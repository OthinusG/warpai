# Project Memory

## Project

- **Name**: Warpai Website (`warpai` repository, `gh-pages` branch)
- **Path**: `/Users/wqin/workplace/warpai-release-site`
- **Remote**: `https://github.com/OthinusG/warpai.git` (branch: `gh-pages`)
- **Hosting**: GitHub Pages at `https://othinusg.github.io/warpai/`
- **Stack**: Jekyll, HTML5, CSS3, Vanilla JS, GitHub Pages native build

## Decisions & Context

- The bilingual site uses the 256px stable desktop icon from Warpai
  `5fbac698d` for navigation and browser tabs. Both layouts reference
  the same PNG to preserve the transparent corners. The social preview matches the
  README cover from `7059ca097`. Keep both under `assets/images/`.

- The Warpai 2.0 Shared Memory guides live at `/docs/memory.html` and
  `/zh/docs/memory.html`. Both homepages introduce Memory in the hero and link
  to the matching guide from feature 03. Short-term and Long-term describe
  project and host/account scope, respectively. Both persist across sessions.
  The guides cover desktop Settings and Companion CLI backup/restore, Warpai
  Ember, and fixed startup notes. A TOML restore replaces the selected curated
  library, preserves project IDs, and leaves task findings in task history.
  Download versions follow published release assets.

- Supervision and handoff explanations live in bilingual overview, features,
  workflow and MCP pages, aligned with main's READMEs and source Agent guides.
  Use current capability prose, not version comparisons or release summaries.
  Recovery reads acknowledge nothing; archive does not resolve outstanding facts.
  Follow-up browsing uses native View all; Agent recovery uses
  warp_project_bootstrap/warp_supervision_index, not a warp_task_followups tool.
- Mobile docs header uses two rows at <=700 px, preserving all navigation,
  language and theme controls. Share --docs-header-height with sidebar offsets;
  desktop stays 54 px and narrow headers use 100 px. Long inline commands may
  wrap; preformatted blocks/tables retain scoped scrolling. Acceptance and
  visual decisions: docs/MOBILE-HEADER.md (112 bilingual/width/theme checks).

- Current documentation targets Warpai 2.0.2 / Companion 6.2.0. Companion is
  only required for SSH remote hosts and local WSL; ordinary native local
  terminals need no Companion installation/update. Keep the current Companion
  version in setup instructions; the owner removed the repeated
  compatibility notices from homepages and installation guides on Nov6.
- Task handoffs belong in feature, collaboration usage and MCP reference docs,
  describing immutable pins, current source/review checks, scoped sharing and
  normal execution authorization. Keep implementation tweaks out of user docs.

- **Workspace screenshots (2026-11-06)**: Use the owner-approved locally edited
  native light/dark PNGs at 4032 × 2304, shared byte-for-byte with main's bilingual
  READMEs. Do not regenerate or resize. Both Overviews and both homepage download
  previews retain ink/paper selection; homepage keeps its CSS crop/fade/reveal.
  Source hashes and acceptance: docs/SCREENSHOT-REFRESH.md.

- **Warpai 1.8.1 download sync (2026-10-31)**: Both homepages, strings/footer,
  install and SSH/WSL guides target the public 1.8.1 installers; Companion remains
  5.5.0. Config/features pages describe pane-owned icons saved in existing tab
  configs. PAC and Qoder CLI usage guidance describe current behavior. All 19
  release assets passed independent checksum checks and public HTTP checks.
  Production Jekyll build and internal links across 34 current pages passed.

- Release documentation uses current functionality and exact published download
  links. Keep update history in GitHub Release notes, not homepages or user guides.
- Pane icon usage belongs in bilingual config/features pages: local
  SVG/PNG files live in `~/.config/warpai/icon`; selections belong to individual
  panes and are saved in the existing tab config [[panes]] TOML entries;
  Agent branding/status takes priority over selections and automatic SSH badges.

- **Documentation copy (2026-10-22)**: The owner requires current product and
  usage documentation, without release summaries, patch fix lists, or upgrade
  narratives. Keep current versions, downloads, and scope names; put change
  history in release notes only.
