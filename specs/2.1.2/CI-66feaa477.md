# Native Resume verification and repair plan

Tested fix/2.1.2 at 66feaa477 on 2026-12-27. Both protocol jobs,
both desktop build modes and the ordinary Windows UI capture passed.
The native Resume release gate remains open.

## Evidence

- [macOS capture](https://github.com/OthinusG/warpai/actions/runs/52037505799/job/160898302312)
  reached WaitRemote with SshArgsMissing after opening and focusing the
  split. Host and user matched. The new session had no SSH argument vector.
  The matching check correctly rejected it.
- [WSL acceptance](https://github.com/OthinusG/warpai/actions/runs/52037621869)
  timed out at WaitRemote with WslUnknownSent in en, zh-Hans and zh-Hant.
  The host sent the unknown-shell probe. The test observed neither confirmed
  guest attachment nor PID continuity. This also occurred on 401dc8d70.
- [Windows desktop](https://github.com/OthinusG/warpai/actions/runs/52037505799/job/160898302247)
  completed the ordinary three-language capture without WSL.
  Usage fixtures only seed Codex, Claude and OpenCode Zen. This gate cannot
  establish Qoder icon contrast.

## Proposed work

1. Use the fix-errors workflow to reproduce the SSH route loss. Compare the
   preexec event, active block command and session inheritance before and
   after shell reinitialization. Record presence and equality only. Test
   wrapped commands and quoted arguments. Preserve the full route check.
2. Trace the Windows PTY write and guest InitSubshell and InitShell events.
   Distinguish a missing guest prompt from an unrecognized response before
   changing bootstrap timing. Do not blindly retry or assume the guest shell.
3. Include Qoder and Qoder CN in native toolbar and panel fixtures for light
   and dark themes. Include terminal::cli_agent:: in the desktop test filters.

## Revalidation

Run cargo test --locked -p warpai --lib -- guardian_resume terminal::cli_agent::
and both desktop checks. Repeat validate-agent-communication.yml at the same
candidate SHA with capture_ui and check_app enabled, then native_windows_only
and wsl_acceptance enabled. Require the same PID, original directory and
verified route in a new split, followed by Unkeep and targeted Stop.

## Implementation contract

- Bind a staged SSH command to the exact preexec report on its own terminal.
  Consume it once during shell initialization. Reject missing, mismatched or
  stale reports and keep the host, user and argument checks.
- Launch a WSL split using the existing native WSL starter with an explicit
  user for shell discovery, home lookup and PTY launch. Do not persist the
  account in settings. Fail closed if the requested shell cannot be started.
- Exercise light and dark Qoder usage fixtures, preserving the existing
  account counts and ordinary shell launch defaults.

## Follow-up after 2811d1c90

All WSL jobs reached ChangeDirectory with a verified guest function. The
macOS SSH job still lacked the arguments. Bind the transport to the input
dispatch and consume it only on a native SSH handshake. Use the guest's
initial working directory and confirm its prompt path. Match a completed
directory change by submission block and confirmed directory when display
text is incomplete. Never accept a truncated command prefix.

## Follow-up after 84e75e345

Windows Simplified Chinese completed both reattachments. The English
capture attempted navigation before the active route had settled. Require
a fresh catalog for the focused source before operating on a row. Permit
navigation while a catalog changes, without transferring any row action.
The macOS SSH dispatch and parent existed but the reconstructed arguments
were absent. Transfer the already validated argument vector through the
per-pane Sessions model to the first matching native handshake. Preserve
divergent arguments as a hard failure.

## Follow-up after b32450d47

All three WSL captures passed. The SSH session now matches the complete
route, but directory change timed out. Wait for the remote shell's first
usable prompt before changing directories. A successful command on the
submitted block and a new prompt at the resolved root are authoritative
even if the rendered command text is absent. Track readiness without logging
command text, identities or paths.
