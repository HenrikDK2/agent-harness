# agent find: bounded matches from rg, or grep where rg is missing. Sourced by bin/agent, which holds the shared helpers and limits.

# Every -g counts, as in rg. $globs is a list of quoted words for eval.
add_glob() {
    [ -n "$1" ] || return 0
    case $1 in
        *[/{]* | !*) glob=$1 ;;    # not a plain file name pattern, so grep cannot take it
        *) [ -n "$glob" ] || glob=$1 ;;
    esac
    quote_word "$1"
    globs="$globs $glob_flag$quoted"
}

[ $# -ge 1 ] || { usage >&2; exit 2; }
pattern=
patterns=
flags=
glob=
globs=
missed=
before=0
after=0
counts=0
no_ignore=0
if command -v rg >/dev/null 2>&1; then have_rg=1; glob_flag='-g '; else have_rg=0; glob_flag=--include=; fi
left=$#
# Options are the few that rg and grep share. Anything else first is the pattern.
while [ "$left" -gt 0 ]; do
    arg=$1
    shift
    left=$((left - 1))
    case $arg in
        -e)
            [ "$left" -gt 0 ] && [ -n "$1" ] || { echo "agent: -e needs a non-empty pattern" >&2; exit 2; }
            quote_word "$1"
            patterns="$patterns -e $quoted"
            shift
            left=$((left - 1))
            continue
            ;;
        -[ABC] | -[ABC][0123456789]*)
            value=${arg#-?}
            if [ -z "$value" ]; then
                [ "$left" -gt 0 ] || { echo "agent: $arg needs a number" >&2; exit 2; }
                value=$1
                shift
                left=$((left - 1))
            fi
            case $value in "" | *[!0123456789]* | ????*) echo "agent: $arg needs a number up to 999" >&2; exit 2 ;; esac
            case $arg in -A*) after=$value ;; -B*) before=$value ;; *) after=$value; before=$value ;; esac
            continue
            ;;
        -*[!EFHIRchilnrwu]* | -) ;;
        -*)
            # Grouped as in grep. Those not named here are what find does anyway.
            case $arg in *i*) flags="$flags -i" ;; esac
            case $arg in *F*) flags="$flags -F" ;; esac
            case $arg in *w*) flags="$flags -w" ;; esac
            case $arg in *[cl]*) counts=1 ;; esac
            case $arg in *u*) no_ignore=1 ;; esac
            continue
            ;;
    esac
    case $arg in
        --no-ignore) no_ignore=1; continue ;;
        --glob | --include | --path | --scope)
            if [ -z "$pattern$patterns" ] && [ "$left" -lt 2 ]; then
                pattern=$arg
                continue
            fi
            [ "$left" -gt 0 ] || { echo "agent: $arg needs a value" >&2; exit 2; }
            value=$1
            shift
            left=$((left - 1))
            case $arg in
                --path | --scope) set -- "$@" "$value" ;;
                *) add_glob "$value" ;;
            esac
            continue
            ;;
        -g)
            [ "$left" -gt 0 ] || { echo "agent: $arg needs a value" >&2; exit 2; }
            value=$1
            shift
            left=$((left - 1))
            add_glob "$value"
            continue
            ;;
        --glob=* | --include=*) add_glob "${arg#*=}"; continue ;;
        --)
            if [ -z "$pattern$patterns" ] && [ "$left" -gt 0 ]; then
                pattern=$1
                shift
                left=$((left - 1))
            fi
            # Preserve any paths accumulated before the separator.
            while [ "$left" -gt 0 ]; do
                value=$1
                shift
                set -- "$@" "$value"
                left=$((left - 1))
            done
            break
            ;;
        --*)
            # An unknown leading --word is more likely the text to look for.
            [ -n "$pattern$patterns" ] || { pattern=$arg; continue; }
            ;;
    esac
    if [ -z "$pattern$patterns" ]; then
        if [ -z "$arg" ]; then
            echo "agent: pattern must not be empty" >&2
            exit 2
        fi
        pattern=$arg
    elif [ -e "$arg" ]; then
        set -- "$@" "$arg"
    else
        case $arg in
            -*) echo "agent: unsupported option: $arg; find takes -e PATTERN -i -F -w -l -u -A N -B N -C N -g GLOB" >&2; exit 2 ;;
            *[\*\?]*) add_glob "${arg#./}" ;;
            *) missed=1; missing path "$arg" ;;
        esac
    fi
