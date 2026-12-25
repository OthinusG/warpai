#!/usr/bin/env python3
"""Publish only source-owned step names from an isolated capture failure."""
import argparse
import json
import os
from pathlib import Path
import re


def failed_steps(source: str, log: str) -> list[str]:
    allowed = set(re.findall(r'TestStep::new\(\s*"([^"\n]+)"\)', source))
    observed = re.findall(r"Test step '([^'\n]{1,200})' failed", log)
    return sorted(set(observed).intersection(allowed))


def failed_assertions(source: str, log: str) -> list[str]:
    allowed = set(re.findall(r'add_named_assertion(?:_with_data_from_prior_step)?\(\s*"([^"\n]+)"', source))
    observed = re.findall(r"Native checkpoint failed: ([^\n]{1,200})", log)
    return sorted(set(observed).intersection(allowed))


def failed_fixture_tests(source: str, log: str) -> list[str]:
    allowed = set(re.findall(r"async fn (native_ssh_file_tools_[a-z0-9_]+)\(", source))
    observed = set(re.findall(r"test (native_ssh_file_tools_[a-z0-9_]{1,150}) \.\.\. FAILED", log))
    return sorted(allowed.intersection(observed))


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--log", type=Path, action="append", required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--exit-code", type=int, required=True)
    args = parser.parse_args()
    source = Path(__file__).resolve().parents[1] / "app/src/agent_communication/panel.rs"
    panel_source = source.read_text(encoding="utf-8") + source.with_name("panel_processes.rs").read_text(encoding="utf-8")
    log = "\n".join(log.read_text(errors="replace") for log in args.log)
    for checkpoint in args.output.parent.rglob("checkpoint-assertion.txt"):
        log += "\nNative checkpoint failed: " + checkpoint.read_text(errors="replace")
    panic_records = "\n".join(checkpoint.read_text(errors="replace") for checkpoint in args.output.parent.rglob("checkpoint-panic.txt"))
    for name in ["checkpoint-panic.txt", "checkpoint-singleton.txt", "checkpoint-agent-projection.txt", "checkpoint-deadline.txt", "checkpoint-tree.txt", "checkpoint-worktree.txt", "checkpoint-worktree-creation.txt", "checkpoint-worktree-error.txt", "checkpoint-private-git.txt", "checkpoint-private-git-runner.txt", "checkpoint-wsl-phase.txt", "checkpoint-guardian-resume.txt"]:
        for checkpoint in args.output.parent.rglob(name):
            log += "\n" + checkpoint.read_text(errors="replace")
    locations = sorted({location for location in re.findall(r"((?:app|crates)/[A-Za-z0-9_./-]+\.rs:\d+:\d+)", panic_records.replace("\\", "/")) if (source.parents[3] / location.rsplit(":", 2)[0]).is_file()})
    diagnostic = {
        "source": os.environ.get("GITHUB_SHA", "local"),
        "exit_code": args.exit_code,
        "ssh_master_alive": [value == "True" for value in re.findall(r"^Owned SSH master alive after capture: (True|False)$", log, re.MULTILINE)],
        "fixture_stages": re.findall(r"^Owned SSH fixture stage: (prepare|connect|sftp|direct-tests|jump-tests|installed-tests|capture)\r?$", log, re.MULTILINE),
        "fixture_exceptions": sorted(set(re.findall(r"^(?:subprocess\.)?(TimeoutExpired|CalledProcessError|UnicodeDecodeError|UnicodeEncodeError|FileNotFoundError|PermissionError|RuntimeError|AssertionError):", log, re.MULTILINE))),
        "fixture_trace_lines": [int(line) for line in re.findall(r'File "[^"\n]*[\\/]verify-ssh-file-tools\.py", line (\d{1,4}),', log)],
        "fixture_test_failures": failed_fixture_tests((source.parents[3] / "crates/agent_bus/tests/ssh_companion.rs").read_text(encoding="utf-8"), log),
        "fixture_panic_locations": sorted(set(re.findall(r"(crates/agent_bus/tests/ssh_companion\.rs:\d{1,5}:\d{1,4})", log.replace("\\", "/")))),
        "failed_steps": failed_steps(panel_source, log),
        "failed_assertions": failed_assertions(panel_source, log),
        "connection_errors": sorted(set(re.findall(r"Native SSH file failure: (InvalidProfile|SshUnavailable|SshAuthenticationUnavailable|ConnectionLost|IncompatibleVersion|StaleAttachment|CompanionUnavailable|FeatureUnavailable|InvalidInput|Conflict|CapacityExceeded|PermissionDenied|NotFound)\b", log))),
        "remote_trees": [dict(zip(["active", "current", "selected", "attached", "error", "roots", "entries"], [value == "true" for value in values[:5]] + [int(value) for value in values[5:]])) for values in re.findall(r"Native SSH tree: active=(true|false), current=(true|false), selected=(true|false), attached=(true|false), error=(true|false), roots=(\d{1,6}), entries=(\d{1,6})\b", log)],
        "worktree_states": [dict(zip(["connected", "form", "joined", "team", "main", "submitting", "query_error", "git_rev_parse", "git_registry"], [value == "true" for value in values[:6]] + [int(value) for value in values[6:]])) for values in re.findall(r"Native Worktree: connected=(true|false), form=(true|false), joined=(true|false), team=(true|false), main=(true|false), submitting=(true|false), query_error=(\d{1,2}), git_rev_parse=(-?\d{1,3}), git_registry=(-?\d{1,3})\b", log)],
        "worktree_creation": [dict(zip(["snapshot", "child", "coordinator", "roles", "candidates", "tabs", "modal"], [value == "true" for value in values[:3]] + [int(value) for value in values[3:6]] + [values[6] == "true"])) for values in re.findall(r"Native Worktree creation: snapshot=(true|false), child=(true|false), coordinator=(true|false), roles=(\d{1,6}), candidates=(\d{1,6}), tabs=(\d{1,6}), modal=(true|false)\b", log)],
        "worktree_read_errors": sorted(set(int(value) for value in re.findall(r"Native Worktree read error: category=(\d{1,2})\b", log))),
        "private_git_errors": sorted(set(int(value) for value in re.findall(r"Native private Git error: code=(\d{1,3})\b", log))),
        "private_git_runner": [dict(stage=int(stage), exit=int(exit_code)) for stage, exit_code in re.findall(r"Native private Git runner: stage=([123]), exit=(-?\d{1,3})\b", log)],
        "panic_locations": locations,
        "missing_singletons": sorted(set(re.findall(r"^Native missing singleton: ([A-Za-z_][A-Za-z0-9_]*::[A-Za-z0-9_:<>, &\[\]();]{1,1000})$", log, re.MULTILINE))),
        "singleton_references": [dict(model=model, present=present == "true", matching=matching == "true") for model, present, matching in re.findall(r"^Native unavailable singleton: ([A-Za-z_][A-Za-z0-9_]*::[A-Za-z0-9_:<>, &\[\]();]{1,1000}) present=(true|false) matching=(true|false)$", log, re.MULTILINE)],
        "agent_projection": [dict(zip(["connected", "remote", "project_uuid", "fixture", "online", "renamed", "run_uuid"], [value == "true" for value in values])) for values in re.findall(r"Native Agent projection: connected=(true|false), remote=(true|false), project_uuid=(true|false), fixture=(true|false), online=(true|false), renamed=(true|false), run_uuid=(true|false)\b", log)],
        "deadline_exceeded": bool(re.search(r"Native collaboration capture exceeded its \d+-second deadline", log)),
        "wsl_phases": sorted(set(re.findall(
            r"^Native WSL capture phase: (start-terminal|configure-guest|seed-guest-session|wait-for-guest-selection|open-guest-explorer|check-local-collaboration|return-to-guest-pane|start-guarded-process|resume-guarded-process|check-guest-settings)$",
            log, re.MULTILINE,
        ))),
        "resume_exit": [dict(code=int(code), category=category) for code, category in re.findall(
            r"^Native resume exit: code=(-?\d{1,10}), category=(permission|connection|guardian|session|terminal|ssh|other)$",
            log, re.MULTILINE,
        )],
        "guardian_resume": [dict(
            scope=scope, attempt=int(attempt),
            **dict(zip(("split", "focus", "source", "pending", "attached", "pid", "writer_busy"),
                       (value == "true" for value in flags))),
        ) for scope, attempt, *flags in re.findall(
            r"^Native guardian resume: scope=(SSH|WSL), attempt=([12]), split=(true|false), focus=(true|false), source=(true|false), pending=(true|false), attached=(true|false), pid=(true|false), writer_busy=(true|false)$",
            log, re.MULTILINE,
        )],
        "guardian_resume_detail": [dict(stage=stage, failure=failure, submitted=submitted == "true", observation=observation) for stage, failure, submitted, observation in re.findall(
            r"^Native guardian resume detail: stage=([A-Za-z]+) failure=([^\r\n]*?) submitted=(true|false) observation=([A-Za-z]+)$",
            log, re.MULTILINE,
        )],
        "remote_editors": [dict(zip(["source", "cache", "loaded"], [value == "true" for value in values])) for values in re.findall(r"Remote editor diagnostic: source=(true|false), cache=(true|false), loaded=(true|false)", log)],
    }
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(diagnostic, indent=2) + "\n")
    print(json.dumps(diagnostic))


if __name__ == "__main__":
    main()
