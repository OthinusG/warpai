# Companion guardian implementation

## Launch and ownership

The terminal integration forwards explicit argv to the installed Companion.
The CLI resolves a native executable in the invoking remote shell's context,
opens its current working directory through managed control, and asks the
guardian to start a guarded PTY. The invocation attaches directly. Returning
from the CLI releases only the connection's writer.

Companion elects one guardian for each operating-system execution account.
The guardian has a separate state directory and startup lock from the ordinary
Companion. Unix uses a private local socket and independent session. Windows uses a
same-SID named pipe, a launcher verified outside the original Job, and ConPTY
with a guardian-owned process Job. Linux SSH and WSL share an owner only when
the native account is the same. Logical routes, project access and task stores
remain scoped.

## IO and catalog

Reuse the managed PTY, bounded 256 KiB output ring, input receipts, per-run
writer fencing and native process observation. The existing Agent path can
keep its headless task notifications. The CLI presents a bounded screen built
from retained output on attachment and then forwards live terminal IO. It
never evaluates the program's output as shell input.
Companion marks the lifetime of an interactive attachment in its terminal
output. The desktop uses that marker to enable its editable detach action in
the focused terminal. Invoking the action sends a dedicated UTF-8 detach
signal. Companion treats ordinary keystrokes as task input.

The catalog stores only identity, optional display name, route/project,
sequence and observed lifecycle. Review, file transfer, editor, shell model and
rendering state stay outside the guardian. On an unclean guardian restart any
previous live record becomes interrupted. Drain final output, discard exit receipts after five seconds and shut
down the account service after the idle period.

Background launch takes the regular launch path and releases its initial
attachment before returning. Logs copy the existing ring for an exact run
without acquiring its writer. The CLI strips control sequences before printing.
Rename updates the catalog label atomically and never changes the native run.

## Verification

Run platform-native SSH and WSL tests for explicit launch, bridge loss,
same-PID reattach, stop of descendants, and unguarded compatibility. Measure
resident memory, CPU time, threads and context switches separately from the
native programs. Validate the installed helper and shell gates on the same
source as those tests.

## On-demand Agent retention

For supported native, SSH and direct WSL Agent launches, acquire a Guardian PTY
before exec. Initially stop on writer loss. Keep ordinary shells and explicit
run semantics. Resolve keep/unkeep by exact active broker name in the invoking
account and route, with an optional explicit project filter. Reject missing, ambiguous, unmanaged or ended
bindings. Serialize retention changes with detach and disconnect. Only confirm
safe closure after a positive acknowledgement. Require a writer for unkeep.
Resume by the same identity through the existing fenced attach path, preserving
the native PID, broker run and tasks. Never replay launch after uncertain IO.

Verify matching and denial, repeated and racing requests, attached input,
disconnect before and after keep, same-run resume, logs/list/stop, Processes
and Agents status, shell compatibility and both desktop builds.

## 2026-12-20 lifecycle and responsiveness

Show only live runs in CLI text and JSON. Drop exited records and output after
a short internal exit acknowledgement window. Drain attached output first.
Keep requires an authenticated foreground run in the authenticated account. Test
direct QoderCN launch, wrong project, detach and resume without PID changes.
Back off empty reads, wake immediately on input, preserve resize and replay.
Verify shell control registration, SSH file hover against the open capability,
Processes heading artwork and full-bleed macOS icon exports. Preserve the
approved desktop master and all non-macOS exports.

## Idle resource budget (2026-12-21)

Target less than 30 MiB total RSS and 1% of one core for a single idle
Guardian and attached CLI, excluding the child program. Record platform,
process count, elapsed CPU and resident memory separately from GUI and
active output. Preserve immediate input, bounded replay, exact identities,
stop and reconnect. Reduce idle read traffic and redundant workers, skip
empty guest scans and stop polling hidden process lists after discovery.
Measure identical PTY fixtures before and after, test wakeup, attachment,
broker and process lifecycles. Avoid hard memory limits that kill sessions.

## Account-wide process selection

An initialized connection without ProjectOpen resolves an exact Agent name
across its authenticated account and route. An explicit project narrows
selection. The ordinary broker only resolves guest identity. Only a Guardian
operator may change retention. Reject ambiguous names, foreign routes,
stale owners and stale run IDs. Do not expose workspace paths in the catalog.
Reopen the selected session's original project for attachment. Never change
task, message, memory or file access as a side effect of process selection.
Verify from an unrelated directory and a sibling worktree, with and without
an explicit project. Keep Processes available across collaboration modes.
