# Warpai 2.2.0 · Agent Journal

Implementation in progress · 2026-12-30

## User outcome

Turn on **Settings → Features → Agent Journal** once. Finish a conversation in
Codex, continue in Claude Code and start DSH tomorrow. **Open Journal** reveals
readable Markdown for both earlier conversations, grouped by day, with a daily
overview. The first Agent of the day handles the trigger for every source.
No prompt, manual export, dedicated panel or Warpai account is required.

A turn is one user submission and its completed, user-visible Agent response.
A session can contain many turns. Full coverage means every eligible turn since
opt-in, including resumed sessions and missed days. It excludes private reasoning,
tool arguments and results, terminal scrollback, system instructions, nested
Agent internals and historical content from before consent.

## Reference and product decisions

The local Codex and Claude wrappers delegate to shared DSH hooks.
`queue_journal_session.py` accepts Stop and SessionEnd. `daily.py` handles
startup/resume, coordinates a daily lease and checks completion.
`sanitize_journal_sessions.py` includes a QoderCN project reader.
`prepare_journal.py` merges session sections into dated source Markdown and
prepares bounded excerpts for a separate Agent-written diary. These are design
references. Ship no personal paths, Python dependency or knowledge-base access.
Existing personal hooks and their queues remain independent.

- Default off, independent of Agent communication and Guardian. Explain before
  enablement that visible conversations across Warpai projects are stored as
  local plaintext and may contain sensitive material. Scope capture to verified
  Warpai sessions, including recognized direct CLI launches and resumes.
- Enable for the next verified turn. For adapters requiring launch-time setup,
  show “Restart Agent to start recording”. Never restart a running Agent.
- Disable immediately fences late writes, stops readers and removes only owned
  registrations. Discard unpublished staging on disable as disclosed in Settings.
  Keep published Markdown accessible. Re-enable starts a fresh capture interval.
- Use the platform Warpai config root plus `library/` (typically
  `~/.config/warpai/library/`). Open it in the native file manager, including
  while disabled if it exists. Show folder errors and incomplete coverage inline
  using existing settings feedback. Localize all controls in EN, zh-Hans and zh-Hant.
- Target local desktop on macOS, Windows and Linux first. Treat SSH and WSL as
  separate consent and storage domains. The desktop switch alone never authorizes
  guest reads or transfers. See the remote milestone below.

## What the user finds

    library/
      Journal/2026/12/codex_2026-12-22.md
      Diary/2026/12/2026-12-22.md
      .journal/

Use the personal hook pipeline as the behavioral reference. Keep sanitized
pending turns and publication checkpoints private in .journal. Never import
the personal queue. Start with explicit per-launch consent via
`warpai journal run <agent> [args...]`. Bind hook delivery to that live launch.
Accept only bounded top-level final pairs with stable session and turn IDs.
The child adapter contract is a single JSON object on stdin containing
session_id, turn_id, user and assistant strings. Reject extra fields.
Provider and project come from the launcher. Native hooks require independent
schema validation. Test replay across days, interrupted writes, manual edits,
invalid events and isolation with temporary roots before expanding activation.
The experimental desktop switch is default off. Only local recognized commands
without shell overrides may carry the generation to the launcher. Preserve the
original command for agent detection. Exclude WSL, SSH and shared viewers.
Revocation and publication must share a lock. Reject old generations after
re-enable. Validate native builds and registry tests on all three desktop OSes
in the cached communication workflow. Report adapter gaps on the settings row.

Each source file groups turns under stable session headings with project label,
local completion time and offset, followed by **User** and **Assistant** text.
Preserve code blocks and multiline text. Assign each turn to the date of its
completion using the recorded timezone. A resumed session can span days.
The dated diary links to the sessions, lists counts and includes short redacted
request and response excerpts. Mark missing sources and partial days visibly.
Only Journal and Diary are public Markdown trees.

The baseline overview is deterministic and offline. The reference also produces
a narrative summary of work, decisions and open items. For parity, plan a
separately consented summary step using a user-selected existing Agent and
bounded, sanitized excerpts only. Explain possible provider disclosure. Never
send other projects' content implicitly to the first Agent, inject instructions
into the user's turn or grant summary tools filesystem access. Exclude summary
runs from capture. Failure leaves the offline overview intact.

## Integration contract

Use the [CLI registry](../../app/src/terminal/cli_agent.rs) for identity and
[existing coverage](../agent-communication/COVERAGE.md) for launch entry points.
MCP connectivity alone supplies neither a reliable turn boundary nor a full
response. Select the strongest verified source per CLI version.

