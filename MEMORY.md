# Project Memory

Updated 2026-12-27. Archives: docs/history/MEMORY-2026-10-{13,19-SSH-MCP,30}.md.

- WarpUI tint masks sample the red channel. A dark SVG rendered through
  to_warpui_icon can be nearly transparent even with correct foreground colors.
  Use full red masks with the tinted renderer and inspect native captures.
- Check CLI marks in the lower-left toolbar and collaboration panel separately
  from tab badges. An alternate-screen CLI can supply a different background
  from the desktop theme. Preview thin marks at 16 px on both surfaces.
- Probe Pi help before MCP setup. Older versions treat unknown commands as
  model prompts. Reserve cmd for the system shell on Windows, including remote
  discovery. OpenCode remote bridge argv must include the installed program.
- Companion 6.2.0 protocol 1 builds can differ in project resolution support.
  Verify the build and __resolve-project capability, not just the version.
  Linux installer and raw review payload evidence is in specs/2.1.2/README.md.
- Ordinary Windows desktop captures omit the WSL Resume gate. Run with
  wsl_acceptance separately. For 66feaa477, see specs/2.1.2/CI-66feaa477.md
  for macOS SSH and Windows WSL observations and validation scope.
- Guardian Resume diagnostics are per command stage. Windows capture on
  af8d6cd19 reached WaitRemote with WslNotInteractive before the PowerShell
  trim fix. Check interactive preexec validation before investigating guest setup.
- Keep Agent request previews safe for lock screens. A stable mailbox count
  alone does not prove deduplication because desktop delivery follows new IDs.
- Warpai 2.2.0 targets opt-in Agent Journal across CLI Agents, with per-turn
  recording, daily reconciliation and a Markdown folder instead of a panel.
  Mirror the personal hook layout in ~/.config/warpai/library/{Journal,Diary}
  with private .journal state. Keep PersonalLibrary and its queues independent.
  Desktop and Companion share the writer. SSH and WSL guests each require
  consent on that account and keep their own library/{ssh,wsl} tree. Never
  transfer guest journals implicitly or authorize model access with capture
  consent. Claude Code Diary is a separate prior-day disclosure grant.
  Local Journal uses an independent opt-in checklist, empty on first enable.
  Unchecking revokes the selected CLI's live grants and removes owned hooks.
  MCP selection and vendor trust must remain independent of Journal.
  The local Journal launch adapters are experimental. OSC and registry fixtures
  cannot qualify native capture. See specs/journal/COVERAGE.md for gates.
- Maximized Code Review occupies the terminal center slot. Appending it
  after the vertical columns leaves an empty center and clips the review.
- SSH retention fixtures nested under a checkout need an independent Git repository
  with a valid HEAD so CLI discovery and Guardian admission agree on the project.
- Offline task cancellation is a coordination decision. Match the original Agent
  and run under the Broker lock. A new session cannot acknowledge an old run.
  Preserve uncertain effects and require separate approval for overlapping work.
  Project recovery rows do not transfer ownership. See specs/2.1.0/TASK-RECOVERY.md.
- Windows native-only captures run per language. SSH resume intermittently missed
  the original PID even on an isolated runner (50523141863, passed on retry).
  A zero exit code alone does not prove reattachment.

- MCP renames must migrate local/SSH/WSL persisted add/get/remove argv and
  server_name together; QoderCN may return status-zero for not-found. See specs/RELEASE.md.

## Working and delivery rules

- Rust builds/native acceptance: GitHub with caches. Local syntax/scripts only; no personal install/config changes.
- Owner's CI monitoring preference: remain in the active working turn, poll every
  30 minutes, and merge only after required checks pass; do not detach a monitor.
- Capture baseline: `fixtures * 8 + 256` PNGs/language, including Memory
  navigation and restore confirmation. Keep the macOS and Windows counts aligned.
  macOS 14 GB runner: incremental off, clean warpai before relink.
