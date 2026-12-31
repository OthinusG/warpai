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

## Experimental local launch · 2026-12-30

Enable Agent Journal in Features. The local command dispatch path passes the
consent generation for recognized interactive agent commands. It excludes
shell overrides, shared viewers, SSH and WSL. Other launch paths still need
verification. The CLI also accepts `warpai journal run <agent> [args...]`
when enabled. These commands refer to the desktop binary, not Companion.

| Adapter | Delivery and constraints |
| --- | --- |
| Claude | Launch --settings with UserPromptSubmit and Stop, keyed by prompt_id. |
| Qoder, QoderCN | Launch --settings with [QueryEnd](https://docs.qoder.com/cli/hooks) following submit and Stop. Check that the installed build emits end_turn. |
| DSH | Temporary Cordis patch, live root session events in TUI profiles. No historical transcript access. |
| Pi, oh-my-pi | Temporary extension, [Pi settled event](https://github.com/badlogic/pi-mono/blob/main/packages/coding-agent/docs/extensions.md) or [omp end event](https://github.com/can1357/oh-my-pi/blob/main/docs/extensions.md) and branch cursor. |
| Codex | Review `warpai journal codex-hooks` with existing [Codex hook configuration](https://developers.openai.com/codex/hooks/). Trust the commands in /hooks. |
| Cursor | Review `warpai journal cursor-hooks` for [Cursor hooks](https://cursor.com/docs/hooks). Require a matching generation and a completed stop. |
| Gemini | Review `warpai journal gemini-hooks` for [BeforeAgent and AfterAgent](https://geminicli.com/docs/hooks/reference/). |
| Antigravity | Review `warpai journal agy-hooks` for [PreInvocation and Stop](https://antigravity.google/docs/hooks/?tab=cli). Only a bounded suffix of the known UUID-specific CLI log is eligible. |
| Other named providers | No built-in final-pair adapter. A cooperating source can call `"$WARPAI_JOURNAL_BIN" journal hook` with the PLAN.md contract over stdin (1 MiB maximum). |

Existing --settings arguments skip the overlay. Generated hook fragments are
for review and merging without replacing unrelated entries. No persistent
vendor files or trust changes are installed. Outside a launch, the hook exits
without reading stdin. Descendants inherit the launch binding. The lifetime
lock cannot authenticate a vendor against a malicious child. The default local
profile is assumed. Replaying a full sequence on a client without immutable
turn IDs may duplicate it. These adapters are not yet vendor-qualified.

The private inbox and per-day checkpoints under ~/.config/warpai/library/.journal
feed dated Journal, Diary and bounded diary-brief files. A writer lock covers
replay and publication. Resolve an edit conflict using the recovery copy
before running `warpai journal retry`. A pending conflict can delay other
publications. No model receives excerpts. A narrative diary, full launch
coverage, profile isolation and cross-platform vendor qualification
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

### Guest command contract

The Companion advertises journal_v1 for guest-side capture. Guest consent
belongs to the account running the verified Companion and its SSH or WSL
route. The command set is journal enable, disable, status, retry, run and
diary. Use the matching installed guest binary. No new network endpoint,
desktop transfer, or remote permission inherited from a desktop is implied.
Unconfirmed routes and older binaries have no automatic capture entitlement.
