# CLI integration

`warpai list --json` returns a bounded array of tasks in the current
route with `id`, `name`, `program`, `state`, `attached` and `project_id`.
The project identifier describes the original PTY and is optional on older helpers. A successful
empty response indicates an active guardian with no matching tasks.
Noninteractive operations use `rename --id ID NAME`, `stop --id ID`
and `logs --id ID`. Interactive resume uses `resume --id ID`.

Account operators use an initialized account connection for exact Agent
names across projects and worktrees. Only an explicit `--project` opens a
project before selection. The Agent's registration and the original terminal
may have different projects after a directory change. Verify both identities
and open the original terminal project by session ID and run ID for resume. The reply identifies the live session and run. Resume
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

## Native shell retention on Unix

Managed interactive Linux SSH starts a verified Bash or Zsh login PTY
automatically. Elsewhere run `warpai shell` before starting an interactive Agent.
The Guardian owns the PTY, and launch kind 5 starts with retention disabled.
Use Keep in Agents or `warpai keep <agent-name>` from another pane on this account.
The name must be the current MCP registration displayed by Agents. Use
`warpai resume <agent-name>` after reconnecting or `warpai unkeep <agent-name>`
while attached. A regular sshd PTY cannot be adopted after launch.

Before mutation, operation 17 without a retention value on
the ordinary account service resolves an exact live registration to reply 18
(GuestOwner). The account operator forwards that PID, start time and name in
field 6 of operation 17. Guardian checks the foreground group, process
generation, PTY session, route and any explicit project filter. While kept, list exposes the registered
name. The scope is the entire PTY until the selected foreground process
exits or loses the foreground. No shell command or MCP credentials cross
this lookup. Existing explicit runs retain their launch policy.
