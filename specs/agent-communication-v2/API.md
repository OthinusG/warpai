# SSH Agent Communication API

## Paused receiver returns to idle (2026-11-14)

The owner clarified that a paused Agent at an idle prompt can receive tasks.
`paused` is a transient cancellation hold, not a permanent dispatch opt-out.
Cancellation immediately invalidates delayed Enter and does not prove readiness.
A subsequent accepted native idle event, fenced screen-idle sample, authenticated
native-idle report or accepted `agent_ready` clears the hold. No extra user
submission is required. Draft/permission/settling/run and execution-ownership
guards remain independent. Idle never submits, retries or completes a task.

## Supervision recovery corrections (2026-11-14)

`warp_supervision_index` uses the active Worktree Coordinator's existing project
task authority; other Agents retain issuer/assignee/reviewer scope. Archived
tasks remain in recovery when unresolved questions, overtaken follow-ups or
uncertain executions require action. Archival alone is not terminal handling.

Outgoing requests retire on a final succeeded/failed reply or their explicit
`followup_reconciled` event. Real result messages remain `process_result` rows
until acknowledged, including when another actor reconciled the request. An
issuer's self-reconciliation requires no synthetic self-result.

Unanswered questions addressed to the caller also have distinct `question:<id>`
rows with `message_id`, task/thread/reply references, bounded display preview,
`answer` action and recipient role. This includes questions without tasks.
`counts.questions` counts these rows; `total` counts all task/request/result/
question rows, not distinct tasks or actions. Task rows still summarize their
question count. Reading grants no new access and changes no acknowledgement.

Native follow-up pagination retains the current page cursor in its history so
Earlier returns to the immediate prior page. Follow-up browsing remains an
Operator Panel projection (`PanelQuery.followup_*`); there is no
`warp_task_followups` MCP tool. Agents use existing authorized inbox/thread reads.

## Retention and synthetic space cursor correction (2026-11-13)

Task deletion, purge preview and history purge must retain an overtaken
task-linked `message`/`request` even after read acknowledgement, until a
`followup_reconciled` event or a succeeded/failed result ends it. Existing
unread-message, dependency, handoff and execution-uncertainty guards still apply.
Archiving does not end the follow-up. Once it is explicitly ended, the task
becomes eligible for cleanup only if all other guards also permit it.

The synthetic Private space is not a real name-sorted record. If panel byte
trimming leaves only that row, `space_cursor` is `""`, reusing SpaceList's
existing continuation after Private: the next page omits Private and starts at
the first real space. When a real row remains, its name is the cursor. Never
use the synthetic display name `Private` as a scan position. There is no new
field, capability, migration or permission change.

## Panel response byte budget and read-versus-terminal follow-ups (2026-11-12)

One `operator_panel` response is bounded by an aggregate serialized UTF-8 budget
(`MAX_PANEL_RESPONSE`, 448 KiB). It sits below the Companion `MAX_RESULT`
(512 KiB) so the `{"value":…}` wrapper and remote envelope still fit, and below
the local `MAX_FRAME` (1 MiB). Budgeting runs once, after the panel is built, so
local, SSH and direct-WSL reads share identical semantics. Trimming sheds whole
rows one record at a time, starting with the derived `attention.tasks` page,
then `events`, `history.records`, `reservations`, `resources`, `spaces`,
`agents`, `tasks` and `messages`. No collection is trimmed below one record and
no preview is removed from a returned row, so every surviving record keeps its
actions and previews and remains reachable.

Every trimmed collection keeps its cursor on the last returned real row
(`message_cursor`, `history.cursor`, `event_cursor`, `reservation_cursor`,
`context_cursor`, `space_cursor`, `task_cursor`, `agent_cursor`,
`attention.cursor`), or the empty continuation after synthetic Private. The next read therefore resumes exactly after the last
returned row: no skipped or repeated rows and no empty-page loop.
`attention.total`/`counts` and `followup_count` always describe the whole
filtered set; a trimmed attention page sets `truncated` plus `cursor`. Full
bodies remain reachable through `thread_get`. If the panel cannot fit even after
trimming (for example one oversized fixed field), the operation returns
`capacity_exceeded`; the panel keeps its previous snapshot, drafts and
filter/cursor query and marks the state stale instead of rendering a partial
view as current.

Overtaken follow-ups are listed until a terminal fact exists, not until they are
read. "Terminal" is the persisted `followup_reconciled` event or a
`result_succeeded`/`result_failed` reply to the follow-up; an ordinary
acknowledgement (`acknowledged=1`, read receipt) is not terminal. Consequences:

- The attention `followups` count and previews exclude only ended follow-ups and
  follow-ups that already reached a final result. An ACKed but
  unreconciled, unfinalised overtaken `message`/`request` stays visible and
  actionable.