- Windows fixtures must retain the real disposable KnownFolder profile; spoofing USERPROFILE can make LocalAppData unavailable.
- Peer wake cancellation fixtures end on captured paste; scheduling all agents
  first can exhaust Claude's Enter delay. Receipts: specs/agent-communication-v2/CI-2026-10-21.md.
- Dependencies: docs/FEATURE-DEPENDENCIES.md; desktop Git stays unbundled.
- Preserve assets/receipts and gh-pages; remove only authorized, merged, clean,
  unused branches/worktrees. Linux packaging: specs/linux-desktop/TECH.md.
  Bullseye Git 2.30.2 needs global safe.directory for canonical `/__w/...`;
  command-line `-c` and runner workspace aliases do not work.
- Immutable tagged releases: accept UI, create draft, then attach Windows/Linux.
  See specs/RELEASE.md gates/HTTP 500 recovery. SSH major 1; Agent Bus 2.
- Fork LFS quota exhausted: pull `*.pdb` via temporary upstream `lfs.url`, then unset and `git reset`.

## Published releases and maintenance

- Warpai 2.1.0 uses the approved navy and silver folded-page desktop icon.
  Companion adds silver connection arrows to the same design. See specs/APP-ICON.md.
  Bilingual README cover and website asset mapping: docs/images/SOCIAL-PREVIEW.md.

- Guardian CLI and Processes integration: specs/2.1.0/INTEGRATION.md.
  Local Guardian is opt-in via the native Companion install. Register control
  before the shell function snapshot. Native local and SSH share the same
  account route. Never fall back to local when SSH or WSL is unconfirmed.
  Processes shows live runs and resumes in a new split. CLI management is live-only. Exit receipts have a short internal grace period.
  Direct Agent commands stay native. Do not rewrite them through the
  foreground helper. SSH guest MCP and Guardian can have distinct identities
  for the same process. Managed Linux SSH prehosts Bash/Zsh with a compatible
  Companion. Elsewhere use warpai shell before launching a native Agent.
  Processes and exact Agent names span checkouts on the current account
  and route. Only --project narrows lookup. Preserve project fences for
  collaboration and reattach via the original session/run IDs.
  Read-only polls must not prevent idle exit. WarpUI icons use the red
  channel for opacity on Metal. Black strokes are invisible.
  Never infer a retention target from the program name.
  Explicit runs retain by default. Unkeep requires a live writer and applies
  to the selected run only, fenced by its current attachment generation.
  See specs/2.1.0/LOCAL-KEEP.md. For generic delegation query warp_agent_list,
  select an existing idle peer by ID and recheck its run. Never infer a
  recipient, implicitly create pool tasks or spawn background Agents.
  Desktop and CLI share one writer per run; ordinary shells keep their lifecycle.
  Preserve the separate Guardian state and the 2.0.2 account memory library.
  Project overview sections share full-width rules and a heading inset.
  Keep Send and History with Agents. Features separators use equal gaps.

- On December 2, 2026, the owner authorized integrating validated Warpai 2.0.0
  and starting the draft workflow. Companion 6.2.0 carries the new memory
  capabilities. Check status every 20 minutes. See specs/2.0.0/RELEASE.md.
- The owner halted the original 2.0.0 draft build after sampling continuous
  idle Metal submission on macOS. The native redraw contract in specs/2.0.0/TECH.md
  requires a pending frame request before acquiring a drawable. Verify the
  replacement candidate before releasing it as 2.0.1. Keep the `v2.0.0` tag.
- The owner stopped 2.0.1 at the draft stage. A matching installed binary
  still submitted Metal frames after invalidations. Warpai 2.0.2
  skips presentation for equivalent render scenes and uses native section
  headings and dividers for the collaboration and communication settings.
  It also adapts Warp PR 12087's per-pass Metal bindings, inline glyph
  batches, and packed shader instance layouts for active rendering.
  Warpai 2.0.2 / Companion 6.2.0 published from `90f599322` on December 3,
  2026 (China Standard Time). All 19 release assets passed independent hashes
  and public URL checks. Follow publication with bilingual `main` download
  docs, a verified `gh-pages` deployment, and the Homebrew tap cask update
  from a separately downloaded public DMG. See specs/2.0.0/RELEASE.md.

