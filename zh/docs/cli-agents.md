---
layout: docs
lang: zh
title: CLI Agent 配置指南
description: "查看 Warpai 识别的 21 种 CLI Agent、启动命令、安装入口和 MCP 协作条件。"
section: Agent 生态
doc_id: cli-agents
prev_url: /docs/using-warpai-agents.html
prev_title: 多 Agent 协同工作流
next_url: /docs/mcp-api.html
next_title: 原生 MCP 协同工具体系
---

Warpai 可以识别 **{{ site.data.cli_agents | size }} 种 CLI Agent**。在下表中选择工具名称，查看安装入口和启动方式。若要在断线后保留进程，请阅读 [Warpai CLI]({{ '/zh/docs/warpai-cli.html' | relative_url }})。

## 连接第一个 Agent

1. 在运行任务的环境中安装 CLI。使用 SSH 时安装在远程主机上，使用 WSL 时安装在对应发行版中。不同工具支持的系统以各自的安装指南为准。
2. 在 Warpai 中打开项目目录，输入表中的启动命令。按客户端提示登录或选择模型服务。可以在 Bash 或 Zsh 中用 `command -v codex`、在 PowerShell 中用 `Get-Command codex` 检查可执行文件位置。
3. 需要 Agent 之间收发任务时，在目标环境中配置原生 MCP，重新启动客户端，在协作面板确认 Agent 在线。识别到进程并不代表 MCP 已连接。

## 21 种 Agent 与启动命令

同一行中的别名属于同一种 Agent。请使用实际安装的命令。部分别名用于协议通信，点击 Agent 名称可查看交互启动示例。

{% include cli-agent-list.html %}

## Agent 无法参与协作时

- **找不到命令**。确认安装位置和当前终端的 PATH，特别是[远程 SSH]({{ '/zh/docs/ssh-installation.html' | relative_url }}) 和 [WSL]({{ '/zh/docs/wsl-installation.html' | relative_url }}) 环境。
- **能启动但不在线**。确认当前版本具备原生 MCP 客户端，并在实际运行 Agent 的账号和项目下检查配置。自定义命令匹配只负责识别，不会自动提供 MCP。
- **在线但收不到输入**。检查该会话是否处于交互提示符、正在运行任务或等待授权。批处理、服务端和协议模式不能像普通交互终端一样接收提示词。

[多 Agent 协同工作流]({{ '/zh/docs/using-warpai-agents.html' | relative_url }}) · [MCP 工具参考]({{ '/zh/docs/mcp-api.html' | relative_url }})