- `task_followup_reconcile` rejects an already-reconciled follow-up with
  `invalid_state`, and rejects a follow-up that already has a succeeded/failed
  result with `invalid_state`. Blocked results are not final; such a follow-up
  stays reconcilable.
- The retirement rule is unchanged for existing rows: the check reads persisted
  events and results, so rows written before this change follow it without a
  migration. Archival and purge keep the events/results that the closure
  decision depends on.

## Follow-up reconciliation and attention paging (2026-11-11)

An overtaken task-linked `message`/`request` stays unread until an authorized
actor ends it explicitly with `task_followup_reconcile`, exposed to Agents as the
MCP tool `warp_task_followup_reconcile`
(`{task_id,message_id,note,expected_version,request_id}`). Authority is the
operator, task issuer, reviewer or selected Worktree Coordinator. The operation
returns only the receipt, never a message body, so it grants no message read
access; an authorized actor still obtains the body through its inbox or a thread
it participates in. Behaviour:

- `expected_version` must equal the task's current version and the message must
  belong to that task and project; a stale version returns `version_conflict`.
- Only an unacknowledged `message`/`request` whose recorded revision differs from
  the current task revision can be reconciled; a current-revision instruction is
  `invalid_state` and must be delivered normally.
- Reconciliation acknowledges the original message without rewriting its body,
  revision, thread or sender. Task ownership, assignment and execution are
  unchanged; no retry, cancel or permission change is implied.
- When the actor is not the message sender, a `result_failed` with subject
  `Superseded follow-up` is queued to the original sender, tagged with the
  current task revision and `reply_to` the original message, so a waiting
  `expects_result` sender is released. Sending the new instruction remains a
  separate `warp_agent_send` against the current revision.
- Reconciliation is terminal for the follow-up. A later `agent_reply` with
  `succeeded`, `failed` or `blocked` returns `invalid_state`; the check uses the
  persisted `followup_reconciled` event, not `acknowledged`, because an ordinary
  read message that was never reconciled can still be answered.
- A reconciled `message` never requested a result and produces none. A reconciled
  `request` from another sender produces the superseded `result_failed` above. A
  request reconciled by its own sender produces no self-addressed result: the
  receipt (`result_message_id: null`) and the `followup_reconciled` event are the
  durable terminal record, so the issuer's inbox and unresolved-work sets close
  without a self-wake or a reply loop.
- Unacknowledged `question` messages whose `reply_to` is the reconciled follow-up
  are retired in the same transaction; questions belonging to other instructions
  or revisions are untouched. The `followup_reconciled` payload adds
  `retired_questions`, and `waiting_for_answer` reflects the retirement.
- A reply and a reconciliation race resolves inside one transaction: whichever
  commits first wins and the other returns `invalid_state`. No second terminal
  result is created.
- The receipt is `{message_id,acknowledged,task_id,revision,version,result_message_id}`
  and is idempotent under `request_id`; the same `request_id` with a different
  note returns `request_conflict`, and a different `request_id` after
  reconciliation returns `invalid_state`. History records `followup_reconciled`
  with task revision, message revision, kind, thread, note and result message ID.
- Capability name `followup_reconcile`. Companions without it do not expose the
  operation; an older panel payload without the new accounting fields stays
  readable, and absent `followups`/`cursor` simply render no previews or next
  page.

`attention` rows add `version`, `created_seq`, `followup_count` and
`followups:[{message_id,revision,kind,sender,thread_id,body,truncated}]` (at most
8 per task, `body` the readable display text of the structured message truncated
to 512 characters; `truncated` marks a longer original).
The preview is never the only copy: `thread_get` with the follow-up's thread ID,
or with the message ID when it has no thread, returns the full body to a sender,
recipient or the operator. `tasks` is a page ordered by `created_seq`;
`operator_panel` accepts `attention_after` and returns `cursor` only when another
row exists. `total` and `counts` always describe the whole filtered set, not the
page, so a page length is never a total and the sum of action counts may exceed
`total`. Changing the task state/assignee filter or archive scope resets the
cursor; resolution of the last row on a page may empty it and the panel reloads
the first page.

The collection is dynamic, not a cross-request snapshot: each page re-evaluates
the filter, newly created tasks have higher `created_seq` and appear on a later
page, and rows that stop matching disappear. A task whose pending work shrinks
below the current page start is reached again from the first page. The panel
shows the loaded row count against `total` rather than claiming completeness.

## Task-linked follow-ups and attention projection (2026-11-08)

`warp_agent_send` with `task_id` (explicit or inherited through `reply_to`) records
the task revision at queue time on the `message`/`request`. Native wake,
`agent_wait` and panel pending work skip a task-linked `message`/`request` whose
recorded revision differs from the current task revision: a review rejection or
other revision bump must not drive work with an overtaken instruction. The
message remains in the inbox/history, is not rewritten, retargeted, acknowledged
or deleted, and the operator sends a fresh follow-up against the current
revision. State notifications (`assignment`, `review`, `observation`,
`cancel_requested`, `interrupted`) keep their existing transition semantics.
No schema or protocol-major change is required.

