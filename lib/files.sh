# agent files: a bounded file list. Sourced by bin/agent, which holds the shared helpers and limits.

globs=''
no_ignore=0
set -- "$@" --
paths_done=0
while [ $# -gt 0 ]; do
    arg=$1
    shift
    if [ "$paths_done" -eq 0 ] && [ "$arg" = "--" ]; then
        paths_done=1
        break
    fi
    case $arg in
        -u|--no-ignore)
            no_ignore=1
            ;;
        -g|--glob)
            [ $# -gt 0 ] || { echo "agent files: missing argument for $arg" >&2; exit 2; }
            quote_word "$1"
            globs="$globs $quoted"
            shift
            ;;
        -g*)
            quote_word "${arg#-g}"
            globs="$globs $quoted"
            ;;
        --glob=*)
            quote_word "${arg#--glob=}"
            globs="$globs $quoted"
            ;;
        *)
            set -- "$@" "$arg"
            ;;
    esac
done
if [ $# -eq 0 ]; then
    set -- .
fi
# Allow explicitly named paths under target/, node_modules/, or __pycache__/ without needing -u.
skip_target=1
skip_node=1
skip_pycache=1
for p in "$@"; do
    case "/$p/" in
        */target/*) skip_target=0; no_ignore=1 ;;
    esac
    case "/$p/" in
        */node_modules/*) skip_node=0; no_ignore=1 ;;
    esac
    case "/$p/" in
        */__pycache__/*) skip_pycache=0; no_ignore=1 ;;
    esac
done
if [ "$no_ignore" -eq 1 ]; then
    rg_ignore_opts="--no-ignore"
else
    rg_ignore_opts=""
fi
if command -v rg >/dev/null 2>&1; then
    rg_excl="--glob '!.git/'"
    if [ "$no_ignore" -eq 0 ]; then
        [ "$skip_pycache" -eq 1 ] && rg_excl="$rg_excl --glob '!__pycache__/'"
        [ "$skip_node" -eq 1 ] && rg_excl="$rg_excl --glob '!node_modules/'"
        [ "$skip_target" -eq 1 ] && rg_excl="$rg_excl --glob '!target/'"
    fi
    if [ -n "$globs" ]; then
        eval "set -- --files $rg_ignore_opts $rg_excl $(for g in $globs; do printf ' --glob %s' "$g"; done) -- \"\$@\""
    else
        eval "set -- --files $rg_ignore_opts $rg_excl -- \"\$@\""
    fi
    raw_list=$(rg "$@" 2>/dev/null | LC_ALL=C sort || true)
else
    if [ "$no_ignore" -eq 1 ]; then
        prune_expr="-name .git"
    else
        prune_expr="-name .git -o -name __pycache__ -o -name node_modules -o -name target"
    fi
    if [ -n "$globs" ]; then
        find_glob_expr=""
        for g in $globs; do
            if [ -n "$find_glob_expr" ]; then
                find_glob_expr="$find_glob_expr -o -name $g"
            else
                find_glob_expr="-name $g"
            fi
        done
        raw_list=$(eval "find \"\$@\" \\( $prune_expr \\) -prune -o -type f \\( $find_glob_expr \\) -print" 2>/dev/null | sed 's|^\./||' | LC_ALL=C sort || true)
    else
        raw_list=$(eval "find \"\$@\" \\( $prune_expr \\) -prune -o -type f -print" 2>/dev/null | sed 's|^\./||' | LC_ALL=C sort || true)
    fi
fi
printf '%s\n' "$raw_list" | awk -v max_lines="$MAX_LINES" -v max_bytes="$MAX_BYTES" '
    NF == 0 { next }
    {
        n = length($0) + 1
        if (lines >= max_lines || bytes + n > max_bytes) {
            more++
            next
        }
        print
        lines++
        bytes += n
    }
    END {
        if (more > 0) {
            printf "... [truncated: %d more file(s); narrow path or pass -g GLOB]\n", more
        }
    }
'
