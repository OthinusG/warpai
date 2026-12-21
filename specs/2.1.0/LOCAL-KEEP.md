# Local Agent retention

Extend the Guardian retention contract to native Warpai shells with a matching
installed Companion. Direct Agent commands use the native shell across local,
SSH and WSL sessions. Do not substitute a foreground helper or probe for it
during shell startup. Preserve verified CLI and Processes launches.
Preserve opt-outs, user overrides, shell
syntax, ordinary commands and existing behavior when control is absent.
Never retry a launch after the first write. The authenticated native account,
route and project own the binding for its lifetime. Keep, unkeep and resume
must resolve that binding and never select by display label.

Check opt-in, unavailable helpers, exact command and argument preservation,
ordinary shell behavior, detach races and PID/run/Agent continuity. Verify
that a remote session can never select the desktop's local Guardian. Confirm
the native Processes and Agents projections in desktop CI.

## Delegation

Before generic delegation, use warp_agent_list to choose a different existing
online peer by ID. Only idle, authorized peers without drafts, delivery blockers,
pending mail or running tasks are eligible. Check eligibility again on assignment.
Reject stale targets, preserve successful retries and ordinary offline messaging.
Never invent a recipient, start background workers or implicitly create pool work.

## Native SSH shell retention

On Unix, "warpai shell" opens an interactive, initially unkept PTY in the
selected project. The shell executes commands unchanged. From another pane
in that project, keep, unkeep and resume resolve a live MCP name through the
ordinary Companion. An AgentRetention lookup without a mutation may return
a GuestOwner (PID and kernel start time). The CLI submits that owner to the
Guardian only after exact-name resolution. The Guardian must independently
verify the active foreground group, session leader, project and process
generation. Never grant a guest access to the operator connection. A new
ForegroundShell wire kind makes older servers reject unsupported launches.
Keep must expire when the foreground owner exits, including while detached.
Test an unkept disconnect, a kept disconnect and reattachment, stale PID
rejection and explicit run compatibility. No adoption of a raw sshd PTY.
