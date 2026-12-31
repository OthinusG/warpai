#!/usr/bin/env bash
# Run inside an isolated CI guest. No vendor account or personal profile.
set -euo pipefail
companion=$1
route=$2
case "$route" in
    ssh) other=wsl ;;
    wsl) other=ssh ;;
    *) exit 2 ;;
esac
export HOME
HOME=$(mktemp -d)
trap 'rm -rf -- "$HOME"' EXIT
cd "$HOME"
export PATH="$HOME:$PATH"
cat > goose <<'AGENT'
#!/usr/bin/env bash
set -euo pipefail
test "$1" = 'preserved argument'
test "$WARPAI_JOURNAL_GUEST" = "$2"
hook() { "$WARPAI_JOURNAL_BIN" journal hook; }
printf '%s\n' '{"event":"UserPromptSubmit","session_id":"guest","message":"fixture question"}' | hook
for attempt in 1 2; do
    printf '%s\n' '{"event":"Stop","session_id":"guest","last_assistant_message":"guest visible answer","tool_input":"excluded detail"}' | hook
done
AGENT
chmod +x goose
"$companion" journal enable
"$companion" journal status | grep -Fx "journal_v1 $route enabled"
"$companion" journal run goose 'preserved argument' "$route"
root="$HOME/.config/warpai/library"
test ! -e "$root/$other"
test ! -e "$root/Journal"
files=("$root/$route"/Journal/*/*/goose_*.md)
test "${#files[@]}" -eq 1
test "$(grep -Fc 'guest visible answer' "${files[0]}")" = 1
grep -Fq 'fixture question' "${files[0]}"
if grep -Fq 'excluded detail' "${files[0]}"; then exit 1; fi
"$companion" journal disable
if "$companion" journal run goose 'preserved argument' "$route"; then exit 1; fi
"$companion" journal status | grep -Fx "journal_v1 $route disabled"
