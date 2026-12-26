"""Conservative libtest adapter. Never infer a pass from process status alone."""
from collections import deque
import re

RESULT = re.compile(r"^test result: (ok|FAILED)\. (\d{1,18}) passed; (\d{1,18}) failed; (\d{1,18}) ignored;")
EVIDENCE = re.compile(r"^error\b|^\s*(left|right):")
START = re.compile(r"^running (\d{1,18}) tests?$")
ANSI = re.compile(r"\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b\[[0-?]*[ -/]*[@-~]|[\x00-\x08\x0b-\x1f\x7f]")
_CTRL = str.maketrans("","","".join(chr(c) for c in (*range(0,9),*range(11,32),127)))
_CTRL_BYTE_SET = bytes((*range(0,9),*range(11,32),127))
_NON_ESC_CTRL_BYTES = bytes((*range(0,9),*range(11,27),*range(28,32),127))
_START_NEEDLES = ("running ", "test result:", "error", "failures:")
_SUB_NEEDLES = ("panicked at", "FAILED", "assertion", "left:", "right:")


def _label(i,line):
    return f"{i}: {line[:240]}"


def summarize(path,meta):
    passed = failed = ignored = warnings = suites = started = 0
    evidence: dict[int,str] = {}
    priority: dict[str,tuple[int,str]] = {}
    bad = False
    expected = None
    mismatch = False
    # PERF: CAP1 — skip ANSI regex on plain lines and format only emitted labels; tests/capture_perf.py.
    data = path.read_bytes()
    has_ctrl = len(data.translate(None, _CTRL_BYTE_SET)) != len(data)
    text = data.decode(errors="replace")
    # PERF: CAP2 — gate regex work on literal candidates; tests/capture_perf.py.
    esc_lines: set[int] = set()
    if has_ctrl:
        ctrl = _CTRL
        ansi_sub = ANSI.sub
        if "\x1b" in text and len(data.translate(None, _NON_ESC_CTRL_BYTES)) == len(data):
            # Only ESC sequences exist: clean just the lines containing ESC, leaving plain lines untouched.
            parts = []
            out_len = 0
            cur = 0
            tlen = len(text)
            while cur < tlen:
                esc = text.find("\x1b", cur)
                if esc < 0:
                    parts.append(text[cur:])
                    break
                ls = text.rfind("\n", cur, esc) + 1
                le = text.find("\n", esc)
                if le < 0:
                    le = tlen
                if ls > cur:
                    chunk = text[cur:ls]
                    parts.append(chunk)
                    out_len += len(chunk)
                esc_lines.add(out_len)
                cleaned = ansi_sub("", text[ls:le].rstrip())
                parts.append(cleaned)
                out_len += len(cleaned)
                cur = le
            clean_text = "".join(parts)
            if clean_text.endswith("\n"):
                clean_text = clean_text[:-1]
            rstripped_all = False
        else:
            raw_lines = text[:-1].split("\n") if text.endswith("\n") else (text.split("\n") if text else [])
            if "\x1b" in text:
                clean_text = "\n".join(
                    ansi_sub("", raw.rstrip()) if "\x1b" in raw else raw.rstrip().translate(ctrl)
                    for raw in raw_lines
                )
            else:
                clean_text = "\n".join(raw.rstrip().translate(ctrl) for raw in raw_lines)
            rstripped_all = True
    else:
        clean_text = text[:-1] if text.endswith("\n") else text
        rstripped_all = False

    # Count warnings directly in C without visiting every warning line in Python.
    if "warning" in clean_text:
        warnings = (
            clean_text.count("\nwarning:")
            + clean_text.count("\nwarning[")
            + int(clean_text.startswith(("warning:", "warning[")))
        )

    # Locate only candidate line-start offsets using C memmem (`str.find`), avoiding full-file regex/split.
    tlen = len(clean_text)
    line_starts: set[int] = set()
    if tlen:
        for needle in _START_NEEDLES:
            if clean_text.startswith(needle):
                line_starts.add(0)
            pat = "\n" + needle
            pos = clean_text.find(pat)
            while pos >= 0:
                line_starts.add(pos + 1)
                pos = clean_text.find(pat, pos + len(pat))
        for needle in _SUB_NEEDLES:
            pos = clean_text.find(needle)
            while pos >= 0:
                ls = clean_text.rfind("\n", 0, pos) + 1
                line_starts.add(ls)
                ne = clean_text.find("\n", pos)
                if ne < 0:
                    break
                pos = clean_text.find(needle, ne + 1)
        # At most 10 `--> ` evidence slots can ever be taken (error locations are added via successor below).
        arrow_pos = clean_text.find("--> ")
        arrows = 0
        while arrow_pos >= 0 and arrows < 10:
            ls = clean_text.rfind("\n", 0, arrow_pos) + 1
            line_starts.add(ls)
            arrows += 1
            ne = clean_text.find("\n", arrow_pos)
            if ne < 0:
                break
            arrow_pos = clean_text.find("--> ", ne + 1)

    ordered_starts = sorted(line_starts)
    # Include immediate successor line after `panicked at` or `error:`/`error[` for message/location capture.
    if ordered_starts:
        extra: list[int] = []
        for ls in ordered_starts:
            le = clean_text.find("\n", ls)
            if le < 0:
                continue
            seg = clean_text[ls:le].rstrip()
            if "panicked at" in seg or seg.startswith(("error[", "error:")):
                nxt = le + 1
                if nxt <= tlen and nxt not in line_starts:
                    extra.append(nxt)
        if extra:
            line_starts.update(extra)
            ordered_starts = sorted(line_starts)

    start_match = START.match
    result_match = RESULT.match
    evidence_match = EVIDENCE.match
    after_panic = False
    after_error = False
    prev_end = -2
    lno = 1
    prev_pos = 0
    for ls in ordered_starts:
        if ls != prev_end + 1:
            after_panic = False
            after_error = False
        if ls > prev_pos:
            lno += clean_text.count("\n", prev_pos, ls)
            prev_pos = ls
        le = clean_text.find("\n", ls)
        if le < 0:
            le = tlen
        prev_end = le
        i = lno
        seg = clean_text[ls:le]
        line = seg if (rstripped_all or ls in esc_lines) else seg.rstrip()
        if line.startswith(("warning:","warning[")):
            pass
        elif line.startswith("running ") and (start := start_match(line)):
            started += 1
            mismatch |= expected is not None
            expected = int(start[1])
        elif line.startswith("test result: ") and (result := result_match(line)):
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
        if panic and "panic" not in priority:
            priority["panic"] = (i,line[:240])
        if after_panic and "message" not in priority:
            priority["message"] = (i,line[:240])
        has_failed = "FAILED" in line
        is_test_fail = has_failed and " ... FAILED" in line
        if is_test_fail and line.startswith("test "):
            priority.setdefault("test",(i,line[:240]))
        if after_error and "-->" in line:
            priority.setdefault("location",(i,line[:240]))
        after_error = line.startswith(("error[","error:"))
        if after_error:
            priority.setdefault("error",(i,line[:240]))
            bad = True
        if len(evidence)<10 and (after_panic or panic or has_failed or
                "assertion" in line or "--> " in line or line.startswith("failures:") or
                ((line.startswith("error") or "left:" in line or "right:" in line)
                 and evidence_match(line))):
            evidence[i] = line[:240]
        after_panic = panic
        if is_test_fail:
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
    if ordered:
        return [_label(i,line) for i,line in ordered]
    if status=="PASS":
        return []
    tail = deque(maxlen=3)
    if tlen or (text and not text.endswith("\n")):
        end = tlen
        total_lines = clean_text.count("\n") + 1 if (tlen or text) else 0
        cur_no = total_lines
        while end >= 0 and len(tail) < 3:
            ls = clean_text.rfind("\n", 0, end) + 1
            raw_seg = clean_text[ls:end]
            seg = raw_seg if (rstripped_all or ls in esc_lines) else raw_seg.rstrip()
            if seg:
                tail.appendleft((cur_no, seg[:240]))
            if ls == 0:
                break
            end = ls - 1
            cur_no -= 1
    return ["excerpt:",*(_label(i,line) for i,line in tail)]