`operator_panel` adds a derived `attention` projection for the same project and
task filters as the Tasks list:
`{tasks:[{task_id,description,state,revision,assignee,reviewer,actions,observation_age_ms}],total,truncated,counts}`.
Actions are `answer`, `review`, `permission`, `recovery`, `unreachable`,
`dependency`, `overdue` and `reconcile`; each task appears once with every
pending action. `total` and `counts` cover the whole filtered set while `tasks`
is paged (see 2026-11-11). The projection derives from
current tasks, unfinished uncertain attempts, unread questions/follow-ups,
dependencies, deadlines and the latest current-revision native observation; it
stores no new lifecycle state. Companions that predate the field omit it and the
panel hides the section. This is additive: no new operation, automatic retry,
automatic approval or capability/version bump.

## Task dispatch and panel projection (2026-11-03)

Use `warp_task_assign` when delegating execution or when the user explicitly
requests a task. Assignment atomically persists the task and queues its native
notification. The Tasks projection reads these persisted task records.
`warp_agent_send` sends messages only: `expects_result=true` creates a result
request, not a task; a task-shaped body does not change the operation. Both
messages and tasks enter the ordered History stream. Do not infer task intent
from prose or silently convert/replay historical messages. This contract is
shared by local, SSH and direct WSL transport; no wire/schema change is needed.

## Result delivery (2026-10-12)

Local, SSH and native WSL share the Operation contract. `agent_send` optionally
sets `expects_result` (default false); true queues a `request`. `agent_reply`
requires `reply_to`, `body`, `outcome` (`succeeded`, `failed`, `blocked`) and a UUID
`request_id`. The destination is the original sender, never supplied by the
caller. Only the original recipient can reply. Thread/task associations persist.
Final outcomes atomically queue the result and acknowledge the original request;
blocked leaves it outstanding. A second final outcome is rejected; identical
request retries return their saved receipt. Results have kinds `result_succeeded`,
`result_failed`, `result_blocked` and are acknowledged by their recipient after
processing. Request acknowledgement without a final result is refused.
Task submission separately notifies issuer and reviewer when different. Project
issuers collect their own delegated results; Worktree orchestration remains
Coordinator-only. Busy queues preserve arrival order across all three transports.
Native notification submission is not handling: wake selection skips previously
submitted messages, while inbox/wait retains unacknowledged history for recovery.

### Dynamic supervision (2026-10-16)

The issuer (or selected Worktree Coordinator) maintains an evolving set of
outstanding task IDs and result-bearing message IDs. Sending or assigning work
returns queue admission immediately; it never creates an exclusive watch on its
recipient. New authorized tasks and messages may be issued at any point during
supervision and join this set immediately. There is no dispatch phase or fixed
batch boundary. Handle incoming results, questions and new instructions alongside
dispatch, without waiting for an earlier recipient to finish.

Remove work from active supervision only after handling its final result or
resolved terminal task outcome. Submitted tasks remain until review; blocked,
cancel-requested and execution-uncertain work remains outstanding. Preserve task
history and message acknowledgements; removal from supervision is not deletion.
Retry or reassignment retains the existing revision/run safeguards.

Use inbox/task reads to refresh the whole outstanding set, including offline
assignees, rather than tracking only the last recipient. `agent_wait` is an
optional bounded wait when no action is available. On timeout, reassess new work
and the current set; do not enter an unconditional wait loop. An Agent may finish
its current turn with `agent_ready` when no immediate action remains and it owns
no executing work, retaining outstanding supervision for notification-driven
resumption. Reporting pending work never claims overall completion.

Acceptance: while A is running, assign B; after A is reviewed, assign C while B
is still running. The supervisor can exchange messages and receive B/C results
without A remaining in its active set. Verify queued-send guidance and shared
MCP instructions, plus a Broker regression covering this interleaving. Local,
SSH and WSL reuse the same bridge/Broker contract; no wire/schema changes or
additional scheduler are required. Run the existing cloud protocol suites on
macOS and Windows and preserve Worktree allocation/review permissions.

## Native state and connection separation (2026-10-15)

Local, native WSL and Companion-owned SSH PTYs share screen classification.
Herdr Blocked maps to existing WaitingApproval/WaitingInput activities. It retains
registration, account/run authority and MCP inbox access; only automatic native
input is gated. Queued messages retain their IDs, task associations and ordering.
Returning to Idle permits guarded delivery; neither transition acknowledges a
message, completes a task, retries an attempt or grants permission.

Native screen captures remain memory-only. Changed evidence is classified off
the desktop UI executor; stable input/output/run stamps reuse prior observations.
Empty queues may be reused against the Broker mutation revision. Pending work and
forwarded Stores retain settling, lease, cancellation and exact-run validation.
No operation fields or protocol majors change.

