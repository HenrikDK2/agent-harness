"""What a Cargo log says beyond progress. Drops known noise and keeps every other line."""
from collections import Counter
import re

ANSI = re.compile(r"\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b\[[0-?]*[ -/]*[@-~]|[\x00-\x08\x0b-\x1f\x7f]")
_CTRL = str.maketrans("","","".join(chr(c) for c in (*range(0,9),*range(11,32),127)))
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
# Bytes of whole blocks, then of headlines. Lines of one failed test. Lines of no known kind. Whole errors of one kind.
FULL,BRIEF,TALL,OTHER,SAME = 4500,1300,30,12,3


def blocks(lines):
    """Compiler diagnostics and failed tests as whole blocks, everything else line by line."""
    at = 0
    while at<len(lines):
        end = at+1
        if SECTION.match(lines[at]):
            while end<len(lines) and lines[end]!="failures:" and not SECTION.match(lines[end]):
                end += 1
        elif FAIL.match(lines[at]):
            while end<len(lines) and (not lines[end].strip() or re.match("    \\S|  std|     ",lines[end])) and not re.match(r"\s+[A-Z]{4,} \[|\s+Summary",lines[end]):
                end += 1
        elif DIAGNOSTIC.match(lines[at]) and end<len(lines) and re.match(r"\s*--> .+",lines[end]):
            while end<len(lines) and lines[end].strip():
                end += 1
        yield at,lines[at:end]
        at = end


def tall(at,block,body):
    """What a test printed before it failed matters less than how it failed."""
    if len(body)<=TALL:
        return body
    panic = next((i for i,line in enumerate(body) if "panicked at" in line),len(body)-7)
    return [body[0],f"[log lines {at+1}-{at+len(block)}, shortened]",*body[max(1,panic-3):panic+TALL-4]]


def digest(lines, *, lint=False):
    """Totals, and the lines that matter with their position in the log."""
    total = dict(passed=0,failed=0,ignored=0,filtered=0,warnings=0,errors=0,suites=0)
    explained = {m[1] for line in lines if (m := SECTION.match(line))}
    kept,seen = [],set()
    names = False
    for at,block in blocks(lines):
        head = block[0]
        found = RESULT.match(head) or NEXTEST.match(head)
        if found:
            total["suites"] += 1
            counts = list(map(int,(n or 0 for n in found.groups())))
            for key,value in zip(("passed","failed","ignored","filtered") if head.startswith("test") else
                                 ("","passed","failed","filtered"),counts):
                if key:
                    total[key] += value
        slow = FAIL.match(head)
        if slow:
            # The summary at the end repeats the line without the output.
            if slow[1] not in explained:
                explained.add(slow[1])
                body,names = [head.strip()],False
                for line in (line[4:] if line.startswith("    ") else line for line in block[1:]):
                    names = line=="failures:" or names and line.startswith("    ")
                    if not (names or NOISE.match(line) or re.match(r"test .* \.\.\. ",line)):
                        body.append(line)
                kept.append((at,at+len(block),0,head.strip(),tall(at,block,body)))
            names = False
            continue
        if found:
            names = False
            continue
        # The second "failures:" only repeats the names of the blocks above it.
        names = head=="failures:" or names and bool(re.match(r"    \S",head))
        if names or NOISE.match(head):
            continue
        failed = re.match(r"test (.+?)(?: - should panic)? \.\.\. FAILED$",head)
        if failed and failed[1] in explained:
            continue
        if SECTION.match(head):
            kept.append((at,at+len(block),0,head,tall(at,block,[line for line in block if not NOISE.match(line)])))
        elif len(block)>1:
            where = re.match(r"\s*--> (.+)",block[1])[1]
            if (head,where) in seen:
                continue
            seen.add((head,where))
            kind = DIAGNOSTIC.match(head)[1]
            total[kind+"s"] += 1
            # The label under the source line often says more than the headline.
            label = next((m[1] for line in block if (m := re.match(r"[\s|]*\^+ (.{3,80})$",line))),"")
            brief = f"{head} --> {where}"+(f" ({label})" if label and label not in head and not label.startswith("not found") else "")
            body = [brief] if kind=="warning" and not lint else [line for line in block if not NOISE.match(line)]
            kept.append((at,at+len(block),2 if kind=="warning" else 0,brief,body))
        else:
            kept.append((at,at+1,0 if re.match("error|Error|test |thread ",head) else 1,head,block))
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
        cost = sum(len(line.encode())+1 for line in body)
        kind = re.sub(r"`[^`]*`|\d+","",body[0]) if len(body)>1 and DIAGNOSTIC.match(brief) else ""
        alike[kind] += 1
        limit = 1 if rank==2 else SAME
        if size+cost>FULL or kind and alike[kind]>limit:
            body = [brief[:200]] if DIAGNOSTIC.match(brief) or SECTION.match(brief) else []
            cost = sum(len(line.encode())+1 for line in body)
            if not body or size+cost>FULL+BRIEF:
                left.append((at+1,end))
                continue
        rows += body
        size += cost
    if left:
        rows.append(f"[{len(left)} more: bin/agent log read {key} {min(a for a,_ in left)}-{max(b for _,b in left)}]")
    return rows


def report(text, argv, code, key):
    lines = [ANSI.sub("",line) if "\x1b" in line else line.translate(_CTRL) for line in text.split("\n")]
    total,kept = digest(lines,lint="clippy" in argv)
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
