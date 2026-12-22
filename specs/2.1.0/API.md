# CLI and protocol integration

## Live workload view

`warpai list --json` returns a bounded array of current managed workloads in
the selected account and route with `id`, `name`, `program`, `state`,
`attached`, `retained` and `project_id`, plus optional `agent_alias` and
`logs_available`. The JSON `id` is the opaque workload ID, not a session ID.
An idle guarded shell host is not a selectable row. A successful empty response
returns `[]`; a failed discovery exits non-zero rather than reporting empty
success.

The project identifier describes the original PTY and remains valid after a
directory change. Only an explicit `--project` opens or filters a project
before selection; it does not change the login PTY's project scope. Read-only
listing does not extend the service idle lifetime.

Noninteractive controls use `warpai keep --id ID`, `warpai unkeep --id ID`,
`warpai stop --id ID`, `warpai logs --id ID` and
`warpai rename --id ID NAME`. Interactive attachment uses
`warpai resume --id ID`. Full workload IDs are preferred; a unique prefix is
accepted where unambiguous. ID/name collisions and nonunique prefixes are
rejected with guidance to use the full explicit ID. Bare resume selects only
the most recently used confirmed detached retained workload; bare stop keeps
its legacy whole-account scope and is never used for a row action.

## Workload identity, capability and targeting

The protocol definition in `remote_server.proto` is the source of truth. The
`workload_retention_v1` capability negotiates optional workload identity,
retention, attachment observation and targeted Stop fields while preserving
existing field numbers, session/run meanings and absent-value semantics.
Absence means unknown, not false; legacy peers keep safe explicit-run operations
and suppress mutations that require unverified workload proof. Private
ownership proofs stay server-side.

A workload ID is a fresh non-nil UUID per verified job lifetime; its generation
is positive per session and independent of attachment/writer generation.
Explicit runs reuse the session ID with workload generation 1. Identity never
relies on PID alone: Unix foreground groups are cross-checked against session,
TTY, process start identity and group membership, and PID reuse does not match a
successor. Hosted workloads and canonical fields are:

- `AgentRetention` fields 7 `workload_id` and 8 `workload_generation`, in
  addition to the resolved `CurrentGuardedSession` (session/run/workload IDs and
  generations, policy and writer generation) and observed `writer_generation`.
- `CurrentGuardedSession` optional `workload_id`, `workload_generation`,
  `retained` and `writer_attached`.
- `TerminalState` optional `workload_id`, `workload_generation` and `retained`;
  `TerminalControl` optional `workload_id` and `workload_generation` fence live
  attach.
- `AccountCatalogRow` optional `workload_id`, `workload_generation`, `retained`,
  `agent_alias` and `logs_available`.
- `AccountCatalogInspect`, `AccountTaskRename` and `AccountTaskOutput` validate
  the optional workload generation fence and clear stale presentation proofs
  when the row no longer matches.
- `AccountStopTarget` carries optional `workload_id`, `workload_generation` and
  observed `writer_generation`; `AccountStopReceipt` returns the affected
  workload identity.

Workload IDs are resolved back to the original session/run IDs for Resume,
Logs, Rename, Inspect and Stop. An opaque workload ID is never passed to a
session-only endpoint, and an old session ID never silently retargets a later
native command. Every targeted mutation carries the authenticated account fence,
resolved session/run, workload identity, desired policy and observed writer
generation where applicable; contradictory selectors are rejected and ownership
is rechecked under the serialized mutation lock.

## Retention, Stop and lifecycle

A running managed workload is represented once: an attached foreground job
that is not kept, a detached kept job, or an attached explicit run according to
its policy. Starting a new foreground job retires the previous row; confirmed
exit removes the row even if the login shell survives. Launch failure leaves no
phantom row. A different job in the same shell is a new workload generation and
rejects stale Keep/Unkeep/Resume/Rename/Logs/Inspect/Stop requests without
touching the successor.

Keep sets the desired policy to retained for an attached verified workload.
Unkeep sets stop-on-disconnect only while a writer is attached; a detached
retained workload must be resumed before Unkeep, and Stop remains available.
Repeated desired-policy requests are idempotent and do not rotate attachment,
change workload identity or restart the process. A detached kept workload
reattaches the same workload with a fresh writer generation; a stale or
superseded writer is rejected. Disconnect and writer rotation serialize with
retention writes; a lost acknowledgement is reconciled by reading back the
matching workload, and obsolete callbacks are discarded. Lost writer for an
unkept workload stops owned work and retires the host when safe; lost writer
for a kept workload preserves the PTY and job for Resume. Retention does not
survive reboot, Guardian failure or explicit exit.

Stop revalidates the exact workload and writer target, requests graceful then
bounded forced termination (including native foreground process group signaling
without SIGHUP to a shared login shell), and waits for authoritative exit when
observed. Receipt outcome distinguishes `REQUESTED`, `OBSERVED` and `UNKNOWN`;
catalog status maps incomplete requested/unknown work to `PARTIAL`, observed or
completed work to `COMPLETED`, and rejected targets to `REJECTED`. A still-live
workload keeps its row and reports timeout or partial completion. Hosted native
jobs stop only their verified foreground process group, preserving the login
shell and unrelated background groups; explicit runs use their dedicated PTY.
An unused hosted shell is released after the detached native job exits without
running another command.

## Agent aliases and native shells

Account operators use an initialized account connection for exact Agent alias
lookup across projects and worktrees. A canonical request resolves an alias
once through the broker, verifies native ownership independently, then
revalidates before mutation. Permit verified workload-ID control without a
broker. Reject ambiguous aliases, wrong-project matches, cross-route fallbacks,
local namesakes and any fallback from a failed Agent alias to a display label,
program or name search. Rename changes only the presentation label; display
label, program and alias remain separate.

Managed interactive Unix SSH shells start a verified Bash or Zsh login PTY
with retention disabled; platforms without Unix job control use verified native
ownership mechanisms or report unsupported discovery. A direct foreground
command in a supported native shell becomes a workload with a fresh ID; input
whose arguments, aliases or shell expressions do not meet native foreground
conditions keeps its existing launch path, and unmanaged processes are never
adopted. Pipelines and the foreground process group form one job; shell
background jobs, arbitrary OS processes, raw sshd PTYs and other multiplexers
are excluded. Logs and rename metadata are scoped to the verified job; a hosted
foreground job whose output cannot be isolated reports Logs unavailable rather
than exposing the parent shell buffer.

Retention controls live in **Warpai Processes** with full workload IDs and
per-row proof; **Agents** retains collaboration, Send to Agent and History.
The desktop requires confirmed detached plus retained proof for Resume, requires
confirmed attachment for Unkeep, disables actions while observations are
unknown or pending, and supports legacy safe explicit-run operations with an
upgrade hint when exact workload management is unavailable.