## Native SSH and WSL terminal delivery

Desktop SSH clients and the opt-in WSL service support `GuestNative` on the existing
fenced ProjectTasks channel. Native SSH MCP and `native_screen_activity` require
the updated Companion 5.5.0 build. `NativeRequest` contains a confirmed remote
shell PID and observe/claim/validate/finish action.
The service matches canonical checkout, shell/Agent PID start times and exact
run. `NativeState` contains run/program and a serialized Broker wake claim.
Observe carries only edit epochs, draft/approval flags and optional native
readiness. Native readiness false plus a blocked flag projects WaitingApproval;
false without a blocker projects Working. Blocker changes update lifecycle even
when readiness is unchanged, retaining the original MCP run and pending work.
Services advertising `native_screen_activity` additionally accept optional
`screen_run` and `screen_activity`. The exact run must match before any
input/guard mutation; no screen text is transferred. Since Companion 5.3.0, a
stale Observe can return current identity/activity with valid=false and no wake,
without applying old evidence or edit epochs. Claim/Validate/Finish with a stale
terminal or run still fail with ManagedStaleAttachment. A fenced observation returns
optional `activity` and unacknowledged `pending_work` in NativeState. Older hosts omit the fields and receive the
original response shape; newer hosts omit them when the capability is absent.
Known Agent screens follow the owner-approved Herdr policy: after the native
quiet window, no matching rule defaults to Idle. Matching approval/question
rules prevent native submission; recognized viewers retain the prior state.
Unknown custom clients retain existing lifecycle evidence. Submitted/cancelled edit epochs
veto the same sample; host edits fence response projection and wake submission. For local/WSL delivery, native draft presence does not block a queued wake; the owner authorizes
clearing unsent native input at the idle prompt before task submission. Composer
drafts stay in the app. Clearing never grants readiness or bypasses an input epoch,
approval, cancellation or run fence. No draft text is added to the wire.
The Windows host tracks native draft presence locally for clearing and sends
draft=false so an already-running older guest service cannot reintroduce a draft
delivery gate. Approval and edit/cancel epochs continue to cross the wire.
The SSH path preserves an unsent native/composer draft and blocks submission
until the input is empty and the native UI is idle. The same remote account,
project, process birth, run and input epoch are revalidated before Enter.
Never transfer draft text or credentials. A settings selection is not authority
to access another guest account. No scoped wrapper or nested command is accepted.
Validate precedes delayed Enter; finish records submission, not acknowledgement.

## Worktree orchestration contract (2026-10-08)

`PanelQuery.worktree` selects a read projection and never changes permissions.
Private `worktree_mode { worktree, request_id }` persists the project's active
communication mode in existing Store metadata. Snapshots expose `worktree_mode`
so focus changes restore the project setting. Switching mode preserves selected
Coordinator, Agent IDs, runs, checkout bindings and task ownership. Project mode
permits project peers; Worktree mode permits same-checkout peers and Coordinator
links. Both participant projections filter offline Agents before pagination.
Worktree projection includes bounded active `candidates`, durable
`roles`, registered `worktrees` and `coordinator_online`. Candidates identify the
native Agent, exact run and physical checkout; panel selection never supplies an
arbitrary process identity or changes a process working directory.

Private controller intents `worktree_coordinator` and `worktree_worker` carry
`root`, `agent`, `run`, `request_id`. The owning local Broker or SSH Companion
validates the active run, native repository/root. Multiple Agents may share the same checkout.
Native registration uses repository project identity before any task exists.
Legacy private enrollment retains its unresolved-work safeguard and original
history; it is not the native launch or mode-switch path.
Selection does not spawn or restart a process. Any active Agent in any registered
checkout can become Coordinator; a new selection demotes the old Coordinator
without ending its run. Stale selection must fail. Coordinator state belongs to
the repository and run, independent of the panel's focused terminal. Schema v9
removes the checkout uniqueness constraint after a consistent v8 backup.
Active participants automatically join an enabled repository team. Messages and
Agent discovery are scoped to the same checkout or the selected Coordinator;
other workers in different checkouts are excluded. Project panel pagination
filters offline participants before applying its page limit.

Process exit/revocation or app shutdown clears Coordinator authority and demotes
the role; a same-name restart remains a worker until explicitly selected. A new
Coordinator receives a bounded unfinished-task handoff with paginated retrieval
instructions and subsequent task update notifications. Original assignee,
issuer and designated reviewer provenance remain unchanged.

`worktree_create` carries `root`, a bounded branch `name`, local `base` ref and
`request_id`. It creates a registered checkout through trusted private Git only;
it never starts an Agent or writes through the file protocol. Existing files or
branches are never reset or deleted. Coordinator authority is required before
workers can receive team assignments. Role changes are trusted panel operations;
ordinary Agent tools cannot nominate a Coordinator or claim another checkout.

