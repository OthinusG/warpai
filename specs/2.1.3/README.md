# Process display and remote detach

Prefer an explicit rename, then the Agent alias, then the program or short ID.
Hide runtime names for Agents. Test renamed and plain jobs.

On Linux SSH and WSL, only an authorized detach response for a retained hosted
workload may include optional TerminalState field 25 (detached_shell_directory).
Read the PTY leader's cwd. After explicit detach, release the writer and restore
the terminal before restarting the hosted shell there. Never interpolate paths
into commands. Preserve exit, EOF, nested resume and legacy peer behavior.
Verify with a disposable SSH PTY, retained workload identity, directory checks,
and the Companion and desktop CI suites including WSL.

## Windows verification plan

Run 52451678273 exposed a Unix-only executable in the shell inheritance test.
Use an installed native shell on each runner, keep the launch-data equality
assertion and rerun both workflows with native capture and WSL enabled.

## Public distribution and product copy

Verify the tagged commit, all asset digests and both Linux manifests before
publication. Match every installer link and the Homebrew DMG hash to Latest.
Use the existing homepage card, documentation layout and bilingual navigation
for About Warpai. Check the live Stars count and fallback, build with the
production base URL, and verify both languages on wide and narrow screens.
Keep product copy focused on workflows and preserve remote installation cautions.
