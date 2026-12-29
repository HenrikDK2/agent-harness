# agent outline: the declarations and headings of files. Sourced by bin/agent, which holds the shared helpers and limits.

if [ "${1-}" = -- ] && { [ $# -gt 1 ] || [ ! -e "$1" ]; }; then shift; fi
[ $# -ge 1 ] || { usage >&2; exit 2; }
if [ $# -gt 1 ]; then
    refused=
    nth=0
    for file in "$@"; do
        nth=$((nth + 1))
        if [ ! -e "$file" ]; then refused="$refused $nth=missing"
        elif [ -d "$file" ]; then refused="$refused $nth=directory"
        elif [ ! -f "$file" ]; then refused="$refused $nth=special"
        elif [ ! -r "$file" ]; then refused="$refused $nth=unreadable"
        fi
    done
    multi=1
    mode=generic
else
    file=$1
    require_file "$file"
    refused=
    multi=0
    case $file in
        *.md | *.markdown | *.mdx) mode=md ;;
        *.rs) mode=rs ;;
        *.py) mode=py ;;
        *.go) mode=go ;;
        *.js | *.jsx | *.ts | *.tsx | *.mjs | *.cjs) mode=js ;;
        *.sh | *.bash | *.zsh) mode=sh ;;
        *) mode=generic ;;
    esac