`task_integrate` is a Coordinator-only Agent operation carrying an accepted
`task_id`, optional final integration `commit`, and `request_id`. It records the
Coordinator's integration choice; it does not execute Git. If a commit is supplied,
verify it in the Coordinator checkout. Existing task assignment, messages, evidence
and designated peer reviewer transitions remain the task/context/review engine.
Project mode does not impose these role restrictions.

> Current 1.1.0 iteration: [remote installation and terminal-driven connection](INSTALLATION.md) supersedes manual SSH alias/root/companion forms and raw companion delivery.

The active scope is PLAN S0–S5. The former manager contract is archived in
https://github.com/OthinusG/warpai/blob/47a2a5a/specs/agent-communication-v2/legacy-ssh-project-manager/API.md and is not an implementation checklist.

## Transport and authority

Use bounded, length-prefixed protobuf over a clean system SSH stdio connection.
No format auto-detection, public listener, device enrollment or federation.
Initialize verifies protocol major, private account/service/boot/connection IDs.
ProjectOpen binds a canonical native root and opaque project UUID. Every later
request/result carries that exact fence; replaced roots and late responses fail.
Removed host-status/list tags and detach/attach/generation fields are reserved.

Capabilities: project_open, managed_agent, project_tasks, project_mcp.

## Existing file tools over SSH

The 2026-10-07 self-contained-tools iteration reuses `project_git_review` and the
existing Git root/status/diff/branches/base-file operations. Explorer and Review
share a session/project attachment. Native installers resolve Git from the private
runtime named by companion-manifest.json; no system Git installation is required.
No wire schema or protocol-major change is introduced.

`project_files` admits only typed `ProjectFilesRequest` operations under the
current project fence: directory metadata, staged reads, staged saves, explicit
create/rename/delete and transfer release. Requests and results echo selection
generation. Metadata reuses the existing repository snapshot schema, including
non-Git directories. File bytes use SFTP, never a managed file-content payload.
Staged transfers are bounded and connection-owned; transfer IDs are not reusable
across attachments. Saves require the observed SHA-256 before replacement.
Root/path replacement, symlink escape and stale replies must fail before access.
An old Companion without this capability keeps existing Agent operations.

Managed file errors distinguish invalid input, missing path (`MANAGED_NOT_FOUND`,
appended as code 9), permission denial, conflict, capacity and stale attachment.
Stale/incompatible control and failed SFTP routes close the retained attachment;
they cannot silently retry against a desktop path or a newly connected host.
Service crash-transfer cleanup requires exclusive service ownership.

## Agent lifecycle and IO

TerminalLaunch carries a launch-intent UUID, absolute executable, bounded argv,
terminal dimensions and optional Agent program. A managed Agent uses the existing
session::launch adapter inside the service-owned native PTY. Fresh MCP endpoint,
capability and terminal binding are injected into its environment only; credentials
never enter control responses, arguments or preferences. The Broker run UUID equals
the owned native run. Ordinary commands receive no Agent authority.

Only the launch connection may read/input/resize/stop/release its run. Input is
bounded and sequenced; output is bounded and paged with explicit truncation.
Release requires observed full group/job exit and output EOF. Disconnect revokes
MCP and requests owned stop; no listing, detach/reattach or takeover. Failed native
activity observation retains ownership. Launch-intent replay reconciles only the
same connection and immutable payload.

## Existing communication domain

ProjectTasks carries a typed command (panel/operator/controller), query generation
and bounded JSON domain payload. The private remote Broker/Store is authoritative.
The GUI receives value/error envelopes, scoped projections and fixed failure
metadata. It cannot register Agents, claim readiness, start/submit Agent execution,
or access retired device operations. Existing messages/tasks/reviews/versions/
original request receipts remain unchanged. Changed-payload retries conflict;
unknown writes retain their original intent and are never automatically replayed.

Panel Agent rows include optional `run` from the currently observed Broker run.
It is projection metadata, separate from the persisted Agent identity, and is
absent when no active run is observed. Offline cached rows are explicitly stale.

## Explicit SSH terminal launch

`warpai-companion agent <absolute-root> <program> <absolute-vendor-executable>
[vendor-arguments...]` joins the same private service, forwards native terminal IO
and tracks resize. The companion supports mcp and the existing forward relay.
System SSH and vendor authentication remain user-managed on the remote account.

## Owned local Codex bridge invocation

`warpai-agent mcp --native-directory` captures its OS working directory and
supplies it through the existing authenticated request directory field before
MCP discovery. The flag takes no user-supplied path and does not change cwd.
The Codex per-invocation server uses this mode; other native adapters retain
`mcp`. Initial local scope follows the verified native directory, while already
registered or explicitly bound workspace identities cannot change scope.

### Existing Review over SSH

