"""What a Cargo log says beyond progress. Drops known noise and keeps every other line."""
from collections import Counter
import re

ANSI = re.compile(r"\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b\[[0-?]*[ -/]*[@-~]|[\x00-\x08\x0b-\x1f\x7f]")
_CTRL = str.maketrans("","","".join(chr(c) for c in (*range(0,9),*range(11,32),127)))
_CTRL_STR = re.compile(r"[\x00-\x08\x0b-\x1f\x7f]")
NOISE = re.compile(r"""
    \s*$ | running\ \d+\ tests?$ | test\ .*\.\.\.\ (?:ok|ignored\b.*)$ | test\ result:\ | failures:$
    | \s+(?:Compiling|Checking|Fresh|Dirty|Finished|Downloading|Downloaded|Updating|Locking|Adding|Blocking|Building
        |Running|Doc-tests|Executable|Documenting|Starting|PASS|SKIP)\b
    | \s*\|\s*$ | \s*=\ note:\ `\#\[(?:warn|deny)\( | \s*=\ help:\ for\ further\ information\ visit
    | For\ more\ information\ about | Some\ errors\ have\ detailed | note:\ run\ with\ `RUST_BACKTRACE
    | (?:warning|error):\ .*\ generated\ \d+\ warnings? | warning:\ build\ failed,\ waiting
    | error:\ could\ not\ compile | error:\ aborting\ due\ to | ─+$ | \s*Nextest\ run\ ID | \s+(?:stdout|stderr)\ ─+$
    """,re.X)
DIAGNOSTIC = re.compile(r"(error|warning)(?:\[[^\]]+\])?: ")
RESULT = re.compile(r"test result: \w+\. (\d{1,18}) passed; (\d{1,18}) failed(?:; (\d{1,18}) ignored)?(?:;.*? (\d{1,18}) filtered)?")
NEXTEST = re.compile(r"\s+Summary .*?(\d{1,18}) tests? run: (\d{1,18}) passed(?:.*?, (\d{1,18}) failed)?(?:.*?, (\d{1,18}) skipped)?")
SECTION = re.compile(r"---- (.+) std(?:out|err) ----$")
# Nextest prints the harness's own output below its line, indented.
FAIL = re.compile(r"\s+(?:FAIL|TIMEOUT|ABORT|SIG[A-Z]+) \[.*?\] +(.+)$")
_FAIL_CONT = re.compile(r"    \S|  std|     ")
_FAIL_STOP = re.compile(r"\s+[A-Z]{4,} \[|\s+Summary")
_ARROW = re.compile(r"\s*--> (.+)")
_IND_NONWS = re.compile(r"    \S")
_TEST_FAILED = re.compile(r"test (.+?)(?: - should panic)? \.\.\. FAILED$")
_TEST_LINE = re.compile(r"test .* \.\.\. ")
_CARET_LABEL = re.compile(r"[\s|]*\^+ (.{3,80})$")
_OTHER_RANK = re.compile(r"error|Error|test |thread ")
_KIND_NORM = re.compile(r"`[^`]*`|\d+")
_FAST_PREFIXES = (
    "   Compiling ", "    Checking ", "       Fresh ", "       Dirty ", "    Finished ",
    " Downloading ", "  Downloaded ", "    Updating ", "     Locking ", "      Adding ",
    "    Blocking ", "    Building ", "     Running ", "   Doc-tests ", "  Executable ",
    " Documenting ", "    Starting ", "        PASS ", "        SKIP ",
)
# Bytes of whole blocks, then of headlines. Lines of one failed test. Lines of no known kind. Whole errors of one kind.
FULL,BRIEF,TALL,OTHER,SAME = 4500,1300,30,12,3


