# Command Code, Pi, OpenCode and Hermes

## Product and acceptance

Recognize interactive sessions, display the product icon in the existing tab and
status surfaces, and route working, approval, input and settled states through
the same native observer and notification mailbox as Qoder. Exclude management,
batch and protocol stdin from peer delivery. Reserve cmd for the Windows shell
on Windows. Prefer commandcode as the portable launcher.

Use the existing opt-in MCP setup, account-scoped bridge and ownership checks.
Verify install, conflict preservation and removal in disposable homes. Pi needs
a version with native MCP. Avoid invoking old Pi with an unrecognized positional
prompt. Use real help contracts before starting management commands.

Use the configured Hermes provider's read-only usage JSON for account windows.
Keep OpenCode Go and Zen accounts distinct. Do not substitute context fill,
token costs, or invented balances for missing account quota. Do not start model
turns, sign in, or read credentials for discovery or tests.

## Tasks and checks

1. Wire detection, shell classification, branding and safe prompt routing.
2. Test native state transitions and MCP discovery using isolated fixtures.
3. Verify quota parsing, unavailable cases, default and warp_platform builds.
4. Exercise installed CLIs without model calls. Check native UI if available.

## macOS verification

Run `cargo test --locked -p warp-agent-bus --test installed_cli_probe -- --ignored --nocapture`
with all four clients on PATH. The test creates a disposable home, starts a
local broker, configures each client and removes the owned entry.

- Pi 1.12.0 and Hermes (1.0.6 source with MCP extras) listed warp_agent_list.
- OpenCode 1.19.6 reported a connected Warpai server.
- Command Code 1.100.3 reported the registered bridge and MCP arguments.
  This checks configuration only. Authenticated tool calls remain untested.

No provider sign-in or model turn is required. Rebuild the guest Companion
for the remote setup changes. Windows and Linux GUI checks remain open.

## Monochrome icon contrast

Use theme text contrast for standalone Qoder, Qoder CN and Command Code marks
in vertical tabs. Use dark Qoder marks inside white badges in both themes.
Check both aliases against their badge fill and preview at tab size.

For the lower-left CLI toolbar, use the actual terminal background, including
alternate screens. For collaboration rows and usage, use the panel background.
Choose black or white for Qoder marks and preserve other agents' existing fills.
Verify both launchers with light and dark fixtures at 16 px.