- Warpai 1.9.0 published 2026-11-17 from immutable tag source f2542163.
  Companion 6.1.0 confirmed by owner; protocol majors unchanged. All 19 release
  files fully downloaded and hashed; canonical public URLs return HTTP 200.
  Acceptance, native captures and release run receipts: specs/1.9.0/RELEASE.md.
  DMG independent public SHA-256 is recorded there. Homebrew PR #3 merged as
  3599d7f7 after parsing/style/audit/fetch/dry-run checks; website source f615f39a
  is deployed with 34 live pages checked. Mobile header acceptance is retained.

- Owner requested 1.9.0 release preparation on 2026-11-17. Contract/ledger:
  specs/RELEASE.md and specs/1.9.0/RELEASE.md. Target Companion 6.1.0 distinguishes
  additive shared supervision/follow-up features from published 6.0.0; protocol
  majors stay unchanged. Prepare source-matched native/WSL acceptance and draft
  installers with auto_publish=false before the publication gate.

- Public: Warpai 1.9.0 / Companion 6.1.0. All 19 assets verified; match README links.
  Linux x64/ARM64: AppImage/DEB/RPM/Arch, glibc >=2.31. Changes go in Release notes.
- Preserve unpublished v1.7.2, immutable v1.7.6 and unpublished v1.8.0 tags/drafts.
  Pane icons passed both desktops (41053972438); immutable release source 8ff0c00f.
  Authorization/receipts: specs/RELEASE.md. Release monitoring follows its 30-minute cadence.
- Windows SSH uses PowerShell, never CMD; remote OS owns grammar/path/completion.
  See SSH-POWERSHELL-AUDIT.md; preserve SSH evidence and drafts.
- Artifact-only macOS must not publish Windows. Windows CI/release pins official
  protoc 36.2 + SHA-256; Chocolatey NuGet 503/504 blocked builds. See specs/RELEASE.md.
- macOS DMG creation retries normal detach on temporary busy mounts; never
  convert before successful detach or delete a still-mounted workspace.
  Failure evidence and acceptance: specs/RELEASE.md (2026-11-16).
- `warpdotdev` mirrors `warpdotdev/warp` `master` fast-forward only; it is reference,
  never merged into `main`. Daily sync: `.github/workflows/sync-warpdotdev.yml` (03:17 UTC).

## Project, worktree and Agent ownership

- Shared memory: specs/2.0.0/TECH.md. MCP initialization carries at most five
  owner-pinned notes within 750 UTF-8 bytes, without changing Agent readiness.
  Load the bundled Warpai Ember skill over MCP and scope search to project or global.
  Desktop, SSH and WSL keep separate account libraries. Native Memory and MCP
  list/add/exact-delete share `memory_management_v1`; SSH/WSL use the fenced
  Companion scope. Fixed startup note deletion requires the native operator.
  UI names are Short-term memory (project) and Long-term memory (global).
  Both persist; MCP scope names remain `project` and `global`.
  Memory opens from the collaboration overview. Back from Details preserves
  the active scope, list page, and scroll position.
  Local Features settings and Ember back up the curated TOML library, including
  fixed briefs. Restore replaces it atomically and preserves project IDs.
  Task findings stay in their source histories. Companion CLI backup uses the
  SSH or WSL account's own library.

