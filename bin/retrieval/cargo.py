"""Conservative libtest adapter. Never infer a pass from process status alone."""
from collections import deque
import re

RESULT = re.compile(r"^test result: (ok|FAILED)\. (\d{1,18}) passed; (\d{1,18}) failed; (\d{1,18}) ignored;")
EVIDENCE = re.compile(r"^error\b|^\s*(left|right):")
START = re.compile(r"^running (\d{1,18}) tests?$")
ANSI = re.compile(r"\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b\[[0-?]*[ -/]*[@-~]|[\x00-\x08\x0b-\x1f\x7f]")
_CTRL = str.maketrans("","","".join(chr(c) for c in (*range(0,9),*range(11,32),127)))


def _label(i,line):
    return f"{i}: {line[:240]}"


def summarize(path,meta):
    passed = failed = ignored = warnings = suites = started = 0
    evidence: dict[int,str] = {}
    priority: dict[str,tuple[int,str]] = {}
    tail = deque(maxlen=3)
    bad = False
    expected = None
    mismatch = False
    after_panic = False
    after_error = False
    with path.open("rb") as stream:
        for i,raw in enumerate(stream,1):
            # PERF: CAP1 — skip ANSI regex on plain lines and format only emitted labels; tests/capture_perf.py.
            line = raw.decode(errors="replace").rstrip()
            line = ANSI.sub("",line) if "\x1b" in line else line.translate(_CTRL)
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
            elif line.startswith("test result:"):
                mismatch = True
            panic = "panicked at" in line
            # Keep a slot per failure signal even when warning locations filled the excerpt.
            if panic and "panic" not in priority:
                priority["panic"] = (i,line[:240])
            if after_panic and "message" not in priority:
                priority["message"] = (i,line[:240])
            if " ... FAILED" in line and line.startswith("test "):
                priority.setdefault("test",(i,line[:240]))
            if after_error and "-->" in line:
                priority.setdefault("location",(i,line[:240]))
            after_error = line.startswith(("error[","error:"))
            if after_error:
                priority.setdefault("error",(i,line[:240]))
                bad = True
            if len(evidence)<10 and (after_panic or panic or "FAILED" in line or
                    "assertion" in line or "--> " in line or line.startswith("failures:") or
                    ((line.startswith("error") or "left:" in line or "right:" in line)
                     and EVIDENCE.match(line))):
                evidence[i] = line[:240]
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
    chosen = dict(priority.values())
    for i,line in evidence.items():
        if len(chosen)==10:
            break
        chosen[i] = line
    ordered = sorted(chosen.items()) if chosen.keys()==evidence.keys() else chosen.items()
    return [_label(i,line) for i,line in ordered] or (
        ["excerpt:",*(_label(i,line) for i,line in tail)] if status!="PASS" else [])
