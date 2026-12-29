# agent read: bounded lines from one or more files. Sourced by bin/agent, which holds the shared helpers and limits.

# Independent ranges from several files under one shared cap. Bad operands do not hide good ones.
read_many() {
    # Opening a FIFO or device can wait forever, and some awks stop at a directory.
    refused=
    nth=0
    for operand in "$@"; do
        nth=$((nth + 1))
        [ -e "$operand" ] || operand=${operand%:[0123456789]*}
        if [ -d "$operand" ]; then refused="$refused $nth=directory"
        elif [ -e "$operand" ] && [ ! -f "$operand" ]; then refused="$refused $nth=special"; fi
    done
    # PERF: awk replaces this shell instead of running under it.
    LC_ALL=C exec awk -v refused="$refused " -v max_bytes="$MAX_BYTES" -v max_lines="$MAX_LINES" '
    function fail(text) { say("agent: " text); failed = 1; prev_path = "" }
    function say(text) { print text; bytes += length(text) + 1 }
    function quote(s) {
        if (s ~ /^[A-Za-z0-9._\/:@%+=,-]+$/) return s
        gsub(/\047/, "\047\\\047\047", s)
        return "\047" s "\047"
    }
    function readable(path,    got) {
        got = (getline line < path)
        close(path)
        return got >= 0
    }
    BEGIN {
        nul = sprintf("%c", 0)
        sees_nul = !index("a", nul)
        limit = max_bytes - 300
        prev_path = ""
        rn = extra = 0
        for (n = 1; n < ARGC; n++) {
            spec = ARGV[n]
            if (full) {
                if (length(rest) <= 250) {
                    qspec = quote(spec)
                    rest = rest " " qspec
                    rest_items[++rn] = qspec
                } else {
                    extra++
                }
                continue
            }
            if (index(refused, " " n "=directory ")) { fail("directory, not a file: " spec); continue }
            if (index(refused, " " n "=special ")) { fail("not a regular file: " spec); continue }
            first = 1
            last = 0
            path = spec
            if (match(spec, /:[0-9]+(-[0-9]*)?$/)) {
                range = substr(spec, RSTART + 1)
                path = substr(spec, 1, RSTART - 1)
            } else range = ""
            source = path ~ /^\// ? path : "./" path
            if (range != "" && readable(spec ~ /^\// ? spec : "./" spec)) {
                range = ""
                path = spec
                source = spec ~ /^\// ? spec : "./" spec
            }
            if (path == "" || !readable(source)) { fail("not a readable file: " spec); continue }
            if (range != "") {
                dash = index(range, "-")
                first = (dash ? substr(range, 1, dash - 1) : range) + 0
                end_str = dash ? substr(range, dash + 1) : ""
                if (dash && end_str != "" && end_str + 0 < 1) { fail("invalid range: " spec); continue }
                last = dash ? (end_str == "" ? 0 : end_str + 0) : first
                if (first < 1 || (last && last < first)) { fail("invalid range: " spec); continue }
            }
            if (path != prev_path) {
                say("@ " path)
                prev_path = path
            }
            row = shown = 0
            while ((getline line < source) > 0) {
                row++
                if (sees_nul ? index(line, nul) : line ~ /[\001-\006\016-\032\177]/) { fail("binary data at line " row); break }
                if (row < first) continue
                if (last && row > last) break
                size = length(line) + length(row) + 3
                if (bytes + size > limit || total >= max_lines) {
                    if (size > limit && total < max_lines) {
                        note = "agent: line " row " has " length(line) " bytes; read it alone"
                        if (bytes + length(note) + 1 <= limit) {
                            say(note)
                            shown++
                            total++
                            continue
                        }
                    }
                    full = 1
                    rest_items[rn = 1] = quote(path ":" row "-" (last ? last : ""))
                    rest = " " rest_items[1]
                    break
                }
                say(line == "" ? "" : row ": " line)
                shown++
                total++
            }
            close(source)
            if (!shown && !full && row < first) fail(path " has " row " line(s)")
        }
        if (full) {
            if (length(rest) > 250) {
                out_rest = ""
                for (k = 1; k <= rn; k++) {
                    if (length(out_rest) + length(rest_items[k]) + 1 > 230) break
                    out_rest = out_rest " " rest_items[k]
                }
                rem = (rn - k + 1) + extra
                if (out_rest == "") out_rest = substr(rest, 1, 230)
                rest = out_rest "... (+" rem " unread)"
            }
            print "... [truncated: capped at " (total >= max_lines ? max_lines " lines" : max_bytes " bytes") "; next: read" rest "]"
        }
        exit failed
    }' "$@"
}

for arg in "$@"; do
    case $arg in
        --) break ;;
        -h | --help)
            printf '%s\n' "$read_usage" '  Example: agent read README.md 1-20'
            exit 0 ;;
    esac