`project_git_review`, alongside `project_files`, admits typed, read-only `PROJECT_GIT_ROOT`,
`PROJECT_GIT_BRANCHES`, `PROJECT_GIT_STATUS`, `PROJECT_GIT_DIFF`, and
`PROJECT_GIT_PREPARE_BASE` actions. There is no caller-supplied command or argument
vector. `git_previous_path` admits a validated project-relative old path for
rename/copy patch selection; it is never a command argument override. Status carries porcelain-v2 records, the resolved base commit, and
name-status records for merge-base comparisons. Git metadata and patches are
bounded at 512 KiB and each subprocess has a 10-second deadline. Base file bytes
use the same connection-owned, hashed SFTP staging and release lifecycle.

Head mode includes staged, unstaged and untracked files. Branch comparisons use
local remote-host refs and merge bases; no implicit network fetch occurs. Git
write operations remain available in the remote terminal and are visibly disabled
in Review. Failed reads never fall through to desktop Git or desktop file paths.

Task list projections include a bounded 512-character `description` preview.
Task detail continues to carry the full description; mutation revisions remain
unchanged and are no longer displayed in the daily Collaboration view.

Remote Review verifies working-content hashes against the patch observation and
checks status/HEAD again before publishing. Rapid branch changes coalesce after
the bounded transfer; obsolete observations never replace the selected mode.
Remote cache sources stay referenced while Review or an editor uses them.
Explicit reconnect verifies the original account, canonical root and root identity;
it cannot replay an uncertain write or silently adopt a replaced project.
# Cross-worktree extension — 2026-10-08

Optional Companion capability `worktree_collaboration` adds private controller
operations `worktree_join` and `worktree_leave`, each with a canonical checkout
`root` and UUID `request_id`. Remote roots are derived from the current native
attachment; a payload cannot select another checkout. Agent MCP tools are unchanged.

Task commands may use `{ "kind": "scoped", "operation": { "scope": "...",
"command": { "kind": "operator", "operation": { "op": "..." } } } }`.
Only one wrapper is accepted. Team task writes require the scope returned by the
last panel projection; mismatches fail with `scope_denied`. Membership operations
pin the physical project and reconcile their original receipt in the repository
Store even after joining/leaving changes task routing. Private old clients retain
their unwrapped command contract. Desktop wraps commands only when the Companion
advertises this capability.

Panel responses keep `project` equal to the physical attachment's project ID for
existing client fence checks. Additive fields `collaboration_scope`,
`worktree_available`, `worktree_joined`, `worktree_root`, and `worktree_branch`
describe the selected team/checkout. Each participant row may carry its own
`worktree_branch` alongside existing `workspace`. Scope changes discard task
selection and pagination cursors. File requests, SFTP roots and ManagedFence are
unchanged. See [the acceptance contract](WORKTREE-COLLABORATION.md).

## Direct local WSL extension (1.6.0 / Companion 4.0.0)

The additive file-chunk fields/actions and capability are specified in
[the WSL contract](../wsl-1.6.0/TECH.md). Protocol major remains 1.
SSH clients retain SFTP; WSL requires project_file_chunks before file access.

## Peer supervision and decisions (2026-10-12)

Additive MCP operations shared by local, SSH and WSL:
`agent_ask {task_id?, reply_to?, question, request_id}` requires a task or original
instruction; `agent_answer {question_id, answer, request_id}` routes exclusively
to the asker and consumes the question atomically; `agent_questions
{task_id?, cursor?, limit?}` pages unresolved questions in arrival order.
Mutation UUID replay preserves the original response and never duplicates a
question or answer. Project participants can inspect and answer shared questions
and supervise all project tasks. Worktree participation restrictions remain.
Question/answer events preserve task-linked decision history; revision changes
retire obsolete questions. Pending decisions prevent submission and review.
Task detail adds `supervision` with observation age, pending-answer count,
deadline flags and execution uncertainty. Agent discovery adds last-observed and
last-output timestamps and whether the observation is confirmed. None of these
observations authorizes automatic re-execution. Decisions retain version/run
fences and history. Capabilities: `correlated_results`, `decision_questions`,
`project_supervision`; SSH control major remains 1 and local Agent Bus major
remains 2. Informational sends do not promise a processing result; work requests
and their correlated results have separate response instructions.

Cooperative `agent_wait` uses the same per-run notification receipt as native
wake: delivering an unacknowledged head does not hide later mail. It returns
each notification once per run; `agent_inbox` retains the full pending history.
Asking about an instruction records that instruction's notification as delivered,
so waiting for its answer does not repeatedly return the original request.

Native lifecycle and permission-guard changes append `task_observed` events to
the current task/attempt run, without storing draft or output text. Disconnect
records loss of observation, not a stopped execution. Supervision combines these
durable observations with progress and keeps unknown/interrupted attempts visible
even outside the bounded detail history. These events never grant execution.