- Task handoff contract: specs/agent-communication-v2/HANDOFF.md; immutable pins grant no execution or source-task access.
  1.9.0 plan: specs/1.9.0/TODO.md; process-mapping audit: specs/1.9.0/PROCESS-REVIEW.md.
  R2 prompt: AGENT-EXECUTION-1.9.0-R2.md; assume round one provisionally complete, work only the delta.
  research: specs/SUPERAGENT-REVIEW-1.9.0.md; Nov12 audit: specs/1.9.0/BRANCH-AUDIT-2026-11-12.md
  (attention byte budget; ACK versus terminal follow-up closure). Nov13 review:
  specs/1.9.0/IMPLEMENTATION-REVIEW-2026-11-13.md (retention guards and synthetic space cursors).
  Owner authorized reviewer repair, independent follow-up browsing and supervision
  recovery plus CI: specs/1.9.0/AGENT-EXECUTION-THREE-GAPS-2026-11-13.md.
  Assigned to qoder-cn via task `7aba27fa-7b33-41b5-83fa-53d43fd86e4f`.
  Implementation Agent reports directly to owner; sender must not monitor.
  Owner excludes external event intake
  and danger-full-access remediation; retain native authority/guarded recovery.

- Supervision dispatches anytime, retaining unresolved task/request IDs across
  waits/yields and retiring only handled outcomes. No batch/exclusive watch.
- Task-linked follow-ups pin the task revision at send; wake/wait delivery skips
  overtaken `message`/`request` entries (kept unread in inbox/history), and the
  panel derives a bounded, filter-scoped `attention` projection with
  reconcile/answer/review/recovery/permission/unreachable/dependency/overdue
  actions. Additive only: no lifecycle/schema/protocol change, and older
  Companions omit the field. See specs/agent-communication-v2/API.md (2026-11-08).
- Overtaken follow-ups end only via `task_followup_reconcile` (operator/issuer/
  reviewer/active Coordinator; version+revision checked; acknowledges without
  rewriting; releases a waiting sender with `result_failed`). A durable
  `followup_reconciled` event is the terminal fact: late results are refused
  without treating every acknowledged message as resolved, a self-ended request
  closes with no self-result, and questions derived from the ended follow-up are
  retired. "Resend" is a new `agent_send`, never a task restart. Attention is
  cursor-paged with whole-set `total`/`counts`; previews stay bounded (8 per task,
  truncation marked) and the full body stays readable through its thread; never
  derive totals from page length. Acknowledgement is read state only: an ACKed
  overtaken follow-up stays listed until the `followup_reconciled` event or a
  succeeded/failed result, so late results stay refused without hiding unhandled
  work. One panel response is bounded by an aggregate serialized UTF-8 budget
  (`MAX_PANEL_RESPONSE`, 448 KiB, under Companion `MAX_RESULT` 512 KiB):
  collections and attention previews shed tails, every cursor stays on the last
  real row (Private-only spaces resume with `""`), totals stay whole-filter, and an unfittable panel returns
  `capacity_exceeded` instead of an oversized frame. Capability
  `followup_reconcile`. See API.md (2026-11-11, 2026-11-12).
- TaskDelete/purge preview/HistoryPurge protect ACKed overtaken instructions
  until reconciliation/final result; read acknowledgement alone cannot release
  their history. Nov13 regression coverage: `storage::review_tests`.
- Nov13 three execution gaps (code `5e69f5e81`, base `9441e9f79`): an omitted
  reviewer on reassignment keeps the exact synthetic `warp:<project>` Operator
  without a persisted Agent lookup (explicit reviewers still replace it). Follow-ups page
  independently of the attention cursor via native `PanelQuery.followup_*`
  (task-scoped, nonmutating, 256 KiB page, resume
  cursor); those request fields are omitted when idle so older Companions still
  decode. `warp_project_bootstrap` adds a bounded `supervision` block
  (`Operation::SupervisionIndex`, capability `project_supervision`) rebuilding
  delegated tasks, outgoing requests without a final reply and unacknowledged
  results without changing state. Evidence: specs/1.9.0/TODO.md.
