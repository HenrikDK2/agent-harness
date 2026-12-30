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

# Python for a part of the harness that runs often: compiled once, into a folder that no closed room can write.
python_of() {
    cache=${XDG_CACHE_HOME:-${HOME:+$HOME/.cache}}
    [ -n "$cache" ] || exec python3 -ISB "$@"
    exec python3 -IS -X pycache_prefix="$cache/agent-harness-python" "$@"
}

# Whether the command in $input is one of a project under `agent task`, so that it has to run in the closed room.
roomed() {
    case $input in *'"Bash"'* | *'"run_command"'*) ;; *) return 1 ;; esac
    said=${input#*\"cwd\":*\"}
    for at in "${CLAUDE_PROJECT_DIR-}" "${said%%\"*}" "$PWD"; do
        while [ -n "$at" ] && [ ! -e "$at/.git" ]; do
            case $at in */*) at=${at%/*} ;; *) at= ;; esac
        done
        [ -n "$at" ] && [ -f "$at/.git/agent/tasks.json" ] && return 0
    done
    return 1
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
        # In a closed room, `agent task` of its project is run by the process outside. 125: it is about another one.
        if [ -n "${AGENT_ROOM-}" ]; then
            case $(pwd -P)/ in
                "${AGENT_ROOM_PATHS%%:*}"/* | "${AGENT_ROOM_PATHS#*:}"/*)
                    code=0
                    "$0" room door "$@" || code=$?
                    [ "$code" -eq 125 ] || exit "$code" ;;
            esac
        fi
        # Python keeps its compiled files in the cache, as the installed folder cannot be written. That halves the start.
        python_of "$root/lib/task" "$@"
        ;;
    room)
        python_of -c 'import sys; sys.path.append(sys.argv.pop(1)); import closed; sys.exit(closed.main(sys.argv[1:]))' "$root/lib" "$@"
        ;;
    usage)
        exec python3 -ISB "$root/lib/task/usage.py"
        ;;
    harness)
        if [ "$*" = guard ]; then
            # This runs before every shell command, so Python starts only for a word the guard knows.
            input=$(cat)
            # While a project is paused, every tool call is looked at.
            set -- "${XDG_CACHE_HOME:-${HOME-}/.cache}"/agent-harness/*/paused
            [ -e "$1" ] || case $input in
                *[!A-Za-z0-9_]grep[!A-Za-z0-9_]* | *[!A-Za-z0-9_][ef]grep[!A-Za-z0-9_]* | *[!A-Za-z0-9_]rg[!A-Za-z0-9_]* | \
                *[!A-Za-z0-9_]ag[!A-Za-z0-9_]* | *[!A-Za-z0-9_]ack[!A-Za-z0-9_]* | *[!A-Za-z0-9_]cat[!A-Za-z0-9_]* | \
                *[!A-Za-z0-9_]head[!A-Za-z0-9_]* | *[!A-Za-z0-9_]tail[!A-Za-z0-9_]* | *[!A-Za-z0-9_]nl[!A-Za-z0-9_]* | \
                *[!A-Za-z0-9_]bat[!A-Za-z0-9_]* | *[!A-Za-z0-9_]batcat[!A-Za-z0-9_]* | *[!A-Za-z0-9_]sed[!A-Za-z0-9_]* | \
                *[!A-Za-z0-9_]gsed[!A-Za-z0-9_]* | *[!A-Za-z0-9_]python[!A-Za-z0-9_]* | *[!A-Za-z0-9_]python3[!A-Za-z0-9_]* | \
                *[!A-Za-z0-9_]cargo[!A-Za-z0-9_]* | *'\n'cargo[!A-Za-z0-9_]* | *cmake[!A-Za-z0-9_]* | *meson[!A-Za-z0-9_]* | \
                *ninja[!A-Za-z0-9_]* | *[!A-Za-z0-9_]make[!A-Za-z0-9_]* | *'\n'make[!A-Za-z0-9_]* | *zig' build'* | *swift' '[btr]* | *dotnet' '[btr]* | \
                *[!A-Za-z0-9_]go' '[btr]* | *'\n'go' '[btr]* | *pytest* | *py.test* | *npm' '* | *pnpm' '* | *yarn' '* | \
                *[!A-Za-z0-9_]git[!A-Za-z0-9_]* | *[!A-Za-z0-9_]rm[!A-Za-z0-9_]* | *'\n'rm[!A-Za-z0-9_]* | *'\n'git[!A-Za-z0-9_]* | */agent-harness/* | *'agent task'* | *'"Edit"'* | *'"Write"'* | *'"NotebookEdit"'* | *'"apply_patch"'* | *'"write_file"'* | *'"edit_file"'*) ;;
                *) case $input in "{"*) roomed || exit 0 ;; esac ;;  # What is no longer JSON goes to the guard, which tells of it.
            esac
            printf '%s\n' "$input" | {
                python_of -c 'import sys; sys.path.append(sys.argv.pop(1)); import harness; sys.exit(harness.main(["guard"]))' "$root/lib"
            }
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
