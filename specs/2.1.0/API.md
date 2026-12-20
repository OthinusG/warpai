# CLI integration

`warpai list --json` returns a bounded array of tasks in the current
route with `id`, `name`, `program`, `state` and `attached`. A successful
empty response indicates an active guardian with no matching tasks.
Noninteractive operations use `rename --id ID NAME`, `stop --id ID`
and `logs --id ID`. Interactive resume uses `resume --id ID`.

Account operators may request keep or unkeep with an exact Agent name under
an open project fence. The reply identifies the live session and run. Resume
by Agent name uses the same scoped lookup without changing retention. No
label, prefix or launch fallback is permitted for an Agent identity.

The agent_retention_v1 capability admits foreground Agent launch kind 4
and managed operation 17. An absent keep value resolves a retained identity.
The caller verifies the returned session and run against the scoped catalog.
Explicit run, legacy Agent and ordinary shell lifetimes are unchanged.

## Explicit run unkeep

Select a unique live run by label or ID in the caller's account and route.
Open its fenced project. For operation 17, an explicit run target requires
an empty Agent name, keep=false and the observed writer generation. Reject
stale writers, detached, ended or Agent-owned runs. Repeating the change on
the same writer succeeds without stopping it. Verify stop on subsequent loss.