- Nov14 recovery repair: specs/1.9.0/COMMUNICATION-AUDIT-2026-11-14.md. Recovery
  retires self-reconciled requests, retains real unhandled results, uses active
  Coordinator scope and keeps archived pending facts. Questions addressed to the
  caller have distinct answer rows (`counts.questions`); totals count entities.
  Follow-up history stores current page cursors. Browsing uses the native Panel;
  no `warp_task_followups` MCP tool or broader message read permission was added.
- Vendor structured observation stays `existing_unverified`: only screen
  manifests exist; no adapter or whole-task retry wrapper. Keep unknown on
  missing identity, and never infer failure/health from idle, timeout, "429" or
  disconnect. See specs/1.9.0/TODO.md P0-07.
- Expired advisory reservations tied to `active` or unresolved `unknown` attempts
  keep their row and `abandoned` warning until execution resolves; TTL still
  permits new writes because reservations are not OS locks. See specs/1.9.0/TECH.md.
- Native worktrees own creation/catalog/tabs; creation never launches an Agent.
- Membership uses canonical Git common-directory identity across registered
  checkouts/subdirectories, including empty tabs. Never infer it from names,
  ancestry, branches or remotes. Checkout changes keep old tasks/history and
  cannot transfer durable identity or Coordinator authority.
- Non-Git canonical roots are separate projects with Worktree unavailable; they
  neither inherit nor clear Git Coordinators. Isolate clones and SSH authorities.
- Project lists all online peers before pagination and owns mode. Worktree messages
  stay checkout-local except Coordinator traffic; panel reads never grant admission.
- Eligible Agents may replace the Coordinator without stopping its process or
  changing tasks. Authority belongs to the project and exact native run, survives
  focus/view changes, and ends only on termination/revocation/shutdown. Restarts
  cannot inherit it. Bound handoffs with unfinished counts/paginated instructions.
- Worktree removal: native Git, recheck exact registered path, protect main/open/
  locked/dirty/untracked/ignored checkouts; never force or delete branches. No SSH removal.
- Sidebar owns sessions; panel owns communication/history. Native widgets, 8px
  spacing, default closed; preserve focus/drafts. Derive icons/coverage from
  CLIAgent, retaining aliases/custom MCP; no duplicate allowlist/shell fallback.

- Native system HTTP on all desktops (Nov3): specs/system-network.md.

## Usage accounts and native Orca port

- Antigravity child routing: specs/antigravity-cli/USAGE-NETWORK.md.
  Resolve the usage API through CFNetwork PAC / WinHTTP / GIO, apply proxy
  variables only to the usage child, and keep loopback direct. CLI environment
  supports one route per invocation, not arbitrary per-host PAC or failover.
  Native static/PAC/CONNECT/loopback acceptance, default/warp_platform app checks,
  agent_usage and release_updates regressions passed on all three desktop
  runners in run 43859471781. Owner authorized
  checking every 30 minutes and merging PR #12 into main once all checks pass.
- Antigravity timeout diagnosis (2026-11-16, installed Warpai 1.9.0,
  agy 1.5.9): the exact free `/usage` invocation succeeded in 3.72s with
  shell HTTP(S) proxy variables (SUCCESS, zero model turns); removing proxy
  variables exceeded 35s despite `--print-timeout 20s`. The macOS launch
  environment had no proxy variables while system networking used PAC.
  CLI child networking does not inherit Warpai's native HTTP PAC transport;
  distinguish this path from desktop-owned HTTP before increasing timeouts.
- Native Orca: https://github.com/stablyai/orca at
  3e0b82835856dde57f43a47661cf736e3e3dd90d; preserve MIT notices. Native UI/TLS,
  no new runtime. Contract: specs/agent-communication-v2/USAGE-PROVIDERS.md.
- Accounts/OS-secure credentials persist app-wide; never expose credentials in
  metadata/IPC/logs. Cache across focus, requery on restart. Vendor CLI owns login;
  synthetic fixtures cannot prove auth. Personal credentials are off-limits.
