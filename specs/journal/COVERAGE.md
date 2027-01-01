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

## Experimental local launch · 2026-12-31

Enable Agent Journal in Features and select installed agents. The initial
selection is empty, including upgrades. Selection applies across aliases
and does not require MCP. Rescan after installing another CLI. The eight
temporary adapters below are attached at launch. The other rows use
per-user hook or plugin configuration on selection. Default profiles only,
including OpenCode v2. Review trust prompts in the vendor client. Uncheck
to revoke live recording and remove owned entries. Disabling the master
clears local selections. Configuration conflicts require manual review.
The fragment commands below support inspection and separate guest setup.
Do not also install the same fragment manually on a managed desktop.
 The local command dispatch path passes the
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
| Auggie | Temporary --extension. Pair before_agent_start with a successful agent_end and the final persisted branch entry. |
| Copilot | Temporary [--plugin-dir](https://docs.github.com/en/copilot/how-tos/copilot-cli/customize-copilot/plugins-creating). Match [userPromptSubmitted and agentStop](https://docs.github.com/en/copilot/reference/hooks-reference) to session-state events. |
| Amp | Review `warpai journal amp-plugin` and save as .amp/plugins/warpai-journal.ts in a trusted project. [Active thread start and done](https://ampcode.com/docs/customize/plugins) only. |
| OpenCode | Review `warpai journal opencode-plugin` for .opencode/plugins/warpai-journal.js. Uses the [v2 plugin API](https://opencode.ai/docs/build/plugins/migrate-v1/), matching inbox delivery, visible text, step stop and execution success. Use `opencode-v1-plugin` for chat.message and message.updated clients. |
| Droid | Merge `warpai journal droid-hooks` in [Factory hook settings](https://docs.factory.ai/cli/configuration/hooks-guide). Match UserPromptSubmit, message ID and Stop. |
| Command Code | Merge `warpai journal commandcode-hooks` in [hook settings](https://commandcode.ai/docs/hooks). Pin at SessionStart and advance after each committed Stop. |
| Goose | Review `warpai journal goose-hooks` as hooks/hooks.json inside a [Goose plugin](https://goose-docs.ai/docs/guides/context-engineering/hooks/). |
| Hermes | Merge `warpai journal hermes-hooks` under config.yaml using the [shell hook wire format](https://github.com/NousResearch/hermes-agent/blob/main/agent/shell_hooks/wire.py). Approve post_llm_call in Hermes. |
| Vibe | Merge `warpai journal vibe-hooks` into hooks.toml. Match [pre_agent and post_agent](https://github.com/mistralai/mistral-vibe/blob/main/vibe/app_server/_hook_runner.py) by session and turn. |
| Grok | Merge `warpai journal grok-hooks` into [Grok config.toml](https://github.com/xai-org/grok-build/blob/main/crates/codegen/xai-grok-pager/docs/user-guide/10-hooks.md). |
| Trae | Merge `warpai journal trae-hooks` in [CLI hook settings](https://docs.trae.cn/cli_hooks). Require a top-level prompt and Stop with a final reply. |

Generate fragments on the machine that runs the agent using its own binary.
For SSH or WSL replace `warpai` with the corresponding Companion command.
Only enable a provider after reviewing its trust and disclosure settings.
Once configured, launches and subsequent turns need no manual export.
Copilot, Droid and Command Code require a pre-existing regular session file
at the start hook in the standard home layout, with at most 1 MiB of new
JSONL per turn. New sessions whose file appears later, log rotation, custom
storage, interrupted multi-prompt intervals and incomplete records may skip
capture. No fallback reads of other sessions are permitted.

Existing --settings arguments skip the overlay. Generated hook fragments are
for review and merging without replacing unrelated entries. Generating a fragment alone does not install it or change trust. Outside a launch, the hook exits
without reading stdin. Descendants inherit the launch binding. The lifetime
lock cannot authenticate a vendor against a malicious child. The default local
profile is assumed. Replaying a full sequence on a client without immutable
turn IDs may duplicate it. These adapters are not yet vendor-qualified.

The private inbox and per-day checkpoints under ~/.config/warpai/library/.journal
feed dated Journal, Diary and bounded diary-brief files. A writer lock covers
replay and publication. Resolve an edit conflict using the recovery copy
before running `warpai journal retry`. A pending conflict can delay other
publications. Diary initially contains a deterministic overview. Independently
enable Write Diary with Claude Code or run `warpai journal diary claude`.
The next launch or hook after a date change starts an isolated CLI worker.
Only prior days are eligible. It sends source labels and up to 400 characters
each of the first and last prompts and final answer per session, capped at
64 KiB per day. Provider charges may apply. The worker needs bare-mode
authentication. Failed days retain the local overview and can be retried
with `warpai journal diary retry`. Disable future writes with `warpai journal
diary off`. Revocation prevents publication but cannot recall submitted text.

Isolated Rust tests exercise the registry writer with synthetic pairs.
A subprocess smoke test used simulated Claude, Codex and generic producers.
These results do not qualify any installed CLI.

## Tasks and acceptance

1. Exercise the normalized two-turn fixture against every registry row in
   desktop CI. Check replay, cross-project separation, day rollover, consent
   revocation, plaintext filtering and edit preservation. Fixtures assume
   trusted completed pairs and cannot qualify a vendor.
2. Before declaring vendor support, demonstrate fresh and resumed sessions in disposable
   profiles with a coexisting personal hook and a negative external run.
   Require a verified run channel, start cursor and stable completion marker.
   Keep experimental capture opt-in until qualification.
3. Before shipping, exercise durable queue recovery, owner permissions,
   cross-window contention and native settings on all desktops per PLAN.md.

## Future optional import (outside guest capture)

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