1. Prefer session-scoped lifecycle hooks plus native structured messages.
   On start/resume bind the vendor session to the verified Warpai run. On
   completion enqueue a reference to the committed turn. SessionEnd only flushes
   confirmed turns. Preserve existing hooks, command arguments and MCP servers.
2. Where hooks are absent, consume structured events or incrementally read an
   explicitly bound session store with stable message IDs and a final marker.
   Use a bounded catch-up read on resume. Skip ambiguous sessions. Never select
   the newest file by time, crawl home directories or scrape the terminal.
3. Use an existing scoped MCP connection only if the client can automatically
   report equivalent verified events. Model-initiated calls are supplemental.
   Journal must work with collaboration disabled. No general journal read,
   arbitrary path, shell execution or cross-project MCP tool.
4. If no safe source exists, report the affected CLI and reason in Settings.
   Track this as a coverage gap. Never count idle, disconnect, permission
   prompts, partial streaming or process exit as a successful reply.

The internal adapter supplies event kind, trusted account/route and run binding,
provider, stable native session and turn IDs, completion time, capture generation
and a bounded source cursor. Derive authority from the registered connection,
never caller-supplied paths or labels. Resolve aliases to one provider. Validate
the source root, owner, file type and size, reject symlink escapes, and read
only eligible records. If stable turn IDs are absent require a tested immutable
message position with rotation detection. Keep the deduplication key independent
of process IDs and reattachment generations.

## Recording and daily reconciliation

1. **At enablement** record the consent boundary and establish source cursors.
   Exclude turns already in progress. No global config rewrite. If a persistent
   hook is unavoidable, preview the exact change, merge only owned entries and
   support safe removal after user edits. Preserve local Codex session-only setup.
2. **At each completion** persist a small pending reference and process it off
   the UI thread. Allowlist visible roles, redact suspected credentials as
   `Sensitive content omitted.` before persistence and skip uncertain records.
   Store a sanitized snapshot promptly for short-lived sources. Publish the
   session section immediately so today's work is readable before tomorrow.
   Key by account/route, provider profile, session and turn. Duplicate Stop,
   SessionEnd and replay events produce one turn. Retry incomplete source flushes.
3. **At the first start, resume or new submission each local day** acquire one
   expiring lease per account and route across windows and providers. Freeze a
   high-water mark, reconcile every registered source up to that point, recover
   missed completions within authorized intervals and rebuild affected daily
   files, including prior dates. This also covers a session left open overnight.
   Later turns update their files incrementally. No midnight daemon.
4. **Commit** under a single writer lock with same-directory atomic replacement.
   Verify expected turn keys and links before advancing each cursor. Record
   daily success only after the whole snapshot passes. Retry failed items on
   later activity without duplicating successes. Recover expired leases and
   crashes between file publication and checkpoint. Never silently overwrite
   user edits. Detect changes against the last published digest, preserve the
   original and write a clearly named recovery Markdown file once per conflict.
5. **Bound resource use** by streaming large sources in batches, retaining
   unfinished cursors and removing staged bodies after verification. Never
   truncate a turn silently. Apply owner-only permissions or equivalent ACLs.
   Logs contain counts and error categories only. Keep Journal separate from
   Memory, collaboration history, backups, telemetry and automatic model context.

## Delivery plan and evidence

| Step | Work and exit condition |
| --- | --- |
| 1. Capability audit | For each registry entry document version, OS, launch/resume paths, event, identity, content source, opt-out cleanup and a synthetic two-turn fixture. Confirm feasibility before promising coverage. |
| 2. Reference adapters | Validate Codex, DeepSeek Harness (DSH), Claude Code and QoderCN first. Prove existing personal hooks coexist and ordinary non-Warpai sessions stay excluded. |
| 3. Shared writer and settings | Deliver consent, queue, immediate Markdown, daily catch-up, folder action and error feedback. Validate with collaboration off and no Companion installed locally. |
| 4. Remaining adapters | Verify Gemini, Amp, Droid, OpenCode, Copilot, Pi, oh-my-pi, Auggie, Cursor, Goose, Hermes, Mistral Vibe, Antigravity, Grok Build, Qoder and Trae. Test aliases and custom/Unknown through the same capability contract. Detection alone grants no access. |
| 5. Remote parity | Specify a versioned Companion capability before implementation. Bind guest capture to confirmed host or distro, account and run with separate consent. For a unified folder require explicit import of sanitized Markdown via existing SSH SFTP or bounded WSL chunks into route-specific subfolders. Test disconnect, old Companion and wrong-account rejection. |
| 6. Release review | Publish the tested matrix, including gaps. Compare it with the live registry. Require verified automatic capture for every named Agent before claiming full coverage. Report remote and narrative-summary acceptance separately. |