- Keep fixed HTTPS hosts, sensitive headers, bounded IO/generations. agy >=1.1.11
  uses verified free /usage flags. Qoder/CN query CLI --sdk daemon v2, falling back
  to legacy JSONL get_usage_info; no Prompt/model turn or SDK dependency.
  Poll once/account/5 minutes; manual bypass. Unknown quotas remain unavailable;
  Zen USD stays a balance. Keep fixed header/scroll; children prepend binary PATH
  and hide Windows consoles without breaking PTY/services. Revalidate protocol changes.

## SSH, task integrity and files

- SSH masters need no retained argv; independent transport does. OpenSSH owns
  ~/.ssh. SSH Remote defaults off and gates all Companion APIs independently of
  OpenSSH; current SSH/WSL needs Companion 6.0.0; native local needs none. Contracts: specs/agent-communication-v2/{SSH-MCP-SETTINGS,INSTALLATION}.md.
- WSL setup/recovery/discovery must use spawn_blocking to avoid nested-runtime
  panic; empty scans prove nothing. Receipts: FIXES-1.6.4.md.
- Diagnose real stage exit/stderr, not launcher failures. Use script/diagnose-wsl-companion
  .bat/.ps1 for account/HOME and nonsecret stderr; redact config/credentials.
- Language restart: cancelable; Unix waits for exit; AppImage reopens its original
  file. Windows isolates jobs.
- WSL contract: specs/wsl-1.6.0/TECH.md. Use the Windows-bundled guest binary,
  confirmed WSL 2 distro/user and native integration; preserve opt-outs and guards.
  Account detection needs no Companion; launch text cannot grant account authority.
  Failed connections await explicit retry/context change; recovery uses the trusted
  bundle. Explorer respects the WSL switch; mutations release clients; uncertain
  installs remain removable. Use sh -c and hidden background consoles.
  Native capture/rlto/debug-cfg gates: CI-DIAGNOSIS.md. No host MCP injection.
- Active scope: specs/agent-communication-v2/{PLAN,API,WORKTREE-COLLABORATION}.md.
  Archived enrollment is historical; cross-host federation is outside scope and
  must not appear as missing functionality in product copy.
- Native SSH/cd selects the confirmed remote project; opening files must not
  change project context. Pending/unconfirmed SSH never falls back to a local root.
  Same selected remote project shares one account-owned Companion Broker/Store.
- Reuse Explorer/Code View/previews/original Review. Companion carries private Git
  and runtime dependencies; vendor CLI/auth remain user-owned. Keep on-demand
  startup/60-second idle shutdown; no tray or desktop auto-deployment requirement.
- Fence SFTP/control by confirmed host/account/root/session/generation. Reject
  traversal/aliases; keep atomic save, no-replace rename, bounded staging/deletion
  and stale-save checks. Never repeat uncertain writes.
- Keep original request UUID/content, task revision/run identity and receipts.
  PTY submission is not Agent acknowledgement or execution. Disconnect/view loss
  does not prove a process stopped; unknown attempts block new ownership until
  explicit guarded reconciliation/override. Preserve unresolved history/export.
- Audit: MACOS-FIXES-2026-10-12.md. Local/SSH/WSL share results/questions and
  focused-terminal enablement (also command-entered sessions). Project peers
  supervise; Worktree allocation is Coordinator-only. Final replies atomically
  queue results/consume requests; blocked stays unresolved. Persist exact-attempt
  permission/cancel/disconnect evidence, never drafts/output. Wait receipts retain
  unacknowledged messages; notifications prove neither execution nor handling.
- Keep drafts in memory, MCP idle evidence and truthful sidebar lifecycle projections.
  Native draft clearing was authorized Oct13; receipts: FIXES-1.6.4.md.
- Replacement repositories need fresh admission; isolate old history/capabilities.
  Same-repository checkout replacement requires rejoin; receipt: FIXES-1.6.4.md.
