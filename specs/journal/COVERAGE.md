# Journal source audit and implementation gates

2026-12-28, macOS. Versions are local executable probes, not live capture
results. Windows and Linux vendor runs are outstanding for every row.
The table covers managed launch, direct CLI and resume. None currently
establishes a trusted Journal binding on any of those paths. The explicit launcher is tracked separately below. A dash means
no tested version. Use the registry for aliases, including Windows cmd exclusion.

| Registry | Version | Existing evidence and missing proof |
| --- | --- | --- |
| Codex | 0.180.0 | OSC 9 status only. Check scoped hook trust and turn ID on resume. |
| DeepSeekHarness | 0.2.0-rc.2 | tui profile missing locally. Verify profile overlay and committed reply identity. |
| Claude | 2.1.332 | --settings and --resume. OSC Stop may include text but lacks authenticated turn ID. |
| QoderCN | 1.2.5 | --resume and --session-id. Persistence optional. Verify committed message cursor. |
| Gemini | - | OSC Stop |
| Amp | - | No listener |
| Droid | - | No listener |
| OpenCode | - | OSC Stop |
| Copilot | - | No listener |
| Pi | - | No listener |
| OhMyPi | - | OSC Stop |
| Auggie | - | Community OSC Stop |
| CursorCli | - | No listener |
| Goose | - | No listener |
| Hermes | - | No listener |
| Vibe | - | No listener |
| Antigravity | 1.6.3 | No listener |
| Grok | - | OSC 9 status only |
| CommandCode | 1.100.3 | No listener |
| Qoder | - | No listener |
| Trae | - | No listener |
| Unknown | - | Custom regex identifies no trusted provider |

See app/src/terminal/cli_agent_sessions/listener/mod.rs and event/v1.rs.
OSC is terminal output. Never open transcript_path or trust query, response,
session_id or cwd from it. No listener means no structured session event in
this module. MCP readiness alone is insufficient.

## Experimental explicit launcher · 2026-12-30

From a local Warpai shell, `warpai journal run claude [args...]` passes scoped
UserPromptSubmit and Stop commands via --settings. An existing --settings
argument fails closed. `warpai journal codex-hooks` prints a JSON fragment
for review. Merge its two command entries into the corresponding arrays
without replacing existing hooks. Review them in Codex /hooks before using
`warpai journal run codex [args...]`. No installation or trust changes occur
automatically. Without a launch binding the hook exits without reading stdin.
The launch lock limits lifetime. Descendants inherit the binding, so this
does not authenticate a particular vendor against a malicious child.

Other registered commands can run a cooperating adapter. It invokes
`"$WARPAI_JOURNAL_BIN" journal hook` with the PLAN.md JSON contract on stdin
(up to 1 MiB). They have no bundled native converters yet. No ordinary
desktop launch, direct CLI invocation or remote session is automatically
enabled. The explicit launcher currently uses the local default profile.

The private inbox and per-day checkpoints under ~/.config/warpai/library/.journal
feed dated Journal, Diary and bounded diary-brief files. A writer lock covers
replay and publication. Resolve an edit conflict using the recovery copy
before running `warpai journal retry`. A pending conflict can delay other
publications. No model receives excerpts. A narrative diary, automatic
desktop activation, profile isolation and cross-platform vendor qualification
are outstanding.

Isolated Rust tests exercise the registry writer with synthetic pairs.
A subprocess smoke test used simulated Claude, Codex and generic producers.
These results do not qualify any installed CLI.

## Tasks and acceptance

1. Exercise the normalized two-turn fixture against every registry row in
   desktop CI. Check replay, cross-project separation, day rollover, consent
   revocation, plaintext filtering and edit preservation. Fixtures assume
   trusted completed pairs and cannot qualify a vendor.
2. Before wiring capture, demonstrate fresh and resumed sessions in disposable
   profiles with a coexisting personal hook and a negative external run.
   Require a verified run channel, start cursor and stable completion marker.
   Do not offer a recording switch until a source passes.
3. Before shipping, exercise durable queue recovery, owner permissions,
   cross-window contention and native settings on all desktops per PLAN.md.

## Proposed Companion journal v1 contract

Negotiate journal_v1 independently. Absent capability, mismatched authenticated
account, changed host key or WSL distro, and revoked guest consent all deny
capture and import. Keep the guest generation and verified run local to that
guest. Explicit import lists sanitized Markdown by opaque ID, byte length
and digest. Resolve IDs inside the guest export root and verify digest before
atomic publication under a route-specific directory. Use SFTP for SSH and
bounded Companion chunks for WSL. Abort on disconnect and renegotiate before
retry. No automatic summary or provider submission.

## Isolated executable probes

Claude Code 2.1.332 on macOS, temporary HOME and config, per-invocation
--settings, --print and --continue, loopback synthetic provider. Two invocations
returned the expected fixture text. SessionStart, UserPromptSubmit and Stop
fired in order twice. The same session_id survived resume, prompt_id matched
within each pair and differed between turns. Both last_assistant_message
values matched the fixture. No transcript lookup was needed. This verifies
headless hook fields only. Interactive launch, trustworthy channel binding
and coexistence with personal hooks remain open.

Without a signed-in disposable profile, Claude reached submit but not Stop.
Codex exec and QoderCN print exited before a completed turn. The DSH tui
profile was unavailable. No personal credentials or transcripts were used.