done
[ $# -ge 1 ] || { usage >&2; exit 2; }
case $1 in
    --)
        # Preserve an existing file named "--", including a directly adjoining range.
        if [ ! -e "$1" ] || { [ $# -gt 1 ] && ! is_span "$2"; }; then shift; fi
        [ $# -ge 1 ] || { printf 'usage: %s\n' "$read_usage" >&2; exit 2; }
        ;;
    -*)
        [ -e "$1" ] || { printf 'agent: unsupported option: %s; usage: %s\n' "$1" "$read_usage" >&2; exit 2; }
        ;;
esac
# Several FILE or FILE:A-B operands. A literal existing name wins over the suffix.
many=0
span=
if [ $# -gt 1 ] && [ ! -e "$2" ]; then
    # 10:20 and 10,20 mean 10-20; a lone 10 means from there on.
    case $2 in
        *[!0123456789:,]* | [:,]* | *[:,]*[:,]*) ;;
        *[:,]*) span=${2%%[:,]*}-${2#*[:,]} ;;
        *) [ $# -gt 2 ] || span=$2- ;;
    esac
    if [ -n "${span-}" ]; then
        if [ $# -eq 2 ]; then set -- "$1" "$span"
        else file=$1; shift 2; set -- "$file" "$span" "$@"; fi
    fi
fi
# A-B belongs to the file before it: FILE A-B C-D, FILE A-B OTHER C-D, FILE A-B OTHER:C-D.
if [ $# -gt 2 ]; then
    spans=0
    files=0
    for operand in "$@"; do
        case $operand in -*) [ -e "$operand" ] || { spans=0; break; } ;; esac
        if is_span "$operand"; then spans=1; else files=$((files + 1)); fi
    done
    if [ "$spans" -eq 1 ]; then
        [ "$files" -ne 1 ] || require_file "$1"
        file=
        unread=
        for operand in "$@"; do
            shift
            if [ -n "$file" ] && is_span "$operand"; then
                [ -z "$unread" ] || [ "$unread" = "$file" ] || set -- "$@" "$unread"
                set -- "$@" "$file:$operand"
                unread=
                continue
            fi
            [ -z "$unread" ] || set -- "$@" "$unread"
            unread=$operand
            file=$operand
            [ -e "$file" ] || file=${file%:[0123456789]*}
        done
        [ -z "$unread" ] || set -- "$@" "$unread"
        read_many "$@"
        exit
    fi
fi
if [ ! -e "$1" ]; then
    case $1 in *:[0123456789]*) many=1 ;; esac
fi
if [ "$many" -eq 0 ] && [ $# -gt 1 ]; then
    case $2 in
        *:[0123456789]*) many=1 ;;
        -*) ;;
        *-) [ ! -e "$2" ] || many=1 ;;    # a range without an end, even a misspelt one
        *[!0123456789-]*) many=1 ;;
    esac
fi
if [ "$many" -eq 1 ]; then
    read_many "$@"
    exit