- OSC 9/warnings/silence cannot prove completion; native observations cover all
  Agents. Vendor runtime acceptance stays pending.
- WSL setup hardens owned real namespaces to 0700; preserve SSH/account data.
  Restore saved live accounts with one deferred rescan, never a failure retry loop.
- Input/cancel/run replacement fences Enter; closing invalidates its run.
- A cancellation pause is transient: confirmed native/screen idle or accepted
  AgentReady restores receiving without another user submit. Keep input/run,
  settling, permission and execution-ownership guards; idle never retries a task.
- Back up schema migrations consistently; no downgrade or automatic legacy
  identity migration. Preserve read-only legacy metadata, uncertainty and receipts.
  macOS sockets require short private /tmp paths; Windows uses bounded asynchronous
  native named pipes, with a new listener before handing off a connection.

## Product defaults, CLI integration and website

- Product documentation describes supervision and handoff as current workflows,
  without version comparisons or changelog framing. Keep bilingual READMEs,
  source Agent guides and gh-pages overview/features/workflow/MCP pages aligned.
  Distinguish read acknowledgement from explicit follow-up closure and submission
  from acceptance/integration; recovery includes unresolved archived facts.

- Hero screenshots: owner-approved locally edited light/dark PNGs (Nov6), both
  4032x2304, shared byte-for-byte by bilingual READMEs/gh-pages Overviews and
  homepage CTA previews. Preserve resolution; do not regenerate whole images.
  READMEs use picture media selection; site retains ink/paper CSS and CTA fade.
  Omit fixed README img dimensions: GitHub clamps width without resetting height.
  Homepage and installation-guide compatibility notices removed by owner request;
  retain current Companion downloads and setup steps. Provenance: docs/images/README.md.

- Icons belong to panes, not tabs (owner correction Oct30). Save each icon in its
  existing tab-config [[panes]] TOML entry: builtin string or { local = "file.svg" }.
  Reuse bounded async ~/.config/warpai/icon discovery; Agent > selection > SSH > WSL > terminal.
  Contract: specs/custom-tab-icons.md. Published in 1.8.1; preserve v1.8.0.
- Local SVG icons opt into theme tint with `autocolor="true"` + `currentColor`;
  normalize to a red mask and paint with `main_text_color`. Single-color only;
  PNG and non-opted icons keep original colors.
- Bundle btop/herdr/spotify/ssh/wsl in app/assets/bundled/pane-icons; user files
  override by name. Defaults: SSH ssh.svg, WSL wsl.svg. Keep herdr-white out;
  herdr.svg carries autocolor="true".
- Keep WARP_* compatibility and ~/.config/warpai recovery sources/profiles/values.
  English/zh-Hans/zh-Hant need restart; localize outcomes, preserve IDs.
- Native capture: each locale owns/closes an SSH master; close dropdowns; preserve
  UTF-8/POSIX tooling and PROTOC. Test real Windows glyph fallback/font rendering.
- The live collaboration seed sends nine revision-pinned follow-ups, then
  cancels/retries so the task continues at revision 3; later capture assertions
  on the private/retry state must track that revision.
- Preserve saved themes, Claude Warm Light/Latte/Dark and approved SVG branding.
- Vertical chrome: side toolbars live inside inset floating columns; no title
  search setting/config override. Closed columns retain reopening controls.
  Reserve the center toolbar height even with both columns open so terminal input
  stays at the closed-right-column top position; specs/terminal-top-alignment.md.
  Field correction contract: specs/macos-bugcheck-2026-11/TECH.md. Left inset: 6px; right: 12px. Column shadows use matching centered halos.
  Resize strips include the column padding and use their own cursor layer;
  dragging preserves grab offsets. Contract: specs/sidebar-resize-hit-area.md.
  History Archive is idempotent and visibly labeled; task Delete is versioned,
  scoped and retains existing certainty/reference/unread-message guards.
  Archive requires no reason. Home excludes cancelled tasks before pagination;
  Back clears archive/state/page filters. History and recovery retain records.
  Acceptance: specs/1.9.0/TASK-ARCHIVE-VISIBILITY.md (2026-11-16).
  Agent executable detection ignores ASCII case; argv stays verbatim. Shell override lookup
  follows shell semantics: PowerShell ignores ASCII case; POSIX shells retain it.
  Warpui shadow spread is drawable blur padding; zero clips the outer shadow.
