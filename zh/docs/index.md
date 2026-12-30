---
layout: docs
lang: zh
title: 文档概览
description: "Warpai 官方文档概览：专为自主编码 Agent 打造的本地优先、GPU 加速多 Agent 原生终端。"
section: 快速入门
doc_id: overview
next_url: /docs/about.html
next_title: 关于 Warpai
---

欢迎查阅 **Warpai** 官方技术文档 —— 专为多 Agent 深度协同打造的本地优先、高隐私原生终端工作空间。

Warpai 将独立的 CLI Agent 会话提升为第一公民工作单元。针对代码工程，Warpai 提供严格的 **Git Worktree 并发编码模式**，支持在物理隔离的分支中并行开发不同功能并执行自动化对等评审；针对泛行业与非 Coding 场景，重磅提供 **Project 全向协同模式**，打破单一指挥链，让所有 Agent 自由互通消息与任务，在科研论文、视觉设计、量化金融、专利法务等场景中高效攻坚。

持久任务将委派、问答、提交和评审连接为可跨会话接续的工作流。**Needs attention**
集中呈现待处理决定，返回的监督者可从保留的事实重建未完成工作。不可变交接简报把
准确的结果或检查点交给下一位 Agent，并提供源变化提示和按需证据读取。参见
[督办与交接流程]({{ site.baseurl }}/zh/docs/using-warpai-agents.html#持续督办与恢复)。

<figure class="docs-figure">
  <img class="workspace-shot-light" src="{{ '/docs/images/warpai-hero-showcase.png' | relative_url }}" alt="Warpai 工作空间：垂直标签栏、Spotify 与 btop 分屏终端，以及 Agent 协同面板" width="4032" height="2304">
  <img class="workspace-shot-dark" src="{{ '/assets/images/warpai-hero-showcase-dark.png' | relative_url }}" alt="Warpai 工作空间：垂直标签栏、Spotify 与 btop 分屏终端，以及 Agent 协同面板" width="4032" height="2304">
  <figcaption>Warpai 工作空间：左侧垂直标签栏，中间 Spotify 与 btop 分屏终端，右侧 Agent 协同面板与服务商用量。</figcaption>
</figure>

---

## 快速导航

<div class="table-wrapper">
<table>
  <thead>
    <tr>
      <th>分类</th>
      <th>文档章节</th>
      <th>内容概述</th>
    </tr>
  </thead>
  <tbody>
    <tr>
      <td><strong>产品介绍</strong></td>
      <td><a href="{{ '/zh/docs/about.html' | relative_url }}">关于 Warpai</a></td>
      <td>认识终端、Agent 协作与远程会话。</td>
    </tr>
    <tr>
      <td><strong>快速入门</strong></td>
      <td><a href="{{ '/zh/docs/install.html' | relative_url }}">安装指南</a></td>
      <td>macOS、Windows 与 Linux 桌面端安装包及安装说明、系统安全性信任说明，以及 Linux SSH 远程伴侣配置。</td>
    </tr>
    <tr>
      <td></td>
      <td><a href="{{ '/zh/docs/quick-start.html' | relative_url }}">快速上手 (5分钟)</a></td>
      <td>5 分钟极速指引：启动你的第一个 Agent、快速熟悉工作空间布局与额度监控。</td>
    </tr>
    <tr>
      <td><strong>核心架构</strong></td>
      <td><a href="{{ '/zh/docs/concepts.html' | relative_url }}">核心概念与安全保障</a></td>
      <td>深入解析守护式 PTY 交付、VT100 内存屏幕观察器、Git Worktree 物理隔离与 Project 全向协同模式。</td>
    </tr>
    <tr>
      <td></td>
      <td><a href="{{ '/zh/docs/features.html' | relative_url }}">全景功能矩阵与市面体系对比</a></td>
      <td>横向深度对比传统终端、Agent 编辑器、传统 IDE、ADE 新秀、多智能体框架、桌面 AI 与原版 Warp，详述 7 大系统架构差异与 Warpai 核心优势。</td>
    </tr>
    <tr>
      <td><strong>使用指南</strong></td>
      <td><a href="{{ '/zh/docs/using.html' | relative_url }}">使用指南总览</a></td>
      <td>面向日常开发、代码审阅、多任务并行的顶层工作流指引。</td>
    </tr>
    <tr>
      <td></td>
      <td><a href="{{ '/zh/docs/project-mode.html' | relative_url }}">Project 模式实战手册</a></td>
      <td>重点扶持非 Coding 场景：打破层级、全员互通消息与任务，涵盖科研论文、视觉设计、金融量化等 6+ 场景实战教程。</td>
    </tr>
    <tr>
      <td></td>
      <td><a href="{{ '/zh/docs/worktree-mode.html' | relative_url }}">Worktree 模式完全手册</a></td>
      <td>面向 Git 代码仓库的大规模并行开发：物理工作树隔离、多分支并行编码、Coordinator 统筹与自动化对等评审。</td>
    </tr>
    <tr>
      <td></td>
      <td><a href="{{ '/zh/docs/using-warpai-agents.html' | relative_url }}">多智能体协同架构</a></td>
      <td>Worktree 并发编码模式与 Project 泛行业全向网状协同双架构原理与机制。</td>
    </tr>
    <tr>
      <td></td>
      <td><a href="{{ '/zh/docs/memory.html' | relative_url }}">共享记忆</a></td>
      <td>保存项目决策、跨项目复用工作偏好，并在其他 Agent 会话中按需查阅。</td>
    </tr>
    <tr>
      <td></td>
      <td><a href="{{ '/zh/docs/using-terminal.html' | relative_url }}">终端与命令块深入</a></td>
      <td>命令块交互、智能命令补全、垂直标签页、内置轻量 Vim 编辑器与实时 Markdown 预览。</td>
    </tr>
    <tr>
      <td></td>
      <td><a href="{{ '/zh/docs/warpai-cli.html' | relative_url }}">Warpai CLI</a></td>
      <td>使用 Guardian 启动、保留、分离和接回本机、SSH 与 WSL 任务。</td>
    </tr>
    <tr>
      <td><strong>远程接入</strong></td>
      <td><a href="{{ '/zh/docs/ssh-installation.html' | relative_url }}">OpenSSH Server 安装与配置</a></td>
      <td>在 Linux、macOS 和 Windows 上安装并启用 OpenSSH Server，将 Windows SSH 登录 Shell 切换为 PowerShell，安装 Companion 并配置远端 MCP。</td>
    </tr>
    <tr>
      <td></td>
      <td><a href="{{ '/zh/docs/wsl-installation.html' | relative_url }}">Windows WSL 安装与配置</a></td>
      <td>启用 WSL 2、安装发行版、在 Warpai 中接入，安装 WSL Companion，并在客户机内部配置各 Agent 的 MCP。</td>
    </tr>
    <tr>
      <td><strong>Agent 生态</strong></td>
      <td><a href="{{ '/zh/docs/cli-agents.html' | relative_url }}">CLI Agent 配置指南</a></td>
      <td>查看 Warpai 识别的 21 种 CLI Agent、启动命令、安装入口和 MCP 协作条件。</td>
    </tr>
    <tr>
      <td></td>
      <td><a href="{{ '/zh/docs/mcp-api.html' | relative_url }}">原生 MCP 协同工具体系</a></td>
      <td>38+ 项内置 MCP 本地协议工具（<code>warpai-local-com</code>）接口参考。</td>
    </tr>
    <tr>
      <td><strong>配置与帮助</strong></td>
      <td><a href="{{ '/zh/docs/config.html' | relative_url }}">配置项与外观主题</a></td>
      <td><code>settings.toml</code> 参数详解、外观主题切换、快捷键绑定与长任务防止休眠（Keep-Awake）。</td>
    </tr>
    <tr>
      <td></td>
      <td><a href="{{ '/zh/docs/troubleshooting.html' | relative_url }}">故障排查与常见问题</a></td>
      <td>环境自检清单、常见终端报错排查、SSH 连通性与权限问题诊断。</td>
    </tr>
  </tbody>
</table>
</div>

---

## 核心设计哲学

1. **本地优先与纯粹隐私**：零遥测埋点、零云端账号壁垒、不锁定专有闭源模型。你的代码、Shell 命令与 Agent 交互内容均保留在本地受控环境中，绝不在未经许可的情况下外传。
2. **开放无界的 Agent 生态**：不强推任何内置单一模型订阅。直接复用你熟悉的 CLI Agent 工具（Claude Code、Codex、Cursor、Gemini 等），沿用现有 API 密钥与授权。
3. **双架构驱动规模化协同**：严肃的代码工程借助物理隔离的 Git Worktree 独立开发不同功能；跨领域的泛行业协作通过 Project 模式打破层级、全员互通消息与任务，构筑多智能体并行交付的坚实基石。