def blocks(lines):
    """Compiler diagnostics and failed tests as whole blocks, everything else line by line."""
    at = 0
    n = len(lines)
    sec_match = SECTION.match
    fail_match = FAIL.match
    diag_match = DIAGNOSTIC.match
    arrow_match = _ARROW.match
    fail_cont = _FAIL_CONT.match
    fail_stop = _FAIL_STOP.match
    while at<n:
        line = lines[at]
        end = at+1
        if line.startswith("---- ") and sec_match(line):
            while end<n and lines[end]!="failures:" and not (lines[end].startswith("---- ") and sec_match(lines[end])):
                end += 1
        elif line and line[0] in " \t" and fail_match(line):
            while end<n and (not lines[end].strip() or fail_cont(lines[end])) and not fail_stop(lines[end]):
                end += 1
        elif line.startswith(("error","warning")) and diag_match(line) and end<n and arrow_match(lines[end]):
            while end<n and lines[end].strip():
                end += 1
        yield at,lines[at:end]
        at = end


def tall(at,block,body):
    """What a test printed before it failed matters less than how it failed."""
    if len(body)<=TALL:
        return body
    panic = next((i for i,line in enumerate(body) if "panicked at" in line),len(body)-7)
    return [body[0],f"[log lines {at+1}-{at+len(block)}, shortened]",*body[max(1,panic-3):panic+TALL-4]]


def digest(lines, *, lint=False, _has_section=True):
    """Totals, and the lines that matter with their position in the log."""
    total = dict(passed=0,failed=0,ignored=0,filtered=0,warnings=0,errors=0,suites=0)
    sec_match = SECTION.match
    explained = {m[1] for line in lines if line.startswith("---- ") and (m := sec_match(line))} if _has_section else set()
    kept,seen = [],set()
    names = False
    res_match = RESULT.match
    nxt_match = NEXTEST.match
    fail_match = FAIL.match
    noise_match = NOISE.match
    diag_match = DIAGNOSTIC.match
    ind_match = _IND_NONWS.match
    test_fail_match = _TEST_FAILED.match
    test_line_match = _TEST_LINE.match
    arrow_match = _ARROW.match
    caret_match = _CARET_LABEL.match
    other_rank_match = _OTHER_RANK.match
    fail_cont = _FAIL_CONT.match
    fail_stop = _FAIL_STOP.match
    fast_prefixes = _FAST_PREFIXES
    at = 0
    n = len(lines)
    while at<n:
        head = lines[at]
        if not head:
            names = False
            at += 1
            continue
        c0 = head[0]
        # Fast path for the two dominant single-line Cargo noise shapes (zero list/slice allocations).
        if c0 == "t" and head.startswith("test "):
            if head.endswith(" ... ok"):
                names = False
                at += 1
                continue
            if head.startswith("test result: ") and (found := res_match(head)):
                total["suites"] += 1
                counts = list(map(int,(x or 0 for x in found.groups())))
                for key,value in zip(("passed","failed","ignored","filtered"),counts):
                    total[key] += value
                names = False
                at += 1
                continue
        elif not names and c0 == " " and head.startswith(fast_prefixes):
            at += 1
            continue

        # Block grouping (inlined from blocks() to avoid per-line list allocations on noise).
        end = at+1
        is_sec = False
        slow = None
        is_diag = False
        if c0 == "-" and head.startswith("---- ") and sec_match(head):
            is_sec = True
            while end<n and lines[end]!="failures:" and not (lines[end].startswith("---- ") and sec_match(lines[end])):
                end += 1
        elif c0 in " \t":
            if (found := nxt_match(head)):
                total["suites"] += 1
                counts = list(map(int,(x or 0 for x in found.groups())))
                for key,value in zip(("","passed","failed","filtered"),counts):
                    if key:
                        total[key] += value
                names = False
                at += 1
                continue
            if (slow := fail_match(head)):
                while end<n and (not lines[end].strip() or fail_cont(lines[end])) and not fail_stop(lines[end]):
                    end += 1
        elif (c0 == "e" or c0 == "w") and diag_match(head) and end<n and arrow_match(lines[end]):
            is_diag = True
            while end<n and lines[end].strip():
                end += 1

        if slow:
            block = lines[at:end]
            if slow[1] not in explained:
                explained.add(slow[1])
                body,names = [head.strip()],False
                for line in (line[4:] if line.startswith("    ") else line for line in block[1:]):
                    names = line=="failures:" or names and line.startswith("    ")
                    if not (names or noise_match(line) or test_line_match(line)):
                        body.append(line)
                kept.append((at,end,0,head.strip(),tall(at,block,body)))
            names = False
            at = end
            continue
        # The second "failures:" only repeats the names of the blocks above it.
        names = head=="failures:" or names and bool(ind_match(head))
        if names or noise_match(head):
            at = end
            continue
        failed = test_fail_match(head) if c0 == "t" else None
        if failed and failed[1] in explained:
            at = end
            continue
        if is_sec:
            block = lines[at:end]
            kept.append((at,end,0,head,tall(at,block,[line for line in block if not noise_match(line)])))
        elif is_diag:
            block = lines[at:end]
            where = arrow_match(block[1])[1]
            if (head,where) not in seen:
                seen.add((head,where))
                kind = diag_match(head)[1]
                total[kind+"s"] += 1
                label = next((m[1] for line in block if (m := caret_match(line))),"")
                brief = f"{head} --> {where}"+(f" ({label})" if label and label not in head and not label.startswith("not found") else "")
                body = [brief] if kind=="warning" and not lint else [line for line in block if not noise_match(line)]
                kept.append((at,end,2 if kind=="warning" else 0,brief,body))
        else:
            kept.append((at,at+1,0 if other_rank_match(head) else 1,head,[head]))
        at = end
    return total,kept


