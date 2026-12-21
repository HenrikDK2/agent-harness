"""Conservative libtest adapter. Never infer a pass from process status alone."""
from collections import deque
import re

RESULT = re.compile(r"^test result: (ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored;")
EVIDENCE = re.compile(r"^error\b|^\s*(left|right):")
START = re.compile(r"^running (\d+) tests?$")
ANSI = re.compile(r"\x1b\[[\d;]*m")


def _label(i,line):
    return f"{i}: {line[:240]}"


def summarize(path,meta):
    passed = failed = ignored = warnings = suites = started = 0
    evidence,tail = [],deque(maxlen=3)
    bad = False
    expected = None
    mismatch = False
    after_panic = False
    with path.open("rb") as stream:
        for i,raw in enumerate(stream,1):
            # PERF: CAP1 — skip ANSI regex on plain lines and format only emitted labels; tests/capture_perf.py.
            line = raw.decode(errors="replace").rstrip()
            if "\x1b[" in line:
                line = ANSI.sub("",line)
            if line:
                tail.append((i,line[:240]))
            # PERF: CAP2 — gate regex work on literal candidates; tests/capture_perf.py.
            if line.startswith(("warning:","warning[")):
                warnings += 1
            elif line.startswith("running ") and (start := START.match(line)):
                started += 1
                mismatch |= expected is not None
                expected = int(start[1])
            elif line.startswith("test result: ") and (result := RESULT.match(line)):
                suites += 1
                count = int(result[2])
                mismatch |= expected != count
                expected = None
                passed += count
                failed += int(result[3])
                ignored += int(result[4])
                bad |= result[1]!="ok"
            panic = "panicked at" in line
            if len(evidence)<10 and (after_panic or panic or "FAILED" in line or
                    "assertion" in line or "--> " in line or line.startswith("failures:") or
                    ((line.startswith("error") or "left:" in line or "right:" in line)
                     and EVIDENCE.match(line))):
                evidence.append(_label(i,line))
            after_panic = panic
            if line.startswith("error:") or " ... FAILED" in line:
                bad = True
    if meta["timeout"]:
        status = "TIMEOUT"
    elif meta["exit"] or failed or bad:
        status = "FAILED"
    elif not suites or started!=suites:
        status = "UNKNOWN"
    elif (not passed or ignored or mismatch or any(
            arg.split("=")[0] in ("--no-run","--list","--skip") for arg in meta["argv"])):
        status = "BLOCKED"
    else:
        status = "PASS"
    meta.update(status=status,passed=passed,failed=failed,ignored=ignored,warnings=warnings,suites=suites)
    return evidence or (["excerpt:",*(_label(i,line) for i,line in tail)] if status!="PASS" else [])
