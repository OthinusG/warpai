#!/usr/bin/env bash
# Invoked as the native executable of a bound Claude terminal in disposable CI.
set -euo pipefail
test "$1" = --settings
test "$3" = --mcp-config
test "$5" = "$WARPAI_JOURNAL_GUEST"
test "$WARPAI_JOURNAL_PROVIDER" = claude
test -n "$WARPAI_JOURNAL_RUN"
hook() { "$WARPAI_JOURNAL_BIN" journal hook; }
printf '%s\n' '{"hook_event_name":"UserPromptSubmit","session_id":"bound","prompt_id":"1","prompt":"bound fixture question"}' | hook
printf '%s\n' '{"hook_event_name":"Stop","session_id":"bound","prompt_id":"1","stop_hook_active":false,"last_assistant_message":"verified guest reply"}' | hook
grep -Fq 'verified guest reply' "$HOME/.config/warpai/library/$5"/Journal/*/*/claude_*.md
"$WARPAI_JOURNAL_BIN" journal disable
echo WARPAI_GUEST_CAPTURE_OK
