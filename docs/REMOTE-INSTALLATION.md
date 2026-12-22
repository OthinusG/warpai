# Remote companion installation

[English](REMOTE-INSTALLATION.md) | [简体中文](REMOTE-INSTALLATION.zh-CN.md)


Warpai 2.0.2 uses the remote component installed for the SSH account. Install it
once on each remote machine, then connect from an ordinary Warpai terminal:

```sh
ssh user@host
cd /absolute/path/to/project
```

An existing SSH host nickname also works. There is no required SSH alias setting,
project-path form or companion-path field. System OpenSSH handles authentication,
jump hosts and host-key review. Warpai follows confirmed shell session metadata;
installation alone does not make an opaque SSH session report its working directory.
Use Warpai's SSH shell integration when the panel requests it. At a remote
PowerShell prompt, select **Integrate PowerShell** in the SSH terminal banner.
This loads integration only in that session; no profile file is written.

## Install on the remote machine

Choose the installer for the **remote** operating system and architecture.

| Remote system | Package | Installation |
| --- | --- | --- |
| Linux x64 | [Self-contained installer](https://github.com/OthinusG/warpai/releases/download/v2.0.2/WarpaiCompanion-6.2.0-linux-x64.run) | Run `sh WarpaiCompanion-6.2.0-linux-x64.run`. |
| macOS Apple silicon | [DMG](https://github.com/OthinusG/warpai/releases/download/v2.0.2/WarpaiCompanion-6.2.0-macos-arm64.dmg) | Open the image and double-click **Install Warpai Companion.command**. |
| Windows x64 | [EXE installer](https://github.com/OthinusG/warpai/releases/download/v2.0.2/WarpaiCompanion-6.2.0-windows-x64-setup.exe) | Run the installer under the remote SSH account. |

The packages contain the correct executable, checksum, version/source manifest and
license notices. No manual extraction or executable-path entry is required. Unix
installation sets executable permissions; Windows uses a per-account installer.
Both use the stable account location:

- Linux/macOS: `~/.config/warpai/bin/warpai-companion`
- Windows: `%USERPROFILE%\.config\warpai\bin\warpai-companion.exe`

Install using the same account you use for SSH. Reinstalling the newer package
updates the component in the same location. Keep the desktop and remote installer
from the same release; protocol compatibility is checked before project binding.

## Connect and troubleshoot

Companion 6.2.0 bundles a private Git runtime. Explorer/file operations,
Agent coordination and the MCP bridge run
inside Companion; code/text and Markdown preview render in the desktop app.
These features do not require a separate Git, Python, Node, tmux or socat
installation on the remote account. Vendor Agent CLIs retain their own runtimes
and authentication. SSH/SFTP and session shell integration remain transport
prerequisites. Private Git does not change the account's PATH or replace system Git.
Use `warpai-companion --check-runtime` at its installed absolute path to verify
the bundled runtime.

Select the SSH terminal and enter the project with `cd`. The collaboration panel
uses the confirmed remote home, OS and directory to locate and probe the companion.
If it is missing, cannot execute or has an incompatible protocol, install/update
with the matching package and select **Reconnect**. Changing host, account, terminal
or project fences outstanding responses; disconnected state is stale and cannot write.

The companion starts its existing private account service on demand and exits
after 60 idle seconds once connections and active Agents end. Installation
does not register another system service, change shell startup files or PATH,
copy credentials, edit SSH configuration or replace vendor commands. Install and
authenticate CLI agents with their own tools on the remote machine.

## Start a remote agent

In **Settings > Features > Agent communication**, enable **SSH Remote**, select
its confirmed SSH account and enable the discovered Agents you want to use.
Warpai configures `warpai-ssh-com` in each selected Agent's remote configuration.
Start that Agent in a new remote terminal session. See the [SSH setup guide](SSH-INSTALLATION.md#53-configure-per-agent-mcp)
for installation, rescanning and account-specific settings.

The explicit Companion entry is also available. For example, on Linux/macOS
with a native Codex executable on PATH:

```sh
"$HOME/.config/warpai/bin/warpai-companion" agent "$PWD" codex "$(command -v codex)"
```

The entry accepts `agent <absolute-project-root> <program> <absolute-vendor-executable>
[vendor-arguments...]`. Use the same root selected by `cd` and the original installed
vendor executable; optional arguments follow it. On Windows PowerShell, invoke
`& "$env:USERPROFILE\.config\warpai\bin\warpai-companion.exe" agent` with that
same argument sequence and native absolute paths. The owned agent keeps interactive
terminal IO and uses the existing remote MCP adapter. This does not add an alias,
change PATH or replace the vendor installation.

Use Project mode for communication in the current project. For parallel changes
in one repository, switch the panel to Worktree, select an active Coordinator,
create worktrees and start worker Agents in those directories with the same
entry above. Bind the active workers in the panel; creating a worktree does not
start an Agent. All participants must use the same SSH host/account and actual
Git repository. The Coordinator assigns tasks, requests peer review and performs
integration and final commits through the SSH terminal.

## Linux

Run the Linux installer under your SSH account. Open the SSH terminal and use
`cd` to select the project after shell integration confirms the remote session.

## macOS

Open the companion DMG under your SSH account and run its install command.
Connect in the terminal and select the project with `cd`.

## Windows

Run the per-account companion EXE. At the remote PowerShell prompt, select
**Integrate PowerShell** in Warpai's SSH terminal banner, then use `cd`.
Native Windows OpenSSH does not support ControlMaster; the companion control
connection uses the same destination/options with system key or SSH-agent
authentication. A password-only login cannot authenticate that independent
noninteractive connection. The terminal remains usable; the panel explains
authentication failure and offers reconnect. No password is stored.

Reference: [Microsoft Win32-OpenSSH scope](https://github.com/PowerShell/Win32-OpenSSH/wiki/Project-Scope).

## Direct WSL on Windows

Warpai for Windows bundles the dedicated WSL Companion payload. Open a WSL
terminal, then enable **WSL communication** in
**Settings > Features > Agent communication**, select the distribution and
Linux user, and check **Install WSL Companion**.

The installer streams the bundled payload over `wsl.exe` standard input without
an external download. The dedicated service lives at
`~/.config/warpai/wsl/bin/warpai-wsl-companion`; the SSH Linux `.run` package does
not install this service. WSL files travel through bounded stdio chunks without
an SSH daemon or SFTP.

After entering your Linux project directory, Explorer, editing, previews, Review
and Agent collaboration follow the confirmed WSL project. Distributions, users
and Windows-local projects remain isolated. See the [WSL installation guide](WSL-INSTALLATION.md)
for complete installation, MCP configuration and troubleshooting steps.

## Keep an SSH task running

In the participating Bash, Zsh or PowerShell shell inside Warpai, start a
guarded task with `warpai run program arguments --name task1`. Press Ctrl+B
then lowercase q to detach. Edit **Detach guarded task** in **Settings > Keys**
to change the shortcut. The command continues after Warpai closes. Reconnect
normally, then manage it from **Warpai Processes** with Keep, Unkeep, Resume,
Rename and Stop actions, or use `warpai list`, `warpai resume task1` and
`warpai stop task1`. A confirmed exited task disappears from the live list.
Unkeep requires an attached writer; resume a detached retained task first.
Stop reports requested versus observed exit and preserves unrelated work.

Direct foreground commands in supported native shells are also managed
workloads and appear in **Warpai Processes** with Keep, Unkeep and Resume
actions. **Agents** handles collaboration, Send to Agent and History; retention
controls do not require an Agent registration. Ordinary commands keep their
existing lifetime, shell background jobs are not adopted and a host restart
ends native tasks. Use `--background` at launch to return immediately,
`warpai logs task1` to read isolated retained output when available and
`warpai rename task1 task2` to change its display label. `warpai list --json`
returns machine-readable current workloads. When labels collide, pass the
workload ID from `warpai list` or **Warpai Processes** with `--id`.

The command comes from the matching Companion and is scoped to the current
Warpai shell. It does not install a global command or modify shell profiles.
