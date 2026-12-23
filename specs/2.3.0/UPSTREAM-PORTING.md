# Warpai v2.2.0 upstream porting guide

**Recommendation.** Start with terminal startup, command delivery, crash prevention, and redaction. Adapt completion, Agent detection, and workspace features in separate changes. Run a dependency maintenance track with its own lockfile and platform gates. Carry the existing Guardian and Processes integration through these changes.

[Porting decisions](#a-terminal-shell-and-platform-correctness) · [Integration sequence](#integration-sequence-and-evidence-required) · [Commit index](#appendix-1-commit-by-commit-decisions) · [Changed files](#appendix-2-every-changed-source-tree-path) · [Dependency index](#appendix-3-external-dependency-versionpin-changes)

## Scope and source baseline

| Source | Revision |
| --- | --- |
| Official Warp Lite 0.5.7 | `2f02dca80acaa63ecfa4cd8ae98c76078aeb3c62` |
| Official Warp Lite 0.5.8 | `4286947a2344df96dccf529e0c718431b6f90709` |
| Official Warp Lite 0.5.9 | `a33c6debb0e9aed8a8abedfe4d325741050a62ec` |
| Official Warp Lite 0.5.10 | `dd37e2aadeb76362232e8e0ab3c60f88ff11553b` |
| Warpai integration branch reviewed | `fix/2.1.0` at `78f60aca319f1bd2b329f84f1962474ef4019ba2` |

The official 0.5.7 commit is an ancestor of both tips. Warpai's local `v0.5.7-lite` resolves to `50aa705bb`, which already contains downstream changes. The official tag ranges contain 82, 4, and 35 commits respectively. The full comparison contains 121 commits and 353 changed paths, with 35,059 insertions and 8,817 deletions. A three-way merge preview at the official common base produced 31 conflicted paths. Many changes without conflicts still touch Warpai-specific behavior. [Official source comparison](https://github.com/terzigolu/warp-lite/compare/v0.5.7-lite...v0.5.10-lite) · [Warpai baseline](https://github.com/OthinusG/warpai/tree/78f60aca319f1bd2b329f84f1962474ef4019ba2)

The evidence comes from the tagged Git trees, commit patches, Warpai's source at the reviewed revision, reverse and forward patch checks, and the local lockfile. Git blob comparisons classify file state in the appendices. A clean patch check establishes textual applicability only. All runtime gates below are implementation acceptance criteria. The review itself did not build or run either application. Warpai paths in this guide are relative to the repository root.

## A. Terminal, shell, and platform correctness

| ID | Decision and source evidence | Port and acceptance |
| --- | --- | --- |
| A1 | **Port together.** `08e40a8` escapes the selected Bash path and sets `BASH` in its generated rcfile. `12f22ef` supplies the complete rcfile through fd 3 and closes it inside the script. Warpai still uses `exec -a bash … --rcfile <(echo …)` in `app/src/terminal/local_tty/shell.rs:611`. | Keep the resolved executable and argv semantics. Exercise macOS system Bash and Homebrew Bash with a GUI-style PATH, quotes and spaces in paths, repeated parallel startup, and a real PTY. Assert shell readiness, `$BASH`, and fd closure. Audit nested and SSH Bash independently because `bootstrap/{bash_body.sh,zsh_body.sh,fish.sh}` still have process-substitution launches, including on the Lite tip. |
| A2 | **Port narrowly.** `a7c06f3` retains Bash plugin information. `da37412` suppresses a second expansion of `PS1` in honor mode. `04827bc` sources the offset from the prompt-owning block and uses a shell-specific right margin in `terminal/model/block.rs`. | Keep local and remote prompt ownership. Test a prompt with side effects that must run once, plugin detection, right prompts on zsh/fish/PowerShell, terminal width changes, and a prompt carried across blocks. Upstream assumes the default zsh indent rather than reading custom `ZLE_RPROMPT_INDENT`. |
| A3 | **Adapt and port.** `ec8fbb0`, `b3b3adb`, `159fb33`, `e2f7e6b`, and `2f12213` fix distinct command-delivery issues. Warpai's `bytes_to_execute_command` still replaces linefeeds in the generic unbracketed branch. Current fish pre-exec and helper code also predate the Lite changes. | Separate shell byte encoding from dispatch. Send PowerShell's escape-prefixed kill-buffer chord separately only where necessary, preserving callbacks, ordering and bracketed-paste boundaries. Use CR for PowerShell and normalize CRLF for Windows-hosted POSIX where applicable. Include the PSReadLine vi submission, PowerShell 5.1 login, and current-directory changes with their fixture cases. Keep existing process-group cancellation ownership. Test Windows PowerShell 5.1 and 7, vi/emacs, CRLF/LF, native SSH PowerShell, WSL POSIX, and Guardian dispatch. |
| A4 | **Port with terminal tests.** `34d0902` handles a zero-width selector turning a one-cell grapheme into a two-cell grapheme at the last column. Warpai still appends the selector and places the spacer at the current cursor. `a1f9711` unifies finished-block cursor visibility before draw and cursor-shape calculation. | Keep whole grapheme, hyperlink, terminal mode and scrollback invariants. Cover wrap on/off, repeated selectors, glyphs already wide, resize/clear, capped graphemes and OSC 8 styling. Add the cursor regression separately for finished, active and background blocks. |
| A5 | **Port.** `b717071` queues Up/Down to avoid re-entering a checked-out `InlineHistoryMenuView`. Warpai still updates that view synchronously in both branches of `terminal/input.rs`. `33d9f13` adapts the test harness. | Defer only the inline history action and verify the suggestion mode when dispatched. Preserve normal history navigation, and test repeated Up/Down, closing/reopening before dispatch, and leaving the input. |
| A6 | **Port selectively.** `329ed36` suppresses expected in-band reset warnings. `f81f861` / `a292801` bound noisy grid-render diagnostics and broaden IME marked text. Warpai has marked-text machinery and a feature definition, with macOS-only release promotion in `crates/warp_features/src/lib.rs`. | Retain warnings for unexpected in-band failures. Treat IME rollout separately from the log change. Verify composed Chinese/Japanese input, candidate placement, cancellation and commit in Windows and Linux desktop sessions, including Wayland where available. Keep macOS behavior and alternate-screen input intact. |
| A7 | **Port on Windows.** 0.5.9 checks `resources.device_lost` before WGPU frame acquisition. Warpai has the callback and event-loop recovery branch already. `2c2c36c` queries Windows Job Object policy before requesting `CREATE_BREAKAWAY_FROM_JOB`; Warpai's blocking and async command defaults still request it unconditionally. `9771709` excludes crash watcher forwarding on Windows/Linux, a path that also exists downstream. | Place the WGPU guard at the existing acquisition boundary and leave the Metal frame comparison path in place. Test RDP disconnect/reconnect and no recovery loop. Exercise permitted and restricted Job Objects, child visibility and lifetime, Guardian/SFTP/Companion subprocesses, and a single window on Windows/Linux launch including the recovery watcher. Check shell and migration processes under the existing ownership rules. |
| A8 | **Port narrow guards.** `b5c0246` handles repeat discard and missing settings views, `3260479` skips unavailable panes during undo-close and `0101113` keeps About attached to the owning responder. Warpai's confirmation action still indexes `discard_file_paths[0]`. | Introduce each guard at the failing ownership boundary, with a repeat-action or missing-view fixture. Preserve remote stale-save checks and existing Code Review permissions. Test duplicate discard, window/pane close and reopen, and moving the About/settings pane across windows. |
| A9 | **Port when separate from settings layout.** `44660af` fixes the `to_uppercase()` comparison against mixed-case `Tab` in Warpai as well. | Use the keybinding system's canonical Tab representation. Test completion, autosuggestion, and custom bindings, plus Settings reload and localized labels. |
| A10 | **Port without adopting the dormant AI UI.** `a862017` extends patterns for four new key families and removes the generic 100-character limit. The Warpai detector in `terminal/model/secrets.rs` still uses bounded legacy patterns. | Match whole supported dummy values, including URL-safe separators, and preserve preceding/following text and legacy formats. Exercise block copy/export and other current consumers that share this detector. Retain bounded processing and check that adjacent ordinary text is not swallowed. Keep actual provider values out of fixtures and logs. |

## B. Completion, local history, and shell widgets

Warpai already has `NativeShellCompletions`, a force-native context, and a session support check in `app/src/terminal/input.rs:10420`. Lite changes routing and the native request/response lifecycle. Plan separate changes for parser correctness, path completion, revised native routing, and interactive shell widgets. [0.5.8 source patch](https://github.com/terzigolu/warp-lite/commit/f2efb93) · [0.5.10 zsh termination patch](https://github.com/terzigolu/warp-lite/commit/7b947bb)

| ID | Decision and source evidence | Port and acceptance |
| --- | --- | --- |
| B1 | **Port parser/cache corrections first.** `91f815d` splits the append-only signature cache into stable positive hits and bounded FIFO misses with an oversized key guard. Warpai's current `signatures/legacy/registry.rs` stores successful and failed lookups in one `MemoMap`. `5921c73` selects the option value by position. `7f5c382` fixes positional handling after a POSIX separator. `d457f76` adds fixture compatibility. | Keep borrowed positive-cache references, prevent stale negative results from hiding a newly inserted signature, and preserve shell-specific token grammar. Test repeated misses, long tokens, late registration, option arguments of different kinds, quoted `--`, directories starting with a dash, and PowerShell's distinct grammar. Review the command-signature pin in `9ebdfe2` separately from its winit change. |
| B2 | **Adapt native routing as one coherent feature.** `f2efb93` adds explicit built-in/native source selection, runs integration commands on the active shell, carries replacement spans and separates explicit Tab from as-you-type completion. `ca286b4` and `30db781` recover file fallback for empty native or combined results. `7b947bb` wraps zsh's native completion in an `always` path and guards absent `_generic`; `794b398` separately handles clustered `compadd -ld` descriptions. | Map to existing session IDs, shell type, terminal generation, command executor and stale-result checks. Reject expired results after edits, focus, reconnect, or cancellation. Preserve current completion settings on upgrade and keep user-entered text unchanged if no candidates arrive. Exercise all source/picker settings, no `compinit`, native errors, empty native/combined results, Bash/readline, fish and PowerShell, multibyte replacement spans and filename quoting. `905c887`, `2223b95` and `ec8fbb0` contain supporting compatibility fixes. |
| B3 | **Adapt WSL directory listing to Warpai's routed filesystem.** `bc0f8a5` lists in the guest, recognizing directory symlinks and distinguishing empty results from malformed/truncated output. `92fe0ed` avoids a guest process during directory chip updates when this is unnecessary. Warpai already routes SSH and WSL filesystem operations and has an older remote symlink completion fix. | Reuse the confirmed host/account/root or distro/user and existing directory APIs when they can supply the data. Keep SSH on SFTP and direct WSL on its scoped guest route. Exercise a symlink directory, broken symlink, empty path, failed listing, a home-relative path, restart and authority switch. Verify route failure leaves the local filesystem untouched. Count guest process launches for directory chip refresh. |
| B4 | **Separate interactive widget project.** `e687191`, `cc48349`, `52a2daf`, `acfaf2f`, `1ece0f3` and portions of `2223b95` add Ctrl+R/Ctrl+T, fish integration, Alt+C, picker layout and zsh query forwarding. The upstream state applies the shell reply only if it matches a pending handoff and session. | Reuse Warpai's PTY input, session/generation checks and existing terminal fallback. Separate replacing a command line, inserting a path, and changing directory. Opt the latter into its own UX decision. Verify cancellation preserves the draft, picker choice is accepted once, a stale/reconnected or unrelated session has no effect, quoted paths work, and shell history or clipboard behavior stays predictable without either tool installed. Protect a busy Agent or Guardian-owned input from being reused for a picker. |
| B5 | **Port history improvements in separate reviewable pieces.** `b20b860` / `5462e22` coalesce rebuilds with event ordering and reliable startup testing. `de040b1` / `7304bf6` add match quality, time decay, current-session and successful-exit priors plus a local compatibility adjustment. | Keep existing command preview, history privacy, and pagination semantics. Test rebuild bursts with incremental events around the latest rebuild, first request during startup, deterministic result ties, exact old commands versus recent partial matches, duplicate commands, and SSH/WSL identity boundaries. |
| B6 | **Defer plugin-host removal until active callers are proven absent.** `98d71cb` removes legacy completion-v2 modules, plugin JS host/interfaces, scripts and Cargo features. `58bc27f` removes additional declarations. Warpai still has portions of the old tree and has a separate native local Agent MCP system. | Check default and `warp_platform` feature graphs, entry points, plugin manifest usage and Cargo proof of dead code. Remove only the unused completion/plugin subtree on its own. Preserve local CLI notifications, session listeners, MCP and Companion. |

## C. Documents, tabs, settings, and optional UI

| ID | Decision and source evidence | Port and acceptance |
| --- | --- | --- |
| C1 | **Adapt the final tab context-menu behavior.** `95c1071` introduced unconditional focus restoration, `6d7d7cf` reverted it, and `b9e34b2` restores focus only when no tab, pane, or group is being renamed. `5830c3a` further handles rename editor focus. Warpai clears the menu state in `workspace/view.rs:9813` and already exposes rename-state helpers. | Review menu close ordering and reuse those helpers. Test menu dismiss and Rename on tabs, groups and panes, Escape, tab drag, and focused Explorer/Editor/Agent/Processes surfaces. Preserve the destination responder on active editing flows. |
| C2 | **Adapt group persistence, search and hints.** `901a8b0` extends the upstream window-level YAML Launch Config with group descriptors and indices. `e2481bd` filters/highlights group labels. `4a24ad6`, `78e6ba0`, and the remaining relevant part of `2223b95` cover switch hints, including the last tab. `d0dedc6` makes New Window rebindable and `d464e4a` removes a hard-wired Explorer binding. Warpai has a separate TOML Tab Config, saved pane icons and richer vertical tab rows. | Preserve TOML tab exports and runtime session restore. Reuse group labels already displayed. Implement group round-trip in the existing window-profile entry point where it is actually exposed. Default absent group fields, regenerate IDs, keep contiguous memberships and ignore invalid groups safely. Test name/color/pin/collapse/selection, pane icon and split identity, older config, invalid/noncontiguous references, matching collapsed groups, and custom keybindings. Check active action conflicts before removing the hard-wired binding or adding hints. |
| C3 | **Port Markdown mode and location as one UX change.** `13810f6` maps the old viewport location into the replacement view and `70a1115` scopes a rebindable Cmd/Ctrl+E to Markdown. Warpai's Code View and file notebook already have explicit Markdown mode toggles and downstream remote-preview reload and save fencing. | Reuse the existing toggle action and keep independent preview/editor ownership. Carry source position through mode switch using document identity and anchors. Test the Markdown focus chain, document and rendered headings, long blocks, selection, dirty drafts, local/SSH/WSL preview, and a stale remote response. Confirm the shortcut never runs in a non-Markdown editor or terminal. |
| C4 | **Port the editing behavior.** `f463bdb` / `136a993` add Vim `il` and `al` text objects in shared and code-editor handlers. `30cb3da` moves the line-number control to settings relevant to editors and review. | Preserve pending operators, counts and linewise semantics. Assert cursor, selection, spaces, blank lines, document bounds, and both editor surfaces. Keep existing line-number value/key across UI relocation and translate changed labels. Verify Code Review local and remote. |
| C5 | **Use only needed settings primitives.** `c768a30`, `4823d46` and `a292801` suppress empty settings headings and allow trailing controls. Warpai already has its own collaboration and Features separators from `5c36e6169`. | Port empty heading handling where current search or platform gating leaves a header. Add trailing controls when there is a real caller. Validate the current bilingual/Traditional Chinese layouts, local and remote settings, and the equal-gap dividers. |
| C6 | **Optional terminal paste UX.** `9b45b3e` / `3c795ab` add one Paste item to terminal right-click menus. The 0.5.9 patch expands this to an opt-in preference routed through block, prompt, input, rich input and alternate screen. Shift continues opening the menu, and mouse-owning terminal programs retain input. | Land the menu command separately if useful. For the preference, reuse Warpai's active-terminal paste action and actual selected input. Verify default behavior, Shift, mouse-reporting TUI, rectangular selection, clipboard types, Agent input and SSH/WSL routes. Context menus must remain accessible with keyboard and mouse. |
| C7 | **Optional native media and appearance.** 0.5.9 adds `public.tiff` recognition at the macOS pasteboard. Warpai's shared clipboard MIME preference excludes TIFF and its workspace image features do not enable TIFF decoding. The same patch introduces `WindowBackdrop` with a legacy Acrylic migration. `33aedae` drives animated background frames. `239ad18` adds zoom and two-axis scroll to lightbox. | Exercise a TIFF-only pasteboard through a real supported handler and choose conversion or decoding at the existing boundary. Backdrop migration must preserve explicit settings and gracefully handle unsupported Windows versions. Defer animated backgrounds until idle Metal presentation and power use are measured. Defer lightbox until local Markdown media or another approved surface has a reachable action. |

## D. CLI Agent detection and notifications

| ID | Warpai-specific assessment | Port and acceptance |
| --- | --- | --- |
| D1 | **Port detection in the shared registry.** `5e627bc` strips path prefixes after alias expansion. `835b7d2` examines the parsed command for one-shot authentication subcommands. Warpai currently extracts the first command, expands aliases, lowercases the resolved token and checks `command_prefixes()`. It also has a dedicated DeepSeek Harness TUI predicate. | Apply basename handling within the existing shell-aware parser and preserve Windows executable suffix conventions, aliases, leading environment assignments and DeepSeek special handling. Use the same predicate for agent sessions and footer entry where applicable. Check POSIX absolute path, quoted Windows path, a full-path alias, interactive launches, and authentication commands with and without arguments. Existing local/SSH/WSL session authority and confirmed execution routes continue to determine what can be controlled. |
| D2 | **Keep the present Antigravity identity. Adapt missing names and events.** Warpai already registers `agy`, has Antigravity usage/proxy integration and uses `DefaultSessionListener`. The Lite base addition in `b7c2a8d` is covered in substance. `c68fcdb` adds the long command/event name, `task_started` and `task_complete` aliases and a paste/submit strategy. Warpai's V1 event parser still matches the old event names. | Add only names and events that the supported provider actually emits. Scope event aliases to the confirmed provider and session. Evaluate the rich-input/submit difference independently. Verify start, stop, restoration, duplicate notifications, passive discovery and account proxy behavior. Do not infer task acceptance or completion from vendor terminal events. |
| D3 | **Keep the existing Grok identity and handler. Adapt richer status only if required.** Warpai already defines Grok Build and a provider-aware OSC 9 fallback handler that rejects structured events claiming a different agent. The Lite 0.5.9 patch adds a dedicated plugin writer and richer OSC 777 handling, and `a86f918` decouples detection from plugin presence. Warpai declares `pluggable_notifications` and promotes the runtime flag only when that Cargo feature is selected. The feature is absent from the reviewed default list. | Use the current native registry/listener as the path to parity. Confirm whether plain and rich notifications arrive through both release feature sets, deduplicate fallback after valid rich events, test foreign identities/stale sessions, and leave vendor config writes separate from detection. Keep hook installation user-triggered if developed and preserve Warpai's local/SSH/WSL MCP namespaces. |
| D4 | **Optional new vendor support.** 0.5.9 adds `kiro-cli` / `kiro`, rich-input and icon for Kiro. `4dba5d2` adds `muse`, icon, skills-provider mappings, rich-input and OSC 777 handling for Muse. Neither appears in the reviewed Warpai registry. | Add each through Warpai's existing provider and coverage model if demanded for v2.2.0. Verify detection and native readiness separately from vendor auth, notifications and delivery. Avoid inheriting dormant Warp AI, telemetry enum wiring or an unrelated hook installer. |

## E. Performance, fonts, and local diagnostics

| ID | Decision and code change | Required evidence |
| --- | --- | --- |
| E1 | **Port two crash guards early.** 0.5.9 changes `warpui_core::fonts::Cache::em_width` to fall back to glyph advance and a positive width, and guards reversed visual/logical endpoints in RTL smart selection. Warpai's corresponding font method still uses `expect` on typographic bounds, and its formatted selection still derives bounds from visual first/last glyphs. | Use a stub font with advance but no outline, missing/invalid advance fallback, and a mixed RTL/LTR selection fixture. Include a Windows or Linux native font sample and pressure-test fallback behavior for CJK. |
| E2 | **Port repository cache as a complete group.** `c4edbd7`, `44c9b12` and their compatibility commits share compiled gitignore matchers across traversal and bound the cache, including misses. Warpai's repo metadata still copies `Vec<Gitignore>` into watcher and tree paths. The final Lite cache parses the same snapshot it fingerprints. | Include negative entries, fingerprint invalidation and fallback behavior in one patch chain. Keep per-root relative path semantics, parent/child precedence, edit invalidation, symlink rules and ignored/untracked handling. Measure large-repository tree refresh and traversal. Preserve Warpai's downstream file watcher, worktree and remote Explorer boundaries. |
| E3 | **Port editor memory work in order.** `e1781a6` avoids copying large styled block lists. `f9a3274` bounds parallel layout by task and character budgets, with an explicit very-long-line layout bound. 0.5.9 bypasses temporary layout cache entries while preserving fallback-font requests and cached placeholder rendering. Those helper paths do not exist in the reviewed editor. | Use existing Arc-owned block data and keep source offsets unchanged. Gate on large paste/reload, long single lines, text/shaping with BOM and Unicode, hidden-range order across chunk boundaries, failed layout tasks, and remote reload. Record peak memory and elapsed time before and after on representative files. |
| E4 | **Measure before porting terminal throughput changes.** `c05a9d3` builds completed-block strings lazily, with shared cached values and a default-value fallback if the source block cannot be found; `9687584` changes block-ID indexing to a faster map; `49bbc98` replaces Serde content buffering in DCS hook decoding with JSON-value conversion. | Inventory all Warpai `UserBlockCompleted` consumers before switching to lazy payloads, including persistence/history, redaction and native observers. Preserve data from the completed block until all consumers can read it. Verify malformed, unknown and valid DCS frames, field aliases, empty/missing content and supported shell payloads. Benchmark sustained output, retained memory and event delivery on the existing paths. |
| E5 | **Defer broad compile-time work until measured.** `9557906` shares settings registration and events. 0.5.9 extracts generic model/view bookkeeping, and `f7366cc` further consolidates erased spawn paths. `ad1a4d9` shares settings persistence by value type while retaining per-setting location metadata. | Land one crate at a time only after useful compile-time/size measurements. Keep responder removal/reinsertion, cancellation, callback order, persisted preferences, transient/private state, serde errors and all existing setting keys. Preserve the Warpai GPU path and the default/`warp_platform` build behavior. |
| E6 | **Selective follow-up.** 0.5.9 updates the non-CoreText `cosmic-text` fork to avoid using Hack as a fallback donor; it also bounds flex diagnostics and records complete keybinding error chains locally. Warpai pins its own fork revision in the lockfile. | Test font fallback on Windows/Linux with loaded and missing glyphs. Bring over local log throttling only where the Warpai diagnostic is still noisy. Keep logs local, bounded and free from sensitive content. |

## F. Dependencies, build, test and packaging

| ID | Disposition | Warpai implementation notes |
| --- | --- | --- |
| F1 | **Separate dependency maintenance.** `38e2af1` raises Rust/Candle, `a0c61ca` changes archive APIs and lock edges, `11c2fe0` and `25076cc` update TLS packages and roots, `0f38dfa` refreshes RustSec edges, `adca6fc` selects the AWS-LC provider and prefers hybrid key exchange, and `0178fff` raises the toolchain and adapts build profile detection. | Audit Warpai's selected feature/target graphs before choosing versions or a Rust floor. Resolve the two zip versions independently. The local lockfile associates zip 2.4.2 with `node_runtime` and `warp_logging`, and zip 7.2.0 with Candle. Candle 0.9.2 is declared by `input_classifier` as optional. Check feature reachability on shipped artifacts. Preserve signature and archive validation, size limits, extraction boundaries and packaging. Audit TLS changes alongside Warpai's system proxy/PAC, proxy handshake, certificate trust and native transport implementations. Confirm the actual provider selected per target before changing defaults. |
| F2 | **Audit active MCP separately.** The tags retain a 0.10 fork of `rmcp`. Warpai's `warp-agent-bus` declares it with `server` and `transport-io` and also has a child-process client edge for tests. Lite's historical dependency judgment does not establish Warpai's exposure. | Triage applicable advisories on the actual default/release and Companion targets. If migration is warranted, split it from both the Rust/zip change and product work. Validate built-in initialization, tool discovery, resource handling, local/SSH/direct WSL registrations, v2 bus semantics and older supported Companions. Keep authorization checks and protocol versions intact unless an explicit contract change warrants them. |
| F3 | **Port tooling only where there is an active downstream need.** `711bc5f`, `2f12213`, `c256f97` and `1a9bb3b` change bootstrap checks, Windows lint output, macOS bootstrap and a toolchain component. `6519a04` adds an application schema-dump command that avoids rebuilding a generator. Warpai's build script already uses `CARGO_FULL_PROFILE` and a downstream Windows asset copy path. | Reuse the current validation and release pipelines, with supported-shell syntax checks plus lint fixtures if adding the lint gate. Adopt the schema dump only if Warpai consumes it. Verify no private settings or runtime values appear in generated schema, preserve schema defaults/feature filtering, and verify custom Cargo profiles and platform packaging before adopting a higher Rust version. |
| F4 | **Selective test hardening.** `9763173` waits for notebook layout, `c0767d4` sequences Windows clipboard tests, and `2f843b7` scopes AgentView test overrides. Formatting and Lite fixture adaptations accompany behavior changes. | Port corresponding fixes only for equivalent downstream tests. Verify tests run under a single test process where intended and don't leak flags, OS clipboard contents, cwd or personal config. Prefer disposable fixtures. |
| F5 | **Leave Lite-only infrastructure upstream.** The range contains Lite packaging/version metadata, sync scripts/reports, upstream-oriented specifications, test dependency changes and the Sentry framework rerun fix `c25d512`. Some app hunks only keep dormant AI callers or emitted enum shapes compiling. | Preserve Warpai package names, versioning, copyright, release and CI ownership, Companion bundling, Linux compatibility target and local-first boundary. Carry a compatibility edit in dormant callers only when the selected change requires it to compile. Keep local logging independent of Sentry and leave upstream link/branding changes upstream. |

## Integration sequence and evidence required

1. **First patch set, small correctness fixes.** A1, A4, A5, A8–A10 and E1. Use focused before/after regressions and keep each failure mechanism independently reviewable. Pair the two Bash startup commits and the history action with its test. Separate local platform helpers from remote contract changes.
2. **Platform and Agent stability.** A2, A3, A6, A7, D1 and missing D2/D3 behavior. Exercise Windows/Linux startup and Windows RDP, compose text, alternate screen, canonical Windows paths, Guardian launch/detach/resume and expired SSH/WSL generations. Reuse the existing test fixtures in `validate-agent-communication.yml` and `validate-remote-companion.yml`.
3. **Completion and workspace.** B1–B3, C1–C5 and B5. Keep B4 interactive widgets and C6/C7 optional behind independent UX decisions. Both workspace configurations and remote editors need backward-compatibility coverage.
4. **Performance and dependencies.** E2–E6 and F1–F4 as independent changes. Use measurements and targeted dependency-tree evidence to choose what reaches the release. Only retire legacy completion code after B2 reaches parity and B6 has feature/caller proof.

For each application change, run focused crate/app tests and the locked default plus `warp_platform` `cargo check -p warpai --bin warpai` variants in supported CI. For platform-sensitive code, verify macOS, Windows, Linux, SSH and WSL where that path is exercised. For shell code, run syntax checks and native PTY fixtures with the pinned tooling. For UI code, verify native menus, focus, sizing, and localized settings. For dependency changes, inspect reverse trees and selected feature sets first, then run an advisory audit, platform artifact checks, and Companion protocol tests as appropriate. Preserve published data, file ownership and retry behavior across restarts. No release publication is part of this guide.

## Appendix 1. Commit-by-commit decisions

Every commit between the official tags maps to one or more decisions above. The preflight uses the original per-commit patch on the reviewed Warpai worktree, without staging or writing it. **Forward** means textual application passed, **reverse** means textual reversal passed, and **context** means neither passed. Squashed changes and dependent commits commonly need adaptation. A reverse match may indicate equivalent starting context, especially for reverts.

| Lite commit | Patch subject | Decision | Git preflight |
| --- | --- | --- | --- |
| [`878dd3e`](https://github.com/terzigolu/warp-lite/commit/878dd3e) | docs(warp-lite): publish August sync report in English | F5 | Context |
| [`794b398`](https://github.com/terzigolu/warp-lite/commit/794b398) | fix(shell): preserve zsh clustered completion descriptions | B2 | Forward |
| [`91f815d`](https://github.com/terzigolu/warp-lite/commit/91f815d) | fix(completions): bound signature misses and oversized command tokens | B1 | Forward |
| [`c4edbd7`](https://github.com/terzigolu/warp-lite/commit/c4edbd7) | perf(repo): share bounded gitignore matchers across file traversals | E2 | Forward |
| [`9557906`](https://github.com/terzigolu/warp-lite/commit/9557906) | perf(settings): share registration code and change event construction | E5 | Context |
| [`a1f9711`](https://github.com/terzigolu/warp-lite/commit/a1f9711) | fix(terminal): hide finished block cursors consistently | A4 | Forward |
| [`ec8fbb0`](https://github.com/terzigolu/warp-lite/commit/ec8fbb0) | fix(shell): correct generator cancellation and PowerShell command writes | A3, B2 | Forward |
| [`a7c06f3`](https://github.com/terzigolu/warp-lite/commit/a7c06f3) | fix(shell): retain Bash plugin information in bootstrap | A2 | Forward |
| [`c25d512`](https://github.com/terzigolu/warp-lite/commit/c25d512) | fix(build): avoid self-invalidating Sentry framework reruns | F5 | Forward |
| [`d464e4a`](https://github.com/terzigolu/warp-lite/commit/d464e4a) | fix(shortcuts): remove hidden Alt-1 project explorer binding | C2 | Forward |
| [`95c1071`](https://github.com/terzigolu/warp-lite/commit/95c1071) | fix(tabs): restore focus when tab context menu closes | C1 | Forward |
| [`5921c73`](https://github.com/terzigolu/warp-lite/commit/5921c73) | fix(completions): resolve option arguments by value position | B1 | Forward |
| [`e1781a6`](https://github.com/terzigolu/warp-lite/commit/e1781a6) | perf(editor): share styled blocks when replacing large files | E3 | Forward |
| [`f9a3274`](https://github.com/terzigolu/warp-lite/commit/f9a3274) | perf(editor): bound parallel layout work and temporary blocks | E3 | Context |
| [`159fb33`](https://github.com/terzigolu/warp-lite/commit/159fb33) | fix(shell): preserve submitted commands in PowerShell vi mode | A3 | Forward |
| [`e2f7e6b`](https://github.com/terzigolu/warp-lite/commit/e2f7e6b) | fix(shell): support login commands in PowerShell 5.1 | A3 | Forward |
| [`c256f97`](https://github.com/terzigolu/warp-lite/commit/c256f97) | build(macos): include protobuf in bootstrap | F3 | Forward |
| [`1a9bb3b`](https://github.com/terzigolu/warp-lite/commit/1a9bb3b) | build: include rust-analyzer toolchain component | F3 | Forward |
| [`b26bbd1`](https://github.com/terzigolu/warp-lite/commit/b26bbd1) | fix(sync): adapt registration imports and repository cache lockfile | E2, E5 | Context |
| [`f2efb93`](https://github.com/terzigolu/warp-lite/commit/f2efb93) | feat(shell): use in-band native completions across all shells | B2 | Context |
| [`da37412`](https://github.com/terzigolu/warp-lite/commit/da37412) | fix(shell): avoid expanding Bash PS1 twice in honor mode | A2 | Forward |
| [`329ed36`](https://github.com/terzigolu/warp-lite/commit/329ed36) | fix(terminal): silence expected in-band reset warnings | A6 | Forward |
| [`fd13cba`](https://github.com/terzigolu/warp-lite/commit/fd13cba) | fix(sync): preserve local logging and Rust 2021 cache syntax | E2 | Context |
| [`e687191`](https://github.com/terzigolu/warp-lite/commit/e687191) | feat(shell): hand history and file widgets to fzf and atuin | B4 | Context |
| [`cc48349`](https://github.com/terzigolu/warp-lite/commit/cc48349) | fix(shell): support fzf.fish history widgets | B4 | Context |
| [`52a2daf`](https://github.com/terzigolu/warp-lite/commit/52a2daf) | feat(shell): support fzf Alt-C directory switching | B4 | Context |
| [`d548484`](https://github.com/terzigolu/warp-lite/commit/d548484) | fix(sync): adapt dormant repository readers to shared gitignore matchers | E2 | Forward |
| [`acfaf2f`](https://github.com/terzigolu/warp-lite/commit/acfaf2f) | fix(shell): constrain external history picker layout | B4 | Context |
| [`1ece0f3`](https://github.com/terzigolu/warp-lite/commit/1ece0f3) | fix(shell): forward typed query to zsh history picker | B4 | Context |
| [`ca286b4`](https://github.com/terzigolu/warp-lite/commit/ca286b4) | fix(completions): fall back to file paths after empty native results | B2 | Context |
| [`30db781`](https://github.com/terzigolu/warp-lite/commit/30db781) | fix(completions): retain file fallback for combined completion sources | B2 | Context |
| [`5830c3a`](https://github.com/terzigolu/warp-lite/commit/5830c3a) | fix(tabs): preserve focus while renaming tabs and groups | C1 | Context |
| [`901a8b0`](https://github.com/terzigolu/warp-lite/commit/901a8b0) | feat(tabs): save and restore groups in launch configurations | C2 | Forward |
| [`fbbb427`](https://github.com/terzigolu/warp-lite/commit/fbbb427) | fix(sync): finish shared matcher type adaptation | E2 | Context |
| [`e2481bd`](https://github.com/terzigolu/warp-lite/commit/e2481bd) | feat(tabs): search and highlight vertical tab group names | C2 | Forward |
| [`0603b31`](https://github.com/terzigolu/warp-lite/commit/0603b31) | fix(sync): wrap local ignore matchers in shared handles | E2 | Forward |
| [`34d0902`](https://github.com/terzigolu/warp-lite/commit/34d0902) | fix(terminal): handle wide-character promotion at the line boundary | A4 | Forward |
| [`b20b860`](https://github.com/terzigolu/warp-lite/commit/b20b860) | perf(search): coalesce full index rebuilds and preserve event order | B5 | Forward |
| [`545a095`](https://github.com/terzigolu/warp-lite/commit/545a095) | fix(sync): adapt explicitly typed rule-scan matcher vector | E2 | Forward |
| [`905c887`](https://github.com/terzigolu/warp-lite/commit/905c887) | fix(sync): adapt shell features to Lite syntax and lifecycle APIs | B2, B4 | Context |
| [`0101113`](https://github.com/terzigolu/warp-lite/commit/0101113) | fix(settings): retain About page ownership during tab transfer | A8 | Context |
| [`3260479`](https://github.com/terzigolu/warp-lite/commit/3260479) | fix(tabs): skip undo-close cleanup for unavailable panes | A8 | Forward |
| [`d0dedc6`](https://github.com/terzigolu/warp-lite/commit/d0dedc6) | feat(shortcuts): make new window keybinding editable | C2 | Context |
| [`4a24ad6`](https://github.com/terzigolu/warp-lite/commit/4a24ad6) | feat(tabs): show switch shortcuts while the modifier is held | C2 | Context |
| [`78e6ba0`](https://github.com/terzigolu/warp-lite/commit/78e6ba0) | fix(tabs): hint the last-tab shortcut consistently | C2 | Context |
| [`e96fd81`](https://github.com/terzigolu/warp-lite/commit/e96fd81) | test(sync): adapt matcher and editor regression fixtures to Lite | E2, E3 | Context |
| [`9b45b3e`](https://github.com/terzigolu/warp-lite/commit/9b45b3e) | feat(terminal): add paste to block context menu | C6 | Context |
| [`13810f6`](https://github.com/terzigolu/warp-lite/commit/13810f6) | feat(editor): preserve scroll when toggling rendered markdown | C3 | Context |
| [`3c795ab`](https://github.com/terzigolu/warp-lite/commit/3c795ab) | fix(sync): retain single block menu entries and Lite test imports | C6 | Context |
| [`de040b1`](https://github.com/terzigolu/warp-lite/commit/de040b1) | feat(history): rank command search with recency and session priors | B5 | Context |
| [`7f5c382`](https://github.com/terzigolu/warp-lite/commit/7f5c382) | fix(completions): honor POSIX double-dash argument separators | B1 | Context |
| [`bc0f8a5`](https://github.com/terzigolu/warp-lite/commit/bc0f8a5) | fix(wsl): enumerate guest symlink targets for completion | B3 | Forward |
| [`92fe0ed`](https://github.com/terzigolu/warp-lite/commit/92fe0ed) | perf(wsl): avoid guest processes when updating directory chips | B3 | Context |
| [`7304bf6`](https://github.com/terzigolu/warp-lite/commit/7304bf6) | fix(sync): preserve Lite history summaries and local file API | B3, B5 | Context |
| [`c05a9d3`](https://github.com/terzigolu/warp-lite/commit/c05a9d3) | perf(terminal): compute completed-block payloads lazily | E4 | Context |
| [`9687584`](https://github.com/terzigolu/warp-lite/commit/9687584) | perf(terminal): use a faster map for block identifiers | E4 | Forward |
| [`2f12213`](https://github.com/terzigolu/warp-lite/commit/2f12213) | fix(shell): aggregate PowerShell lint findings and use current PWD | A3, F3 | Forward |
| [`711bc5f`](https://github.com/terzigolu/warp-lite/commit/711bc5f) | fix(shell): validate Bash bootstrap with conservative ShellCheck gate | F3 | Context |
| [`9ebdfe2`](https://github.com/terzigolu/warp-lite/commit/9ebdfe2) | build(deps): refresh terminal windowing and command signatures | B1, F1 | Forward |
| [`f463bdb`](https://github.com/terzigolu/warp-lite/commit/f463bdb) | feat(vim): support Neovim inner-line and all-lines text objects | C4 | Forward |
| [`c768a30`](https://github.com/terzigolu/warp-lite/commit/c768a30) | fix(settings): hide category headers with no visible widgets | C5 | Forward |
| [`4823d46`](https://github.com/terzigolu/warp-lite/commit/4823d46) | feat(settings): support trailing controls on titles and categories | C5 | Context |
| [`9771709`](https://github.com/terzigolu/warp-lite/commit/9771709) | fix(startup): prevent recovery watchers from opening duplicate windows | A7 | Context |
| [`b5c0246`](https://github.com/terzigolu/warp-lite/commit/b5c0246) | fix(panes): guard repeated discard and unavailable settings views | A8 | Forward |
| [`5462e22`](https://github.com/terzigolu/warp-lite/commit/5462e22) | test(search): eliminate the coalesced rebuild startup race | B5 | Context |
| [`f81f861`](https://github.com/terzigolu/warp-lite/commit/f81f861) | feat(terminal): enable IME marked text and bound renderer error logs | A6 | Context |
| [`a292801`](https://github.com/terzigolu/warp-lite/commit/a292801) | fix(sync): adapt page title callers and release-mode log throttling | A6, C5 | Context |
| [`98d71cb`](https://github.com/terzigolu/warp-lite/commit/98d71cb) | refactor(completions): remove obsolete v2 and plugin-host code | B6 | Context |
| [`136a993`](https://github.com/terzigolu/warp-lite/commit/136a993) | test(vim): retain line-object fixtures without unrelated replacement tests | C4 | Context |
| [`6519a04`](https://github.com/terzigolu/warp-lite/commit/6519a04) | perf(build): generate settings schema from an existing Lite binary | F3 | Forward |
| [`49bbc98`](https://github.com/terzigolu/warp-lite/commit/49bbc98) | perf(shell): deserialize DCS hooks through JSON values | E4 | Context |
| [`6e762c8`](https://github.com/terzigolu/warp-lite/commit/6e762c8) | test(sync): adapt new regression cases to Lite models and Rust 2021 | B2, E4, F4 | Context |
| [`30cb3da`](https://github.com/terzigolu/warp-lite/commit/30cb3da) | feat(settings): move line-number preference to Editor and Code Review | C4 | Context |
| [`33aedae`](https://github.com/terzigolu/warp-lite/commit/33aedae) | feat(themes): animate workspace background images | C7 | Context |
| [`44c9b12`](https://github.com/terzigolu/warp-lite/commit/44c9b12) | fix(cache): bound empty gitignores and parse fingerprinted snapshots | E2 | Context |
| [`58bc27f`](https://github.com/terzigolu/warp-lite/commit/58bc27f) | chore(features): remove unreferenced legacy feature declarations | B6 | Forward |
| [`d457f76`](https://github.com/terzigolu/warp-lite/commit/d457f76) | test(completions): import POSIX separator regression signatures | B1 | Forward |
| [`2223b95`](https://github.com/terzigolu/warp-lite/commit/2223b95) | fix(sync): complete shortcut rendering and validate widget handoff sessions | B2, B4, C2 | Context |
| [`b3b3adb`](https://github.com/terzigolu/warp-lite/commit/b3b3adb) | fix(shell): normalize command line endings for the target shell | A3 | Forward |
| [`dff37b1`](https://github.com/terzigolu/warp-lite/commit/dff37b1) | docs(sync): record October upstream decisions and validation evidence | F5 | Forward |
| [`b713525`](https://github.com/terzigolu/warp-lite/commit/b713525) | docs(sync): record release build and installed native smoke validation | F5 | Context |
| [`4286947`](https://github.com/terzigolu/warp-lite/commit/4286947) | release: prepare v0.5.8-lite October upstream sync | F5 | Context |
| [`15a8303`](https://github.com/terzigolu/warp-lite/commit/15a8303) | feat: adapt remaining October local terminal and UI improvements | C6, C7, D3, D4, E1, E3, E5, E6 | Context |
| [`a86f918`](https://github.com/terzigolu/warp-lite/commit/a86f918) | fix: enable local CLI notifications without assuming plugin installation | C7, D3 | Context |
| [`81a2ae1`](https://github.com/terzigolu/warp-lite/commit/81a2ae1) | docs: record October follow-up provenance and native validation | F5 | Context |
| [`a33c6de`](https://github.com/terzigolu/warp-lite/commit/a33c6de) | release: prepare v0.5.9-lite terminal and UI improvements | F5 | Context |
| [`756ae4d`](https://github.com/terzigolu/warp-lite/commit/756ae4d) | docs: add December 2026 upstream sync plan and inventory | F5 | Forward |
| [`38e2af1`](https://github.com/terzigolu/warp-lite/commit/38e2af1) | build: bump Rust to 1.94.0 and Candle to 0.11.1 to drop zip 7.2.0 | F1 | Context |
| [`a0c61ca`](https://github.com/terzigolu/warp-lite/commit/a0c61ca) | deps: bump zip to 9 (GHSA-m665-v7pm-7grj, GHSA-q7v9-x93c-xqv3, GHSA-8hxf-qr8p-62x4) | F1 | Context |
| [`11c2fe0`](https://github.com/terzigolu/warp-lite/commit/11c2fe0) | deps: bump rustls from 0.23.39 to 0.23.45 | F1 | Context |
| [`25076cc`](https://github.com/terzigolu/warp-lite/commit/25076cc) | deps: update bundled TLS certificate verification and roots | F1 | Context |
| [`0f38dfa`](https://github.com/terzigolu/warp-lite/commit/0f38dfa) | deps: patch RustSec advisories from the November dependency audit | F1 | Context |
| [`adca6fc`](https://github.com/terzigolu/warp-lite/commit/adca6fc) | deps: pin rustls to aws-lc-rs with post-quantum key exchange preferred | F1 | Forward |
| [`0178fff`](https://github.com/terzigolu/warp-lite/commit/0178fff) | build: bump Rust toolchain from 1.94.0 to 1.100.1 | F1, F3 | Context |
| [`6d7d7cf`](https://github.com/terzigolu/warp-lite/commit/6d7d7cf) | Revert "Restore focus after closing tab context menus (#16138)" (#16303) | C1 | Reverse |
| [`b9e34b2`](https://github.com/terzigolu/warp-lite/commit/b9e34b2) | fix: preserve tab rename focus from context menus (#16294) | C1 | Forward |
| [`b717071`](https://github.com/terzigolu/warp-lite/commit/b717071) | Defer inline history navigation to avoid circular view updates (#14396) | A5 | Forward |
| [`f7366cc`](https://github.com/terzigolu/warp-lite/commit/f7366cc) | Compile the warpui_core spawn path once instead of per entity and output type (#16789) | E5 | Context |
| [`ad1a4d9`](https://github.com/terzigolu/warp-lite/commit/ad1a4d9) | Share settings storage code per value type instead of per setting (#16788) | E5 | Context |
| [`2c2c36c`](https://github.com/terzigolu/warp-lite/commit/2c2c36c) | Fix Windows cloud agent checkout: only request job breakaway when permitted (#17026) | A7 | Context |
| [`33d9f13`](https://github.com/terzigolu/warp-lite/commit/33d9f13) | test: adapt inline history Up regression test to the Lite test harness | A5 | Context |
| [`08e40a8`](https://github.com/terzigolu/warp-lite/commit/08e40a8) | Pin $BASH to the executed bash binary when bootstrapping bash sessions | A1 | Forward |
| [`7b947bb`](https://github.com/terzigolu/warp-lite/commit/7b947bb) | Guarantee native zsh completion responses on initialization and errors | B2 | Context |
| [`04827bc`](https://github.com/terzigolu/warp-lite/commit/04827bc) | Use shell defaults for right-prompt placement (#16264) | A2 | Forward |
| [`835b7d2`](https://github.com/terzigolu/warp-lite/commit/835b7d2) | Exclude Codex and Claude auth commands from CLI session detection | D1 | Context |
| [`a862017`](https://github.com/terzigolu/warp-lite/commit/a862017) | Improve detection of API keys in secret redaction | A10 | Forward |
| [`b7c2a8d`](https://github.com/terzigolu/warp-lite/commit/b7c2a8d) | Support for Google's new Antigravity CLI (agy) (#12380) | D2 | Context |
| [`c68fcdb`](https://github.com/terzigolu/warp-lite/commit/c68fcdb) | feat(cli-agent): support Antigravity CLI session listener and rich input strategy (#16373) | D2 | Context |
| [`4dba5d2`](https://github.com/terzigolu/warp-lite/commit/4dba5d2) | [GH-15768] Add first-class Muse Code CLI agent support (#15999) | D4 | Context |
| [`44660af`](https://github.com/terzigolu/warp-lite/commit/44660af) | Fix Tab key behavior always detected as user defined (#16529) | A9 | Forward |
| [`70a1115`](https://github.com/terzigolu/warp-lite/commit/70a1115) | Add keyboard shortcut to toggle Markdown rendered/raw view (#16413) | C3 | Context |
| [`239ad18`](https://github.com/terzigolu/warp-lite/commit/239ad18) | Add scroll and zoom to opened Mermaid diagrams (#17021) | C7 | Context |
| [`9763173`](https://github.com/terzigolu/warp-lite/commit/9763173) | [APP-6241] Wait for notebook layout before command dispatch test (#16271) | F4 | Forward |
| [`c0767d4`](https://github.com/terzigolu/warp-lite/commit/c0767d4) | Run Windows clipboard scenarios in one sequential test (#16906) | F4 | Forward |
| [`9141488`](https://github.com/terzigolu/warp-lite/commit/9141488) | style: rustfmt lines touched by the December 2026 sync | F4 | Context |
| [`2f843b7`](https://github.com/terzigolu/warp-lite/commit/2f843b7) | test: scope AgentView override in use_agent_footer tests | F4 | Forward |
| [`b170697`](https://github.com/terzigolu/warp-lite/commit/b170697) | docs: record the December 2026 upstream sync results | F5 | Context |
| [`5e627bc`](https://github.com/terzigolu/warp-lite/commit/5e627bc) | fix(cli-agent): detect agents launched by full path | D1 | Context |
| [`12f22ef`](https://github.com/terzigolu/warp-lite/commit/12f22ef) | fix(bash): pass the bootstrap rcfile as a here-string, not a pipe | A1 | Context |
| [`25abed8`](https://github.com/terzigolu/warp-lite/commit/25abed8) | release: prepare v0.5.10-lite December upstream sync | F5 | Context |
| [`dd37e2a`](https://github.com/terzigolu/warp-lite/commit/dd37e2a) | docs: note v0.5.10-lite release in sync report | F5 | Context |

## Appendix 2. Every changed source-tree path

File state compares the reviewed Warpai blob or absence against both Lite tags. **Lite tip** means byte-for-byte equality with the end state. **Lite base** means Warpai still matches Lite 0.5.7 for that path. **Downstream** means the path differs from both, including downstream deletions and additions. The counts are 1, 244 and 108 respectively. Cross-reference the decision IDs for behavior and compatibility, especially for shared files. The Lite change column uses Git status letters. **Conflict** marks paths reported by the three-way preview at the official common base.

| Lite change | Path | Warpai file state | Decision IDs | Merge preview |
| --- | --- | --- | --- | --- |
| M | `Cargo.lock` | Downstream | B1, C4, E2, E4, E5, E6, F1, F3 | Conflict |
| M | `Cargo.toml` | Downstream | B1, B6, F1, F3 | — |
| M | `README.md` | Downstream | F5 | Conflict |
| M | `WARP_LITE_SYNC_2026-08.md` | Downstream | F5 | Conflict |
| A | `WARP_LITE_SYNC_2026-10.md` | Lite base | F5 | — |
| A | `WARP_LITE_SYNC_2026-12.md` | Lite base | F5 | — |
| A | `WARP_LITE_SYNC_FOLLOWUP_2026-10.md` | Lite base | F5 | — |
| A | `WARP_LITE_SYNC_PLAN_2026-12.md` | Lite base | F5 | — |
| M | `app/Cargo.toml` | Downstream | A6, B2, B4, B5, B6, C7, D3, D4, E4, F1, F3 | — |
| A | `app/assets/bundled/bootstrap/.shellcheckrc` | Lite base | F3 | — |
| M | `app/assets/bundled/bootstrap/bash_body.sh` | Downstream | A2, A3, B2, B4, F3 | — |
| M | `app/assets/bundled/bootstrap/fish.sh` | Downstream | A3, B2, B4 | — |
| M | `app/assets/bundled/bootstrap/pwsh.ps1` | Downstream | A3, B2, F3 | — |
| M | `app/assets/bundled/bootstrap/zsh_body.sh` | Downstream | B2, B4 | — |
| A | `app/assets/bundled/svg/antigravity_cli.svg` | Downstream | D2 | Conflict |
| A | `app/assets/bundled/svg/grok.svg` | Lite tip | D3, D4 | — |
| A | `app/assets/bundled/svg/kiro.svg` | Lite base | D3, D4 | — |
| A | `app/assets/bundled/svg/muse.svg` | Lite base | D4 | — |
| M | `app/build.rs` | Downstream | F1, F3, F5 | — |
| M | `app/src/ai/aws_credentials.rs` | Lite base | E4 | — |
| M | `app/src/ai/block_context.rs` | Lite base | E4 | — |
| M | `app/src/ai/blocklist/agent_view/agent_input_footer/mod.rs` | Downstream | C6 | — |
| M | `app/src/ai/blocklist/block/view_impl/common.rs` | Downstream | C6 | — |
| M | `app/src/ai/blocklist/inline_action/inline_action_header.rs` | Lite base | C6 | — |
| M | `app/src/ai/blocklist/passive_suggestions/legacy.rs` | Lite base | E4 | — |
| M | `app/src/ai/blocklist/passive_suggestions/maa.rs` | Lite base | E4 | — |
| M | `app/src/ai/predict/next_command_model.rs` | Lite base | E4, F1 | — |
| M | `app/src/app_menus.rs` | Downstream | C2 | — |
| M | `app/src/app_services/linux/mod.rs` | Lite base | A7 | — |
| M | `app/src/app_services/windows/mod.rs` | Downstream | A7 | Conflict |
| M | `app/src/code/editor/model.rs` | Lite base | C4 | — |
| M | `app/src/code/editor/model_tests.rs` | Lite base | B2, E3, E4, F4 | — |
| M | `app/src/code/editor/scroll.rs` | Lite base | C3 | — |
| M | `app/src/code/editor/view.rs` | Lite base | C3 | — |
| M | `app/src/code/editor/view/vim_handler.rs` | Lite base | C4 | — |
| M | `app/src/code/editor/view/vim_handler_tests.rs` | Lite base | C4 | — |
| M | `app/src/code/local_code_editor.rs` | Downstream | C3 | — |
| M | `app/src/code/view.rs` | Downstream | C3, F4 | — |
| M | `app/src/code_review/code_review_view.rs` | Downstream | A8 | — |
| M | `app/src/code_review/code_review_view_tests.rs` | Lite base | A8, B2, E4, F4 | — |
| D | `app/src/completer/js.rs` | Lite base | B6 | — |
| M | `app/src/completer/mod.rs` | Lite base | B3, B5, B6 | — |
| M | `app/src/completer/test.rs` | Lite base | B3 | — |
| A | `app/src/completer/wsl_guest_listing.rs` | Lite base | B3 | — |
| A | `app/src/completer/wsl_guest_listing_tests.rs` | Lite base | B3 | — |
| M | `app/src/context_chips/current_prompt.rs` | Downstream | E4 | — |
| M | `app/src/context_chips/directory_fetcher.rs` | Lite base | B3 | — |
| M | `app/src/editor/view/mod.rs` | Downstream | C4 | — |
| M | `app/src/editor/view/model/mod.rs` | Downstream | C4 | — |
| M | `app/src/editor/view/vim_handler_test.rs` | Lite base | C4 | — |
| M | `app/src/env_vars/view/env_var_collection.rs` | Downstream | C6 | — |
| M | `app/src/launch_configs/launch_config.rs` | Downstream | B2, B4, C2 | — |
| M | `app/src/launch_configs/launch_config_tests.rs` | Downstream | C2 | — |
| M | `app/src/lib.rs` | Downstream | A7, B2, B4, B5, B6, C2, C7, F3 | — |
| M | `app/src/notebooks/file/mod.rs` | Downstream | C3, C6 | Conflict |
| M | `app/src/notebooks/file/mod_tests.rs` | Downstream | C3, F4 | Conflict |
| M | `app/src/notebooks/notebook.rs` | Downstream | C6 | — |
| M | `app/src/notebooks/notebook_tests.rs` | Lite base | F4 | — |
| M | `app/src/pane_group/mod.rs` | Downstream | B3, B5, C3 | — |
| M | `app/src/pane_group/pane/mod.rs` | Downstream | C3 | — |
| M | `app/src/persistence/commands.rs` | Lite base | E4 | — |
| D | `app/src/plugin/app/mod.rs` | Lite base | B6 | — |
| D | `app/src/plugin/app/service_impl/completions.rs` | Lite base | B6 | — |
| D | `app/src/plugin/app/service_impl/logging.rs` | Lite base | B6 | — |
| D | `app/src/plugin/app/service_impl/mod.rs` | Lite base | B6 | — |
| D | `app/src/plugin/app/service_impl/plugin_host_bootstrap.rs` | Lite base | B6 | — |
| D | `app/src/plugin/host/native/js_api/mod.rs` | Lite base | B6 | — |
| D | `app/src/plugin/host/native/logging.rs` | Lite base | B6 | — |
| D | `app/src/plugin/host/native/mod.rs` | Downstream | B6 | Conflict |
| D | `app/src/plugin/host/native/plugin.rs` | Lite base | B6 | — |
| D | `app/src/plugin/host/native/plugin_caller.rs` | Lite base | B6 | — |
| D | `app/src/plugin/host/native/plugin_ref.rs` | Lite base | B6 | — |
| D | `app/src/plugin/host/native/runner.rs` | Lite base | B6 | — |
| D | `app/src/plugin/host/native/runners.rs` | Lite base | B6 | — |
| D | `app/src/plugin/host/native/service_impl.rs` | Lite base | B6 | — |
| D | `app/src/plugin/host/wasm/mod.rs` | Lite base | B6 | — |
| D | `app/src/plugin/mod.rs` | Lite base | B6 | — |
| D | `app/src/plugin/service/call_js_function.rs` | Lite base | B6 | — |
| D | `app/src/plugin/service/completions.rs` | Lite base | B6 | — |
| D | `app/src/plugin/service/logging.rs` | Lite base | B6 | — |
| D | `app/src/plugin/service/mod.rs` | Lite base | B6 | — |
| D | `app/src/plugin/service/plugin_host_bootstrap.rs` | Lite base | B6 | — |
| M | `app/src/resource_center/utils.rs` | Downstream | C2 | — |
| M | `app/src/root_view.rs` | Downstream | C7 | — |
| M | `app/src/search/command_palette/launch_config/data_source.rs` | Lite base | B5 | — |
| M | `app/src/search/command_palette/new_session/data_source.rs` | Downstream | B5 | — |
| M | `app/src/search/command_palette/warp_drive/data_source.rs` | Lite base | B5 | — |
| M | `app/src/search/command_search/history/history_data_source.rs` | Lite base | B5 | — |
| M | `app/src/search/command_search/history/history_search_item.rs` | Lite base | B5 | — |
| M | `app/src/search/command_search/history/mod.rs` | Lite base | B5 | — |
| A | `app/src/search/command_search/history/rank.rs` | Lite base | B5 | — |
| A | `app/src/search/command_search/history/rank_tests.rs` | Lite base | B5 | — |
| M | `app/src/search/command_search/view.rs` | Downstream | B5 | — |
| M | `app/src/search/searcher.rs` | Lite base | B5 | — |
| M | `app/src/search/searcher_test.rs` | Downstream | B2, B5, C4, E4, F4 | — |
| M | `app/src/server/telemetry/events.rs` | Downstream | D2, D3, D4 | Conflict |
| M | `app/src/settings/init.rs` | Downstream | C6, C7 | — |
| M | `app/src/settings/input.rs` | Downstream | B2 | — |
| M | `app/src/settings/mod.rs` | Downstream | F3 | — |
| A | `app/src/settings/schema_generation.rs` | Lite base | F3 | — |
| A | `app/src/settings/schema_generation_tests.rs` | Lite base | F3 | — |
| M | `app/src/settings/select.rs` | Lite base | C6 | — |
| M | `app/src/settings_view/about_page.rs` | Downstream | A8 | Conflict |
| M | `app/src/settings_view/ai_page.rs` | Downstream | A6, C5 | — |
| M | `app/src/settings_view/appearance_page.rs` | Downstream | C7 | Conflict |
| M | `app/src/settings_view/code_page.rs` | Downstream | C4 | — |
| M | `app/src/settings_view/features_page.rs` | Downstream | A9, B2, C4, C6, D3 | Conflict |
| M | `app/src/settings_view/main_page.rs` | Downstream | C5 | — |
| M | `app/src/settings_view/mod.rs` | Downstream | A8, B2, C6, C7 | — |
| M | `app/src/settings_view/mod_test.rs` | Downstream | C5 | — |
| M | `app/src/settings_view/privacy_page.rs` | Downstream | C5 | Conflict |
| M | `app/src/settings_view/settings_page.rs` | Downstream | C5 | — |
| M | `app/src/settings_view/warpify_page.rs` | Downstream | C5 | Conflict |
| M | `app/src/tab.rs` | Downstream | C2 | — |
| M | `app/src/tab_tests.rs` | Downstream | C2 | — |
| M | `app/src/terminal/alt_screen/alt_screen_element.rs` | Lite base | C6, D3, D4 | — |
| M | `app/src/terminal/block_list_element.rs` | Downstream | A4, C6, D3, D4 | — |
| M | `app/src/terminal/cli_agent.rs` | Downstream | C6, D1, D2, D3, D4 | Conflict |
| M | `app/src/terminal/cli_agent_sessions/event/v1.rs` | Lite base | D2, F4 | — |
| M | `app/src/terminal/cli_agent_sessions/listener/mod.rs` | Downstream | C6, D2, D3, D4 | Conflict |
| A | `app/src/terminal/cli_agent_sessions/plugin_manager/grok.rs` | Lite base | C6, D3, D4 | — |
| A | `app/src/terminal/cli_agent_sessions/plugin_manager/grok_tests.rs` | Lite base | C6, D3, D4 | — |
| M | `app/src/terminal/cli_agent_sessions/plugin_manager/mod.rs` | Downstream | C6, D2, D3, D4 | Conflict |
| M | `app/src/terminal/cli_agent_sessions/plugin_manager/mod_tests.rs` | Lite base | D4 | — |
| M | `app/src/terminal/cli_agent_tests.rs` | Downstream | C6, D1, D2, D3, D4 | Conflict |
| M | `app/src/terminal/event.rs` | Lite base | B2, B4, E4 | — |
| M | `app/src/terminal/grid_renderer.rs` | Lite base | A6, C5 | — |
| M | `app/src/terminal/input.rs` | Downstream | A2, A5, B2, B4, C2, C6, D3, D4, E4 | — |
| M | `app/src/terminal/input/cli_agent.rs` | Lite base | C6, D3, D4 | — |
| M | `app/src/terminal/input/slash_commands/mod.rs` | Downstream | B3 | — |
| M | `app/src/terminal/input_test.rs` | Lite base | A5, B2, B4, E4, F4 | — |
| M | `app/src/terminal/local_tty/shell.rs` | Downstream | A1, F4 | — |
| M | `app/src/terminal/local_tty/shell_tests.rs` | Downstream | A1, F4 | — |
| M | `app/src/terminal/local_tty/terminal_manager.rs` | Downstream | E4 | — |
| M | `app/src/terminal/mod.rs` | Lite base | C6, D3, D4 | — |
| M | `app/src/terminal/model/ansi/dcs_hooks.rs` | Downstream | B2, B4, E4 | — |
| A | `app/src/terminal/model/ansi/dcs_hooks_tests.rs` | Lite base | B2, E4, F4 | — |
| M | `app/src/terminal/model/ansi/handler.rs` | Downstream | B2, B4, C2 | — |
| M | `app/src/terminal/model/ansi/mod.rs` | Downstream | B2, B4, C2 | — |
| M | `app/src/terminal/model/ansi/mod_test.rs` | Downstream | B2, B4, C2 | Conflict |
| M | `app/src/terminal/model/block.rs` | Downstream | A2, A4, E4 | — |
| M | `app/src/terminal/model/blocks.rs` | Lite base | B4, E4 | — |
| M | `app/src/terminal/model/blocks_test.rs` | Lite base | B2, E4, F4 | — |
| M | `app/src/terminal/model/completions.rs` | Lite base | B2 | — |
| M | `app/src/terminal/model/grid/ansi_handler.rs` | Downstream | A4 | — |
| M | `app/src/terminal/model/grid/grid_handler_test.rs` | Downstream | A4 | — |
| M | `app/src/terminal/model/secrets.rs` | Downstream | A10 | — |
| M | `app/src/terminal/model/secrets_test.rs` | Lite base | A10 | — |
| M | `app/src/terminal/model/session.rs` | Downstream | B3, B4 | — |
| M | `app/src/terminal/model/session/command_executor/in_band_command_executor.rs` | Downstream | B2 | Conflict |
| M | `app/src/terminal/model/session/command_executor/local_command_executor.rs` | Lite base | A3 | — |
| M | `app/src/terminal/model/terminal_model.rs` | Downstream | A6, B2, B4, C2 | — |
| M | `app/src/terminal/model/terminal_model_test.rs` | Downstream | B2, B4, C2 | Conflict |
| M | `app/src/terminal/model_events.rs` | Lite base | B2, B4 | — |
| M | `app/src/terminal/prompt_render_helper.rs` | Downstream | C6, D3, D4 | — |
| M | `app/src/terminal/shared_session/presence_manager.rs` | Lite base | F1 | — |
| M | `app/src/terminal/view.rs` | Downstream | B2, B4, C1, C6, D3, D4, E4 | Conflict |
| M | `app/src/terminal/view/action.rs` | Downstream | B2 | — |
| M | `app/src/terminal/view/open_in_warp.rs` | Downstream | E4 | — |
| M | `app/src/terminal/view/tab_metadata.rs` | Lite base | B2, B4 | — |
| M | `app/src/terminal/view/use_agent_footer/mod.rs` | Downstream | C6, D2, D3, D4, F4 | Conflict |
| M | `app/src/terminal/view/use_agent_footer/mod_test.rs` | Lite base | D2, D4, F4 | — |
| M | `app/src/terminal/view_test.rs` | Downstream | C6, D3 | Conflict |
| M | `app/src/terminal/writeable_pty/command_history.rs` | Lite base | B2 | — |
| M | `app/src/terminal/writeable_pty/pty_controller.rs` | Downstream | A3, B2, B4 | — |
| A | `app/src/terminal/writeable_pty/pty_controller_command_bytes_tests.rs` | Lite base | A3, B2 | — |
| M | `app/src/undo_close/stack.rs` | Downstream | A8, C7 | — |
| M | `app/src/util/bindings.rs` | Lite base | C2 | — |
| M | `app/src/util/bindings_tests.rs` | Lite base | C3 | — |
| M | `app/src/window_settings.rs` | Lite base | C7 | — |
| M | `app/src/workspace/action.rs` | Downstream | B4, C2 | — |
| M | `app/src/workspace/lightbox_view.rs` | Lite base | C7 | — |
| M | `app/src/workspace/mod.rs` | Downstream | C2 | — |
| M | `app/src/workspace/view.rs` | Downstream | A8, B2, B4, C1, C2, C6, C7 | Conflict |
| M | `app/src/workspace/view/tab_grouping.rs` | Downstream | C2 | — |
| M | `app/src/workspace/view/vertical_tabs.rs` | Downstream | B2, B4, C2 | Conflict |
| M | `app/src/workspace/view/vertical_tabs_tests.rs` | Lite base | B2, C2, E4, F4 | — |
| M | `app/src/workspace/view_test.rs` | Downstream | B4, C1, C2, C3, F4 | — |
| M | `crates/ai/src/index/file_outline/mod.rs` | Lite base | E2 | — |
| M | `crates/ai/src/index/file_outline/native.rs` | Lite base | E2 | — |
| M | `crates/ai/src/project_context/model.rs` | Lite base | E2 | — |
| M | `crates/command/Cargo.toml` | Downstream | A7 | — |
| M | `crates/command/src/async.rs` | Lite base | A7 | — |
| M | `crates/command/src/blocking.rs` | Lite base | A7 | — |
| M | `crates/command/src/windows.rs` | Lite base | A7, F4 | — |
| A | `crates/command/src/windows_tests.rs` | Lite base | A7 | — |
| M | `crates/editor/Cargo.toml` | Downstream | E3 | — |
| A | `crates/editor/benches/text_layout_bench.rs` | Lite base | E3 | — |
| M | `crates/editor/src/content/buffer.rs` | Lite base | E3 | — |
| M | `crates/editor/src/content/buffer_test.rs` | Lite base | E3 | — |
| M | `crates/editor/src/content/core.rs` | Lite base | E3 | — |
| M | `crates/editor/src/content/edit.rs` | Lite base | E2, E3 | — |
| M | `crates/editor/src/content/edit_tests.rs` | Lite base | E2, E3 | — |
| M | `crates/editor/src/content/mermaid_diagram_tests.rs` | Lite base | E3 | — |
| M | `crates/editor/src/render/element/empty.rs` | Lite base | E3 | — |
| M | `crates/editor/src/render/element/header.rs` | Lite base | E3 | — |
| M | `crates/editor/src/render/element/ordered_list.rs` | Lite base | E3 | — |
| M | `crates/editor/src/render/element/paragraph.rs` | Lite base | E3 | — |
| M | `crates/editor/src/render/element/placeholder.rs` | Lite base | E3 | — |
| M | `crates/editor/src/render/element/task_list.rs` | Lite base | E3 | — |
| M | `crates/editor/src/render/element/unordered_list.rs` | Lite base | E3 | — |
| M | `crates/editor/src/render/layout.rs` | Lite base | E3 | — |
| A | `crates/editor/src/render/layout_tests.rs` | Lite base | E2, E3 | — |
| M | `crates/editor/src/render/model/mod.rs` | Lite base | C3, E3 | — |
| M | `crates/editor/src/render/model/offset_map_tests.rs` | Lite base | E3 | — |
| M | `crates/editor/src/render/model/viewport.rs` | Lite base | C3 | — |
| M | `crates/editor/src/render/model/viewport_tests.rs` | Lite base | C3 | — |
| M | `crates/input_classifier/Cargo.toml` | Downstream | F1 | Conflict |
| M | `crates/input_classifier/src/util.rs` | Downstream | D2 | Conflict |
| M | `crates/ipc/src/lib.rs` | Lite base | B6 | — |
| M | `crates/node_runtime/Cargo.toml` | Downstream | F1 | — |
| M | `crates/node_runtime/src/lib.rs` | Lite base | F1 | — |
| M | `crates/repo_metadata/Cargo.toml` | Downstream | E2 | — |
| M | `crates/repo_metadata/src/entry.rs` | Lite base | E2 | — |
| M | `crates/repo_metadata/src/entry_test.rs` | Lite base | E2, E3 | — |
| M | `crates/repo_metadata/src/file_tree_store.rs` | Lite base | E2 | — |
| M | `crates/repo_metadata/src/file_tree_store/file_tree_state.rs` | Lite base | E2 | — |
| A | `crates/repo_metadata/src/gitignore_cache.rs` | Lite base | E2 | — |
| A | `crates/repo_metadata/src/gitignore_cache_tests.rs` | Lite base | E2 | — |
| M | `crates/repo_metadata/src/lib.rs` | Lite base | E2 | — |
| M | `crates/repo_metadata/src/local_model.rs` | Lite base | E2 | — |
| M | `crates/repo_metadata/src/local_model_test.rs` | Lite base | E2, E3 | — |
| M | `crates/repo_metadata/src/repository.rs` | Lite base | E2 | — |
| M | `crates/settings/src/lib.rs` | Downstream | E5 | Conflict |
| M | `crates/settings/src/macros.rs` | Downstream | E5 | — |
| M | `crates/settings/src/manager.rs` | Lite base | E5 | — |
| A | `crates/settings/src/persistence.rs` | Lite base | E5, F4 | — |
| A | `crates/settings/src/registration.rs` | Lite base | B2, E2, E5 | — |
| M | `crates/ui_components/src/lightbox.rs` | Downstream | C7 | — |
| A | `crates/ui_components/src/lightbox/viewport.rs` | Lite base | C7 | — |
| A | `crates/ui_components/src/lightbox/viewport_tests.rs` | Lite base | C7, F4 | — |
| A | `crates/vim/src/text_objects/line.rs` | Lite base | C4 | — |
| A | `crates/vim/src/text_objects/line_tests.rs` | Lite base | C4 | — |
| M | `crates/vim/src/text_objects/mod.rs` | Lite base | C4 | — |
| M | `crates/vim/src/vim.rs` | Lite base | C4 | — |
| M | `crates/vim/src/vim_tests.rs` | Lite base | C4 | — |
| M | `crates/warp_cli/Cargo.toml` | Lite base | B6 | — |
| M | `crates/warp_cli/src/lib.rs` | Downstream | B6, F3 | — |
| M | `crates/warp_completer/Cargo.toml` | Downstream | B6 | — |
| M | `crates/warp_completer/src/completer/context/mod.rs` | Lite base | B6 | — |
| D | `crates/warp_completer/src/completer/context/v2.rs` | Lite base | B6 | — |
| M | `crates/warp_completer/src/completer/describe.rs` | Lite base | B6 | — |
| M | `crates/warp_completer/src/completer/engine/argument/legacy.rs` | Lite base | B1 | — |
| M | `crates/warp_completer/src/completer/engine/argument/mod.rs` | Lite base | B6 | — |
| D | `crates/warp_completer/src/completer/engine/argument/v2.rs` | Lite base | B6 | — |
| M | `crates/warp_completer/src/completer/engine/command.rs` | Lite base | B6 | — |
| M | `crates/warp_completer/src/completer/engine/flag/mod.rs` | Lite base | B6 | — |
| D | `crates/warp_completer/src/completer/engine/flag/v2.rs` | Lite base | B6 | — |
| M | `crates/warp_completer/src/completer/engine/mod.rs` | Lite base | B1, B6 | — |
| M | `crates/warp_completer/src/completer/engine/path.rs` | Lite base | B3 | — |
| M | `crates/warp_completer/src/completer/engine/path_test.rs` | Lite base | B2, B3 | — |
| M | `crates/warp_completer/src/completer/engine/test.rs` | Lite base | B1 | — |
| D | `crates/warp_completer/src/completer/engine/v2.rs` | Lite base | B6 | — |
| M | `crates/warp_completer/src/completer/matchers.rs` | Lite base | B2 | — |
| M | `crates/warp_completer/src/completer/matchers_test.rs` | Lite base | B2 | — |
| M | `crates/warp_completer/src/completer/mod.rs` | Lite base | B6 | — |
| M | `crates/warp_completer/src/completer/suggest/alias.rs` | Lite base | B6 | — |
| M | `crates/warp_completer/src/completer/suggest/alias_test.rs` | Lite base | B6 | — |
| M | `crates/warp_completer/src/completer/suggest/mod.rs` | Lite base | B6, E4 | — |
| M | `crates/warp_completer/src/completer/suggest/priority/mod.rs` | Lite base | B6 | — |
| D | `crates/warp_completer/src/completer/suggest/priority/v2.rs` | Lite base | B6 | — |
| M | `crates/warp_completer/src/completer/suggest/test.rs` | Lite base | B1, B6 | — |
| D | `crates/warp_completer/src/completer/suggest/v2.rs` | Lite base | B6 | — |
| M | `crates/warp_completer/src/completer/testing/mod.rs` | Lite base | B2, B4, B6, C2 | — |
| D | `crates/warp_completer/src/completer/testing/v2.rs` | Lite base | B6 | — |
| M | `crates/warp_completer/src/meta.rs` | Lite base | A3, B2 | — |
| M | `crates/warp_completer/src/meta_test.rs` | Lite base | A3, B2 | — |
| M | `crates/warp_completer/src/parsers/hir/mod.rs` | Lite base | B1 | — |
| M | `crates/warp_completer/src/parsers/legacy.rs` | Lite base | B1 | — |
| M | `crates/warp_completer/src/parsers/mod.rs` | Lite base | B6 | — |
| M | `crates/warp_completer/src/parsers/test.rs` | Lite base | B1, B6 | — |
| D | `crates/warp_completer/src/parsers/v2.rs` | Lite base | B6 | — |
| A | `crates/warp_completer/src/signatures/legacy/miss_cache.rs` | Lite base | B1, E2 | — |
| A | `crates/warp_completer/src/signatures/legacy/miss_cache_tests.rs` | Lite base | B1 | — |
| M | `crates/warp_completer/src/signatures/legacy/mod.rs` | Lite base | B1 | — |
| M | `crates/warp_completer/src/signatures/legacy/registry.rs` | Lite base | B1 | — |
| M | `crates/warp_completer/src/signatures/legacy/registry_test.rs` | Lite base | B1, C6 | — |
| M | `crates/warp_completer/src/signatures/mod.rs` | Lite base | B6 | — |
| M | `crates/warp_completer/src/signatures/testing/legacy.rs` | Lite base | B1, B6 | — |
| M | `crates/warp_completer/src/signatures/testing/mod.rs` | Lite base | B6 | — |
| D | `crates/warp_completer/src/signatures/testing/v2.rs` | Lite base | B6 | — |
| D | `crates/warp_completer/src/signatures/v2/js.rs` | Lite base | B6 | — |
| D | `crates/warp_completer/src/signatures/v2/lookup.rs` | Lite base | B6 | — |
| D | `crates/warp_completer/src/signatures/v2/lookup_test.rs` | Lite base | B6 | — |
| D | `crates/warp_completer/src/signatures/v2/mod.rs` | Lite base | B6 | — |
| D | `crates/warp_completer/src/signatures/v2/registry.rs` | Lite base | B6 | — |
| D | `crates/warp_completer/src/signatures/v2/registry_test.rs` | Lite base | B6 | — |
| D | `crates/warp_completer/src/signatures/v2/signatures_test.rs` | Lite base | B6 | — |
| M | `crates/warp_core/src/ui/icons.rs` | Downstream | D2, D3, D4 | Conflict |
| M | `crates/warp_features/src/lib.rs` | Lite base | A6, B2, B4, B5, C7 | — |
| M | `crates/warp_logging/Cargo.toml` | Lite base | F1 | — |
| M | `crates/warp_terminal/src/model/grid/cell.rs` | Lite base | A4 | — |
| M | `crates/warp_terminal/src/model/grid/cell_test.rs` | Lite base | A4 | — |
| M | `crates/warp_terminal/src/model/grid/flat_storage/row_iterator.rs` | Lite base | A4 | — |
| M | `crates/warp_terminal/src/model/grid/flat_storage/testing.rs` | Lite base | A4 | — |
| M | `crates/warp_terminal/src/shell/mod.rs` | Downstream | B2, B4, C2 | — |
| M | `crates/warp_util/Cargo.toml` | Lite base | E4 | — |
| A | `crates/warp_util/src/lazy.rs` | Lite base | E4 | — |
| A | `crates/warp_util/src/lazy_tests.rs` | Lite base | E4 | — |
| M | `crates/warp_util/src/lib.rs` | Lite base | E4 | — |
| M | `crates/warp_util/src/path.rs` | Lite base | B3 | — |
| M | `crates/warp_util/src/path_test.rs` | Lite base | B3 | — |
| M | `crates/warpui/Cargo.toml` | Lite base | E6 | — |
| M | `crates/warpui/src/platform/headless/windowing.rs` | Lite base | C7 | — |
| M | `crates/warpui/src/platform/mac/clipboard.rs` | Lite base | C7 | — |
| M | `crates/warpui/src/platform/mac/clipboard_tests.rs` | Lite base | C7 | — |
| M | `crates/warpui/src/platform/mac/window.rs` | Downstream | C7 | — |
| M | `crates/warpui/src/rendering/wgpu/renderer.rs` | Downstream | A7 | — |
| M | `crates/warpui/src/windowing/winit/window.rs` | Lite base | C7 | — |
| M | `crates/warpui/src/windowing/winit/windows/clipboard_tests.rs` | Lite base | F4 | — |
| M | `crates/warpui_core/src/core/app.rs` | Downstream | E5, E6 | — |
| M | `crates/warpui_core/src/core/mod.rs` | Lite base | E5 | — |
| M | `crates/warpui_core/src/core/model/context.rs` | Lite base | E5, F4 | — |
| A | `crates/warpui_core/src/core/spawn.rs` | Lite base | E5, F4 | — |
| M | `crates/warpui_core/src/core/view/context.rs` | Lite base | E5, F4 | — |
| M | `crates/warpui_core/src/elements/event_handler.rs` | Lite base | C6 | — |
| M | `crates/warpui_core/src/elements/event_handler_test.rs` | Lite base | C6 | — |
| M | `crates/warpui_core/src/elements/flex/mod.rs` | Lite base | E6 | — |
| M | `crates/warpui_core/src/elements/formatted_text_element.rs` | Lite base | E1 | — |
| M | `crates/warpui_core/src/elements/formatted_text_element_tests.rs` | Lite base | E1 | — |
| M | `crates/warpui_core/src/fonts.rs` | Lite base | E1 | — |
| M | `crates/warpui_core/src/fonts/external_fallback.rs` | Lite base | E3 | — |
| M | `crates/warpui_core/src/fonts/text_layout_system.rs` | Lite base | E3 | — |
| M | `crates/warpui_core/src/fonts_test.rs` | Lite base | E1 | — |
| M | `crates/warpui_core/src/platform/mod.rs` | Lite base | C7 | — |
| M | `crates/warpui_core/src/platform/test/delegate.rs` | Lite base | C7 | — |
| M | `crates/warpui_core/src/text_layout.rs` | Lite base | E3 | — |
| M | `crates/warpui_core/src/text_layout_test.rs` | Lite base | E3 | — |
| M | `crates/warpui_core/src/windowing/state.rs` | Lite base | C7 | — |
| A | `docs/releases/v0.5.10-lite.md` | Lite base | F5 | — |
| A | `docs/releases/v0.5.9-lite.md` | Lite base | F5 | — |
| A | `docs/upstream-sync/2026-10-02-commits.json` | Lite base | F5 | — |
| A | `docs/upstream-sync/2026-10-02-validation.json` | Lite base | F5 | — |
| A | `docs/upstream-sync/2026-10-03-followup.json` | Lite base | F5 | — |
| A | `docs/upstream-sync/2026-10-03-validation.json` | Lite base | F5 | — |
| A | `docs/upstream-sync/2026-12-06-commits.json` | Lite base | F5 | — |
| M | `rust-toolchain.toml` | Lite base | F1, F3 | — |
| M | `script/build-warp-lite-app.sh` | Downstream | F5 | Conflict |
| M | `script/lint_powershell` | Lite base | A3, F3 | — |
| A | `script/lint_shellcheck` | Lite base | F3 | — |
| M | `script/linux/install_test_deps` | Lite base | F3 | — |
| M | `script/macos/bootstrap` | Lite base | F3 | — |
| M | `script/prepare_bundled_resources` | Downstream | F3 | — |
| M | `script/presubmit` | Lite base | F3 | — |
| M | `script/windows/bundle.ps1` | Downstream | A3, F3 | — |
| M | `script/windows/install_build_deps.ps1` | Lite base | A3, F3 | — |
| A | `specs/GH11368/product.md` | Lite base | D2 | — |
| A | `specs/GH11368/tech.md` | Lite base | D2 | — |
| A | `specs/GH13147/product.md` | Lite base | D2 | — |
| A | `specs/GH13147/tech.md` | Lite base | D2 | — |
| A | `specs/GH15768/PRODUCT.md` | Lite base | D4 | — |
| A | `specs/GH15768/TECH.md` | Lite base | D4 | — |
| A | `specs/GH15768/warp-hooks-sample.md` | Lite base | D4 | — |

## Appendix 3. External dependency version/pin changes

The comparison below covers all 119 external package names whose locked version sets or git object pins changed between Lite tags. Versions present in the lockfile are potential edges. Audit reachable features and platform targets before selecting an upgrade. F1–F3 describe the implementation gates, including MCP which was not upgraded in the Lite interval. Manifest/default-feature changes, such as the Rustls provider, are covered in F1.

| Package | Lite 0.5.7 | Lite 0.5.10 | Warpai baseline |
| --- | --- | --- | --- |
| `aes` | `0.8.4` | `0.8.4`, `0.9.4` | `0.8.4` |
| `ahash` | `0.7.8`, `0.8.11` | `0.8.11` | `0.7.8`, `0.8.11` |
| `anyhow` | `1.0.79` | `1.0.103` | `1.0.79` |
| `aws-lc-rs` | `1.16.2` | `1.18.1` | `1.16.2` |
| `aws-lc-sys` | `0.39.1` | `0.45.0` | `0.39.1` |
| `base64` | `0.13.1`, `0.21.7`, `0.22.1` | `0.13.1`, `0.22.1` | `0.13.1`, `0.21.7`, `0.22.1` |
| `bitvec` | `1.0.1` | — | `1.0.1` |
| `block-buffer` | `0.10.4` | `0.10.4`, `0.12.1` | `0.10.4` |
| `bytecheck` | `0.6.12` | `0.8.3` | `0.6.12` |
| `bytecheck_derive` | `0.6.12` | `0.8.3` | `0.6.12` |
| `bzip2` | `0.5.2` | — | `0.5.2` |
| `bzip2-sys` | `0.1.13+1.0.8` | — | `0.1.13+1.0.8` |
| `calloop` | `0.12.3` | `0.13.0` | `0.12.3` |
| `calloop-wayland-source` | `0.2.0` | `0.3.0` | `0.2.0` |
| `candle-core` | `0.9.2` | `0.11.1` | `0.9.2` |
| `candle-nn` | `0.9.2` | `0.11.1` | `0.9.2` |
| `candle-onnx` | `0.9.2` | `0.11.1` | `0.9.2` |
| `cfg_aliases` | `0.1.1`, `0.2.1` | `0.1.1`, `0.2.2` | `0.1.1`, `0.2.1` |
| `cipher` | `0.4.4` | `0.4.4`, `0.5.2` | `0.4.4` |
| `cmov` | — | `0.5.4` | — |
| `const-oid` | `0.9.6` | `0.10.3`, `0.9.6` | `0.9.6` |
| `constant_time_eq` | `0.3.1` | `0.6.2` | `0.3.1` |
| `cosmic-text` | `0.12.0@15198beba692` | `0.12.0@a7c7b7149754` | `0.12.0@15198beba692` |
| `counter` | `0.5.7`, `0.6.0` | `0.6.0` | `0.5.7`, `0.6.0` |
| `cpubits` | — | `0.1.1` | — |
| `cpufeatures` | `0.2.9` | `0.2.9`, `0.3.1` | `0.2.9` |
| `crossbeam-epoch` | `0.9.15` | `0.9.20` | `0.9.15` |
| `crypto-common` | `0.1.6` | `0.1.6`, `0.2.2` | `0.1.6` |
| `ctutils` | — | `0.4.8` | — |
| `cynic` | `3.8.0` | `3.13.0` | `3.8.0` |
| `cynic-codegen` | `3.8.0` | `3.13.0` | `3.8.0` |
| `cynic-parser` | `0.4.5` | `0.11.0` | `0.4.5` |
| `cynic-proc-macros` | `3.8.0` | `3.13.0` | `3.8.0` |
| `daachorse` | — | `3.0.3` | — |
| `derive_arbitrary` | `1.4.1` | — | `1.4.1` |
| `digest` | `0.10.7` | `0.10.7`, `0.11.3` | `0.10.7` |
| `dpi` | `0.1.1@7ef01853ae3f` | `0.1.1@14db95a68638` | `0.1.1@7ef01853ae3f` |
| `event-listener` | `5.4.0` | `5.4.2` | `5.4.0` |
| `float8` | `0.6.0` | `0.7.0` | `0.6.0` |
| `form_urlencoded` | `1.2.1` | `1.2.3` | `1.2.1` |
| `funty` | `2.0.0` | — | `2.0.0` |
| `getrandom` | `0.2.16`, `0.3.4` | `0.2.16`, `0.3.4`, `0.4.3` | `0.2.16`, `0.3.4` |
| `h2` | `0.3.27`, `0.4.15` | `0.3.27`, `0.4.16` | `0.3.27`, `0.4.15` |
| `hashbrown` | `0.12.3`, `0.14.1`, `0.15.2`, `0.16.0` | `0.12.3`, `0.14.1`, `0.15.2`, `0.16.0`, `0.17.2` | `0.12.3`, `0.14.1`, `0.15.2`, `0.16.0` |
| `hmac` | `0.12.1` | `0.12.1`, `0.13.0` | `0.12.1` |
| `hybrid-array` | — | `0.4.10` | — |
| `idna` | `1.0.3` | `1.1.0` | `1.0.3` |
| `inout` | `0.1.4` | `0.1.4`, `0.2.6` | `0.1.4` |
| `io-uring` | `0.7.9` | — | `0.7.9` |
| `lalrpop-util` | `0.20.2` | `0.22.0` | `0.20.2` |
| `libc` | `0.2.180` | `0.2.191` | `0.2.180` |
| `libz-rs-sys` | — | `0.5.5` | — |
| `libz-sys` | `1.1.25` | `1.1.33` | `1.1.25` |
| `line-wrap` | `0.1.1` | — | `0.1.1` |
| `linux-raw-sys` | `0.11.0`, `0.4.15` | `0.12.1`, `0.4.15` | `0.11.0`, `0.4.15` |
| `lzma-rs` | `0.3.0` | — | `0.3.0` |
| `lzma-rust2` | — | `0.25.0` | — |
| `lzma-sys` | `0.1.20` | — | `0.1.20` |
| `memmap2` | `0.8.0`, `0.9.7` | `0.9.11` | `0.8.0`, `0.9.7` |
| `mio` | `1.1.1` | `1.2.0` | `1.1.1` |
| `munge` | — | `0.4.7` | — |
| `munge_macro` | — | `0.4.7` | — |
| `pbkdf2` | `0.12.2` | `0.13.0` | `0.12.2` |
| `percent-encoding` | `2.3.1` | `2.3.2` | `2.3.1` |
| `plist` | `1.5.1` | `1.10.0` | `1.5.1` |
| `ppmd-rust` | — | `1.5.2` | — |
| `ptr_meta` | `0.1.4` | `0.3.2` | `0.1.4` |
| `ptr_meta_derive` | `0.1.4` | `0.3.2` | `0.1.4` |
| `quick-xml` | `0.30.0`, `0.37.4` | `0.37.4`, `0.41.0` | `0.30.0`, `0.37.4` |
| `r-efi` | `5.2.0` | `5.2.0`, `6.0.0` | `5.2.0` |
| `radium` | `0.7.0` | — | `0.7.0` |
| `rancor` | — | `0.1.3` | — |
| `rand` | `0.8.5`, `0.9.1` | `0.8.8`, `0.9.1` | `0.8.5`, `0.9.1` |
| `rend` | `0.4.2` | `0.5.4` | `0.4.2` |
| `rkyv` | `0.7.46` | `0.8.17` | `0.7.46` |
| `rkyv_derive` | `0.7.46` | `0.8.17` | `0.7.46` |
| `rquickjs` | `0.3.1` | — | `0.3.1` |
| `rquickjs-core` | `0.3.1` | — | `0.3.1` |
| `rquickjs-sys` | `0.3.1` | — | `0.3.1` |
| `rust_decimal` | `1.35.0` | `1.43.0` | `1.35.0` |
| `rustix` | `0.38.44`, `1.1.2` | `0.38.44`, `1.1.6` | `0.38.44`, `1.1.2` |
| `rustls` | `0.21.12`, `0.23.39` | `0.21.12`, `0.23.46` | `0.21.12`, `0.23.39` |
| `rustls-webpki` | `0.101.7`, `0.103.13` | `0.101.7`, `0.103.16` | `0.101.7`, `0.103.13` |
| `safemem` | `0.3.3` | — | `0.3.3` |
| `safetensors` | `0.7.0` | `0.8.0` | `0.7.0` |
| `sctk-adwaita` | `0.9.0` | `0.10.1` | `0.9.0` |
| `seahash` | `4.1.0` | — | `4.1.0` |
| `sha1` | `0.10.6` | `0.10.6`, `0.11.0` | `0.10.6` |
| `sha2` | `0.10.9` | `0.10.9`, `0.11.3` | `0.10.9` |
| `smithay-client-toolkit` | `0.18.1` | `0.19.2` | `0.18.1` |
| `socket2` | `0.5.10`, `0.6.0` | `0.5.10`, `0.6.3` | `0.5.10`, `0.6.0` |
| `symbolic-common` | `12.6.0` | `12.17.3` | `12.6.0` |
| `syn` | `1.0.109`, `2.0.117` | `1.0.109`, `2.0.117`, `3.0.10` | `1.0.109`, `2.0.117` |
| `tap` | `1.0.1` | — | `1.0.1` |
| `tokenizers` | `0.21.4` | `0.21.4`, `0.23.2` | `0.21.4` |
| `tokio` | `1.47.1` | `1.51.6` | `1.47.1` |
| `tokio-macros` | `2.5.0` | `2.7.0` | `2.5.0` |
| `typed-path` | `0.10.0`, `0.12.2` | `0.10.0`, `0.13.0` | `0.10.0`, `0.12.2` |
| `url` | `2.5.4` | `2.5.9` | `2.5.4` |
| `warp-command-signatures` | `0.0.0@d79e09c43b64` | `0.0.0@48fd7aa5b7b4` | `0.0.0@d79e09c43b64` |
| `warp-completion-metadata` | `0.0.0@d79e09c43b64` | `0.0.0@48fd7aa5b7b4` | `0.0.0@d79e09c43b64` |
| `wayland-protocols` | `0.31.0`, `0.32.9` | `0.32.9` | `0.31.0`, `0.32.9` |
| `wayland-protocols-plasma` | `0.2.0` | `0.3.9` | `0.2.0` |
| `wayland-protocols-wlr` | `0.2.0`, `0.3.9` | `0.3.9` | `0.2.0`, `0.3.9` |
| `wayland-scanner` | `0.31.7` | `0.31.11` | `0.31.7` |
| `webpki-root-certs` | `0.26.11`, `1.0.1` | `0.26.11`, `1.0.10` | `0.26.11`, `1.0.1` |
| `webpki-roots` | `0.26.11`, `1.0.1` | `0.26.11`, `1.0.10` | `0.26.11`, `1.0.1` |
| `winit` | `0.30.1@7ef01853ae3f` | `0.30.13@14db95a68638` | `0.30.1@7ef01853ae3f` |
| `wyz` | `0.5.1` | — | `0.5.1` |
| `xz2` | `0.1.7` | — | `0.1.7` |
| `zerocopy` | `0.7.32` | `0.7.32`, `0.8.66` | `0.7.32` |
| `zerocopy-derive` | `0.7.32` | `0.7.32`, `0.8.66` | `0.7.32` |
| `zeroize` | `1.8.2` | `1.9.2` | `1.8.2` |
| `zeroize_derive` | `1.4.3` | `1.5.0` | `1.4.3` |
| `zip` | `2.4.2`, `7.2.0` | `9.8.1` | `2.4.2`, `7.2.0` |
| `zlib-rs` | — | `0.5.5` | — |
| `zstd` | `0.13.3` | `0.13.4`, `0.14.4` | `0.13.3` |
| `zstd-safe` | `7.2.4` | `7.4.0`, `8.3.0` | `7.2.4` |
| `zstd-sys` | `2.0.15+zstd.1.5.7` | `2.1.3+zstd.1.5.7` | `2.0.15+zstd.1.5.7` |
