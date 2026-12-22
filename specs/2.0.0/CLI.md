# Companion terminal commands

| Command | Action |
| --- | --- |
| `warpai run program args --name task1` | Start a guarded task in the current remote directory and attach its terminal. Omit `--name` to use the executable's filename. |
| `warpai run program args --name task1 --background` | Start a guarded task and return to your shell with its ID. |
| `warpai keep --id ID` / `warpai unkeep --id ID` | Set the desired retention policy on a verified live workload. The desktop sends the full workload ID. |
| `warpai keep qoder-cn-5d530360` | Compatible exact Agent alias resolved once through the account broker and revalidated before mutation. |
| `warpai resume --id ID` | Reattach the same detached retained workload, rotating the writer without relaunching the process. |
| `warpai list [--json]` | Show current managed workloads, or machine-readable rows in `--json` mode. |
| `warpai stop --id ID` | Request termination of only that workload and report requested versus observed exit. |
| `warpai logs task1` | Print isolated buffered output for a live task when job output can be bounded. |
| `warpai rename task1 task2` | Change the display label without changing workload identity, policy or attachment. |

Use a full workload ID or its unique prefix with `--id`. IDs are opaque per
verified job lifetime and are not reused across successors. Positional IDs are
accepted when unambiguous; ID/name collisions or nonunique prefixes are
rejected with guidance to use the full explicit ID. An exact Agent alias is
never resolved by falling back to a display label, program name or project.

`warpai list --json` returns a JSON array containing only current live managed
workloads with `id`, `name`, `program`, `state`, `attached`, `retained` and
`project_id`, plus optional `agent_alias` and `logs_available`. Idle hosts are
not selectable workloads. A successful empty result is `[]`; discovery failure
exits non-zero instead of reporting an empty list.

Retention and attachment state are explicit. Keep works on an attached workload
and preserves it when the writer detaches or disconnects. Unkeep restores
stop-on-disconnect while a writer is attached; a detached retained workload
must be resumed before Unkeep, while Stop remains available. Repeating the same
policy is idempotent and does not change the workload ID or PID. A confirmed
exited workload disappears from the live view and pending actions for it are
rejected without touching a successor, including after PID reuse.

Logs are bounded to the workload's isolated output region and report when
earlier bytes are discarded. Aggregated shell output is not exposed as a
successor's logs; where a hosted foreground job cannot be isolated, Logs is
unavailable.

In Warpai Settings > Keys, edit **Detach guarded task**. Its default is Ctrl+B
followed by lowercase q. The shortcut applies to the focused guarded task and
keeps that task running. Rebinding it returns the original keys to the task.
EOF also detaches.
Bare resume selects the most recently used detached retained workload on this
route. Use `--project /absolute/path` to narrow lookup to a single checkout
without changing the login PTY's scope. Project and Worktree collaboration
modes do not filter the process list. Bare stop affects all guarded tasks in
the account; desktop row actions and explicit targets never widen to bulk
stop. Explicit takeover requires `--takeover`. List, resume and stop query an
existing daemon. Explicit run starts the guardian when needed.

Run options `--name NAME` and `--background` go after the program's arguments. Use
`warpai run -- program args` to pass every argument literally, including a
trailing `--name NAME` intended for the program. The earlier
`warpai run --name NAME -- program args` form still works.

With Companion installed, open a new Warpai terminal to register the control
function in Bash, Zsh, Windows PowerShell or local Fish with Bash available.
The local desktop needs no Companion for ordinary terminal sessions. Preserve existing aliases, functions and executables. The
installed absolute Companion path and manifest are checked before forwarding
argv. Help and version remain available through the same entry.

For supported native, SSH and WSL sessions, a foreground command entered in a
newly opened terminal is managed when the installed Companion supports
foreground retention and the native shell provides verified job ownership.
Pipelines and the foreground process group count as one job; background shell
jobs, arbitrary OS processes, unsupported platforms and already running
unmanaged commands are not adopted. The initial lifetime follows the pane.
Use **Warpai Processes** for Keep, Unkeep, Resume, Stop, Rename and Logs;
**Agents** handles collaboration, Send to Agent and History. Retention controls
do not require an Agent registration or plugin. Supported native foreground
controls require an attached writer for Unkeep, and confirmed detached plus
retained state for Resume. Commands with arguments, aliases and shell
expressions keep their existing launch path. For an explicit run whose label
looks like an Agent identity, use its workload ID with `--id`.
