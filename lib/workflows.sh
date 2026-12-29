# agent workflows: list the opt-in workflows without reading them. Sourced by bin/agent, which holds the shared helpers and limits.

case ${1-} in
    "" | list) [ $# -le 1 ] || { echo "usage: agent workflows [list]" >&2; exit 2; } ;;
    *) echo "usage: agent workflows [list]" >&2; exit 2 ;;
esac
wf_dir=$(CDPATH= cd "$root" && pwd)/workflows
if [ ! -d "$wf_dir" ]; then
    echo "agent: workflows directory not found: $wf_dir" >&2
    exit 1
fi
found=0
for wf in "$wf_dir"/*.md; do
    [ -f "$wf" ] || continue
    found=1
    base=${wf##*/}
    name=${base%.md}
    title=$(LC_ALL=C awk '
        NR <= 20 && /^#[[:space:]]+/ {
            sub(/^#[[:space:]]+/, "")
            print
            exit
        }
    ' "$wf")
    printf '%s: %s (%s)\n' "$name" "${title:-$name}" "$wf"
done
[ "$found" -eq 1 ] || echo "agent: no workflows found in $wf_dir" >&2
exit 0
