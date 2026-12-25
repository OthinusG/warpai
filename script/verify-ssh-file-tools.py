#!/usr/bin/env python3
"""Run file acceptance against an owned loopback SSH server, optionally capturing UI."""
import argparse
import getpass
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import struct
import zlib
import tempfile
import time
import uuid


def checked_run(command, *, timeout, **kwargs):
    # Windows' capture supervisor must not retain orphan test/GUI descendants.
    process = subprocess.Popen(command, **kwargs)
    try:
        returncode = process.wait(timeout=timeout)
    except subprocess.TimeoutExpired:
        if os.name == "nt":
            try:
                subprocess.run(["taskkill", "/PID", str(process.pid), "/T", "/F"],
                               stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=10)
            except (OSError, subprocess.TimeoutExpired):
                pass
            finally:
                if process.poll() is None:
                    process.kill()
                process.wait(timeout=10)
        else:
            process.kill()
            process.wait(timeout=10)
        raise
    if returncode:
        raise subprocess.CalledProcessError(returncode, command)


def wait_for_master(master, config, socket):
    deadline = time.monotonic() + 10
    while master.poll() is None and time.monotonic() < deadline:
        if socket.exists():
            ready = subprocess.run(
                ["ssh", "-F", str(config), "-S", str(socket), "-O", "check", "warpai-test"],
                stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                timeout=2,
            )
            if ready.returncode == 0:
                return
        time.sleep(0.025)
    raise RuntimeError("Owned SSH master unavailable")


