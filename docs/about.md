---
layout: docs
title: About Warpai
description: "Warpai is a local-first terminal. Ask Codex to implement a change and Claude Code to review it, then run tests and inspect the diff in the same window."
section: Getting Started
doc_id: about
prev_url: /docs/
prev_title: Documentation Overview
next_url: /docs/install.html
next_title: Installation & Setup
---

Warpai is a local-first terminal. Ask Codex to implement a change and Claude Code to review it, then run tests and inspect the diff in the same window.

## Start with a command

Open a project on macOS, Windows or Linux. Each command stays with its output in a block. When a test fails, find the error, open the file and rerun the command. Split the pane to keep the logs visible while you edit.

## Divide work between Agents

To investigate a bug, ask one Agent to reproduce it and another to inspect the logs. In **Project mode**, they share a working directory and can exchange questions and results.

When both tasks involve editing code, use **Worktree mode**. Each Agent works in a separate Git worktree. A Coordinator collects the results so you can inspect each diff and its test evidence before deciding what to merge.

## Warpai CLI and the Guardian daemon
{: #warpai-cli}

The Warpai CLI starts, lists and reconnects to tasks. Guardian is a daemon supplied with Companion that runs on the same host as the task. Commands started with `warpai run` are kept by default, so they can continue when you close a pane or lose your SSH connection.

For an executable named `ci`, choose the command that matches the task’s state.

| Command | Purpose |
| --- | --- |
| `warpai run ci` | Start `ci` with retention enabled by default. |
| `warpai keep ci` | Keep an existing managed `ci` task running without restarting it. |
| `warpai resume ci` | Reconnect to the detached `ci` process while it is still running. |

While attached, use `warpai unkeep <ID>` to restore stop-on-disconnect. To end one task, use `warpai stop --id <ID>`. Local process management requires the native Companion. A task cannot be resumed after it exits or its host reboots.

Read the [Warpai CLI guide]({{ '/docs/warpai-cli.html' | relative_url }}).

## Leave a remote task running

In a managed Linux SSH or WSL session, find a task by its Agent name in **Processes**. Choose **Keep**, then **Detach** or **Ctrl+B Q**. The task keeps running while you use a fresh shell in the same remote directory. Choose **Resume** to reconnect.

## Local data and external services

Warpai builds on the open-source Warp terminal under AGPL-3.0. It stores settings and application data locally, requires no Warpai account and collects no telemetry. Your CLI Agents use the accounts and model services you configure for them.

[Install Warpai]({{ '/docs/install.html' | relative_url }}) · [Quick start]({{ '/docs/quick-start.html' | relative_url }}) · [Source code](https://github.com/OthinusG/warpai)
