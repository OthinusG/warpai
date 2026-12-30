---
layout: docs
lang: zh
title: 关于 Warpai
description: "Warpai 是一款本地优先的终端。你可以让 Codex 写代码、让 Claude Code 审阅改动，在同一个窗口里查看任务进度、运行测试并检查差异。"
section: 快速入门
doc_id: about
prev_url: /docs/
prev_title: 文档概览
next_url: /docs/install.html
next_title: 安装指南
---

Warpai 是一款本地优先的终端。你可以让 Codex 写代码、让 Claude Code 审阅改动，在同一个窗口里查看任务进度、运行测试并检查差异。

## 从一条命令开始

在 macOS、Windows 或 Linux 上打开项目。每条命令和它的输出保存在同一个命令块里。测试失败时，可以回看错误，打开对应文件，再运行那条测试命令。分屏让日志和编辑器同时留在眼前。

## 让多个 Agent 分工

排查一个问题时，可以让一个 Agent 复现故障，另一个检查日志。在**项目模式**中，它们共享工作目录，可以互相提问、传递结果。

如果两个任务都要修改代码，可以使用**工作树模式**。每个 Agent 在独立的 Git 工作树中操作，协调者汇总结果。你可以逐项审阅差异和测试证据，再决定合并哪些改动。

## Warpai CLI 与 Guardian 守护进程
{: #warpai-cli}

Warpai CLI 负责启动、查询和接回任务。Guardian 是随 Companion 提供的守护进程，运行在任务所在的主机上。通过 `warpai run` 启动的任务默认保留，关闭窗格或 SSH 断线后仍会继续执行。

以可执行命令 `ci` 为例，按任务状态选择对应的操作。

| 命令 | 用途 |
| --- | --- |
| `warpai run ci` | 启动 `ci`，默认保留该任务。 |
| `warpai keep ci` | 保留已在受管会话中运行的 `ci`，无需重新启动。 |
| `warpai resume ci` | 接回已分离且仍在运行的 `ci`。 |

接回后，用 `warpai unkeep <ID>` 恢复断线即停止的行为。要结束指定任务，使用 `warpai stop --id <ID>`。本地使用这套命令需要安装本机 Companion。主机重启或进程退出后，无法接回该进程。

查看 [Warpai CLI 完整指南]({{ '/zh/docs/warpai-cli.html' | relative_url }})。

## 离开远程会话，保留运行中的任务

在受管的 Linux SSH 或 WSL 会话中，进程面板按 Agent 代号显示任务。选择 **Keep** 后，点击 **Detach** 或按 **Ctrl+B Q**，任务会继续运行，你可以在原来的远程目录里执行其他命令。选择 **Resume** 即可回到该任务。

## 本地数据与外部服务

Warpai 基于 Warp 的开源终端，采用 AGPL-3.0 许可，无需 Warpai 账号，不收集遥测数据。配置和应用数据保存在本机。你选择的 CLI Agent 按各自的配置使用模型服务和账号。

[安装 Warpai]({{ '/zh/docs/install.html' | relative_url }}) · [快速上手]({{ '/zh/docs/quick-start.html' | relative_url }}) · [查看源码](https://github.com/OthinusG/warpai)
