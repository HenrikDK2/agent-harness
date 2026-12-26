#!/bin/sh
# Every check and every OpenCode case. Installs its tools once, outside the checkout.
# sh tests/all.sh [checks|cases]   Needs network on the first run, then none.
set -eu
cd "$(dirname "$0")/.."
tools=${AGENT_TEST_TOOLS:-${XDG_CACHE_HOME:-$HOME/.cache}/agent-harness-tests}
mkdir -p "$tools"
[ -x "$tools/venv/bin/python3" ] || python3 -m venv "$tools/venv"
"$tools/venv/bin/python3" -c 'import tree_sitter, tree_sitter_rust' 2>/dev/null ||
    "$tools/venv/bin/python3" -m pip install -q -r bin/retrieval/requirements.txt
[ -x "$tools/node_modules/.bin/opencode" ] || npm install --silent --prefix "$tools" @opencode/cli@2.5.1
PATH=$tools/venv/bin:$tools/node_modules/.bin:$PATH
export PATH
mode=${1:-all}
case $mode in
    all|checks|cases) ;;
    *) echo "usage: sh tests/all.sh [checks|cases]" >&2; exit 2 ;;
esac
if [ "$mode" = all ] || [ "$mode" = checks ]; then
    bin/check-harness
fi
[ "$mode" = all ] || [ "$mode" = cases ] || exit 0
out=$(mktemp -d "${TMPDIR:-/tmp}/cases.XXXXXX")
trap 'rm -rf "$out"' EXIT
export out
printf '%s\n' late warm "mixed --paired --batch" "excerpts --paired --batch" keepwarm boundary resume ranges \
    reopen-clean reopen reopen-fork reopen-compact compact-warm compact-auto compact-fail reads nudge tools guard \
    compact threshold dirty later storm hidden writes syntax background host-limit |
    xargs -P 4 -L1 sh -c 'c=$1; shift; timeout 100 python3 tests/surface.py --cache "$@" "$c" >"$out/$c.txt" 2>&1; echo $? >"$out/$c.rc"' _
bad=0
for rc in "$out"/*.rc; do
    [ "$(cat "$rc")" = 0 ] || { bad=$((bad+1)); echo "FAIL $(basename "$rc" .rc): ${rc%.rc}.txt"; }
done
echo "$(ls "$out"/*.rc | wc -l) OpenCode cases, $bad failed"
[ "$bad" = 0 ]
