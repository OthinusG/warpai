<div align="center">

[English](README.md) | **简体中文**

# Warpai

<img src="docs/images/warpai-social-preview.jpg" alt="Warpai：围绕 Agent 构建的终端，支持 Agent 管理与项目内智能体通信。" width="960">

### 为 Agent 协作而生的终端工作空间。

把一次 Agent 会话当作工作的基本单元。在项目中共享协作，或选择一位 Coordinator，
让多个 Agent 在独立 Git worktree 中并行开发。Warpai 以全功能原生终端为基础，桌面原生支持 macOS、Windows 和 Linux，
在远程 Linux、macOS 和 Windows 上也能保持同样的 Agent、文件和审阅工作流。

**一个项目 · 多个 Agent · 一条协作工作流**

[关于 Warpai](https://othinusg.github.io/warpai/zh/docs/about.html) · [Warpai CLI](#warpai-cli) · [下载 2.1.3](#get-warpai) · [Agent 如何协作](#agents-as-the-unit-of-work) ·
[支持的 Agent](docs/AGENTS.zh-CN.md) ·
[官方文档](https://othinusg.github.io/warpai/zh/) ·
[反馈问题](https://github.com/OthinusG/warpai/issues)

[![GitHub Stars](https://img.shields.io/github/stars/OthinusG/warpai?style=flat)](https://github.com/OthinusG/warpai/stargazers)
[![版本](https://img.shields.io/badge/release-2.1.3-blue)](https://github.com/OthinusG/warpai/releases/tag/v2.1.3)
[![许可证：AGPL-3.0](https://img.shields.io/badge/license-AGPL--3.0-blue.svg)](LICENSE-AGPL)
[![桌面平台](https://img.shields.io/badge/desktop-macOS%20%7C%20Windows%20%7C%20Linux-24292f.svg)](#get-warpai)
[![远端平台](https://img.shields.io/badge/remote-Linux%20%7C%20macOS%20%7C%20Windows-24292f.svg)](#remote-workflow)

</div>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/warpai-hero-showcase-dark.png">
  <source media="(prefers-color-scheme: light)" srcset="docs/images/warpai-hero-showcase.png">
  <img src="docs/images/warpai-hero-showcase.png" alt="Warpai 工作空间：垂直标签栏、Spotify 与 btop 分屏终端，以及 Agent 协同面板">
</picture>

*深浅色主题下的 Warpai：左侧垂直标签栏，中间 Spotify 与 btop 分屏终端，右侧 Agent 协同面板与服务商用量。*

<a id="agents-as-the-unit-of-work"></a>

## 为 AI 时代重组工作流

Agent 不只是代码旁边的聊天窗口。它可以接手一项具体工作、汇报进展、向其他 Agent 求助，
并把结果交给同伴审阅。Warpai 让多个 Agent 会话共享同一个项目上下文，也给它们一个协同工作的地方。

### 两种专属协作模式

Warpai 针对不同业务形态提供两种第一公民协作模式：

- **Git Worktree 并发编码模式**：专为高纪律软件工程打造。每个功能分支或子任务对应一个物理隔离的独立 Git 工作树目录。文件变更与编译缓存完全解耦，彻底避免分支切换冲突与未提交改动互相污染。支持从任意活跃会话指定一位 **Coordinator（协调者）**，负责拆解需求、派发任务、组织自动化对等代码审阅（Peer Review diffs），并将验收通过的代码安全合并至主干。
- **Project 全向协同模式**：专为跨领域与非编码场景打造（科研论文、文献综述、量化金融、报告撰写与专利法务）。打破传统单一指挥链与主从层级，所有 Agent 在扁平网状拓扑中对等协作。任意 Agent 均可自由发起定向问答、发布共享上下文契约、在公共任务池中分发与认领任务。无需创建 Git 仓库，可在任意普通文件夹中即开即用。

### 动态任务监督列表

持续推进并行工作，同时保留每一项仍需处理的决定：

1. **持续派发**：其他 Agent 正在执行、提问或提交结果时，仍可追加委派工作。接收方队列持久化保存任务，每位 Agent 串行执行受跟踪任务；提交释放执行位置，评审仍保持待处理。
2. **按行动督办**：**Needs attention** 汇集待回答问题、待评审结果、输入或权限等待、依赖、超期、Agent 不可达和执行不确定性。同一任务可有多个待办行动，分页保留整个筛选范围的总数。
3. **跨会话恢复**：返回的监督者可从持久记录重建未完成任务、已发请求、未处理结果和发给自己的问题。当前 Worktree Coordinator 可在既有权限内接续历史任务监督；读取索引不会改变任务或已读状态。
4. **追问绑定版本**：任务关联指令保留发送时的 revision。旧指令继续可查并需明确收尾，不再作为当前要求自动投递；确认已读不等于问题已解决。
5. **受保护的执行**：忙碌时的投递保留草稿与原生就绪检查。超时、断线或请求取消不代表执行已经停止；重试和重新分配仍需经过明确的恢复检查。
6. **经评审的交付**：提交、验收通过与实际集成是不同步骤。待办事实全部解决后才退出督办；归档不会自动结束追问或执行不确定性。Agent 内部子任务仍由其自行管理。

```mermaid
flowchart TB
    Goal["你的目标与指令"] --> Coordinator["活动 Coordinator / 主 Agent"]
    Coordinator -->|动态派发新任务| TaskPool["动态监督任务列表<br/>(持续跟踪 · 待办解决后退出)"]
    TaskPool --> Team
    subgraph Team["多个并发 CLI Agent (独立会话)"]
        direction LR
        AgentA["Agent A · Worktree A<br/>业务功能实现"]
        AgentB["Agent B · Worktree B<br/>自动化测试与验证"]
        AgentC["Agent C · Project 目录<br/>技术文档与规范契约"]
    end
    Team -->|提交成果材料| Review["Coordinator 交叉审阅"]
    Review -->|需要修改| Team
    Review -->|通过审阅| Delivery["Coordinator 验证整合并提交主干"]
```

## 一个工作空间跑通全协作闭环

Warpai 将 Agent 管理与日常项目工作深度融合在单一桌面应用中，避免在终端、外部 Web 看板、文件管理器与代码审阅工具之间频繁来回跳转：

- **左侧 Agent 协同面板**：
  - 实时监控活跃 CLI Agent 会话细粒度状态（`idle` 空闲、`busy` 忙碌、`waiting_for_input` 等待输入、`waiting_for_dependents` 等待前置依赖、`waiting_for_message` 等待消息）。
  - 直观追踪**动态监督任务列表**、任务分配流转及同伴提交的验收证据。
  - 一键平滑切换 **Project 模式** 与 **Worktree 模式**；支持从任意活动目录切换 Coordinator。
  - 面板底部提供可独立滚动的 **Data usage** 用量栏，实时显示各大模型服务商的配额进度条与账户余额。
- **中间 GPU 加速原生终端**：
  - 基于 Rust `wgpu` 与 `winit` 构建的高性能硬件加速终端渲染管线。
  - 独立命令块（Blocks）设计：独立退出状态码、耗时统计与专属复制/分享。
  - 垂直标签栏、各窗格独立图标、自由分屏、智能命令补全、模糊命令面板以及防休眠控制。
- **右侧 Project Explorer 与内置轻量编辑器**：
  - 轻松浏览、创建、重命名与删除本地及远程 SSH 文件。
  - 内置源码与文本编辑器，支持语法高亮、行号显示以及 Vim 快捷键操作。
  - 实时 Markdown 双栏渲染，完美支持数学公式、架构图表与媒体展示。
  - 本地与远程 Git 改动可视化双栏差异对比（Code Review）。

## 使用你已经选择的 Agent 生态

Warpai 原生支持 **20+ 种主流 CLI Agent**，涵盖 Codex、Claude Code、Gemini CLI、Cursor、Qoder、Goose、Command Code、Pi、Hermes、OpenCode、Antigravity CLI、Trae 等。各 Agent 继续沿用各自的服务商、本地环境变量与鉴权体系；Warpai 充当底层轻量协同中枢。

Windows 请用 `commandcode` 启动，Unix 也支持 `cmd`。Pi 自动配置需要 CLI 原生支持 `pi mcp`。Hermes 额度监控需要服务商通过 `hermes usage --json` 返回限额。Command Code 和 Pi 显示会话状态，暂不显示账户额度。

在 **Settings > Features > Agent communication** 中开启协同支持。协同体系基于内置的 `warpai-local-com` 原生 MCP 服务，提供 **38+ 项标准工具接口**，覆盖任务分派、状态汇报、交叉审阅、上下文共享以及非阻塞文件锁（File Reservations）。

### 任务交接简报（handoff）

受跟踪任务保留交接简报，便于其他 Agent 从指定结果或检查点继续工作。提交任务时
保存基础简报；任务失败和确认取消时保留部分成果或停止点。显式进度检查点还可记录
决策、未解决问题和有序后续步骤。未提交的部分明确标为未提供，不从终端输出中推断。

每份简报通过不可变引用关联任务版本、执行尝试、生产者、源事件和已有证据。
接手的 Agent 可以确认结果来自哪轮执行、为什么做出相关决策，以及从哪里继续，
无需导入完整终端记录。仍被活跃任务或消息引用的源记录受到历史清理保护。

在 **Agent collaboration** 中打开任务，浏览交接版本并按需加载。每条引用固定到
不可变版本；当前源状态、评审和执行不确定性单独核对。源变化提示帮助识别需要
重新验证的引用，不会悄然替换内容或重启下游工作。可将引用附到
后续任务，或向接收者显式共享指定版本。简报不授予源任务、文件系统或执行权限，
接收者仍须遵守正常的任务启动与恢复流程。详见
[Agent 使用指南](docs/AGENTS.zh-CN.md#任务交接简报handoff)。

### 多服务商用量实时监控

协作面板底部的 **Data usage** 栏支持同时添加多个服务商账户。在 **Settings > Features > Data usage** 中配置展示项。用量区域支持独立滚动，常驻显示服务商图标、账户标识、配额进度条与可用代币余额，切换任务与查看进度时一目了然。用量请求支持 macOS 自动代理配置（PAC）。

### 窗格图标与可复用 tab config

右键点击垂直侧栏中的窗格，可选择内置图标或 `~/.config/warpai/icon` 中的
本地 SVG/PNG。各窗格独立保存选择；保存 tab config 时，图标直接写入对应的
`[[panes]]` TOML 配置，再次打开时恢复。选择 **Reset pane icon（恢复窗格默认图标）**
可清除。Agent 品牌与状态优先显示，其次为所选图标和 SSH 标识。根元素声明
`autocolor="true"` 且使用 `currentColor` 绘制的 SVG 图标会跟随主题前景色，
自动适配深色与浅色主题。btop、herdr、Spotify、SSH 与 WSL 图标随应用内置，
同名文件会覆盖内置版本；未选择图标时，SSH 会话默认显示 `ssh.svg`，WSL 会话
默认显示 `wsl.svg`。

<a id="warpai-cli"></a>

## Warpai CLI 与 Guardian 守护进程

Warpai CLI 负责启动、查询和接回任务。Guardian 是随 Companion 提供的守护进程，运行在任务所在的主机上。通过 `warpai run` 启动的任务默认保留，关闭窗格或 SSH 断线后仍会继续执行。

以可执行命令 `ci` 为例，按任务状态选择对应的操作。

| 命令 | 用途 |
| --- | --- |
| `warpai run ci` | 启动 `ci`，默认保留该任务。 |
| `warpai keep ci` | 保留已在受管会话中运行的 `ci`，无需重新启动。 |
| `warpai resume ci` | 接回已分离且仍在运行的 `ci`。 |

接回后，用 `warpai unkeep <ID>` 恢复断线即停止的行为。要结束指定任务，使用 `warpai stop --id <ID>`。本地使用这套命令需要安装本机 Companion。主机重启或进程退出后，无法接回该进程。

<a id="remote-workflow"></a>

## 远程也能完成同样的工作流

在受管的 Linux SSH 或 WSL 会话中，进程面板按 Agent 代号显示任务。选择 **Keep** 后，点击 **Detach** 或按 **Ctrl+B Q**，任务会继续运行，你可以在原来的远程目录里执行其他命令。选择 **Resume** 即可回到该任务。

SSH 和 WSL 请使用 [Warpai 2.1.3 配套的 Companion 6.2.0](https://github.com/OthinusG/warpai/releases/tag/v2.1.3)。普通本地终端无需 Companion。重启 Guardian 前，请先完成保留中的任务。
在远端使用原 SSH 账号安装后重新连接，或在设置中使用 WSL 安装器。请保留原有设置和数据，避免降级数据存储。

**本地与远端保持完全一致的工作体验：**Agent 管理与协同、完整终端、文件管理、应用内编辑与文档预览均无缝延伸至远程环境。在终端中通过 SSH 连接任意 Linux、macOS 或 Windows 机器并进入项目目录，整个 Warpai 工作空间便会自动跟随焦点终端的远程 `cd` 进行漫游。

独立的 **Warpai Companion** 为远端主机赋能：
- **自带私有 Git 运行时**：远程主机**无需预装** Git、Python、Node.js、tmux 或 socat 即可直接使用完整的文件与 Agent 协作功能。
- **按需启动与零常驻开销**：连接时自动唤醒，空闲 60 秒后自动退出，绝不侵占服务器宝贵内存。
- **断网防丢保护**：网络发生波动或断开时，未保存的远程文件修改将妥善保留在本地防丢缓存中。

![Warpai SSH 项目：已连接的远程 Agent 与任务](docs/images/warpai-ssh-project.png)

*SSH 远程工作空间原生运行截图：远程 Agent 接管与 SFTP 文件树联动。详见[截图来源说明](docs/images/README.zh-CN.md)。*

- **详细安装与配置指南**：
  - [OpenSSH Server 安装与配置指南（Linux / macOS / Windows）](docs/SSH-INSTALLATION.zh-CN.md)
  - [Windows WSL 安装与配置指南](docs/WSL-INSTALLATION.zh-CN.md)
  - [远端组件与协议参考](docs/REMOTE-INSTALLATION.zh-CN.md)

## 不止软件开发

只要工作能拆解为任务，并能借助 CLI Agent、自动化脚本或项目文件处理，都可以使用 Warpai 组织专属 Agent 团队：

| 工作场景 | Agent 团队分工示例 |
| --- | --- |
| **科研文献与数据分析** | 主 Agent 规划综述结构；一位 Agent 提取论文研究方法，另一位使用 Python/R 脚本清洗分析数据集，第三位核对公式推导与 DOI 引文链路。主 Agent 统筹汇总为学术初稿。 |
| **写作与知识工程** | 一位 Agent 梳理报告大纲框架，一位搜集事实支撑材料，另一位负责文字润色与术语统一。主 Agent 处理分歧并完成定稿。 |
| **量化金融与商业分析** | 委派不同 Agent 分别执行市场数据抓取、风险模型回测、行业研报分析与合规核验，最后汇聚为高管决策简报。 |
| **软件架构与开发** | 采用 Worktree 模式，将功能实现、单元测试与架构文档分配到独立分支目录中并行推进。由 Coordinator 统一把关交叉审阅并集成提交。 |

## Warpai 的定位

| 对比体系分类 | 代表性工具 | Warpai 的工作流与架构优势 |
| --- | --- | --- |
| **传统终端** | [Ghostty](https://ghostty.org/)、[Kitty](https://sw.kovidgoyal.net/kitty/)、[Windows Terminal](https://github.com/microsoft/terminal)、[Alacritty](https://alacritty.org/) | 保持原生 GPU 极速渲染与超低延迟的同时，内置内存级 VT100 屏幕状态观察器与守护式 PTY 交付，避免 Agent 输出吞键，提供多 Agent 统一状态面板。 |
| **Agent 文本编辑器** | [Zed](https://zed.dev/docs/ai/overview)、[Cursor](https://www.cursor.com/)、[Windsurf](https://codeium.com/windsurf)、[Trae](https://www.trae.ai/) | 打破单工作区文件写踩踏；以物理 Git Worktree 隔离多 Agent 并行开发，原生纳管 20+ 款独立 CLI Agent，零厂商云端绑定。 |
| **传统综合 IDE** | [VS Code](https://code.visualstudio.com/docs/agents/overview)、[JetBrains](https://www.jetbrains.com/)（IntelliJ IDEA）、Eclipse | 极速启动与超轻量内存开销；专注作为多 Agent 敏捷协同中枢，与传统重型 IDE 优势互补，告别 IDE 内置终端发热卡顿。 |
| **自主 ADE 与沙盒** | [Orca](https://github.com/orca-ai)、[Conductor](https://www.conductor.build/)、[OpenDevin](https://github.com/All-Hands-AI/OpenHands)、Devin | 100% 本地优先，免去数十 GB Docker 镜像或高昂云端账单；代码与凭据不出本地设备或自有 SSH 服务器，无数据泄露风险。 |
| **多 Agent 框架与平铺工具** | [Herdr](https://github.com/herdr)、[AutoGen](https://microsoft.github.io/autogen/)、[CrewAI](https://www.crewai.com/)、tmux 脚本 | 将现代化 GUI 终端工作台（多标签、分屏、Diff、编辑器）与工业级本地 MCP 协同总线（38+ 原生工具、异步任务池、对等互审）深度融合。 |
| **桌面端 AI 对话应用** | [ChatGPT Desktop](https://chatgpt.com/)、[Claude Desktop](https://claude.ai/download)、TypingMind | 消除跨应用复制粘贴内耗；直接在真实系统终端与项目目录中自主执行命令、读写文件、跑通测试并在高危节点精准请求授权。 |
| **原版 Warp** | [Warp](https://www.warp.dev/terminal) | Warpai 基于 Warp 的开源终端，采用 AGPL-3.0 许可。无需 Warpai 账号，不收集遥测数据，支持命令行 Agent 在共享项目和独立工作树中协作。 |

## 技术栈

Warpai 是一款使用 **Rust** 编写的高性能原生桌面应用，采用自有 `warpui` UI 框架、**wgpu** GPU 硬件渲染管线和 **winit** 跨平台窗口层。协同状态全部保存在本地 SQLite 数据库中。当前原生桌面安装包支持 **macOS、Windows 和 Linux**；Linux 桌面包提供 x86_64 与 ARM64 架构，Companion 也支持远程 Linux 主机。

<a id="get-warpai"></a>

## 下载与安装

**[Warpai 2.1.3](https://github.com/OthinusG/warpai/releases/tag/v2.1.3)** 提供 macOS、Windows 与 Linux 桌面端安装包。

在 **Settings > Appearance > Language** 中选择 English、简体中文或繁體中文，重启即可生效。应用配置和持久数据存储在本地 `~/.config/warpai`。

Apple 芯片 Mac 也可使用 Homebrew 安装

```sh
brew install --cask OthinusG/tap/warpai
```

### 桌面端安装包（v2.1.3）

| 平台 | 下载地址 | 安装方式 |
| --- | --- | --- |
| **macOS 11.0+（Big Sur+）· Apple 芯片** | [DMG 镜像](https://github.com/OthinusG/warpai/releases/download/v2.1.3/Warpai-2.1.3-macos-arm64.dmg) | 将 **Warpai.app** 拖入 Applications 目录。 |
| **Windows 10/11 · x64** | [EXE 安装器](https://github.com/OthinusG/warpai/releases/download/v2.1.3/WarpaiSetup-2.1.3-windows-x64.exe) | 运行安装向导即可。 |
| **Linux · x86_64** | [AppImage](https://github.com/OthinusG/warpai/releases/download/v2.1.3/Warpai-2.1.3-linux-x64.AppImage) · [DEB](https://github.com/OthinusG/warpai/releases/download/v2.1.3/Warpai-2.1.3-linux-x64.deb) · [RPM](https://github.com/OthinusG/warpai/releases/download/v2.1.3/Warpai-2.1.3-linux-x64.rpm) · [Arch](https://github.com/OthinusG/warpai/releases/download/v2.1.3/Warpai-2.1.3-linux-x64.pkg.tar.zst) | AppImage：`chmod +x Warpai-2.1.3-linux-x64.AppImage && ./Warpai-2.1.3-linux-x64.AppImage`<br>DEB：`sudo apt install ./Warpai-2.1.3-linux-x64.deb`<br>RPM：`sudo dnf install ./Warpai-2.1.3-linux-x64.rpm`<br>Arch：`sudo pacman -U ./Warpai-2.1.3-linux-x64.pkg.tar.zst` |
| **Linux · ARM64** | [AppImage](https://github.com/OthinusG/warpai/releases/download/v2.1.3/Warpai-2.1.3-linux-arm64.AppImage) · [DEB](https://github.com/OthinusG/warpai/releases/download/v2.1.3/Warpai-2.1.3-linux-arm64.deb) · [RPM](https://github.com/OthinusG/warpai/releases/download/v2.1.3/Warpai-2.1.3-linux-arm64.rpm) · [Arch](https://github.com/OthinusG/warpai/releases/download/v2.1.3/Warpai-2.1.3-linux-arm64.pkg.tar.zst) | AppImage：`chmod +x Warpai-2.1.3-linux-arm64.AppImage && ./Warpai-2.1.3-linux-arm64.AppImage`<br>DEB：`sudo apt install ./Warpai-2.1.3-linux-arm64.deb`<br>RPM：`sudo dnf install ./Warpai-2.1.3-linux-arm64.rpm`<br>Arch：`sudo pacman -U ./Warpai-2.1.3-linux-arm64.pkg.tar.zst` |

Linux 桌面包支持 x86_64 与 ARM64，要求 glibc 2.31 或更高版本。发行版安装细节请参阅 [Linux 安装指南](https://othinusg.github.io/warpai/zh/docs/install.html)。

*macOS 说明：应用采用临时签名。若首次打开被拦截，请前往“系统设置 > 隐私与安全性”点击“仍要打开”，或在终端执行 `xattr -d com.apple.quarantine /Applications/Warpai.app`。*

### 远程 Companion（v6.2.0）

Warpai Companion 为远程 Linux、macOS 和 Windows 主机提供轻量项目环境：

| 远程主机 | 下载包 | 安装命令 |
| --- | --- | --- |
| **Linux x64**（Ubuntu 20.04+, Debian, RHEL） | [独立运行包](https://github.com/OthinusG/warpai/releases/download/v2.1.3/WarpaiCompanion-6.2.0-linux-x64.run) | `chmod +x WarpaiCompanion-*.run && ./WarpaiCompanion-*.run` |
| **macOS Apple 芯片** | [DMG 安装镜像](https://github.com/OthinusG/warpai/releases/download/v2.1.3/WarpaiCompanion-6.2.0-macos-arm64.dmg) | 打开 DMG 并运行 **Install Warpai Companion.command** |
| **Windows x64** | [EXE 安装包](https://github.com/OthinusG/warpai/releases/download/v2.1.3/WarpaiCompanion-6.2.0-windows-x64-setup.exe) | 在远程主机运行安装程序。 |

## 本地优先与隐私安全

Warpai 绝不强制要求云端账号、注册登录或按月订阅，应用内部不包含任何捆绑云端 AI、计费拦截或遥测追踪代码。你所配置的 CLI Agent 沿用其自有的本地凭据与鉴权机制。

## 开发与贡献

请参阅[开发指南（中文）](docs/DEVELOPMENT.zh-CN.md)、[Agent 规则约定](AGENTS.md)以及 [MCP 协同技术规范](docs/FEATURE-DEPENDENCIES.md)。

<details>
<summary>贡献者核心代码保留守卫（Contributor Guardrails）</summary>

请保留以下渲染、输入与模型关键路径。将其整体替换为占位实现不被视为有效修复：

- `app/src/terminal/view.rs`
- `app/src/terminal/input.rs`
- `app/src/terminal/block_list_element.rs`
- `app/src/terminal/view/`
- `app/src/terminal/input/`
- `app/src/terminal/local_tty/terminal_manager.rs`
- `app/src/terminal/alt_screen/alt_screen_element.rs`
- `app/src/terminal/model/`

</details>

## 致谢与许可证

Warpai 独立维护，源自 [terzigolu/warp-lite](https://github.com/terzigolu/warp-lite) 与 [Warp](https://github.com/warpdotdev/warp)，与上游 Warp 团队无隶属或背书关系，保留原有版权与署名。

源码采用 [AGPL-3.0-only](LICENSE-AGPL) 开源许可证；原始 `warpui`、`warpui_core` 等子库保留 [MIT 许可证](LICENSE-MIT)。完整说明见 [fork notice](FORK_NOTICE.md)。
