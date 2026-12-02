---
layout: docs
lang: en
title: Shared Memory
description: "Share notes across Agent sessions, configure startup briefs, and back up or restore Warpai Memory as a TOML file."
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

## Back up and restore Memory

The TOML backup includes all saved project and account-wide notes in the selected library, including their content and fixed startup notes. Project notes keep their original project IDs after restore. Findings from reviewed tasks stay in task history. Store the backup where only intended readers can access it.

On desktop, open **Settings → Features → Memory backup**. These controls use the running desktop profile.

1. Select **Export memory** and choose a new `.toml` file. Export protects existing files from being overwritten.
2. To restore, select **Import memory** and choose the TOML backup. Check the displayed filename, then select **Replace memory**.

**Import replaces all saved project and account-wide notes in the selected library, including fixed startup notes.** Export a copy of your current notes first if you need to keep them. If validation fails, Warpai keeps the existing notes.

To use the command line on desktop, run the installed `warpai-agent` with the state directory for the intended profile. Below is the default desktop path in a POSIX shell.

```sh
warpai-agent memory-export ~/.config/warpai/state /path/to/new-backup.toml
warpai-agent memory-import ~/.config/warpai/state /path/to/new-backup.toml
```

On an SSH host, run these commands under the intended remote account. For direct WSL, run them inside the intended WSL account and use `warpai-wsl-companion` in place of `warpai-companion`. Each Companion uses its own account data directory.

```sh
warpai-companion memory-export /path/to/new-backup.toml
warpai-companion memory-import /path/to/new-backup.toml
```

You can also ask an Agent to use Warpai Ember for backup or restore. Specify the host, account, and file path. The Agent asks for confirmation before restoring.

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

Export your current library first, add the entry to a copy of the TOML backup, then import the edited file using the restore steps above. Keep all entries you want to retain in that file.
