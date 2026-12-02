---
layout: docs
lang: en
title: Shared Memory
description: "Save project decisions and account-wide preferences, recall them across Agent sessions, and configure a compact startup brief in Warpai."
section: Using Warpai
doc_id: memory
---

Warpai 2.0 gives participating Agents a shared place to keep decisions, findings, and preferences. Save a test command during one session, then ask another Agent in the same project to look it up. Agents can search summaries and open the entries they need.

## Choose a scope

- **Short-term memory** (`project`) is shared with participating Agents in the selected project, including its registered Git worktrees. Save project conventions, verification commands, and decisions.
- **Long-term memory** (`global`) is shared with participating Agents across projects under the current account on the current host. Save reusable writing preferences, review checklists, and working conventions.

Both scopes persist across sessions without an expiry date. Desktop, SSH, and WSL use separate libraries. For SSH and direct WSL, use a Companion that supports Warpai 2.0 Memory management.

## Manage notes in the app

1. Focus a terminal in the project you want to work with. Open **Memory** from the **Agent collaboration** overview.
2. Choose **Short-term memory** or **Long-term memory**. Select **New memory**, enter a key unique in that scope (such as `test-command`), a title, and the note body, then select **Save**.
3. Select **Details** to open an entry. **Back** returns you to the same scope, page, and scroll position.
4. Select **Delete** beside an entry and confirm its title and scope. Deleting a project finding removes it from Memory search and preserves its source context and task history.

## Save and recall with an Agent

Enable **Agent communication** in **Settings → Features** and use a participating CLI Agent with the Warpai MCP connection in the relevant project. The bundled **Warpai Ember** skill guides the Agent through saving, recalling, listing, and deleting notes.

- **Save.** “Remember for this project that documentation links are checked against the Jekyll build under `/warpai`.”
- **Recall.** “Look up how this project verifies documentation links.” The Agent searches by scope, then opens the relevant entry.
- **Share across projects.** “Save my preference for concise review summaries to long-term memory.” The Agent asks you to confirm before publishing to the current host and account.
- **Delete.** Specify the scope and note. The Agent lists matching entries and asks you to confirm the exact note. Remove fixed startup notes from the app’s **Memory** page.

With MCP, load Ember using `warp_memory_skill`. Search with `warp_memory_search` using `project`, `global`, or `both` (the default). Open published notes with `warp_memory_get` and task findings with `warp_context_get`. Findings recorded through the project memory workflow become searchable when the corresponding task revision is accepted.

Keep secrets out of memory. Notes retrieved by an Agent may be sent to its configured model provider.

## Pin a short startup brief

Use fixed startup notes for instructions that apply to most sessions. Warpai supplies the brief through MCP initialization and tool discovery. When a client reuses its connection or defers those channels, the Agent can read the brief with `warp_memory_brief`. The combined project and account brief is limited to five notes and 750 UTF-8 bytes including serialization.

To publish fixed notes, prepare a TOML snapshot of the curated library. The example below is account-wide. For a project-only note, set `project` to the exact project ID returned by `warp_memory_brief`. Use a short single line in `brief` and put the full guidance in `body`.

```toml
[[note]]
key = "review-summary"
title = "Review summary preference"
body = "Start review summaries with the highest-impact finding and include verification evidence."
brief = "Lead review summaries with the highest-impact finding."
```

**An import replaces the curated library in one operation.** Include every curated note you want to keep, including notes added in the app or through MCP.

Run the installed `warpai-agent` executable with your profile’s state directory and TOML path. This example uses the standard desktop state path in a POSIX shell.

```sh
warpai-agent memory-import ~/.config/warpai/state /path/to/memory.toml
```

For SSH, run the installed `warpai-companion` on the remote account. For direct WSL, run `warpai-wsl-companion` inside the WSL account. In either case, pass `memory-import` followed by the TOML path in that environment.