## Acceptance tests

- With recording off, no hook changes, transcript reads, queue or journal files.
  Enable, disable during a write, restart and re-enable. No disabled-period
  content appears. Existing hooks, user edits and published files survive.
- Finish two turns, replay Stop and SessionEnd, then resume for a third turn.
  Expect three complete pairs exactly once. Forked sessions omit inherited
  history. Parallel projects with matching vendor IDs remain isolated.
- Start two different Agents simultaneously after three inactive days. Expect
  one reconciliation, all pending dates and working relative links. Exercise
  midnight, timezone changes, late writes, rotation and a long-running session.
- Simulate disk full, locked files, malformed messages, missing sources,
  expired leases and crashes before checkpoint. Verify visible failures,
  bounded retries and no false completion. Ordinary Agent work continues.
- Seed synthetic sensitive strings, tool output, nested messages and malicious
  paths. Assert absence from Markdown, staging, diagnostics and summary inputs.
  Test unsupported clients and unrelated sessions outside Warpai.
- Run focused adapter/writer tests, default and warp_platform app checks, then
  native smoke tests on all three desktops with disposable profiles. Verify
  folder opening, localized controls and direct CLI launches. Record real
  vendor results separately from fixtures. No terminal core changes required
  by this plan.

### Adapter contracts

- DSH adds a run-local Cordis patch after the TUI profile. Observe live
  session/event notices only, accepting user-origin text, the final text
  response and a matching completed turn/end. Exclude child sessions.
- Pi observes interactive input and settled branch entries after a per-input
  cursor. Reject tool-only, failed, cancelled, unpaired or historical entries.
- Qoder and QoderCN use per-launch settings. Stage a cleaned submit and
  matching Stop under the session, then require QueryEnd with end_turn.
  A generated submission ID covers repeated delivery of the completion.
  Full replay of all three events requires native identity qualification.
- No adapter changes user profiles. Verify each producer with artificial
  events, including injected context, failed completion and replay.

- Cursor requires a matching conversation and generation across submit,
  response and completed stop. Gemini requires matching before/after prompts.
- Antigravity binds the first invocation to a validated local UUID log, pins
  creation time and offset, and reads only the bounded suffix at successful
  fully idle Stop. Reject rotation, extra user submissions and incomplete logs.
- oh-my-pi uses the active UI prompt and final agent_end branch cursor.
- Keep ordinary commands without a bundled source native. The explicit run
  command remains available for cooperating adapters under the same switch.

## 2026-12-31 delivery contract

1. Share projection, consent, event filters, queue and launch overlays in the
   existing native Agent Bus library. Verify desktop aliases against the shared
   provider registry. No guest parsing of desktop paths or settings.
2. Companion exposes journal_v1. An authenticated owner runs
   `journal enable` in the guest and can revoke with `journal disable`.
   Keep SSH and WSL storage below separate owner-private library roots. Bind
   managed capture only after the existing broker fence and bridge succeed.
   Preserve vendor executable, cwd, argv, relay and exit status. Never copy
   guest content to the desktop implicitly. Test isolation and revocation.
3. Explicit `journal diary claude` consent authorizes sending only bounded
   redacted prior-day material to that installed CLI. Use isolated working
   directory, no tools or MCP, no nested journal capture. Trigger on startup
   and completed turns. Lock per account/route, checkpoint input digest, retry
   failed days and preserve manual edits. `journal diary off` revokes the grant.
   Test failure, replay, late arrivals, limits, cancellation and output hygiene.
4. Verify the remaining native providers against structured completion sources.
   Never synthesize a completed pair from terminal state or tool output.
   Exercise adapter fixtures, both native build modes, SSH and WSL on CI.

### CI follow-up for bac6cc6d8

The handshake assertion in companion_tests.rs omitted journal_v1. Update
both exact capability fixtures and compile the WSL test connection only on
Windows. Follow fix-errors for diagnostics. Verify on the cached desktop and
Companion workflows, including bound SSH and WSL terminals and Diary stdin.
Re-run cancelled macOS jobs separately if runner capacity is limited.

### Local selection and hook ownership

Reuse Communication's local switch, installed CLI discovery, icon, checkbox
and description layout. Selection is per canonical CLI, independent of MCP,
Diary and guest consent. Start empty, including upgrades. A check authorizes
the indicated launch adapter or installation in the default user profile.
Never accept vendor trust on the user's behalf. Uncheck revokes immediately
and removes only the recorded contribution. A changed or unsupported config
must fail closed with a retry path. Master off revokes every local selection.
Test aliasing, stale sessions, partial failures, preserving existing hooks and
edits, removal, and native screenshots using synthetic view data only.
