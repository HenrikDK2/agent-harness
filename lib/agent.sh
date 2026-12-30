#!/bin/sh
# The one entry point. Each lookup lives in lib/CMD.sh and works without Python or an index.
set -eu

MAX_LINES=400
MAX_BYTES=8000
MAX_MATCHES=100

usage() {
    printf '%s\n' 'usage: agent CMD ...' \
        '  files [PATH...] [-u] [-g GLOB]' \
        '  read FILE [A-B] | read FILE:A-B OTHER:C-D' \
        '  find REGEX [PATH...] [-i -F -w -l -u -C N -g GLOB]' \
        '  outline FILE...' \
        '  task                 work without supervision: what to do now' \
        '  usage                what each provider has left, and which one to use now' \
        '  harness guard' \
        '  harness check [DIR]' \
        '  harness doctor'
}

read_usage='agent read FILE [A-B] | read FILE:A-B OTHER:C-D'
case ${1-}:${2-}:$# in
    files:-h:2 | files:--help:2)
        printf '%s\n' 'agent files [PATH...] [-u] [-g GLOB]' '  Example: agent files src/ -g '\''*.py'\'''
        exit 0 ;;
    find:-h:2 | find:--help:2)
        printf '%s\n' 'agent find REGEX [PATH...] [-i -F -w -l -u -C N -g GLOB]' '  Example: agent find -e TODO -e FIXME src/'
        exit 0 ;;
    outline:-h:2 | outline:--help:2)
        printf '%s\n' 'agent outline FILE...' '  Example: agent outline README.md lib/harness.py'
        exit 0 ;;
esac

# Sets $root without starting a process, except to follow a link.
find_root() {
    self=$0
    while [ -L "$self" ]; do
        target=$(readlink "$self")
        case $target in
            /*) self=$target ;;
            *)
                case $self in */*) self=${self%/*}/$target ;; *) self=$target ;; esac
                ;;
        esac
    done
    case $self in */*) root=${self%/*}/.. ;; *) root=./.. ;; esac
}

is_pos_int() {
    case $1 in
        *[!0123456789]*) return 1 ;;
        *[123456789]*) return 0 ;;
        *) return 1 ;;
    esac
}

# Name the likely file, so a wrong folder does not cost a search.
missing() {
    near=
    case ${2##*/} in
        "" | *[\*\?\[\\]*) ;;
        *) near=$(git ls-files -- "${2##*/}" "*/${2##*/}" 2>/dev/null | awk 'NR <= 5 { printf "%s%s", (NR > 1 ? ", " : "; did you mean "), $0 } NR == 6 { printf ", ..." }') ;;
    esac
    echo "agent: $1 not found: $2$near" >&2
}

is_span() {
    case $1 in
        *[!0123456789-]* | -* | *-*-*) return 1 ;;
        *-*) [ ! -e "$1" ] ;;
        *) return 1 ;;
    esac
}

require_file() {
    if [ ! -e "$1" ]; then
        missing file "$1"
        exit 1
    fi
    if [ -d "$1" ]; then
        # The usual next step is a listing, so give it here.
        echo "agent: directory, not a file: $1; it holds:" >&2
        ls -Ap -- "$1" | awk '{ n += length($0) + 1; if (n > 1500) { print "..."; exit } print }' >&2
        exit 1
    fi
    if [ ! -f "$1" ]; then
        echo "agent: not a regular file: $1" >&2
        exit 1
    fi
    if [ ! -r "$1" ]; then
        echo "agent: file not readable: $1" >&2
        exit 1
    fi
}

# Quote a single word for the search eval. This also preserves embedded and trailing newlines.
quote_word() {
    quoted=
    remaining=$1
    while :; do
        case $remaining in
            *\'*) quoted="$quoted${remaining%%\'*}'\\''"; remaining=${remaining#*\'} ;;
            *) quoted="'$quoted$remaining'"; return ;;
        esac
    done
}

cmd=${1:-}
[ -n "$cmd" ] || { usage >&2; exit 2; }
shift

# A host may hold a command's input pipe open and never write to it: a lookup must not wait on it. Input
# from "< file" stays. Write-only /dev/null makes rg and grep -r search the folder and other readers fail.
case $cmd in
    read | find) [ -f /dev/stdin ] || exec 0>/dev/null ;;
esac

find_root
case $cmd in
    -h | --help | help)
        usage
        exit 0
        ;;
    read | find | outline | files)
        . "$root/lib/$cmd.sh"
        ;;
    task)
        # Python keeps its compiled files in the cache, as the installed folder cannot be written. That halves the start.
        cache=${XDG_CACHE_HOME:-${HOME:+$HOME/.cache}}
        [ -n "$cache" ] || exec python3 -ISB "$root/lib/task" "$@"
        exec python3 -IS -X pycache_prefix="$cache/agent-harness-python" "$root/lib/task" "$@"
        ;;
    usage)
        exec python3 -ISB "$root/lib/task/usage.py"
        ;;
    harness)
        if [ "$*" = guard ]; then
            # This runs before every shell command, so Python starts only for a word the guard knows.
            input=$(cat)
            case $input in
                *[!A-Za-z0-9_]grep[!A-Za-z0-9_]* | *[!A-Za-z0-9_][ef]grep[!A-Za-z0-9_]* | *[!A-Za-z0-9_]rg[!A-Za-z0-9_]* | \
                *[!A-Za-z0-9_]ag[!A-Za-z0-9_]* | *[!A-Za-z0-9_]ack[!A-Za-z0-9_]* | *[!A-Za-z0-9_]cat[!A-Za-z0-9_]* | \
                *[!A-Za-z0-9_]head[!A-Za-z0-9_]* | *[!A-Za-z0-9_]tail[!A-Za-z0-9_]* | *[!A-Za-z0-9_]nl[!A-Za-z0-9_]* | \
                *[!A-Za-z0-9_]bat[!A-Za-z0-9_]* | *[!A-Za-z0-9_]batcat[!A-Za-z0-9_]* | *[!A-Za-z0-9_]sed[!A-Za-z0-9_]* | \
                *[!A-Za-z0-9_]gsed[!A-Za-z0-9_]* | *[!A-Za-z0-9_]python[!A-Za-z0-9_]* | *[!A-Za-z0-9_]python3[!A-Za-z0-9_]* | \
                *[!A-Za-z0-9_]git[!A-Za-z0-9_]* | *[!A-Za-z0-9_]rm[!A-Za-z0-9_]* | *'\n'rm[!A-Za-z0-9_]* | *'\n'git[!A-Za-z0-9_]* | */agent-harness/* | *'"Edit"'* | *'"Write"'* | *'"NotebookEdit"'*) ;;
                *) exit 0 ;;
            esac
            printf '%s\n' "$input" | python3 -ISB "$root/lib/harness.py" guard
            exit
        fi
        exec python3 -ISB "$root/lib/harness.py" "$@"
        ;;
    *)
        echo "agent: unknown command: $cmd" >&2
        usage >&2
        exit 2
        ;;
esac