fi
outline_awk='
BEGIN {
    trailer = sprintf("... [truncated: outline capped at %d lines / %d bytes]\n", max_lines, max_bytes)
    limit = max_bytes - length(trailer)
    if (limit < 1) limit = 1
    multi_limit = max_bytes - 200
    if (multi_limit < 1) multi_limit = 1
    total_bytes = 0
    failed = (refused ~ / [0-9]+=/) ? 1 : 0
    stop_all = 0
    reset_file(mode)
    if (multi) {
        for (fi = 1; fi < ARGC; fi++) {
            path = ARGV[fi]
            hdr = "@ " path
            if (total_bytes + length(hdr) + 1 > multi_limit) {
                print "... [truncated in " path "; outline the rest separately]"
                stop_all = 1
                break
            }
            print hdr
            total_bytes += length(hdr) + 1
            why = ""
            if (index(refused, " " fi "=missing ")) why = "file not found: " path
            else if (index(refused, " " fi "=directory ")) why = "directory, not a file: " path
            else if (index(refused, " " fi "=special ")) why = "not a regular file: " path
            else if (index(refused, " " fi "=unreadable ")) why = "file not readable: " path
            if (why != "") {
                msg = "agent: " why
                if (total_bytes + length(msg) + 1 > multi_limit) {
                    print "... [truncated in " path "; outline the rest separately]"
                    stop_all = 1
                    break
                }
                print msg
                total_bytes += length(msg) + 1
                failed = 1
                continue
            }
            reset_file(detect_mode(path))
            source = path ~ /^\// ? path : "./" path
            row = 0
            while ((getline fline < source) > 0) {
                row++
                scan_line(fline, row)
                if (truncated || stop_all) break
            }
            close(source)
            if (stop_all) {
                print "... [truncated in " path "; outline the rest separately]"
                break
            }
            finish_file(row)
            if (stop_all) {
                print "... [truncated in " path "; outline the rest separately]"
                break
            }
        }
        exit failed
    }
}
function detect_mode(path) {
    if (path ~ /\.(md|markdown|mdx)$/) return "md"
    if (path ~ /\.rs$/) return "rs"
    if (path ~ /\.py$/) return "py"
    if (path ~ /\.go$/) return "go"
    if (path ~ /\.(js|jsx|ts|tsx|mjs|cjs)$/) return "js"
    if (path ~ /\.(sh|bash|zsh)$/) return "sh"
    return "generic"
}
function reset_file(m) {
    mode = m
    in_fence = 0
    fence = ""
    count = 0
    bytes = 0
    truncated = 0
    longest = 0
    inside = 0
    margin = ""
    members = ""
    arms = 0
    js_obj = 0
    js_obj_margin = ""
    js_in_fn = 0
    js_fn_margin = ""
    js_pend_nr = 0
    js_pend_text = ""
}
function put_line(out,    len, room) {
    if (multi) {
        if (total_bytes + length(out) + 1 > multi_limit) {
            stop_all = 1
            return 0
        }
        print out
        total_bytes += length(out) + 1
        bytes += length(out) + 1
        count++
        return 1
    }
    if (count >= max_lines) {
        truncated = 1
        exit
    }
    len = length(out) + 1
    if (bytes + len > limit) {
        if (count == 0) {
            room = limit - 1
            if (room < 1) room = 1
            print substr(out, 1, room)
            count++
        }
        truncated = 1
        exit
    }
    print out
    bytes += len
    count++
    return 1
}
function emit(line_no, text) {
    return put_line(line_no ": " text)
}
function emit_js_pend() {
    if (js_pend_nr > 0) {
        put_line(js_pend_nr ": " js_pend_text)
        js_pend_nr = 0
        js_pend_text = ""
    }
}
# One line names the members of a class: "    12 open, 30 close".
function flush(    len) {
    if (members == "") return
    if (multi) {
        put_line(members)
        members = ""
        return
    }
    len = length(members) + 1
    if (count >= max_lines || bytes + len > limit) truncated = 1
    else { print members; bytes += len; count++ }
    members = ""
}
function is_js_kw(name) {
    return name ~ /^(if|for|while|switch|catch|else|try|finally|with|do|return|throw|new|case|default)$/
}
function finish_file(nr) {
    if (!truncated && !stop_all) {
        flush()
        emit_js_pend()
    }
    if (stop_all) return
    if (truncated) {
        if (multi) put_line(sprintf("... [truncated: outline capped at %d lines / %d bytes]", max_lines, max_bytes))
        else printf "%s", trailer
    } else if (!count) {
        if (multi) put_line(sprintf("no outline: no top-level definitions in %d lines%s", nr, (longest > 2000 ? "; longest has " longest " bytes" : "")))
        else printf "no outline: no top-level definitions in %d lines%s\n", nr, (longest > 2000 ? "; longest has " longest " bytes" : "")
    }
}
function scan_line(line, nr,    text, mark, indent, body, name) {
    if (length(line) > longest) longest = length(line)
    if (mode ~ /^(py|rs|js)$/ && line ~ /^[^[:space:]})]/) {
        flush()
        emit_js_pend()
        if (truncated || stop_all) {
            if (!multi) exit
            return
        }
        inside = (line ~ /^(@[^ ]+ )*(export[[:space:]]+)?(default[[:space:]]+)?(abstract[[:space:]]+)?class[[:space:]]/) || (mode == "rs" && line ~ /^(pub(\([^)]*\))?[[:space:]]+)?(unsafe[[:space:]]+)?(impl|trait)[[:space:]<]/)
        margin = ""
        js_obj = 0
        js_obj_margin = ""
        js_in_fn = 0
        js_fn_margin = ""
    }
    if (inside && line ~ /^[[:space:]]+[^[:space:]]/) {
        text = line
        sub(/[^[:space:]].*/, "", text)
        if (margin == "") margin = text
        if (text != margin) return
        text = substr(line, length(margin) + 1)
        if (mode == "py") {
            if (!sub(/^(async[[:space:]]+)?def[[:space:]]+/, "", text)) return
        } else if (mode == "rs") {
            if (!sub(/^(pub(\([^)]*\))?[[:space:]]+)?(default[[:space:]]+)?(const[[:space:]]+)?(async[[:space:]]+)?(unsafe[[:space:]]+)?(extern[[:space:]]+"[^"]*"[[:space:]]+)?fn[[:space:]]+/, "", text)) return
        } else {
            while (sub(/^(public|private|protected|static|override|abstract|readonly|async|get|set)[[:space:]]+/, "", text)) ;
            sub(/^\*[[:space:]]*/, "", text)
            if (text !~ /^[#A-Za-z_$][A-Za-z0-9_$]*[[:space:]]*(<[^(]*>)?\(/ || text ~ /;[[:space:]]*$/) return
        }
        match(text, /^[#A-Za-z_$][A-Za-z0-9_$]*/)
        if (RLENGTH > 0) members = (members == "" ? "    " : members ", ") nr " " substr(text, 1, RLENGTH)
        return
    }
    if (nr == 1 && mode == "generic" && line ~ /^#!.*sh/) mode = "sh"
    if (mode == "md") {
        # No {n,m} intervals: mawk 1.3.4 aborts on them.
        if (match(line, /^ ? ? ?(```+|~~~+)/)) {
            mark = substr(line, 1, RLENGTH)
            sub(/^ +/, "", mark)
            if (!in_fence) { fence = mark; in_fence = 1 }
            else if (index(mark, fence) == 1 && substr(line, RLENGTH + 1) ~ /^[ \t]*$/) in_fence = 0
            return
        }
        if (!in_fence && line ~ /^##?#?#?#?#?[[:space:]]+/) emit(nr, line)
        return
    }
    if (mode == "rs") {
        if (line ~ /^(pub(\([^)]*\))?[[:space:]]+)?(async[[:space:]]+|const[[:space:]]+|unsafe[[:space:]]+|extern[[:space:]]+("[^"]*"[[:space:]]+)?)?(fn|struct|enum|trait|impl|mod|type|const|static|macro_rules!)[[:space:]<]/) emit(nr, line)
        return
    }
    if (mode == "py") {
        if (line ~ /^(async[[:space:]]+)?(def|class)[[:space:]]+[A-Za-z_]/) emit(nr, line)
        return
    }
    if (mode == "go") {
        if (line ~ /^(package|func|type|const|var)[[:space:]]+/) emit(nr, line)
        return
    }
    if (mode == "js") {
        if (!inside && js_obj) {
            if (line ~ /^}[),;[:space:]]*$/) {
                emit_js_pend()
                js_obj = 0
                js_obj_margin = ""
                js_in_fn = 0
                js_fn_margin = ""
                return
            }
            if (line ~ /^[[:space:]]+[^[:space:]]/) {
                indent = line
                sub(/[^[:space:]].*/, "", indent)
                if (js_obj_margin == "") js_obj_margin = indent
                body = substr(line, length(indent) + 1)
                if (js_in_fn) {
                    if (indent == js_obj_margin && body ~ /^}[),;[:space:]]*$/) {
                        emit_js_pend()
                        js_in_fn = 0
                        js_fn_margin = ""
                        return
                    }
                    if (length(indent) > length(js_obj_margin)) {
                        if (js_fn_margin == "") js_fn_margin = indent
                        if (indent == js_fn_margin) {
                            if (js_pend_nr > 0 && body ~ /^}[),;[:space:]]*$/) {
                                put_line(js_pend_nr "-" nr ": " js_pend_text)
                                js_pend_nr = 0
                                js_pend_text = ""
                                return
                            }
                            if ((body ~ /^const[[:space:]]+[A-Za-z_$][A-Za-z0-9_$]*[[:space:]]*=[[:space:]]*(async[[:space:]]*)?(<[^>]*>[[:space:]]*)?(\(|function([[:space:]]|\()|[A-Za-z_$][A-Za-z0-9_$]*[[:space:]]*=>)/ &&
                                 (body ~ /=>/ || body ~ /=[[:space:]]*(async[[:space:]]*)?function([[:space:]]|\()/ || body ~ /\([[:space:]]*$/)) ||
                                body ~ /^(async[[:space:]]+)?function\*?[[:space:]]+[A-Za-z_$][A-Za-z0-9_$]*[[:space:]]*(<[^>]*>)?\(/) {
                                emit_js_pend()
                                if (body ~ /\{[[:space:]]*$/) {
                                    js_pend_nr = nr
                                    js_pend_text = line
                                } else {
                                    emit(nr, line)
                                }
                                return
                            }
                        }
                        return
                    }
                }
                if (indent == js_obj_margin) {
                    if (body ~ /^[A-Za-z_$][A-Za-z0-9_$]*[[:space:]]*:[[:space:]]*(async[[:space:]]*)?(<[^>]*>[[:space:]]*)?(\(|function([[:space:]]|\()|[A-Za-z_$][A-Za-z0-9_$]*[[:space:]]*=>)/) {
                        emit(nr, line)
                        if (body ~ /\{[[:space:]]*$/) { js_in_fn = 1; js_fn_margin = "" }
                        return
                    }
                    text = body
                    sub(/^(async|get|set)[[:space:]]+/, "", text)
                    sub(/^\*[[:space:]]*/, "", text)
                    if (text ~ /^[A-Za-z_$][A-Za-z0-9_$]*[[:space:]]*(<[^>]*>)?\(/ && text !~ /;[[:space:]]*$/) {
                        match(text, /^[A-Za-z_$][A-Za-z0-9_$]*/)
                        name = substr(text, 1, RLENGTH)
                        if (!is_js_kw(name)) {
                            emit(nr, line)
                            if (body ~ /\{[[:space:]]*$/) { js_in_fn = 1; js_fn_margin = "" }
                            return
                        }
                    }
                }
            }
            return
        }
        if (line ~ /^(export[[:space:]]+)?(default[[:space:]]+)?(async[[:space:]]+|abstract[[:space:]]+)?(function|class|interface|type|enum)[[:space:]]+/ ||
            line ~ /^(export[[:space:]]+)?const[[:space:]]+[A-Za-z_$][A-Za-z0-9_$]*[[:space:]]*=[[:space:]]*(async[[:space:]]*)?(<[^>]*>[[:space:]]*)?(\(|function([[:space:]]|\()|[A-Za-z_$][A-Za-z0-9_$]*[[:space:]]*=>)/) {
            emit(nr, line)
            return
        }
        if (line ~ /^(export[[:space:]]+)?default[[:space:]]+([A-Za-z_$][A-Za-z0-9_$.]*\()?[[:space:]]*\{[[:space:]]*$/ ||
            line ~ /^(export[[:space:]]+)?(const|let|var)[[:space:]]+[A-Za-z_$][A-Za-z0-9_$]*[[:space:]]*=[[:space:]]*([A-Za-z_$][A-Za-z0-9_$.]*\()?[[:space:]]*\{[[:space:]]*$/) {
            emit(nr, line)
            js_obj = 1
            js_obj_margin = ""
            js_in_fn = 0
            js_fn_margin = ""
            return
        }
        return
    }
    # A top-level case is how scripts name their subcommands.
    if (mode == "sh" && line ~ /^case[[:space:]].*[[:space:]]in[[:space:]]*$/) { arms = 1; margin = ""; return }
    if (mode == "sh" && line ~ /^esac/) { arms = 0; return }
    if (mode == "sh" && arms && match(line, /^[[:space:]]*[A-Za-z_-][A-Za-z0-9_ |-]*\)/)) {
        text = line
        sub(/[^[:space:]].*/, "", text)
        if (margin == "") margin = text "x"
        if (text "x" == margin) emit(nr, substr(line, 1, RLENGTH))
        return
    }
    if (mode == "sh") {
        if (line ~ /^[A-Za-z_][A-Za-z0-9_]*[[:space:]]*\(\)[[:space:]]*\{?/ ||
            line ~ /^function[[:space:]]+[A-Za-z_][A-Za-z0-9_]*/) emit(nr, line)
        return
    }
    if (line ~ /^##?#?#?#?#?[[:space:]]+/ ||
        line ~ /^(pub(\([^)]*\))?[[:space:]]+)?(async[[:space:]]+)?(fn|func|def|class|struct|enum|trait|impl|interface|type|mod|export)[[:space:]]+/ ||
        line ~ /^[A-Za-z_][A-Za-z0-9_]*[[:space:]]*\(\)[[:space:]]*\{/) emit(nr, line)
}
!multi { scan_line($0, NR) }
END {
    if (!multi) finish_file(NR)
}'
# PERF: CLI4 — both outline modes finish in their single awk; tests/startup.py.
if [ "$multi" -eq 1 ]; then
    LC_ALL=C exec awk \
        -v multi=1 \
        -v mode=generic \
        -v refused="$refused " \
        -v max_lines="$MAX_LINES" \
        -v max_bytes="$MAX_BYTES" \
        "$outline_awk" "$@"
else
    LC_ALL=C exec awk \
        -v multi=0 \
        -v mode="$mode" \
        -v refused="" \
        -v max_lines="$MAX_LINES" \
        -v max_bytes="$MAX_BYTES" \
        "$outline_awk" < "$file"
fi