def main():
    print("Owned SSH fixture stage: prepare", flush=True)
    parser = argparse.ArgumentParser(__doc__)
    parser.add_argument("--capture", type=Path)
    parser.add_argument("--languages", nargs="+", choices=["en", "zh-Hans", "zh-Hant"], default=["en"])
    parser.add_argument("--guardian", action="store_true", help="Run guarded SSH in a disposable CI account")
    args = parser.parse_args()
    windows = os.name == "nt"
    if args.guardian and os.environ.get("GITHUB_ACTIONS") != "true":
        parser.error("Guardian SSH acceptance requires a disposable CI account")
    server = "C:/Windows/System32/OpenSSH/sshd.exe" if windows else (shutil.which("sshd") or "/usr/sbin/sshd")
    if windows:
        os.environ["PATH"] = str(Path(server).parent) + os.pathsep + os.environ.get("PATH", "")
    if not Path(server).is_file():
        raise SystemExit("Owned SSH acceptance requires the native OpenSSH server")
    # Keep POSIX fixtures under the owner home: sshd StrictModes rejects shared temp ancestors.
    with tempfile.TemporaryDirectory(prefix="warpai-ssh-check-", dir=Path.home(), ignore_cleanup_errors=windows) as temporary:
        fixture = Path(temporary)
        root = fixture / "SSH project with spaces 多语言"
        root.mkdir()
        for name in ["host", "client"]:
            subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", str(fixture / name)], check=True)
        if windows:
            for name in ["host", "client", "client.pub"]:
                subprocess.run(["icacls", str(fixture / name), "/inheritance:r", "/grant:r", f"{getpass.getuser()}:F", "*S-1-5-18:F", "*S-1-5-32-544:F"], check=True, stdout=subprocess.DEVNULL)
            subprocess.run(["icacls", str(fixture / "host"), "/setowner", "*S-1-5-18"], check=True, stdout=subprocess.DEVNULL)
            subprocess.run(["icacls", str(fixture / "host"), "/remove", getpass.getuser()], check=True, stdout=subprocess.DEVNULL)
        public = (fixture / "host.pub").read_text().split()
        (fixture / "known_hosts").write_text(f"[127.0.0.1]:22222 {public[0]} {public[1]}\n")
        native = fixture.as_posix()
        (fixture / "server.conf").write_text(
            f'Port 22222\nListenAddress 127.0.0.1\nHostKey "{native}/host"\n'
            f'AuthorizedKeysFile "{native}/client.pub"\n'
            'PasswordAuthentication no\nKbdInteractiveAuthentication no\nStrictModes yes\n'
            + ("" if windows else "UsePAM yes\n")
            + ('Subsystem sftp C:/Windows/System32/OpenSSH/sftp-server.exe\n' if windows else 'Subsystem sftp internal-sftp\n')
        )
        config = fixture / "client.conf"
        host_settings = f' HostName 127.0.0.1\n Port 22222\n User {getpass.getuser()}\n IdentityFile "{native}/client"\n IdentitiesOnly yes\n UserKnownHostsFile "{native}/known_hosts"\n'
        config.write_text(f'Host warpai-test\n{host_settings}')
        jump_config = fixture / "jump.conf"
        jump_config.write_text(f'Host warpai-test\n ProxyJump warpai-bastion\n{host_settings}Host warpai-bastion\n{host_settings}')
        (root / "preview.md").write_text("# Remote project\n\n![Remote image](image.png)\n\n[Open code](example.rs)\n", encoding="utf-8")
        def chunk(kind, data):
            return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
        png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 240, 80, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress((b"\0" + b"\x44\x77\xaa" * 240) * 80)) + chunk(b"IEND", b"")
        (root / "image.png").write_bytes(png)
        (root / "example.rs").write_text('fn main() { println!("Remote original"); }\n')
        for command in [["init", "--initial-branch=main"], ["add", "--", "."], ["-c", "user.name=Warpai Fixture", "-c", "user.email=fixture@example.invalid", "-c", "core.hooksPath=", "commit", "-m", "Fixture base"]]:
            subprocess.run(["git", *command], cwd=root, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        (root / "example.rs").write_text('fn main() { println!("Remote changed"); }\n')
        command = [server, "-D", "-e", "-f", str(fixture / "server.conf")]
        if not windows and os.geteuid() != 0 and os.environ.get("GITHUB_ACTIONS") == "true":
            command = ["sudo", "-n", *command]
        # Never publish daemon logs: only controlled return codes are diagnostic output.
        with (fixture / "server.log").open("w") as log:
            service = "warpai-file-check-" + uuid.uuid4().hex if windows else None
            if windows:
                subprocess.run(["sc.exe", "create", service, "binPath=", f'"{server}" -f "{fixture / "server.conf"}" -E "{fixture / "server.log"}"', "start=", "demand"], check=True, stdout=subprocess.DEVNULL)
                subprocess.run(["sc.exe", "start", service], check=True, stdout=subprocess.DEVNULL)
                daemon = None
            else:
                daemon = subprocess.Popen(command, stdout=subprocess.DEVNULL, stderr=log)
            try:
                print("Owned SSH fixture stage: connect", flush=True)
                for _ in range(30):
                    probe = subprocess.run(["ssh", "-F", str(config), "-oBatchMode=yes", "-oStrictHostKeyChecking=yes", "warpai-test", "echo", "ready"], stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, timeout=10)
                    if probe.returncode == 0:
                        break
                    time.sleep(0.2)
                else:
                    diagnostic = (fixture / "server.log").read_text(errors="replace")
                    reasons = [label for marker, label in [("bad ownership", "host-key ownership"), ("bad permissions", "key permissions"), ("Bad owner", "file ownership"), ("no hostkeys", "host-key admission"), ("Bad configuration", "server configuration")] if marker.lower() in diagnostic.lower()]
                    reason = ", ".join(reasons) or ("connection refused" if b"refused" in probe.stderr.lower() else "authentication rejected")
                    raise RuntimeError(f"Owned loopback SSH failed: {reason}")
                env = os.environ.copy()
                print("Owned SSH fixture stage: sftp", flush=True)
                batch = f'get "{root.as_posix()}/preview.md" "{fixture.as_posix()}/sftp-preview.md"\n'
                transfer = subprocess.run(["sftp", "-F", str(config), "-b", "-", "warpai-test"], input=batch.encode(), stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, timeout=30)
                if transfer.returncode:
                    output = transfer.stderr.lower()
                    labels = [label for marker, label in [(b"subsystem", "subsystem"), (b"permission denied", "permission"), (b"no such file", "path"), (b"not found", "path"), (b"connection", "connection")] if marker in output]
                    raise RuntimeError("Owned native SFTP failed: " + ", ".join(sorted(set(labels))))
                assert (fixture / "sftp-preview.md").read_bytes() == (root / "preview.md").read_bytes()
                companion = Path("target/debug/warpai-companion" + (".exe" if windows else "")).resolve()
                env.update(WARP_TEST_SSH_CONFIG=str(config), WARP_TEST_REMOTE_ROOT=str(root), WARP_TEST_COMPANION_PATH=str(companion))
                if args.guardian:
                    if windows:
                        acceptance = "controlled_windows_ssh_guardian_retains_exact_conpty"
                    else:
                        agent = next(path for path in Path("target/debug/deps").glob("managed_agent-*") if path.is_file() and os.access(path, os.X_OK))
                        env["WARP_TEST_AGENT_FIXTURE"] = str(agent.resolve())
                        acceptance = "controlled_ssh_guardian_retains_exact_run_across_bridge_exit"
                    print("Owned SSH fixture stage: guarded reconnect", flush=True)
                    checked_run(["cargo", "test", "-p", "warp-agent-bus", "--test", "ssh_companion",
                                 "--locked", "--", "--ignored", "--exact",
                                 acceptance],
                                env=env, timeout=180)
                test = ["cargo", "test", "-p", "warp-agent-bus", "--test", "ssh_companion", "native_ssh_file_tools_", "--locked", "--", "--ignored", "--test-threads=1"]
                print("Owned SSH fixture stage: direct-tests", flush=True)
                checked_run(test, env=env, timeout=120)
                jump_env = dict(env, WARP_TEST_SSH_CONFIG=str(jump_config))
                print("Owned SSH fixture stage: jump-tests", flush=True)
                checked_run(test, env=jump_env, timeout=120)
                print("Owned ProxyJump SSH/SFTP file acceptance passed")
                if args.capture:
                    remote_home = fixture / "remote-home"
                    installed = remote_home / ".config" / "warpai" / "bin" / companion.name
                    installed.parent.mkdir(parents=True)
                    shutil.copy2(companion, installed)
                    env["WARP_TEST_REMOTE_HOME"] = str(remote_home)
                    env["WARP_TEST_COMPANION_PATH"] = str(installed)
                    print("Owned SSH fixture stage: installed-tests", flush=True)
                    checked_run(test, env=env, timeout=120)
                    capture_install_backup = {}
                    capture_installed = capture_manifest = None
                    if not windows:
                        capture_home = Path.home()
                        capture_bin = capture_home / ".config" / "warpai" / "bin"
                        capture_bin.mkdir(parents=True, exist_ok=True)
                        capture_installed = capture_bin / companion.name
                        capture_manifest = capture_bin / "companion-manifest.json"
                        for path in (capture_installed, capture_manifest):
                            if path.is_file():
                                capture_install_backup[path] = path.read_bytes()
                        shutil.copy2(companion, capture_installed)
                        capture_installed.chmod(0o700)
                        capture_manifest.write_text(json.dumps({
                            "sha256": hashlib.sha256(capture_installed.read_bytes()).hexdigest(),
                        }) + "\n")
                        capture_manifest.chmod(0o600)
                        env["WARP_TEST_REMOTE_HOME"] = str(capture_home)
                        env["WARP_TEST_COMPANION_PATH"] = str(capture_installed)
                        probe = lambda *command: subprocess.check_output(
                            ["ssh", "-F", str(config), "-oBatchMode=yes", "-oStrictHostKeyChecking=yes", "warpai-test", *command],
                            text=True, timeout=15,
                        ).strip()
                        env["WARP_TEST_REMOTE_HOSTNAME"] = probe("hostname")
                        env["WARP_TEST_REMOTE_USER"] = probe("id", "-un")
                    executable = args.capture.resolve()
                    capture_timeout = 750 if windows and env.get("WARP_TEST_WSL_ROOT") else 450
                    try:
                        for language in args.languages:
                            print("Owned SSH fixture stage: capture", flush=True)
                            env["WARPAI_CAPTURE_LANGUAGE"] = language
                            # A fresh master fences channels left by the previous capture process.
                            with tempfile.TemporaryDirectory(prefix="wssh-", dir=None if windows else "/tmp") as sockets:
                                master = None
                                try:
                                    if not windows:
                                        socket_directory = Path.home() / ".ssh"
                                        socket_directory.mkdir(mode=0o700, exist_ok=True)
                                        socket = socket_directory / ("warpai-test-" + uuid.uuid4().hex)
                                        master = subprocess.Popen(["ssh", "-F", str(config), "-M", "-S", str(socket), "-N", "-oBatchMode=yes", "-oStrictHostKeyChecking=yes", "warpai-test"], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                                        wait_for_master(master, config, socket)
                                        assert master.poll() is None, "Owned SSH master exited before capture"
                                        # Match the native shell hook instead of hiding home expansion behind an absolute fixture.
                                        env["WARP_TEST_SSH_SOCKET"] = "~/.ssh/" + socket.name
                                    checked_run([str(executable)], cwd=executable.parent, env=env, timeout=capture_timeout)
                                finally:
                                    if master is not None:
                                        print(f"Owned SSH master alive after capture: {master.poll() is None}", flush=True)
                                        master.terminate()
                                        master.wait(timeout=10)
                    finally:
                        if not windows and capture_installed is not None:
                            for path, data in capture_install_backup.items():
                                path.write_bytes(data)
                            for path in (capture_installed, capture_manifest):
                                if path.is_file() and path not in capture_install_backup:
                                    path.unlink()
                print("Owned native SSH/SFTP file acceptance passed")
            finally:
                if windows:
                    subprocess.run(["sc.exe", "stop", service], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                    subprocess.run(["sc.exe", "delete", service], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                else:
                    daemon.terminate()
                    daemon.wait(timeout=10)


if __name__ == "__main__":
    main()
