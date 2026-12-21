"""Conservative libtest adapter. Never infer a pass from process status alone."""
from collections import deque
import re

RESULT = re.compile(r"^test result: (ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored;")
EVIDENCE = re.compile(r"FAILED|panicked at|^error\b|assertion|^\s*(left|right):|--> |^failures:")
START = re.compile(r"^running (\d+) tests?$")
ANSI = re.compile(r"\x1b\[[\d;]*m")


def _label(i,line):
    return f"{i}: {line[:240]}"


def summarize(path,meta):
    passed = failed = ignored = warnings = suites = started = 0
    evidence,tail = [],deque(maxlen=3)
    bad = False
    expected = 0
    after_panic = False
    with path.open("rb") as stream:
        for i,raw in enumerate(stream,1):
            # PERF: CAP1 — skip ANSI regex on plain lines and format only emitted labels; tests/capture_perf.py.
            line = raw.decode(errors="replace").rstrip()
            if "\x1b[" in line:
                line = ANSI.sub("",line)
            if line:
                tail.append((i,line[:240]))
            warnings += int(line.startswith("warning:") or line.startswith("warning["))
            start = START.match(line)
            if start:
                started += 1
                expected += int(start[1])
            result = RESULT.match(line)
            if result:
                suites += 1
                passed += int(result[2])
                failed += int(result[3])
                ignored += int(result[4])
                bad |= result[1]!="ok"
            if len(evidence)<10 and (after_panic or EVIDENCE.search(line)):
                evidence.append(_label(i,line))
            after_panic = "panicked at" in line
            if line.startswith("error:") or " ... FAILED" in line:
                bad = True
    if meta["timeout"]:
        status = "TIMEOUT"
    elif meta["exit"] or failed or bad:
        status = "FAILED"
    elif not suites or started!=suites:
        status = "UNKNOWN"
    elif (not passed or ignored or expected!=passed or any(
            arg.split("=")[0] in ("--no-run","--list","--skip") for arg in meta["argv"])):
        status = "BLOCKED"
    else:
        status = "PASS"
    meta.update(status=status,passed=passed,failed=failed,ignored=ignored,warnings=warnings,suites=suites)
    return evidence or (["excerpt:",*(_label(i,line) for i,line in tail)] if status!="PASS" else [])