- **Homepage release ribbon (2026-10-22)**: Keep the original bilingual
  macOS/Windows/Linux Desktop release wording with the current version;
  the owner prefers platform availability here rather than patch details.
- **Warpai 1.7.8.2 documentation sync (2026-10-22)**: Updated bilingual home,
  shared strings/footer, overview, installation, SSH/WSL, MCP API, and feature
  pages to the published desktop release and its exact asset URLs. Companion
  remains 5.5.0. MCP server names are `warpai-local-com`, `warpai-ssh-com`, and
  `warpai-wsl-com` by Agent environment. The patch migrates persisted install,
  lookup, and cleanup commands and allows reinstalling inactive cleanup records;
  preserve user MCP entries and activation choices. Every release sync must
  update main's bilingual READMEs/source guides and these website surfaces.
- **Repository Structure**: Cloned the dedicated `gh-pages` branch directly into `/Users/wqin/workplace/warpai-gh-pages` for managing documentation and product landing pages.
- **Language Support**: Uses dual-directory structure with root `/` for English and `/zh/` for Simplified Chinese.
- **Jekyll Base URL**: Configured with `baseurl: /warpai`. All internal links and asset references must account for the baseurl prefix.
- **Project Startup Protocol**: Initialized `README.md`, `AGENTS.md`, and `MEMORY.md` on 2026-10-16.
- **Dual Architecture Paradigm (Worktree vs. Project Modes)**:
  - **Worktree Coding Mode**: Tailored for Git repositories. Beyond the Coordinator, each agent writes code concurrently in an isolated physical Git worktree to eliminate build cache and branch collisions, followed by automated peer review and integration.
  - **Project Omnidirectional Mode**: Heavily supported paradigm for non-coding and cross-domain teams (scientific research, creative design, quant finance, patent compliance, media operations, business intelligence). No Git required. All agents communicate as equal peers, dynamically switching between Commander and Worker roles, exchanging messages, questions, shared context, and task pool items.
- **Copy & Terminology Alignments**:
  - Removed "fearless / 无惧中断" (inherited from herdr template) and replaced with "multi-agent / 多智能体协同".
  - Replaced "coral pulse / 珊瑚红光" with status tab indicators (WaitingApproval badge) and native OS desktop notifications.
  - Translated navigation "CLI AGENTS" to "智能体" in Chinese views.
  - Added native Windows WSL/WSL2 integration highlights in Section 05 and documentation.
  - Added dedicated Section 06 on landing pages linking to comprehensive multi-agent guides.
  - Split multi-agent documentation into dedicated standalone guides: `project-mode.md` (omnidirectional, non-coding, 6+ domain tutorials) and `worktree-mode.md` (Git parallel coding, Coordinator peer review) alongside `using-warpai-agents.md`. Updated docs sidebar navigation in `_layouts/docs.html` with direct entries.
  - Streamlined landing page Hero lede and Section 06 copy across both English and Chinese to punchy, &lt;=4 line presentations.
- **Product Showcase Mockup Overhaul (2026-10-16)**:
  - Redesigned landing page mockup widget in `index.html` and `zh/index.html` to faithfully replicate the authentic 3-column Warpai application layout from `/Users/wqin/Desktop/截屏2026-10-15 17.46.51.png`.
  - Left column: Window controls, tab search filter, session list with active indicators, badges, and bottom action links (File Explorer, History).
  - Center column: Terminal viewport running interactive multi-agent session (`claude`, `agy`, `warpai`, `dsh`), ASCII mascot, dark-styled peer notification callout box with interactive focus tags, and command bar.
  - Right column: Agents Collaboration Panel featuring interactive Mode Switcher (`Worktree` vs `Project`), dynamic Coordinator selector, branch/channel lists, dynamic task pool, and data usage counters.
  - Full interaction in vanilla JS: tab switching, mode switching, coordinator changing, branch creation, tag focusing, drawer toggling, sidebars toggle, and in-window theme switching.
  - Bilingual parity across English and Chinese pages with complete styling support for both Light (`paper`) and Dark (`ink`) themes.