Successful ordinary replies require all associated questions to be resolved.
Failed replies atomically retire those questions with the final result; blocked
replies retain them. Native cancellation records an observation, not proof that
the execution stopped. Attention notices wake the issuer through the existing
queue; full inboxes retain the observation in task history for shared polling.

## Shared native supervision and task delivery (2026-10-13)

Native approval/input/error/cancellation observations, and returning to an idle
prompt with an unfinished executing revision, queue an `observation` message to
the task's issuer. These are ordinary durable MCP inbox/wait messages with the
original task/revision, not UI-only notices. Busy receivers preserve arrival
order; idle delivery uses the existing fenced native wake, after which the Agent
reads `warp_agent_inbox` and `warp_task_get`, handles the decision and explicitly
acknowledges the observation. Screen observations never submit/fail/retry a task.

The sidebar projects the same native activity and unacknowledged MCP work as the
collaboration panel. Its unread indicator does not acknowledge MCP messages when
a person focuses the tab or marks UI notices read. Native-grid events are typed
separately from plugin completion events, avoiding broker feedback and legacy
cloud task reporting. Keep awake consumes the same observed activity: working
holds the guard; idle, queued work and approval waits do not. Unknown chrome
retains existing native evidence rather than manufacturing completion.

### WSL attachment recovery

The WSL configuration generation is a desktop selection fence, not account or
project authority. A successful setup verifies Initialize and ProjectOpen for the
confirmed guest account and advances that fence. Explorer, Review and collaboration
invalidate cached pre-install connection failures through their shared selection
key. Scanning does not remove a confirmed WSL project. Failed verification does
not schedule recurring reconnect attempts or repeat uncertain file mutations.
Agent discovery resolves symlinks and excludes Windows drive mappings through
native WSL path translation; imported Windows PATH entries do not authorize
Windows Agent configuration changes from the guest.

## Structured bodies and reusable context (2026-10-14)

All transports share `Operation` and `context::{Instruction,ContextRef,ContextContent}`
from `warp-agent-bus`. Native panel Send, assignment and pool creation use these
same DTOs. Existing textual input remains accepted; typed sends use
`content: {objective, context_refs}` and may omit `body`. Supplying both requires
an identical objective. Do not parse task instructions from notification prose.

`warp_context_publish` accepts `title`, typed `content`, optional `source_revision`
and a UUID `request_id`. New resources omit `resource_id`/`expected_revision`;
updates require both and retain the same kind. Content kinds:

| kind | content fields |
| --- | --- |
| repository_index | entries: [{path, symbols, summary?}] |
| analysis | summary, findings: [string] |
| code_snippet | path, language, start_line, code |
| design_decision | decision, rationale, alternatives: [string] |

Publication returns a compact summary with `reference: {id, revision, sha256}`,
author/project and broker-owned source_workspace provenance when available.
Content is limited to 32 KiB; paths must be workspace-relative. Publish explicitly
supplied snapshots only; the server does not read source files or credentials.
`warp_context_get({reference})` returns that exact immutable version and verifies
project authority/digest. `warp_context_list({cursor?,limit?})` returns summaries
and a continuation cursor; it never copies the resource payloads.
MCP resources/list and resources/read expose the same authority through
`warpai-context://<uuid>/<revision>/<sha256>`; external/file URIs are rejected.

Task assignment/pool creation accept `context_refs`, limited to 16 unique
references. Retry/reassignment retains pins; updating the resource head never
changes existing work. A refreshed snapshot requires an explicit new assignment.
Ordinary typed messages expose a body object:
`{type:"instruction",schema_version:1,instruction:{objective,context_refs}}`.
Task-linked notifications expose
`{type:"task",schema_version:1,event,task_id,revision,objective,acceptance,context_refs,
details:{instruction,state,result,evidence_ids}}`. Coordinator forwards retain
the typed task snapshot without transferring task ownership. Legacy string bodies
stay readable in inbox/history. PTY wake messages contain only notification IDs,
not full resource content. Reading context never acknowledges or starts a task.

SSH/WSL advertise `context_resources` and `structured_task_messages`; unsupported
Companions reject typed/reference-bearing sends before transmission. No fallback
copies resources into text. Panel projections carry compact resource summaries
and `context_cursor`; native selectors show titles/kinds/revisions and pin the
original selection while retrying the same request UUID. Local/remote stores
remain independent per host/account/project, including matching repository URLs.
# Native threads and project memory

Additive Agent Bus operations and native MCP discovery behavior are specified in
[PROJECT-MEMORY.md](PROJECT-MEMORY.md). `execution_threads` and `project_memory`
capabilities cover execution_thread_get, project_bootstrap and project_memory_update.
These operations share the existing authenticated project/account scope on local,
WSL and SSH; memory references confer no execution or filesystem authority.


### Remote shell bootstrap and completion

