# agent files: a bounded file list. Sourced by bin/agent, which holds the shared helpers and limits.

globs=
no_ignore=0
if command -v rg >/dev/null 2>&1; then have_rg=1; glob_flag=--glob; else have_rg=0; glob_flag='-o -name'; fi
add_glob() {
    quote_word "$1"
    globs="$globs $glob_flag $quoted"
}
set -- "$@" --
while [ $# -gt 0 ]; do
    arg=$1
    shift
    case $arg in
        --) break ;;
        -u | --no-ignore) no_ignore=1 ;;
        -g | --glob)
            [ $# -gt 1 ] || { echo "agent files: missing argument for $arg" >&2; exit 2; }
            add_glob "$1"
            shift
            ;;
        --glob=*) add_glob "${arg#--glob=}" ;;
        -g*) add_glob "${arg#-g}" ;;
        *) set -- "$@" "$arg" ;;
    esac
done
# A "--" the caller wrote leaves ours behind it.
if [ $# -gt 0 ]; then
    left=$#
    while [ "$left" -gt 0 ]; do
        arg=$1
        shift
        left=$((left - 1))
        [ "$arg" = -- ] || set -- "$@" "$arg"
    done
fi
[ $# -gt 0 ] || set -- .
for p in "$@"; do
    [ -e "$p" ] || { missing path "$p"; exit 1; }
done
# Allow explicitly named paths under target/, node_modules/, or __pycache__/ without needing -u.
for p in "$@"; do
    case "/$p/" in */target/* | */node_modules/* | */__pycache__/*) no_ignore=1 ;; esac
done
list() {
    if [ "$have_rg" -eq 1 ]; then
        skip="--glob '!.git/'"
        if [ "$no_ignore" -eq 1 ]; then
            skip="--no-ignore $skip"
        else
            skip="$skip --glob '!__pycache__/' --glob '!node_modules/' --glob '!target/'"
        fi
        eval "exec rg --files $skip $globs -- \"\$@\"" 2>/dev/null
    else
        skip="-name .git"
        [ "$no_ignore" -eq 1 ] || skip="$skip -o -name __pycache__ -o -name node_modules -o -name target"
        [ -z "$globs" ] || globs="\\( ${globs# -o } \\)"
        eval "find \"\$@\" \\( $skip \\) -prune -o -type f $globs -print" 2>/dev/null | sed 's|^\./||'
    fi
}
list "$@" | LC_ALL=C sort | awk -v max_lines="$MAX_LINES" -v max_bytes="$MAX_BYTES" '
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