- **Workbench Mockup Precision Cleanup & Project Mode Redesign (2026-10-16)**:
  - Addressed 4 annotated feedback screenshots in `/Users/wqin/Desktop/456` across `index.html`, `zh/index.html`, `assets/css/style.css`, and `assets/js/site.js`.
  - **Window Chrome & Tab Bar**: Removed redundant top window `+` (new tab), split layout button, and right collapse chevron `>`; removed tab search `+` button; renamed Tab 2 label to `codex`. Preserved right panel close button (`✕`) and theme toggle (`☼`).
  - **Claude Code Screen**: Removed shell execution history, folder trust warnings, workspace confirmation, and the `Not logged in · Run /login` status indicator. Elevated Claude Code banner and prompt line to the top of the terminal body.
  - **Antigravity Screen**: Removed top shell startup history, allowing the rainbow pixel arch mascot and conversation stream to start cleanly from the top.
  - **Codex Sub-pane**: Stripped preliminary terminal command output and brew update notice, expanding the OpenAI Codex banner and prompt box to occupy the upper subpane space.
  - **Path Sanitization**: Replaced all user absolute paths (`/Users/wqin/...`) with sanitized tilde paths (`~/...`) across DSH status blocks, Codex terminals, Claude Code, and Project locations.
  - **Project Mode Right Panel**: Fully restructured Project mode view to independently display `Tasks` (`No tasks on this page.`), `Project` (`This Mac · ~/workplace`), `Agents` (`claude-9c9cfc0c · idle`), and `Focus claude-9c9cf` with `Send to Agent` / `History` actions. Completely removed Coordinator and Worktree nodes in Project mode while preserving their full interactive functionality in Worktree mode.
  - **Data Usage Widget**: Stripped the personal identifier (`· mj`), keeping clean brand name `Codex` and quota metrics (`5h · 1% used`).
- **Platform Roadmap & Dynamic Task Supervision Updates (2026-10-16)**:
  - **Linux Desktop Client**: Initially prepared for **v1.7.0** (Ubuntu 20.04+, Debian, Fedora, Arch on Wayland/X11 via AppImage/.deb/tarball); owner later moved desktop package publication to **v1.7.1** on 2026-10-16. Linux Companion remains available for headless remote SSH/WSL servers.
  - **Dynamic Task Supervision & Continuous Multi-Agent Dispatch**: Synchronized documentation across `_data/strings.yml`, `docs/`, `zh/docs/`, `index.html`, and `zh/index.html` to reflect the newly implemented Agent task logic:
    - Senders/Supervisors can publish tasks to multiple agents continuously at any time without batch boundaries or waiting for prior work to finish.
    - Newly dispatched tasks dynamically enroll into the supervising agent's monitored task list (`dynamic supervision set`), tracking progress, blocking questions, and outcomes across turn yields (`warp_agent_ready`).
    - Once tasks are accepted or terminal outcomes are resolved, they actively and automatically exit the supervision list, eliminating stale polling loops.
- **Workbench Mockup Precision Polish (2026-10-16)**:
  - Addressed annotations from Desktop screenshots (`13.34.39` and `13.35.03`):
    - Removed redundant controls: left sidebar toggle button next to traffic lights (`#mock-btn-toggle-sidebar`) and right panel close button (`#mock-btn-close-collab`).
    - Replaced struck-out model copy in Claude Code banner from `Haiku 4.5 · API Usage Billing` to `Opus 5.5 · API Usage Billing`.
    - Aligned directory path between Claude Code terminal (`~/workplace/gameset-1`) and Project mode right panel (`This Mac · ~/workplace/gameset-1`).
    - Fixed codex links in Worktree mode right panel: changed `data-agent="warpai"` on `codex-521bc71b` and `data-focus="warpai"` on `Focus codex-521bc7`, ensuring clicking the circled agent item correctly switches to the `codex` page and synchronizes the Coordinator dropdown.