Remote Windows uses PowerShell; CMD is outside this change. Authenticated shell
wrappers probe `echo $env:OS` before selecting a command grammar. Windows uses a
bundled UTF-16LE EncodedCommand seed, then bounded base64 chunks of the trusted
full bootstrap in a uniquely created remote UTF-8 BOM script. Source and delete
that remote file; never source a client path on the server. POSIX wrappers retain
their existing route and report the remote shell PID. Remote host OS metadata
owns path separators and executable suffix aliases, independently of client OS.

## Task handoff briefs (Companion 5.6.0)

See [HANDOFF.md](HANDOFF.md) for the schema, scope, budgets and acceptance gates.
`task_submit`, `task_progress`, `task_fail` and `task_finish_cancel` accept optional
`handoff: { decisions, unresolved_issues, next_steps }`. Sections are tagged
`{status:"provided",items:[...]}`, `{status:"not_provided"}` or
`{status:"not_applicable"}`. Decisions contain decision/rationale strings and optional evidence_ids. Issues
contain issue and optional impact/state/required_decision; omitted values mean
not provided. Next-step items are ordered strings. Total encoded Agent explanations: 8 KiB. Missing fields remain
missing. Submit/fail/finish_cancel atomically create a Broker-owned snapshot;
progress does so only when handoff is supplied. Legacy submission remains valid.

TaskGet exposes optional current handoff_ref separately from input context_refs.
Its handoff_inputs projection and bootstrap handoff_warning_count flag stale or
unavailable pinned sources, including withdrawn review. Pins and downstream task
states remain unchanged; consumers explicitly revalidate before continuing.
TaskHistory contains immutable handoff_created references; handoff_only=true
returns a paginated version index through the same task authorization. The flag
is omitted when false and requires handoff_briefs_v1 when true; ExecutionThreadGet and
ProjectBootstrap expose compact pins. ContextGet reads the exact immutable brief;
optional handoff_part selects `{kind:"binding"}`, `{kind:"status"}`, `{kind:"task"}`, `{kind:"result"}`
or `{kind:"evidence",id}` without granting access to unrelated source records.
Each ordinary source part is bounded to 48 KiB (immutable content remains 32 KiB).
Large attempt bindings are retained by reference and digest, with an explicit
binding_omitted_for_size flag; their binding source part is bounded to 256 KiB. Status is a current projection, not part of
the immutable digest. Test evidence remains Agent-reported and review is separate.
Public context_publish cannot create or overwrite the reserved handoff kind.

Fixed pins in explicit assignments/pool tasks or instructions grant only those
versions to authorized recipients; other references are not recursively shared.
AgentReply accepts optional handoff_ref only for its associated source task.
Reads never start, accept, stop or acknowledge work. Reviewed memory promotion
still requires explicitly published findings, not a restricted task brief.

`handoff_briefs_v1` gates new remote request fields before transmission. New absent
optional fields are omitted, preserving strict old-Companion parsing. Existing
Agent Bus and SSH protocol majors remain 2 and 1. Updated packaging reports
Companion 5.6.0; this does not publish or replace the released 5.5.0 artifacts.


## Native task deletion (November 4 field correction)

Controller `task_delete` requires `task_id`, `expected_version` and UUID
`request_id`. The human reviews the existing task-bound confirmation form.
Within the existing receipt transaction, resolve the task in the selected project,
check its version, apply terminal/certainty/dependent archive guards, and apply the
same reference/unread-message retention predicate as History purge. Delete only
that task with its retained child rows using the shared purge implementation.
Any rejection rolls back archival. Keep audit events and the original replay
receipt; retries return that receipt even after the task is gone. Old Companions
may reject the new operation and must never fall back to a broad history purge.
Repeated Archive of an already archived task leaves its version unchanged.

### Message observations and native notification policy

`warp_agent_message_get(message_id)` is participant-only. Return delivery, channel,
execution, reply, retry_safe, chain_id, parent_message_id and hop_count. A claim is
uncertain, a submitted notice is not execution, and only a correlated result reports an
outcome. Do not replay a send. Linked sends share a thread budget since the latest
operator instruction (WARPAI_AGENT_MAX_HOPS, 1–64, default 8). Results stay available.
Pi observer traffic is private to a registered run. Presence expires after 10 seconds.
WARPAI_AGENT_STEER=1 permits active Pi reminders and messages. WARPAI_AGENT_FOLLOW_UP=0
disables request reminders. Other clients retain MCP wait and guarded PTY notices.

### Operator cancellation

Only a trusted project controller may issue MessageForceCancel(message_id, reason,
request_id). Atomically retire an outstanding standalone instruction and open questions,
record message_force_cancelled and reject late results. A repeated request_id is
idempotent. No process termination or rollback is implied. Task notifications route
to versioned task controls. Verify stale action, cross-project rejection, claimed
wake invalidation, reminder suppression, history and the pending panel entry.
