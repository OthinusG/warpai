---
layout: docs
title: Warpai CLI
description: "Start, keep and reconnect to commands and Agents with Warpai CLI and the Guardian daemon on local, SSH and WSL terminals."
section: Using Warpai
doc_id: warpai-cli
prev_url: /docs/using-terminal.html
prev_title: Terminal & Command Blocks
next_url: /docs/using-warpai-agents.html
next_title: Multi-Agent Workflows
---

The `warpai` command manages processes from a terminal. **Guardian** runs on the host that owns the process. It keeps a retained command alive when you close a pane or lose the connection. **Processes** in Warpai shows the same managed tasks.

Looking for Codex, Claude Code or another Agent? See the [CLI Agents Guide]({{ '/docs/cli-agents.html' | relative_url }}).

## Choose the host

- **Local** — Install the native [Companion]({{ '/docs/install.html' | relative_url }}) for local process management. Ordinary terminals work without it.
- **SSH** — Install [Companion on the remote host]({{ '/docs/ssh-installation.html' | relative_url }}) under the account that runs the task. Supported Linux Bash and Zsh sessions can open as managed shells.
- **WSL** — Set up [Companion in the distribution]({{ '/docs/wsl-installation.html' | relative_url }}). Open the distribution as the user who owns the task.

Open a fresh terminal in the target environment and run `warpai help`. For Warpai 2.1.3, use the [matching Companion 6.2.0 package](https://github.com/OthinusG/warpai/releases/tag/v2.1.3). Finish retained work before restarting Guardian.

## Run, keep and resume

Suppose your project provides an executable named `ci` on your PATH. Choose the command that matches the task's state.

| Command | When to use it |
| --- | --- |
| `warpai run ci` | Start a command with retention enabled. |
| `warpai keep ci` | Retain an existing managed job named `ci` without restarting it. |
| `warpai resume ci` | Reconnect to a detached job that is still running. |

A task started with `run` is already kept. To retain a command launched directly in a managed shell, select **Keep** in **Processes**, or issue `keep` from another terminal on the same host and account. On Unix, if your shell is unmanaged, open `warpai shell` **before** starting the command. Guardian cannot adopt an arbitrary OS process.

### Example: run a Rust test suite in the background

In a Rust project with Cargo installed, run the following commands. The name `ci` is a label here. The executable is `cargo`.

```sh
warpai run --background --name ci -- cargo test
warpai list
warpai logs ci
```

The separator `--` passes the remaining arguments to the program. While the tests are running, use `warpai resume ci` to watch them. Choose **Detach** or press **Ctrl+B**, then **Q** to leave a kept job running. In a managed Linux SSH or WSL shell, a fresh remote shell opens in the same working directory.

## Find the right task

`warpai list` spans checkouts for the current account and connection. Run it inside the SSH session or WSL distribution where the task lives. Use `--project` with an absolute path to narrow the results and `--json` to obtain full workload IDs.

```sh
warpai list --project "$PWD"
warpai list --json
```

Replace `ID` below with a workload ID from the list. Use the full ID when names overlap. The panel can display an Agent alias or a custom label.

| Command | Effect |
| --- | --- |
| `warpai logs --id ID` | Print retained output when Guardian can isolate it for this task. |
| `warpai rename --id ID tests` | Set the display label to `tests` without changing the ID or retention. |
| `warpai keep --id ID` | Keep the selected managed task across disconnects. |
| `warpai unkeep --id ID` | Restore stop-on-disconnect for an attached task. Resume it first if detached. |
| `warpai resume --id ID` | Attach to the existing process. Without a selector, `warpai resume` picks the most recently used detached retained task. |
| `warpai stop --id ID` | End the selected task. |
| `warpai version` | Show the control tool version. |

**Use an explicit target when stopping a task.** Without a selector, `warpai stop` stops all managed tasks for the current account on this connection.

## If you cannot reconnect

- **Already attached** — Only one terminal can send input at a time. Detach the original pane first. Use `warpai resume --takeover --id ID` only when you intend to replace the current writer.
- **Task missing** — Check the host, account and WSL distribution. Clear the project filter and run `warpai list`. The list shows live jobs. A completed task or a process lost during a host reboot cannot be resumed.
- **Need the saved work** — Open the project task details for progress and submissions. Project history and the lifetime of a running process are independent.
