"""Conservative libtest adapter. Never infer a pass from process status alone."""
from collections import deque
import re

RESULT = re.compile(r"^test result: (ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored;")
EVIDENCE = re.compile(r"FAILED|panicked at|^error\b|assertion|^\s*(left|right):|--> |^failures:")


def summarize(path,meta):
    passed = failed = ignored = warnings = suites = started = 0
    evidence,tail = [],deque(maxlen=3)
    bad = False
    with path.open("rb") as stream:
        for i,raw in enumerate(stream,1):
            line = re.sub(r"\x1b\[[\d;]*m","",raw.decode(errors="replace").rstrip())
            label = f"{i}: {line[:240]}"
            if line:
                tail.append(label)
            warnings += int(line.startswith("warning:") or line.startswith("warning["))
            started += bool(re.match(r"^running \d+ tests?$",line))
            result = RESULT.match(line)
            if result:
                suites += 1
                passed += int(result[2])
                failed += int(result[3])
                ignored += int(result[4])
                bad |= result[1]!="ok"
            if EVIDENCE.search(line) and len(evidence)<10:
                evidence.append(label)
            if line.startswith("error:") or " ... FAILED" in line:
                bad = True
    if meta["timeout"]:
        status = "TIMEOUT"
    elif meta["exit"] or failed or bad:
        status = "FAILED"
    elif not suites or started!=suites:
        status = "UNKNOWN"
    elif not passed or ignored or "--no-run" in meta["argv"] or "--list" in meta["argv"]:
        status = "BLOCKED"
    else:
        status = "PASS"
    meta.update(status=status,passed=passed,failed=failed,ignored=ignored,warnings=warnings,suites=suites)
    return evidence or (["excerpt:",*tail] if status!="PASS" else [])