- Explicit delegated tasks use warp_task_assign; warp_agent_send, including
  expects_result, creates messages only. Both persist in History; do not infer
  task authority from prose. Contract: specs/agent-communication-v2/API.md.
- Chrome: 8/12/20px tokens; main panel outlines must look rounded. See specs/macos-rounded-containers.md.
  Keep-awake tracks activity; no cloud AI/telemetry.
- Local Codex uses session MCP/--no-daemon, preserving CLI/args/cwd/PATH/packages.
  No proxy/impersonation/persistent config writes except explicit reserved legacy
  cleanup. Preserve other servers, report failures, test Windows Unicode argv/TOML.
- Collaboration MCP registrations are scope-specific: local `warpai-local-com`, SSH
  `warpai-ssh-com`, and direct WSL `warpai-wsl-com`; updates remove only recognized
  legacy Warpai entries and preserve user-owned MCP servers.
- WSL stays native without host MCP injection; preserve listeners/drafts, run,
  distro/user identity and Windows-only UI. Verified observations precede wakes.
- About Update checks stable releases/exact platform installers. Startup check
  defaults off/runs once; no installation writes. Docs retain screenshot provenance.
- https://othinusg.github.io/warpai/ lives on gh-pages (EN /, ZH /zh/); preserve
  branding/worktree, cmap-check font subsets, and Jekyll /warpai production baseurl.
- Synchronize both READMEs, source SSH/WSL guides and bilingual gh-pages home,
  strings/footer/install/MCP/features/overview; verify scope names and actual assets.
  Keep change/migration history in Release notes, outside product documentation.

## Retained native lifecycle constraints

- Keep Herdr Idle/blocked semantics, run/input/redraw fences and vt100 capture.
- SSH/WSL installers use `.config/warpai`; setup locks explicitly unlock despite inherited descriptors.
- Signed birth-time hashes preserve positive identities; absent birth time cannot prove inode reuse.
- Focus publishes session before roots; replay cached roots and scope remote polls to admission.
- Bindings register before MCP discovery; readiness stays separate. Focus never acknowledges work.
- Preserve context/version/digest/public guards and task-anchored native threads/reviewed memory.
- Zsh/Bash bootstrap uses raw PTY/ZLE off; Zsh restores sane after reading heredoc,
  before eval. Minify PowerShell SSH seed before UTF-16/base64 to stay below MAX_CANON.
- Untargeted remote-peer polls must not bump WSL/SSH generations or abort auto-warpify.
  Both bootstrap/generation repairs shipped in 1.7.8; details in the Oct30 archive.

## Memory maintenance

Keep under 200 lines / 12 KB; receipts go in specs. Preserve evidence;
replace superseded facts.

- For guarded SSH, keep the validated launch arguments in the pane's Sessions
  model until a native child bootstraps. Rendered command lines and shell
  preexec hooks can be lost during bootstrap. Guarded WSL launches use the
  explicit account and pass the Linux project path without WSL path conversion.

- Agent communication shares CLI identity with Journal, never consent. Keep native
  observers scoped to an authenticated run. A claimed notification without a
  confirmed submission must stay uncertain. See specs/agent-communication-v2/API.md.
- Force cancellation of standalone peer instructions belongs to the scoped human
  controller. It retires delivery and reminders, never certifies stopped execution.
  Linked task notifications use existing versioned task cancellation.
