---
layout: docs
title: CLI Agents Guide
description: "Find launch commands, installation instructions and MCP requirements for all 21 CLI Agents recognized by Warpai."
section: Agent Ecosystem
doc_id: cli-agents
prev_url: /docs/using-warpai-agents.html
prev_title: Multi-Agent Workflows
next_url: /docs/mcp-api.html
next_title: Native MCP Tools API
---

Warpai recognizes **{{ site.data.cli_agents | size }} CLI Agent types**. Select an Agent in the table for its installation guide and launch instructions. To keep processes running across disconnects, see [Warpai CLI]({{ '/docs/warpai-cli.html' | relative_url }}).

## Connect your first Agent

1. Install the CLI where the work runs. For SSH, install it on the remote host. For WSL, install it inside the distribution. Check the linked installation guide for supported platforms.
2. Open the project directory in Warpai and run the launch example. Follow the client's sign-in or provider setup prompts. To locate the executable, try `command -v codex` in Bash or Zsh, or `Get-Command codex` in PowerShell.
3. To exchange tasks, configure native MCP in that environment, restart the client and check that the Agent appears online in the collaboration panel. Process detection and MCP connectivity are separate checks.

## 21 Agents and their commands

Aliases on the same row identify one Agent. Use the command installed on your machine. Some aliases are protocol endpoints, so select the Agent name to see its interactive launch example.

{% include cli-agent-list.html %}

## Troubleshoot collaboration

- **Command missing** — Check the installation directory and PATH inside the active terminal, especially over [SSH]({{ '/docs/ssh-installation.html' | relative_url }}) and [WSL]({{ '/docs/wsl-installation.html' | relative_url }}).
- **Running but offline** — Confirm that the installed version supports native MCP. Check the configuration for the account and project running the Agent. Custom detection patterns alone cannot enable MCP.
- **Online but not receiving input** — Check for a busy task, an approval request or a missing interactive prompt. Batch commands, servers and protocol endpoints do not accept prompts like an interactive terminal.

[Multi-Agent Workflows]({{ '/docs/using-warpai-agents.html' | relative_url }}) · [MCP tools reference]({{ '/docs/mcp-api.html' | relative_url }})