- **Documentation Screenshot Inventory Audit & 1.7.0 Expansions (2026-10-16)**:
  - Audited `docs/SCREENSHOT-INVENTORY.xlsx` against the full collection of docs across English and Chinese.
  - Linked unanchored existing shots to the newly created standalone guides:
    - SHOT-02 (Worktree with Coordinator), SHOT-16 (Task Assignment & Pool), SHOT-03 (Peer Review Diff) -> `docs/worktree-mode.md`.
    - SHOT-15 (Project Mode Flat Collaboration) -> `docs/project-mode.md`.
  - Added 5 new screenshot definitions to cover v1.7.0 additions:
    - SHOT-24 (P2): Linux Desktop Native Interface (`docs/install.md` Section 3).
    - SHOT-25 (P2): Multi-Agent CLI Ecosystem in Action (`docs/cli-agents.md`).
    - SHOT-26 (P1): Continuous Dispatch & Dynamic Supervision List (`docs/mcp-api.md`).
    - SHOT-27 (P2): Structured Q&A Protocol & Shared Memory Context (`docs/project-mode.md`).
    - SHOT-28 (P2): Ink Pure Dark Theme Presentation (`docs/config.md`).
  - Updated `docs/SCREENSHOT-INVENTORY.xlsx` (28 shots total) and embedded all corresponding `docs-shot-placeholder` blocks in both English and Chinese markdown documents.
- **SHOT-01 Hero Showcase Ingestion & Main Repository README Overhaul for v1.7.0 (2026-10-16)**:
  - Ingested `/Users/wqin/Desktop/01.png` into `docs/images/warpai-hero-showcase.png` and `assets/images/warpai-hero-showcase.png`.
  - Replaced `SHOT-01` placeholder block in `docs/index.md` and `zh/docs/index.md` with responsive embedded figure and caption.
  - Added `.docs-figure`, `.docs-figure img`, and `figcaption` styling to `assets/css/docs.css`.
  - Updated row for SHOT-01 in `docs/SCREENSHOT-INVENTORY.xlsx` to `Completed` with link `docs/images/warpai-hero-showcase.png` via Python openpyxl.
  - Summarized and regenerated `README.md` and `README.zh-CN.md` reflecting v1.7.0:
    - Retained badge bandtags bumped to v1.7.0 (macOS | Windows | Linux desktop) and header social preview banner.
    - Updated hero screenshot to `warpai-hero-showcase.png`.
    - Documented **Dynamic Task Supervision List** (continuous multi-agent dispatch, dynamic enrollment in supervision list, and active exit upon verified completion).
    - Structured both Git Worktree Coding Mode and Omnidirectional Project Mode with updated Mermaid architecture diagrams.
    - Formally recorded Native Linux Desktop client downloads (AppImage, deb, tarball) and 20+ CLI agent ecosystem.
  - Created commit on dedicated branch `feat/readme-v1.7.0` (`1fb9c7d0`) in the main repository, and saved reference copies in the active workspace root as `README.main.md` and `README.zh-CN.main.md`.
- **MCP Task Queuing & Execution Lifecycle Documentation (2026-10-16)**:
  - Audited native Rust source code in `crates/agent_bus/src/storage.rs`, `transport.rs`, and `mcp.rs`.
  - Fully synchronized documentation across English and Chinese (`mcp-api.md`, `worktree-mode.md`, `project-mode.md`, `features.md`):
    - Initial `state: "queued"` upon assignment (`warp_task_assign`) or pool creation (`warp_task_create_pool`).
    - Single-active-execution invariant: each agent executes at most one task in `running` status, preventing race conditions and dirty Git index contention.
    - Sequential FIFO dispatch via `warp_task_start` (`queued` -> `running`).
    - Rework re-queuing upon review changes requested (`accepted: false` -> increment revision -> `queued`).
    - Automatic prerequisite unblocking (`blocked` -> `queued`).
    - Active execution slot release on submission (`warp_task_submit` -> `submitted`), allowing immediate activation of the next queued task.