done
[ -n "$pattern$patterns" ] || { echo "agent: pattern must not be empty" >&2; exit 2; }
for arg in "$@"; do
    [ -e "$arg" ] || { missing path "$arg"; exit 1; }
    case $arg in
        /dev/* | /proc/*) ;;
        *) [ ! -p "$arg" ] || { echo "agent: not a regular file: $arg" >&2; exit 1; } ;;
    esac
done
if [ $# -eq 0 ]; then
    # Never widen a search whose named path is missing.
    [ -z "$missed" ] || exit 1
    set -- .
fi
single=
if [ $# -eq 1 ] && [ ! -d "$1" ]; then single=$1; fi
# PERF: the shell makes its own private file; mktemp is only for a name already taken.
errf=${TMPDIR:-/tmp}/agent.$$
umask 077
set -C
{ true >"$errf"; } 2>/dev/null || errf=$(mktemp "${TMPDIR:-/tmp}/agent.XXXXXX")
set +C
trap 'rm -f "$errf"' EXIT
trap 'exit 2' HUP INT PIPE TERM
# Rows are held until the end so every matching file is represented when a cap applies.
# Lines are cut to 300 bytes around the match, or 240 if the result would not fit.
find_awk='
        function window(text, col, width,    size, from, part) {
            size = length(text)
            if (size <= width) return text
            from = col - int(width / 2)
            if (from > size - width + 1) from = size - width + 1
            if (from < 1) from = 1
            part = substr(text, from, width)
            if (from > 1) sub(/^[\200-\277]+/, "", part)
            if (substr(text, from + width, 1) ~ /[\200-\277]/ && match(part, /[\300-\377][\200-\277]*$/))
                part = substr(part, 1, RSTART - 1)
            return (from > 1 ? "..." : "") part "... [line of " size " bytes]"
        }
        # Grep gives the byte offset of the row. For long rows, ask for the first
        # match offset too. One stream per file also serves later matches in it.
        function grep_column(path, row, offset,    source, part) {
            if (path != match_file) {
                if (match_pipe != "") close(match_pipe)
                source = path ~ /^\// ? path : "./" path
                gsub(/\047/, "\047\\\047\047", source)
                match_pipe = ENVIRON["AGENT_GREP_MATCHES"] " \047" source "\047"
                match_file = path
                match_row = 0
            }
            while (match_row < row && (match_pipe | getline part) > 0) {
                if (!match(part, /^[0-9]+:[0-9]+:/)) continue
                match_row = part + 0
                sub(/^[0-9]+:/, "", part)
                match_offset = part + 0
            }
            return match_row == row && match_offset >= offset ? match_offset - offset + 1 : 1
        }
        # Overlapping operands such as "bin ." reach a file twice; it is listed once.
        function start_file(path,    plain) {
            current = plain = path
            sub(/^(\.\/)+/, "", plain)
            again = plain in seen
            if (again) return
            seen[plain] = 1
            nf++
            name[nf] = path
            low[nf] = plain ~ /(^|\/)(Cargo\.lock|package-lock\.json|pnpm-lock\.yaml|yarn\.lock|flake\.lock|poetry\.lock|uv\.lock|Gemfile\.lock|composer\.lock)$/ || plain ~ /\.(min\.js|min\.css|map)$/
            held[nf] = count[nf] = 0
        }
        function binary(path) {
            if (path in opaque) return
            opaque[path] = 1
            opaque_name[++no] = path
        }
        function name_binary(i, path) {
            path = opaque_name[i]
            if (i <= 3) opaques = opaques (i > 1 ? ", " : "") (length(path) > 60 ? "..." substr(path, length(path) - 56) : path)
        }
        # On its own when nothing else matched, so the result is never empty.
        function note_binary() {
            if (no) print "... [binary files also match, not shown: " opaques (no > 3 ? ", +" (no - 3) " more" : "") "]"
        }
        function put(text) {
            if (buffer_context) output = output text "\n"
            else print text
            bytes += length(text) + 1
        }
        # Matches with the lines around them, then plain rows once most of the room is used.
        function around(    p, f, i, j, n, from, to, line, source, last, cut, short) {
            for (p = 1; p <= nf; p++) {
                f = order[p]
                if (!held[f]) continue
                if (bytes + length(name[f]) + 260 > limit || printed >= max) break
                put("@ " name[f])
                source = name[f] ~ /^\// ? name[f] : "./" name[f]
                n = last = 0
                for (i = 1; i <= held[f] && printed < max; i = j + 1) {
                    j = i
                    if (bytes > limit * 0.7) {
                        if (bytes + length(thin[f, i]) + 12 > limit) break
                        put(thin[f, i])
                        printed++
                        if (count[f] > i) put("+" (count[f] - i) " more")
                        break
                    }
                    from = at[f, i] - before
                    if (from <= last) from = last + 1
                    to = at[f, i] + after
                    if (last && from > last + 1) put("--")
                    cut = 0
                    while (n < to && (getline line < source) > 0) {
                        n++
                        if (n < from) continue
                        # The lines above may not use up the room for the match itself.
                        if (n < at[f, j] && bytes + length(line) > limit * 0.8) { short = 1; continue }
                        if (bytes + length(line) + 260 > limit) line = window(line, 1, 240)
                        if (n == at[f, j]) {
                            line = thin[f, j]
                            if (bytes + length(line) + 1 > limit) { cut = 1; break }
                            put(line)
                            printed++
                            if (j < held[f] && printed < max && at[f, j + 1] - before <= to + 1) { j++; to = at[f, j] + after }
                        } else {
                            line = n "-" window(line, 1, 240)
                            if (bytes + length(line) + 1 > limit * 0.8) { short = 1; if (n > at[f, j]) break; continue }
                            put(line)
                        }
                    }
                    last = n
                    if (cut) break
                }
                close(source)
            }
            if (printed < total) put(sprintf("... [truncated: %d of %s matches; narrow pattern or path]", printed, (total > most ? most "+" : total)))
            else if (short) put("... [some lines around matches left out: capped at " max_bytes " bytes]")
            return printed < total || short
        }
        # Bytes used by wide or narrow rows with at most c rows per file.
        function cost(text, c, start, end, room,    p, f, i, sum) {
            sum = shown = 0
            for (p = start; p <= end; p++) {
                f = order[p]
                if (!held[f]) continue
                sum += length(name[f]) + 3
                for (i = 1; i <= held[f] && i <= c; i++) {
                    sum += length(text[f, i]) + 1
                    shown++
                }
                if (count[f] > i - 1 && single == "") sum += length(count[f] - i + 1) + 7
                if (sum > room) return sum
            }
            return sum
        }
        # The order of rg --sort=path: folder by folder, so "/" sorts before any other character.
        function sort_paths(list, rank, n,    i, j, gap, f, key) {
            for (i = 1; i <= n; i++) {
                rank[i] = i
                if (!unsorted) continue
                key[i] = list[i]
                gsub(/\//, "\001", key[i])
                key[i] = "p" key[i]
            }
            if (!unsorted) return
            for (gap = int(n / 2); gap > 0; gap = gap == 2 ? 1 : int(gap / 2.2))
                for (i = gap + 1; i <= n; i++) {
                    f = rank[i]
                    for (j = i; j > gap && key[f] < key[rank[j - gap]]; j -= gap) rank[j] = rank[j - gap]
                    rank[j] = f
                }
        }
        function prioritize(    i, p) {
            regular = 0
            for (i = 1; i <= nf; i++) if (!low[rank[i]]) order[++regular] = rank[i]
            p = regular
            for (i = 1; i <= nf; i++) if (low[rank[i]]) order[++p] = rank[i]
        }
        function allocate(start, end,    lo, hi, mid, slots, room) {
            slots = max - printed
            room = limit - bytes
            hi = slots
            while (lo < hi) {
                mid = int((lo + hi + 1) / 2)
                if (cost(thin, mid, start, end, room) <= room && shown <= slots) lo = mid
                else hi = mid - 1
            }
            return lo ? lo : 1
        }
        function matches(start, end, c, narrow,    p, f, i, row, need, reserve) {
            for (p = start; p <= end && printed < max; p++) {
                f = order[p]
                if (!held[f]) continue
                reserve = single == "" && narrow && count[f] > 1 ? length(count[f] - 1) + 7 : 0
                row = narrow ? thin[f, 1] : wide[f, 1]
                need = length(name[f]) + 3 + length(row) + 1 + reserve
                if (bytes + need > limit) break
                put("@ " name[f])
                listed++
                for (i = 1; i <= held[f] && i <= c && printed < max; i++) {
                    row = narrow ? thin[f, i] : wide[f, i]
                    reserve = single == "" && narrow && count[f] > i ? length(count[f] - i) + 7 : 0
                    if (bytes + length(row) + 1 + reserve > limit) break
                    put(row)
                    printed++
                }
                if (single == "" && count[f] > i - 1) put("+" (count[f] - i + 1) " more")
            }
        }
        BEGIN {
            single = ENVIRON["AGENT_FIND_FILE"]
            limit = max_bytes - 130    # room for the trailer
            most = 20000
            fresh = 1
            blocks = before + after > 0
            if (single != "") start_file(single)
        }
        {
            if (form == "grep") {
                if (/^Binary file .* matches$/) { binary(substr($0, 13, length($0) - 20)); next }
                if (single == "") {
                    # The path, \001, then the row. A path may hold a newline.
                    if (!(cut = index($0, "\001"))) { part = part $0 "\n"; next }
                    path = part substr($0, 1, cut - 1)
                    part = ""
                    $0 = substr($0, cut + 1)
                    if (!nf || path != current) start_file(path)
                }
            } else {
                # --heading: a path, its rows, then an empty line. One file has rows only.
                if ($0 == "") { fresh = 1; next }
                if (!(form == "rg" ? /^[0-9]+:[0-9]+:/ : /^[0-9]+:/) || (fresh && single == "")) {
                    if (match($0, /:? ?(binary file matches|WARNING: stopped searching binary file after match) \(found .*\)$/))
                        binary(single != "" ? single : substr($0, 1, RSTART - 1))
                    else if (fresh) { start_file($0); fresh = 0 }
                    else if (single == "" && !again) current = name[nf] = name[nf] "\n" $0    # a newline in the name
                    next
                }
            }
            if (again) next
            total++
            count[nf]++
            if (!low[nf] && ++regular_total > most) { redo = unsorted; exit }
            if (counts || held[nf] >= max) next
            if (kept[low[nf]] >= 5000) { if (unsorted) { redo = 1; exit } next }
            head = ""
            col = 1
            if (match($0, /^[0-9]+:/)) {
                head = substr($0, 1, RLENGTH)
                $0 = substr($0, RLENGTH + 1)
                if (match($0, /^[0-9]+:/)) {
                    number = substr($0, 1, RLENGTH - 1) + 0
                    $0 = substr($0, RLENGTH + 1)
                    if (form == "rg") col = number
                    else if (length($0) > 240) col = grep_column(name[nf], head + 0, number)
                }
            }
            kept[low[nf]]++
            i = ++held[nf]
            if (blocks) at[nf, i] = head + 0
            wide[nf, i] = head window($0, col, 300)
            thin[nf, i] = head window($0, col, 240)
        }
        END {
            if (match_pipe != "") close(match_pipe)
            # Which rows were seen would depend on chance: the caller searches again in order.
            if (redo) exit 9
            sort_paths(opaque_name, rank, no)
            for (i = 1; i <= no; i++) name_binary(rank[i])
            if (no) limit -= length(opaques) + 60
            if (!total) { note_binary(); exit !no }
            sort_paths(name, rank, nf)
            for (i = 1; i <= nf; i++) {
                order[i] = rank[i]
                if (low[rank[i]]) low_files++
                else if (low_files) priority_needed = 1
            }
            if (counts) {
                for (f = 1; f <= nf; f++) count_bytes += length(count[f] " " name[f]) + 1
                if (single == "" && count_bytes > limit) prioritize()
                for (p = 1; p <= nf; p++) {
                    f = order[p]
                    row = count[f] " " name[f]
                    if (bytes + length(row) + 1 > limit) break
                    put(row)
                }
                if (p <= nf || regular_total > most) printf "... [truncated: %d of %s files]\n", p - 1, (regular_total > most ? nf "+" : nf)
                note_binary()
                exit
            }
            if (blocks) {
                buffer_context = 1
                if (around() && single == "" && priority_needed) {
                    prioritize()
                    bytes = printed = 0
                    output = ""
                    around()
                }
                printf "%s", output
                note_binary()
                exit
            }
            narrow = total > max || cost(wide, max, 1, nf, limit) > limit
            if (narrow && single == "") {
                # Give ordinary files the largest even share before spending the rest.
                prioritize()
                if (regular) matches(1, regular, allocate(1, regular), 1)
                if (regular < nf && printed < max) matches(regular + 1, nf, allocate(regular + 1, nf), 1)
            } else matches(1, nf, max, narrow)
            if (printed < total) {
                row = total > most ? most "+" : total
                if (single == "") printf "... [truncated: %d of %s matches, %s of %s files; narrow pattern or path]\n", printed, row, listed, (total > most ? nf "+" : nf)
                else printf "... [truncated: capped at %s; %d of %s shown]\n", (printed < max ? max_bytes " bytes" : max " matches"), printed, row
            }
            note_binary()
        }'
if [ "$have_rg" -eq 0 ]; then
    case $glob in *[/{]* | !*) echo "agent: without rg, -g takes a file name pattern such as *.py" >&2; exit 2 ;; esac
fi
# $flags holds only the fixed words above, so it may split.
rg_extra=
[ "$no_ignore" -eq 1 ] && rg_extra="--no-ignore"
search_input() {
    if [ "$have_rg" -eq 1 ]; then
        if [ -n "$single" ]; then
            eval 'exec rg --no-config $flags $rg_extra -n --no-filename --no-heading --column --color=never '"$patterns"' "$@" 2>"$errf"'
        else
            # --binary: a match behind a NUL byte is named, not dropped.
            eval 'exec rg --no-config $flags $rg_extra -n --heading --column $sort --hidden --binary '"$globs"' -g "!.git" --color=never '"$patterns"' "$@" 2>"$errf"'
        fi
    else
        # A NUL ends each path, so a name such as a:7:b stays whole. Not every awk can read NUL.
        eval 'exec grep $flags $dialect -rnb $name --null '"$globs"' --color=never --exclude-dir=.git '"$patterns"' "$@" 2>"$errf"' | LC_ALL=C tr '\000' '\001'
    fi
}
search() {
    find_rc=0
    one_folder=0
    [ $# -ne 1 ] || one_folder=9
    if [ -n "$pattern" ]; then set -- -e "$pattern" -- "$@"; else set -- -- "$@"; fi
    form=rg
    # PERF: rg sorts on one core only. For one folder it searches on all, and awk sorts the files.
    sort=
    [ "$have_rg" -eq 1 ] && [ -z "$single" ] && [ $# -le "$one_folder" ] || sort=--sort=path
    if [ "$have_rg" -eq 0 ]; then
        form=grep
        if [ -n "$single" ]; then name=-h; else name=-H; fi
        case " $flags " in
            *" -F "*) dialect= ;;
            *) dialect=-E ;;
        esac
        quote_word "${LC_ALL-}"
        match_command="LC_ALL=$quoted grep $flags $dialect -hnbos --line-buffered -D skip -d skip --color=never $patterns"
        if [ -n "$pattern" ]; then
            quote_word "$pattern"
            match_command="$match_command -e $quoted"
        fi
        match_command="$match_command --"
    fi
    run_search "$@"
    if [ "$find_rc" -eq 9 ]; then
        find_rc=0
        sort=--sort=path
        run_search "$@"
    fi
}
run_search() {
    # A simple command lets the shell launch awk directly and keeps cleanup in this shell.
    search_input "$@" | AGENT_FIND_FILE="$single" AGENT_GREP_MATCHES="${match_command-}" LC_ALL=C awk \
        -v form="$form" -v max="$MAX_MATCHES" -v max_bytes="$MAX_BYTES" \
        -v before="$before" -v after="$after" -v counts="$counts" -v unsorted="$((!${#sort}))" "$find_awk" || find_rc=$?
}
search "$@"
if [ "$find_rc" -eq 1 ] && [ -z "$patterns" ]; then
    # Text such as "call(" is not a regex, and grep habits write alternatives as \|.
    retry=
    if [ -s "$errf" ]; then
        if grep -Eqi 'regex parse error|unmatched|invalid|missing' "$errf"; then
            cause=$(cat "$errf")
            flags="$flags -F"
            retry="not a valid regex; searched for the literal text"
        fi
    else
        case "$flags $pattern" in
            *-F*[\\\|]*)
                cause=
                flags=$(printf '%s' "$flags" | sed 's/-F//g')
                retry='these are regex matches; the literal text of -F is absent'
                ;;
            *-F*) ;;
            *\\\|*)
                cause=
                pattern=$(printf '%s\n' "$pattern" | sed 's/\\|/|/g')
                retry='no literal |; searched with \| read as |'
                ;;
        esac
    fi
    if [ -n "$retry" ]; then
        search "$@"
        if [ "$find_rc" -eq 0 ]; then echo "agent: $retry"
        elif [ -n "$cause" ]; then printf '%s\n' "$cause" >&2; exit 2; fi
    fi
fi
if [ -s "$errf" ]; then
    awk '{ print }' "$errf" >&2
    exit 2
fi
if [ "$find_rc" -ne 0 ]; then
    if [ "$find_rc" -eq 1 ]; then
        if [ -n "$single" ]; then echo "agent: no matches" >&2
        else echo "agent: no matches; gitignored files skipped (pass -u or explicit path)" >&2; fi
        if [ -n "${pattern-}" ] && [ -e "$pattern" ] && { [ $# -eq 0 ] || { [ $# -eq 1 ] && [ "$1" = "." ]; }; }; then
            echo "note: '$pattern' is an existing path; usage: agent find REGEX [PATH...]" >&2
        fi
    fi
    exit "$find_rc"
fi
[ -z "$missed" ] || exit 1
