# Companion terminal commands

| Command | Action |
| --- | --- |
| `warpai run program args --name task1` | Start a guarded task in the current remote directory and attach its terminal. Omit `--name` to use the executable's filename. |
| `warpai run program args --name task1 --background` | Start a guarded task and return to your shell with its ID. |
| `warpai keep codex-0aa7ec1a` | Retain a live foreground Agent from any directory on the same account and route. Wait for confirmation before closing its pane. |
| `warpai unkeep codex-0aa7ec1a` | Restore the default lifetime while its writer is connected. |
| `warpai resume codex-0aa7ec1a` | Reattach the same kept Agent by its exact registered identity. No restart or label fallback. |
| `warpai list` | Show short IDs, names, lifecycle, writer, project ID and last observation time in UTC. |
| `warpai unkeep task1` | Stop an attached explicit run on its next detach or disconnect. Repeating this leaves the current writer running. |
| `warpai unkeep --id ID` | Select an attached run by full ID or unique prefix. Resume a background task first. |
| `warpai resume task1` | Attach to a live task by an exact unique name. |
| `warpai resume --id ID` | Select an exact run when names collide. |
| `warpai stop task1` | Request termination of the exact task and report native exit when observed. |
| `warpai logs task1` | Print buffered terminal output for a live task. |
| `warpai rename task1 task2` | Set the display name without changing the task identity or attachment. |

Use a full ID or its unique prefix of at least eight hexadecimal digits with
`--id`. Logs are bounded to the native output ring and report when earlier
bytes have been discarded. The catalog retains task metadata independently.

In Warpai Settings > Keys, edit **Detach guarded task**. Its default is Ctrl+B
followed by lowercase q. The shortcut applies to the focused guarded task and
keeps that task running. Rebinding it returns the original keys to the task.
EOF also detaches.
Bare resume selects the most recently used detached task on this route.
Use `--project /absolute/path` to narrow a search to a single checkout.
Project and Worktree collaboration modes do not filter the process list. Bare stop affects all guarded tasks in the account.
Explicit takeover requires `--takeover`. List, resume and stop query an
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


For supported native, SSH and WSL sessions, enter a direct interactive
Agent command such as `codex` in a newly opened terminal. The installed
Companion must support foreground retention and Agent communication must be
enabled. The initial lifetime follows the pane. Commands with arguments,
aliases and shell expressions keep their existing launch path. An already
running unmanaged Agent cannot be adopted. For an explicit run whose label
looks like an Agent identity, use its session ID with `--id`.