def fit(kept,key):
    """Failures, then other lines, then warnings. Past the budget only headlines, and where the rest is."""
    rows,size,left = [],0,[]
    others = 0
    alike = Counter()
    for at,end,rank,brief,body in sorted(kept,key=lambda k:k[2]):
        others += rank==1
        if rank==1 and others>OTHER:
            left.append((at+1,end))
            continue
        body = [line.rstrip()[:400] for line in body]
        cost = sum((len(line) if line.isascii() else len(line.encode()))+1 for line in body)
        kind = _KIND_NORM.sub("",body[0]) if len(body)>1 and DIAGNOSTIC.match(brief) else ""
        alike[kind] += 1
        limit = 1 if rank==2 else SAME
        if size+cost>FULL or kind and alike[kind]>limit:
            body = [brief[:200]] if DIAGNOSTIC.match(brief) or SECTION.match(brief) else []
            cost = sum((len(line) if line.isascii() else len(line.encode()))+1 for line in body)
            if not body or size+cost>FULL+BRIEF:
                left.append((at+1,end))
                continue
        rows += body
        size += cost
    if left:
        rows.append(f"[{len(left)} more: bin/agent log read {key} {min(a for a,_ in left)}-{max(b for _,b in left)}]")
    return rows


def report(text, argv, code, key):
    if _CTRL_STR.search(text) is None:
        lines = text.split("\n")
        has_section = "---- " in text
    elif "\x1b" in text:
        if "\x1b]" in text:
            clean = ANSI.sub("", text)
            lines = clean.split("\n")
            has_section = "---- " in clean
        else:
            ansi_sub, ctrl = ANSI.sub, _CTRL
            lines = [ansi_sub("",line) if "\x1b" in line else line.translate(ctrl) for line in text.split("\n")]
            has_section = True
    else:
        clean = text.translate(_CTRL)
        lines = clean.split("\n")
        has_section = "---- " in clean
    total,kept = digest(lines,lint="clippy" in argv,_has_section=has_section)
    rows = fit(kept,key)
    tested = argv[1:2]==["test"] or "nextest" in argv
    ran = total["passed"]+total["failed"]
    word = "PASS" if not code else "FAILED"
    if tested and total["suites"] and not code and not ran:
        word = "NO TEST RAN"
    if code==124:
        word = "TIMED OUT"
    shown = ("passed","failed","ignored","filtered") if tested and total["suites"] else ("errors",)
    counts = " ".join(f"{name}={total[name]}" for name in (*shown,"warnings") if total[name] or name in ("passed","failed"))
    if code and not rows:
        rows = [line for line in lines if line.strip()][-30:]
    return [f"{word} exit={code}"+(" "+counts if counts else "")+f" log={key}",*rows]
