---
layout: docs
lang: zh
title: Warpai CLI
description: "使用 Warpai CLI 和 Guardian 守护进程，在本机、SSH 和 WSL 中启动、保留和接回命令或 Agent。"
section: 使用指南
doc_id: warpai-cli
prev_url: /docs/using-terminal.html
prev_title: 终端与命令块深入
next_url: /docs/using-warpai-agents.html
next_title: 多 Agent 协同工作流
---

`warpai` 是管理进程的命令行工具。**Guardian 守护进程**运行在任务所在的主机上。即使关闭窗格或网络断开，已保留的命令也可以继续运行。桌面端的**进程面板**和命令行管理的是同一批任务。

要安装 Codex、Claude Code 等工具，请查看 [CLI Agent 配置指南]({{ '/zh/docs/cli-agents.html' | relative_url }})。

## 选择任务运行环境

- **本机**。需要管理本机进程时，安装[本机 Companion]({{ '/zh/docs/install.html' | relative_url }})。普通终端无需安装。
- **SSH**。使用运行任务的账号在[远程主机安装 Companion]({{ '/zh/docs/ssh-installation.html' | relative_url }})。支持的 Linux Bash 和 Zsh 会话可以直接进入受管 shell。
- **WSL**。在[目标发行版中配置 Companion]({{ '/zh/docs/wsl-installation.html' | relative_url }})，使用运行任务的用户进入该发行版。

在目标环境中打开新终端，执行 `warpai help`。Warpai 2.1.3 请使用[配套的 Companion 6.2.0 安装包](https://github.com/OthinusG/warpai/releases/tag/v2.1.3)。重启 Guardian 前，请先完成保留中的任务。

## 启动、保留与接回

假设项目提供了一个在 PATH 中可找到的可执行命令 `ci`。根据任务的当前状态选择对应操作。

| 命令 | 适用场景 |
| --- | --- |
| `warpai run ci` | 启动命令，默认保留任务。 |
| `warpai keep ci` | 保留已在受管会话中运行的 `ci`，无需重新启动。 |
| `warpai resume ci` | 接回已经分离且仍在运行的 `ci`。 |

通过 `run` 启动的任务无需再执行 `keep`。如果直接在受管 shell 中启动命令，可以在进程面板选择 **Keep**，也可以在相同主机、相同账号的另一个终端中执行 `keep`。在 Unix 上，如果当前 shell 未受管，请在**启动任务之前**运行 `warpai shell`。Guardian 无法接管任意已有的系统进程。

### 示例：在后台运行 Rust 测试

在已安装 Cargo 的 Rust 项目中执行以下命令。这里的 `ci` 是自定义任务名，实际运行的程序是 `cargo`。

```sh
warpai run --background --name ci -- cargo test
warpai list
warpai logs ci
```

分隔符 `--` 后面的参数会原样传给目标程序。测试还在运行时，可以用 `warpai resume ci` 接回终端查看进度。点击 **Detach** 或先按 **Ctrl+B** 再按 **Q**，即可离开已保留的任务。在受管的 Linux SSH 或 WSL 会话中，终端会在原工作目录打开新的远程 shell。

## 查找与管理指定任务

`warpai list` 会列出当前账号和连接下各个工作目录中的受管任务。远程任务需要在对应的 SSH 会话或 WSL 发行版中查询。使用 `--project` 和绝对路径限定项目范围，用 `--json` 获取完整任务 ID。

```sh
warpai list --project "$PWD"
warpai list --json
```

将下表的 `ID` 替换为列表中的任务 ID。进程面板可以显示 Agent 代号或自定义名称，遇到重名时请使用完整 ID。

| 命令 | 作用 |
| --- | --- |
| `warpai logs --id ID` | 查看 Guardian 能单独归属于该任务的历史输出。 |
| `warpai rename --id ID tests` | 将显示名称改为 `tests`，保留原 ID 和保留策略。 |
| `warpai keep --id ID` | 让指定的受管任务在断开连接后继续运行。 |
| `warpai unkeep --id ID` | 恢复断线即停止的行为。已分离的任务需要先接回。 |
| `warpai resume --id ID` | 接回原进程。单独执行 `warpai resume` 会接回最近使用的、已分离且保留中的任务。 |
| `warpai stop --id ID` | 结束指定任务。 |
| `warpai version` | 查看控制工具的版本。 |

**结束单个任务时务必指定目标。** 直接执行 `warpai stop` 会停止当前连接范围内该账号的全部受管任务。

## 无法接回任务时

- **已有终端连接**。同一时间只有一个终端可以发送输入。请先从原窗格分离。仅在确认要接管当前输入权限时使用 `warpai resume --takeover --id ID`。
- **找不到任务**。检查主机、账号和 WSL 发行版，取消项目筛选后运行 `warpai list`。列表只显示运行中的任务。进程退出或主机重启后，无法接回原进程。
- **需要找回工作记录**。在项目任务详情中查看已保存的进度和提交结果。项目记录和进程的运行状态相互独立。
