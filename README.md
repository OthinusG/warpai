<div align="center">

**English** | [简体中文](README.zh-CN.md)

# Warpai

<img src="docs/images/warpai-social-preview.jpg" alt="Warpai — The terminal built around agents. Agent Management and Project Agent Communication." width="960">

### The terminal built around agents.

Make an Agent session the unit of work. Collaborate in a shared project, or select
a Coordinator to lead parallel development across isolated Git worktrees.
Warpai combines that workflow with a full-featured native terminal for macOS,
Windows, and Linux. Keep the same Agent, file, and review workflow on remote
Linux, macOS, and Windows machines.

**One project · Many agents · One coordinated workflow**

[About Warpai](https://othinusg.github.io/warpai/docs/about.html) · [Warpai CLI](#warpai-cli) · [Download 2.1.3](#get-warpai) · [How teams work](#agents-as-the-unit-of-work) ·
[Supported agents](specs/agent-communication/COVERAGE.md) ·
[Documentation](https://othinusg.github.io/warpai/) ·
[Report an issue](https://github.com/OthinusG/warpai/issues)

[![GitHub Stars](https://img.shields.io/github/stars/OthinusG/warpai?style=flat)](https://github.com/OthinusG/warpai/stargazers)
[![Release](https://img.shields.io/badge/release-2.1.3-blue)](https://github.com/OthinusG/warpai/releases/tag/v2.1.3)
[![License: AGPL-3.0](https://img.shields.io/badge/license-AGPL--3.0-blue.svg)](LICENSE-AGPL)
[![Desktop](https://img.shields.io/badge/desktop-macOS%20%7C%20Windows%20%7C%20Linux-24292f.svg)](#get-warpai)
[![Remote](https://img.shields.io/badge/remote-Linux%20%7C%20macOS%20%7C%20Windows-24292f.svg)](#remote-work-is-part-of-the-same-workflow)

</div>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/warpai-hero-showcase-dark.png">
  <source media="(prefers-color-scheme: light)" srcset="docs/images/warpai-hero-showcase.png">
  <img src="docs/images/warpai-hero-showcase.png" alt="Warpai workspace with vertical tabs, Spotify and btop split terminals, and the Agent collaboration panel">
</picture>

*Warpai in light and dark themes: vertical tabs on the left, Spotify and btop in split terminal panes, and Agent collaboration with provider usage on the right.*

<a id="agents-as-the-unit-of-work"></a>

## A workflow designed for the AI era

An Agent is more than a chat window beside your code. It can take ownership of a
piece of work, report progress, ask another Agent for help, and return a result
for review. Warpai gives those Agent sessions a shared project context and a
place to coordinate.

### Two specialized collaboration modes

Warpai provides two first-class modes tailored for different problem domains:

- **Git Worktree Coding Mode**: Built for disciplined software engineering. Each feature or subtask is assigned to an isolated physical Git worktree checkout. Branch checkouts and file writes remain completely decoupled, eliminating Git checkout collisions and dirty working tree contention. An active Agent is selected as **Coordinator** to decompose requirements, assign tasks, orchestrate automated peer reviews (`accepted` vs. `needs_changes`), and integrate verified diffs into the mainline branch.
- **Omnidirectional Project Mode**: Built for cross-domain and non-coding tasks (scientific research, literature reviews, quantitative finance, report writing, and patent compliance). Project mode breaks rigid single-coordinator hierarchies into an egalitarian mesh network. Any agent can directly message any peer, initiate structured two-way Q&A, publish shared context contracts, and pull work items from a shared task pool. No Git repository is required.

### Dynamic task supervision

Keep parallel work moving while preserving what still needs a decision:

1. **Continuous dispatch**: Delegate more work while other Agents run, ask questions or submit results. Durable recipient queues keep tracked execution serial per Agent; submitting releases its execution slot while review remains pending.
2. **Actionable supervision**: **Needs attention** groups questions, reviews, input/permission waits, dependencies, overdue work, unreachable Agents and uncertain execution. One task can have several pending actions; paged lists retain totals across the whole filter.
3. **Recovery across sessions**: A returning supervisor can rebuild its unfinished tasks, outgoing requests, unhandled results and addressed questions from durable records. The active Worktree Coordinator can recover inherited task supervision within its existing authority. Reading the index changes no task or acknowledgement state.
4. **Revision-aware follow-ups**: Task-linked instructions retain the revision they were sent against. Overtaken instructions stay available for inspection and explicit closure instead of being automatically delivered as current work. Read acknowledgement alone does not resolve them.
5. **Guarded execution**: Busy delivery preserves drafts and native readiness checks. A timeout, disconnect or cancellation request does not prove execution stopped; retry and reassignment retain explicit recovery checks.
6. **Reviewed delivery**: Submission, acceptance and actual integration are separate steps. Work leaves supervision when its outstanding facts are resolved; archiving alone does not close pending follow-ups or execution uncertainty. Internal Agent subtasks remain under that Agent's control.

```mermaid
flowchart TB
    Goal["Your Goal & Instructions"] --> Coordinator["Active Coordinator / Lead Agent"]
    Coordinator -->|Dynamic Task Dispatch| TaskPool["Dynamic Supervision Task List<br/>(Track outstanding work until resolved)"]
    TaskPool --> Team
    subgraph Team["Parallel CLI Agents (Independent Sessions)"]
        direction LR
        AgentA["Agent A · Worktree A<br/>Feature Implementation"]
        AgentB["Agent B · Worktree B<br/>Automated Testing & QA"]
        AgentC["Agent C · Project Explorer<br/>Documentation & Contracts"]
    end
    Team -->|Submit Evidence| Review["Coordinator & Peer Review"]
    Review -->|Needs Revision| Team
    Review -->|Accepted| Delivery["Coordinator Integrates & Commits to Mainline"]
```

## One workspace for the whole loop

Warpai brings Agent management and project work into one unified application, reducing trips between a terminal, a separate Agent dashboard, a file browser, and a code review tool.

- **Left Agent collaboration panel**:
  - Manage and inspect active CLI Agent sessions with fine-grained lifecycle states (`idle`, `busy`, `waiting_for_input`, `waiting_for_dependents`, `waiting_for_message`).
  - Follow the **Dynamic Supervision Task List** and inspect evidence submitted by peers.
  - Switch smoothly between **Project Mode** and **Worktree Mode**; designate or switch the Coordinator from any active checkout.
  - Monitor token quotas, model providers, and available balances in the scrollable **Data usage** footer.
- **Center GPU-accelerated terminal**:
  - High-performance GPU rendering powered by Rust `wgpu` and `winit`.
  - Discrete command blocks with exit codes, execution duration, and isolated copy/share tools.
  - Vertical tab management, independent pane icons, split panes, intelligent autocompletion, fuzzy command palette, and configurable keep-awake controls.
- **Right Project Explorer & built-in editor**:
  - Browse, create, rename, and delete project files locally or across SSH remote hosts.
  - Built-in text and code editor with syntax highlighting, line numbers, and Vim keybindings.
  - Live Markdown preview with rendered math formulas, diagrams, and media.
  - Visual side-by-side Git diff code review for both local and remote checkouts.

## Use the Agents you already choose

Warpai supports **20+ named CLI Agent types**, including Codex, Claude Code, Gemini CLI, Cursor, Qoder, Goose, Command Code, Pi, Hermes, OpenCode, Antigravity CLI, Trae, and more. Agents retain their own vendor accounts, environment variables, and authentication; Warpai provides the local coordination fabric connecting them.

Use `commandcode` on Windows. On Unix, `cmd` also works. Pi needs native `pi mcp` support for automatic setup. Hermes account monitoring requires a provider that reports limits through `hermes usage --json`. Command Code and Pi show session states without account quotas.

Enable **Settings > Features > Agent communication** to select participating agents. Communication is powered by the bundled `warpai-local-com` MCP server, exposing **38+ native tools** for task assignment, status reporting, peer review, context sharing, and non-blocking file reservations.

### Task handoff briefs

Tracked tasks preserve handoff briefs so another Agent can continue from a
specific result or checkpoint. Submitting saves a baseline brief; failure and
confirmed cancellation preserve partial work or a stopping point. An explicit
progress checkpoint can include decisions, unresolved issues and ordered next
steps. Omitted sections are marked as not provided, rather than inferred from
terminal output.

Each brief binds the task revision, execution attempt, producer, source event and
available evidence to an immutable reference. A replacement Agent can identify
which attempt produced the result, why decisions were made and where to resume,
without importing an entire terminal transcript. Referenced source records stay
protected from history cleanup while live tasks or messages depend on them.

Open a task in **Agent collaboration**, browse its handoff versions and load the
selected brief on demand. Each reference pins an immutable version; current
source status, review and execution uncertainty are checked separately. Source
change warnings flag pins that need revalidation without silently replacing their
contents or restarting downstream work.
Attach that reference to the next task, or explicitly share the exact version
with a recipient. A brief does not grant source-task, filesystem or execution
access. The receiving Agent still follows normal task-start and recovery rules.
See the [Agent guide](docs/AGENTS.md#task-handoff-briefs) for the full workflow.

### Multi-provider quota monitoring

The collaboration panel's **Data usage** footer displays connected provider accounts. Configure accounts and thresholds in **Settings > Features > Data usage**. The footer independently scrolls up to four accounts, keeping provider badges, quota progress bars, and token balances visible while you coordinate active tasks. Usage requests support macOS automatic proxy configuration (PAC).

### Pane icons and reusable tab configs

Right-click a pane in the vertical sidebar to choose a bundled icon or a local
SVG/PNG from `~/.config/warpai/icon`. Each pane keeps its own selection. Saving a
tab config includes the icons in the corresponding `[[panes]]` TOML entries and
restores them when reopened. Use **Reset pane icon** to clear a selection. Agent
branding and status take priority, followed by the selected icon and SSH badge.
SVG icons that declare `autocolor="true"` on the root element and paint with
`currentColor` follow the theme foreground color in light and dark themes.
Icons for btop, herdr, Spotify, SSH and WSL ship with the app; a same-named file
in the icon directory overrides the bundled copy. SSH sessions default to
`ssh.svg` and WSL sessions to `wsl.svg` when no icon is selected.

<a id="warpai-cli"></a>

## Warpai CLI and the Guardian daemon

The Warpai CLI starts, lists and reconnects to tasks. Guardian is a daemon supplied with Companion that runs on the same host as the task. Commands started with `warpai run` are kept by default, so they can continue when you close a pane or lose your SSH connection.

For an executable named `ci`, choose the command that matches the task’s state.

| Command | Purpose |
| --- | --- |
| `warpai run ci` | Start `ci` with retention enabled by default. |
| `warpai keep ci` | Keep an existing managed `ci` task running without restarting it. |
| `warpai resume ci` | Reconnect to the detached `ci` process while it is still running. |

While attached, use `warpai unkeep <ID>` to restore stop-on-disconnect. To end one task, use `warpai stop --id <ID>`. Local process management requires the native Companion. A task cannot be resumed after it exits or its host reboots.

<a id="remote-work-is-part-of-the-same-workflow"></a>

## Remote work is part of the same workflow

In a managed Linux SSH or WSL session, find a task by its Agent name in **Processes**. Choose **Keep**, then **Detach** or **Ctrl+B Q**. The task keeps running while you use a fresh shell in the same remote directory. Choose **Resume** to reconnect.

For SSH and WSL, use [Companion 6.2.0 packaged with Warpai 2.1.3](https://github.com/OthinusG/warpai/releases/tag/v2.1.3). Local terminals work without Companion. Finish retained tasks before restarting Guardian.
Install under the same SSH account and reconnect, or use the WSL installer in Settings. Keep existing settings and data. Avoid downgrading the data store.

**The exact same working loop is available locally and remotely:** Agent management, terminal execution, file exploration, in-app editing, and code reviews. Connect to any remote Linux, macOS, or Windows host via SSH and navigate to your project directory; the entire workspace automatically follows the focused terminal's remote directory.

The standalone **Warpai Companion** powers remote projects:
- **Private bundled Git**: Companion includes its own private Git runtime. The remote server does not require Git, Python, Node.js, tmux, or socat to be installed.
- **On-demand execution**: Companion starts automatically upon connection and terminates after 60 idle seconds, leaving zero residual background memory footprint.
- **Safety & resilience**: Unsaved remote file edits remain preserved across unexpected network disconnects.

![Warpai SSH project with a connected remote agent and task](docs/images/warpai-ssh-project.png)

*SSH remote workspace with live remote agent coordination and SFTP file management. See [screenshot provenance](docs/images/README.md).*

- **Detailed installation and setup guides**:
  - [OpenSSH Server Installation and Setup Guide (Linux / macOS / Windows)](docs/SSH-INSTALLATION.md)
  - [Windows WSL Installation and Setup Guide](docs/WSL-INSTALLATION.md)
  - [Remote Components and Protocol Reference](docs/REMOTE-INSTALLATION.md)

## Beyond software development

Warpai is useful wherever complex work can be decomposed into tasks and handled with CLI Agents, scripts, and project files:

| Domain | Example Agent Team |
| --- | --- |
| **Research & data science** | A lead Agent designs the literature review; one Agent extracts scientific methodologies, another analyzes datasets with Python/R, and a reviewer verifies calculations and citation DOI links. Results are consolidated into a publication draft. |
| **Writing & knowledge work** | One Agent structures the document outline, another retrieves supporting evidence, and a third refines tone and consistency. The lead harmonizes disagreements and prepares the final deliverable. |
| **Quantitative finance & ops** | Delegate market data scraping, statistical modeling, algorithmic backtesting, and automated risk verification. Results are consolidated into an executive decision memo. |
| **Software development** | Use Worktree mode to distribute feature implementation, unit testing, and documentation across isolated branch checkouts. The Coordinator oversees peer review and integrates accepted changes. |

## Where Warpai fits

| System Archetype | Representative Tools | Warpai's Workflow & Architectural Focus |
| --- | --- | --- |
| **Traditional Terminals** | [Ghostty](https://ghostty.org/), [Kitty](https://sw.kovidgoyal.net/kitty/), [Windows Terminal](https://github.com/microsoft/terminal), [Alacritty](https://alacritty.org/) | Retains native GPU acceleration and minimal latency while adding in-memory VT100 screen tracking and guarded PTY delivery to eliminate dropped keystrokes during agent redrawing. |
| **Agent-Enabled Editors** | [Zed](https://zed.dev/docs/ai/overview), [Cursor](https://www.cursor.com/), [Windsurf](https://codeium.com/windsurf), [Trae](https://www.trae.ai/) | Replaces single-workspace edit collisions with physical Git Worktree isolation; natively manages 20+ independent CLI agents with zero vendor cloud lock-in. |
| **Full IDEs** | [VS Code](https://code.visualstudio.com/docs/agents/overview), [JetBrains](https://www.jetbrains.com/) (IntelliJ IDEA), Eclipse | Fast startup (<100ms) and low memory footprint; serves as an agile multi-agent hub that complements heavy IDEs without terminal lag or runaway CPU consumption. |
| **Autonomous ADEs & Sandboxes** | [Orca](https://github.com/orca-ai), [Conductor](https://www.conductor.build/), [OpenDevin](https://github.com/All-Hands-AI/OpenHands), Devin | 100% local-first without multi-gigabyte Docker container overhead or costly cloud subscriptions; source code and secrets never leave your local hardware or private SSH nodes. |
| **Multi-Agent Frameworks & Multiplexers** | [Herdr](https://github.com/herdr), [AutoGen](https://microsoft.github.io/autogen/), [CrewAI](https://www.crewai.com/), tmux scripts | Blends a modern GUI terminal workbench (tabs, splits, diffs, editor) with an industrial-grade local SQLite MCP coordination bus (38+ native tools, task pools, peer reviews). |
| **Desktop AI Chat Apps** | [ChatGPT Desktop](https://chatgpt.com/), [Claude Desktop](https://claude.ai/download), TypingMind | Eliminates repetitive copy-paste context switching; agents run directly inside genuine terminal sessions to read/write code, run tests, and gate high-risk actions. |
| **Upstream Warp** | [Warp](https://www.warp.dev/terminal) | Warpai uses the open-source Warp terminal core under AGPL-3.0. It supports CLI agents in shared projects and isolated worktrees, with no Warpai login or telemetry. |

## Technology

Warpai is a native desktop application written in **Rust**, utilizing the `warpui` UI framework, **wgpu** GPU rendering, and **winit** window management. Agent coordination states are managed locally via SQLite. Native desktop installers are available for **macOS, Windows, and Linux**; Linux packages target x86_64 and ARM64, while Companion also supports remote Linux hosts.

<a id="get-warpai"></a>

## Get Warpai

**[Warpai 2.1.3](https://github.com/OthinusG/warpai/releases/tag/v2.1.3)** is available for macOS, Windows, and Linux.

Choose English, 简体中文, or 繁體中文 in **Settings > Appearance > Language** and restart to apply. Desktop settings and application data are stored locally in `~/.config/warpai`.

On Apple silicon, you can also install Warpai with Homebrew

```sh
brew install --cask OthinusG/tap/warpai
```

### Desktop downloads (v2.1.3)

| Platform | Download | Installation |
| --- | --- | --- |
| **macOS 11.0+ (Big Sur+) · Apple Silicon** | [DMG Installer](https://github.com/OthinusG/warpai/releases/download/v2.1.3/Warpai-2.1.3-macos-arm64.dmg) | Drag **Warpai.app** into `/Applications`. |
| **Windows 10/11 · x64** | [EXE Installer](https://github.com/OthinusG/warpai/releases/download/v2.1.3/WarpaiSetup-2.1.3-windows-x64.exe) | Run the setup wizard. |
| **Linux · x86_64** | [AppImage](https://github.com/OthinusG/warpai/releases/download/v2.1.3/Warpai-2.1.3-linux-x64.AppImage) · [DEB](https://github.com/OthinusG/warpai/releases/download/v2.1.3/Warpai-2.1.3-linux-x64.deb) · [RPM](https://github.com/OthinusG/warpai/releases/download/v2.1.3/Warpai-2.1.3-linux-x64.rpm) · [Arch](https://github.com/OthinusG/warpai/releases/download/v2.1.3/Warpai-2.1.3-linux-x64.pkg.tar.zst) | AppImage: `chmod +x Warpai-2.1.3-linux-x64.AppImage && ./Warpai-2.1.3-linux-x64.AppImage`<br>DEB: `sudo apt install ./Warpai-2.1.3-linux-x64.deb`<br>RPM: `sudo dnf install ./Warpai-2.1.3-linux-x64.rpm`<br>Arch: `sudo pacman -U ./Warpai-2.1.3-linux-x64.pkg.tar.zst` |
| **Linux · ARM64** | [AppImage](https://github.com/OthinusG/warpai/releases/download/v2.1.3/Warpai-2.1.3-linux-arm64.AppImage) · [DEB](https://github.com/OthinusG/warpai/releases/download/v2.1.3/Warpai-2.1.3-linux-arm64.deb) · [RPM](https://github.com/OthinusG/warpai/releases/download/v2.1.3/Warpai-2.1.3-linux-arm64.rpm) · [Arch](https://github.com/OthinusG/warpai/releases/download/v2.1.3/Warpai-2.1.3-linux-arm64.pkg.tar.zst) | AppImage: `chmod +x Warpai-2.1.3-linux-arm64.AppImage && ./Warpai-2.1.3-linux-arm64.AppImage`<br>DEB: `sudo apt install ./Warpai-2.1.3-linux-arm64.deb`<br>RPM: `sudo dnf install ./Warpai-2.1.3-linux-arm64.rpm`<br>Arch: `sudo pacman -U ./Warpai-2.1.3-linux-arm64.pkg.tar.zst` |

Linux desktop packages target x86_64 and ARM64 with glibc 2.31 or later. See the [Linux installation guide](https://othinusg.github.io/warpai/docs/install.html) for distribution-specific details.

*macOS Note: Builds are ad-hoc signed. If blocked on first run, click **Open Anyway** under System Settings > Privacy & Security, or run `xattr -d com.apple.quarantine /Applications/Warpai.app`.*

### Remote companion (v6.2.0)

Warpai Companion provides the remote server workspace for Linux, macOS, and Windows machines over SSH:

| Remote Host | Package | Installation |
| --- | --- | --- |
| **Linux x64** (Ubuntu 20.04+, Debian, RHEL) | [Standalone Installer](https://github.com/OthinusG/warpai/releases/download/v2.1.3/WarpaiCompanion-6.2.0-linux-x64.run) | `chmod +x WarpaiCompanion-*.run && ./WarpaiCompanion-*.run` |
| **macOS Apple Silicon** | [DMG Image](https://github.com/OthinusG/warpai/releases/download/v2.1.3/WarpaiCompanion-6.2.0-macos-arm64.dmg) | Open the DMG and run **Install Warpai Companion.command** |
| **Windows x64** | [Setup EXE](https://github.com/OthinusG/warpai/releases/download/v2.1.3/WarpaiCompanion-6.2.0-windows-x64-setup.exe) | Run installer on remote host. |

## Local by design

Warpai requires no cloud account, registration, login, or subscription. The product contains zero bundled cloud AI models, telemetry trackers, or background data harvesting. Your selected CLI Agents retain their own authentication, tokens, and billing.

## Develop and contribute

Read the [development guide](docs/DEVELOPMENT.md), [agent specifications](AGENTS.md), and [MCP protocol definitions](docs/FEATURE-DEPENDENCIES.md). Builds and releases use committed repository sources.

<details>
<summary>Terminal core guardrails for contributors</summary>

Preserve these rendering, input, and model paths. Replacing them with wholesale stubs is not an acceptable compile fix; verify terminal behavior as well as builds:

- `app/src/terminal/view.rs`
- `app/src/terminal/input.rs`
- `app/src/terminal/block_list_element.rs`
- `app/src/terminal/view/`
- `app/src/terminal/input/`
- `app/src/terminal/local_tty/terminal_manager.rs`
- `app/src/terminal/alt_screen/alt_screen_element.rs`
- `app/src/terminal/model/`

</details>

## Acknowledgements and license

Warpai is independently maintained and derives from [terzigolu/warp-lite](https://github.com/terzigolu/warp-lite) and [Warp](https://github.com/warpdotdev/warp). It is not affiliated with or endorsed by the upstream Warp team. Original copyright and attribution are retained.

Source code is licensed under [AGPL-3.0-only](LICENSE-AGPL); original `warpui` and `warpui_core` crates retain their [MIT license](LICENSE-MIT). See [fork notice](FORK_NOTICE.md).