- **Hero Showcase Re-Crop & Privacy Masking (2026-10-16)**:
  - Re-processed SHOT-01 from raw screenshot `/Users/wqin/Desktop/截屏2026-10-16 15.37.07.png`:
    - Cropped strictly to window border coordinates `(x: 11..3817, y: 15..2093)` (size: `3806 x 2078`), stripping out all surrounding wallpaper and drop shadows.
    - Anti-aliased corner alpha mask applied with defringing against Warm Light background to preserve native macOS window rounded corners.
    - Privacy mask seamlessly erased account names `· mj` and `· othinusg` in the Data usage widget (`[233, 232, 229]`), leaving only clean agent names (`Codex`, `Antigravity`).
  - Deployed to `gh-pages` (`docs/images/warpai-hero-showcase.png`, `assets/images/warpai-hero-showcase.png`).
  - Replaced image in repository `main` and `milestone/1.7.0` branches (`docs/images/warpai-hero-showcase.png`), and synchronized task queuing bullet points into `README.md` and `README.zh-CN.md`.
- **Repo About Metadata Update & Item-by-Item Features Comparison (2026-10-16)**:
  - Updated GitHub repository About section via `gh repo edit` (`OthinusG/warpai`):
    - Set description: *"A native GPU-accelerated terminal for autonomous multi-agent teams. Run 20+ CLI agents (Claude, Codex, Antigravity) with in-memory VT100 tracking, guarded PTY, 38+ native MCP tools, Git Worktree isolation & Project collaboration. 100% local-first, zero telemetry, no cloud gates on macOS, Windows & Linux."*
    - Added topics: `terminal`, `ai-agents`, `multi-agent`, `mcp`, `mcp-server`, `claude-code`, `codex`, `antigravity`, `local-first`, `worktree`, `developer-tools`, `rust`, `gpu-accelerated`, `linux-desktop`, `macos`, `windows`.
    - Synchronized site descriptions in `_config.yml` and `_data/strings.yml`.
  - Overhauled `docs/features.md` and `zh/docs/features.md` to resolve table crowding:
    - Replaced the wide, cramped 7-column table with an executive 3-column summary taxonomy (`System Archetype | Representative Systems | Warpai Advantage`).
- **Chinese Documentation & Positioning Alignment across Repositories (2026-10-16)**:
  - Synchronized Chinese documentation navigation, titles, and cross-references on `gh-pages`:
    - Updated sidebar menu label in `_layouts/docs.html` to `全景功能矩阵与体系对比` (English: `Features Matrix & Agent Systems Comparison`).
    - Aligned docs index table in `zh/docs/index.md` and bottom navigation card in `zh/docs/using.md` with the 7-system benchmark description.
  - Overhauled positioning comparison in the main codebase (`main` and `milestone/1.7.0` branches):
    - Expanded `## Warpai 的定位` in `README.zh-CN.md` and `## Where Warpai fits` in `README.md` to cleanly compare all 7 system archetypes (Traditional Terminals, Agent Editors, Full IDEs, Autonomous ADEs/Sandboxes, Multi-Agent Frameworks/Multiplexers, Desktop AI Apps, and Upstream Warp).
    - Replaced Section 2 in `docs/FEATURES.md` (the core Chinese architectural source of truth in the main repo) with the full 7-system benchmark taxonomy and category-by-category 3-column evaluation tables.

- **Warpai 1.7.1 Release (2026-10-17)**:
  - Published the Linux desktop release for x64 and ARM64 with `.deb`, `.rpm`, Arch `.pkg.tar.zst`, and AppImage packages; the install guide now documents glibc 2.31+ and package-specific commands in English and Chinese.
  - Updated the Homebrew tap cask to 1.7.1 after independently confirming the Apple Silicon DMG SHA-256 against the release checksum and GitHub asset digest.

- **Release scope correction (2026-10-16)**: Owner removed Linux desktop packages from
  1.7.0 and moved their release target to 1.7.1. The 1.7.0 release still includes
  Linux Companion for remote hosts. Landing pages and install guides now describe
  macOS/Windows desktop downloads and Linux remote Companion separately.
  - Pushed commits directly to `origin/main` (`5d604fe5`) and merged cleanly to `origin/milestone/1.7.0`.

## CLI documentation

- Keep Warpai CLI process management in /docs/warpai-cli.html and its Chinese
  counterpart. Use the homepage card and the documentation sidebar as entry points.
- Both Agent guides use _data/cli_agents.yml. Compare recognized names and aliases
  with CLIAgent::command_prefixes on main, including the Windows cmd exception.
  Verify the rendered lists, links, navigation and narrow layouts in both languages.