fi
column=1
if [ $# -gt 2 ]; then
    eval "last=\${$#}; flag=\${$(($# - 1))}"
    if [ "$flag" = --column ]; then
        column=$last
        is_pos_int "$column" || { echo "agent: column must be a positive integer" >&2; exit 2; }
        if [ $# -eq 3 ]; then set -- "$1"; elif [ $# -eq 4 ]; then set -- "$1" "$2"; else set -- "$1" "$2" "$3"; fi
    fi
fi
[ $# -le 3 ] || { usage >&2; exit 2; }
file=$1
open_end=0
if [ $# -eq 1 ]; then
    start=1
    end=
    open_end=1
elif [ $# -eq 2 ]; then
    case $2 in
        *-*)
            start=${2%%-*}
            end=${2#*-}
            case $end in *-*) echo "agent: invalid range: $2" >&2; exit 2 ;; esac
            [ -n "$end" ] || open_end=1
            ;;
        *)
            echo "agent: expected start end or start-end range, got: $2" >&2
            usage >&2
            exit 2
            ;;
    esac
else
    start=$2
    end=$3
fi
require_file "$file"
if ! is_pos_int "$start" || { [ "$open_end" -eq 0 ] && ! is_pos_int "$end"; }; then
    echo "agent: start and end must be positive integers" >&2
    exit 2
fi
# Read via stdin: awk operands can be assignments, options, or "-".
AGENT_READ_FILE="$file" LC_ALL=C exec awk \
    -v s="$start" \
    -v e="$end" \
    -v column="$column" \
    -v max_bytes="$MAX_BYTES" \
    -v max_lines="$MAX_LINES" '
function before(a, b) {
    return length(a) < length(b) || (length(a) == length(b) && "d" a < "d" b)
}
# Add a small line-cap offset exactly, without converting the whole input to a number.
function add_lines(n, offset,    width, i, base, low, prefix, zeros) {
    width = length(offset)
    i = length(n) - width
    if (i <= 0) return sprintf("%d", n + offset)
    base = substr("100000000", 1, width + 1) + 0    # busybox may lack ^
    low = substr(n, i + 1) + offset
    prefix = substr(n, 1, i)
    if (low >= base) {
        while (i > 0 && substr(prefix, i, 1) == "9") i--
        zeros = length(prefix) - i
        prefix = i ? substr(prefix, 1, i - 1) (substr(prefix, i, 1) + 1) : "1"
        if (zeros) prefix = prefix sprintf("%0*d", zeros, 0)
        low -= base
    }
    return prefix sprintf("%0*d", width, low)
}
BEGIN {
    raw_s = s
    raw_e = e
    sub(/^0+/, "", s)
    sub(/^0+/, "", e)
    if (e != "" && before(e, s)) {
        printf "agent: end (%s) must be >= start (%s)\n", raw_e, raw_s > "/dev/stderr"
        invalid = 1
        exit 2
    }
    cap_end = add_lines(s, max_lines - 1)
    capped_lines = e == "" || before(cap_end, e)
    if (capped_lines) e = cap_end
    first = s + 0
    last = e + 0
    column += 0
    bytes = printed = more_lines = 0
    limit = max_bytes - 130    # room for the longest trailer
    nul = sprintf("%c", 0)
    sees_nul = !index("a", nul)    # some awks drop NUL; they see other control bytes
}
sees_nul ? index($0, nul) : /[\001-\006\016-\032\177]/ { binary = NR; exit }
NR < first { next }
NR > last {
    more_lines = 1
    exit
}
{
    size = length($0)
    if (NR == first && column > 1) {
        if (column > size) { short_line = size; exit }
        $0 = substr($0, column)
    } else column = 1
    out = $0 == "" ? "" : NR ": " $0    # An empty line needs no number: its neighbours have one.
    len = length(out) + 1
    if (bytes + len > limit) {
        if (printed == 0) {
            prefix_len = length(NR ": ")
            out = substr(out, 1, limit - 1)
            # Back up at most 3 bytes for a genuine incomplete trailing UTF-8 sequence.
            if (match(out, /[\300-\377][\200-\277]*$/)) {
                tail_len = RLENGTH
                lead = substr(out, RSTART, 1)
                incomplete = (lead ~ /[\302-\337]/ && tail_len < 2) || \
                             (lead ~ /[\340-\357]/ && tail_len < 3) || \
                             (lead ~ /[\360-\364]/ && tail_len < 4)
                if (incomplete && tail_len <= 3 && RSTART > prefix_len + 1) {
                    out = substr(out, 1, RSTART - 1)
                }
            }
            print out
            printed = 1
            next_col = column + length(out) - prefix_len
            if (next_col <= column) next_col = column + 1
            rest = sprintf("line %d has %d bytes; pass %d- --column %d to continue", NR, size, NR, next_col)
        } else rest = sprintf("pass %d-%s to continue", NR, capped_lines ? "" : e)
        exit
    }
    print out
    bytes += len
    printed++
}
END {
    if (invalid) exit 2
    if (binary) {
        if (!printed) {
            "wc -c < \"$AGENT_READ_FILE\"" | getline size
            printf "agent: binary file, %d bytes: %s\n", size, ENVIRON["AGENT_READ_FILE"] > "/dev/stderr"
            exit 1
        }
        printf "... [stopped: binary data at line %d]\n", binary
    } else if (short_line != "") {
        printf "agent: line %d has %d bytes\n", first, short_line
    } else if (rest) {
        printf "... [truncated: capped at %d bytes; %s]\n", max_bytes, rest
    } else if (more_lines && capped_lines) {
        printf "... [truncated: capped at %d lines; pass %s as next start]\n", max_lines, add_lines(e, 1)
    } else if (printed == 0) {
        printf "agent: %s has %d line(s) (requested %s-%s)\n", ENVIRON["AGENT_READ_FILE"], NR, s, e
    }
}' < "$file"
