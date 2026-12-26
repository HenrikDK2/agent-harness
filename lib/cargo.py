"""Conservative libtest adapter. Never infer a pass from process status alone."""
from collections import deque
import os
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
_BYTE_NEEDLES = (
    b"running ", b"test result:", b"error", b"failures:",
    b"panicked at", b"FAILED", b"assertion", b"left:", b"right:", b"-->",
)
_CHUNK_BYTES = 262144


def _label(i,line):
    return f"{i}: {line[:240]}"


def summarize(path,meta):
    passed = failed = ignored = warnings = suites = started = 0
    evidence: dict[int,str] = {}
    priority: dict[str,tuple[int,str]] = {}
    # PERF: CAP1 — skip ANSI regex on plain lines and format only emitted labels; tests/capture_perf.py.
    bad = False
    expected = None
    mismatch = False
    # PERF: CAP2 — gate regex work on literal candidates; tests/capture_perf.py.
    start_match = START.match
    result_match = RESULT.match
    evidence_match = EVIDENCE.match
    ctrl = _CTRL
    ansi_sub = ANSI.sub
    after_panic = False
    after_error = False
    line_base = 1
    carry = b""
    file_pos = 0
    long_spans: list[tuple[int, int, int, str]] = []

    with path.open("rb") as stream:
        while True:
            raw_read = stream.read(_CHUNK_BYTES)
            if not raw_read and not carry:
                break
            chunk = carry + raw_read if carry else raw_read
            carry = b""
            eof = not raw_read

            if not eof and b"\n" not in chunk:
                # Single line longer than _CHUNK_BYTES: stream in O(1) memory.
                line_start_off = file_pos
                res = _stream_long_line(stream, chunk, line_start_off, ansi_sub, ctrl)
                (head, exact_full, has_panic, has_failed, has_test_fail, has_assertion,
                 has_arrow, has_arrow_space, lead_lr, next_carry, end_off) = res
                del chunk, raw_read
                carry = next_carry
                file_pos = end_off
                i = line_base
                long_spans.append((line_start_off, end_off, i, head[:240]))
                if head.startswith(("warning:", "warning[")):
                    warnings += 1
                elif exact_full and head.startswith("running ") and (start := start_match(head)):
                    started += 1
                    mismatch |= expected is not None
                    expected = int(start[1])
                elif head.startswith("test result: ") and (result := result_match(head)):
                    suites += 1
                    count = int(result[2])
                    mismatch |= expected != count
                    expected = None
                    passed += count
                    failed += int(result[3])
                    ignored += int(result[4])
                    bad |= result[1] != "ok"
                elif head.startswith("test result:"):
                    mismatch = True
                if has_panic and "panic" not in priority:
                    priority["panic"] = (i, head[:240])
                if after_panic and "message" not in priority:
                    priority["message"] = (i, head[:240])
                if has_test_fail and head.startswith("test "):
                    priority.setdefault("test", (i, head[:240]))
                if after_error and has_arrow:
                    priority.setdefault("location", (i, head[:240]))
                after_error = head.startswith(("error[", "error:"))
                if after_error:
                    priority.setdefault("error", (i, head[:240]))
                    bad = True
                if len(evidence) < 10 and (
                    after_panic or has_panic or has_failed or has_assertion or has_arrow_space
                    or head.startswith("failures:")
                    or lead_lr
                    or (head.startswith("error") and evidence_match(head))
                ):
                    evidence[i] = head[:240]
                after_panic = has_panic
                if has_test_fail:
                    bad = True
                line_base += 1
                continue

            if not eof:
                nl = chunk.rfind(b"\n")
                carry = chunk[nl + 1:]
                chunk = chunk[:nl + 1]
            file_pos += len(chunk)
            ends_nl = chunk.endswith(b"\n")
            nl_count = chunk.count(b"\n")
            n_lines = nl_count if ends_nl else nl_count + 1
            body_bytes = chunk[:-1] if ends_nl else chunk
            has_ctrl = len(chunk.translate(None, _CTRL_BYTE_SET)) != len(chunk)

            if not has_ctrl:
                if b"warning" in body_bytes:
                    warnings += (
                        body_bytes.count(b"\nwarning:")
                        + body_bytes.count(b"\nwarning[")
                        + int(body_bytes.startswith((b"warning:", b"warning[")))
                    )
                if not after_panic and not after_error and not any(n in body_bytes for n in _BYTE_NEEDLES):
                    line_base += n_lines
                    continue
                clean_text = body_bytes.decode(errors="replace")
                esc_lines: set[int] = set()
                rstripped_all = False
            else:
                text = chunk.decode(errors="replace")
                esc_lines = set()
                if "\x1b" in text and len(chunk.translate(None, _NON_ESC_CTRL_BYTES)) == len(chunk):
                    parts = []
                    out_len = 0
                    cur = 0
                    tlen0 = len(text)
                    while cur < tlen0:
                        esc = text.find("\x1b", cur)
                        if esc < 0:
                            parts.append(text[cur:])
                            break
                        ls = text.rfind("\n", cur, esc) + 1
                        le = text.find("\n", esc)
                        if le < 0:
                            le = tlen0
                        if ls > cur:
                            seg0 = text[cur:ls]
                            parts.append(seg0)
                            out_len += len(seg0)
                        esc_lines.add(out_len)
                        cleaned = ansi_sub("", text[ls:le].rstrip())
                        parts.append(cleaned)
                        out_len += len(cleaned)
                        cur = le
                    clean_text = "".join(parts)
                    if ends_nl and clean_text.endswith("\n"):
                        clean_text = clean_text[:-1]
                    rstripped_all = False
                else:
                    raw_lines = text[:-1].split("\n") if ends_nl else text.split("\n")
                    if "\x1b" in text:
                        clean_text = "\n".join(
                            ansi_sub("", raw.rstrip()) if "\x1b" in raw else raw.rstrip().translate(ctrl)
                            for raw in raw_lines
                        )
                    else:
                        clean_text = "\n".join(raw.rstrip().translate(ctrl) for raw in raw_lines)
                    rstripped_all = True
                if "warning" in clean_text:
                    warnings += (
                        clean_text.count("\nwarning:")
                        + clean_text.count("\nwarning[")
                        + int(clean_text.startswith(("warning:", "warning[")))
                    )

            tlen = len(clean_text)
            line_starts: set[int] = set()
            if after_panic or after_error:
                line_starts.add(0)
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
                if len(evidence) < 10:
                    need = 10 - len(evidence)
                    arrow_pos = clean_text.find("--> ")
                    arrows = 0
                    while arrow_pos >= 0 and arrows < need:
                        ls = clean_text.rfind("\n", 0, arrow_pos) + 1
                        ne = clean_text.find("\n", arrow_pos)
                        le = tlen if ne < 0 else ne
                        seg = clean_text[ls:le]
                        line_chk = seg if (rstripped_all or ls in esc_lines) else seg.rstrip()
                        if "--> " in line_chk:
                            line_starts.add(ls)
                            arrows += 1
                        if ne < 0:
                            break
                        arrow_pos = clean_text.find("--> ", ne + 1)

            ordered_starts = sorted(line_starts)
            if ordered_starts:
                extra: list[int] = []
                for ls in ordered_starts:
                    le = clean_text.find("\n", ls)
                    if le < 0:
                        continue
                    seg = clean_text[ls:le]
                    line_chk = seg if (rstripped_all or ls in esc_lines) else seg.rstrip()
                    if "panicked at" in line_chk or line_chk.startswith(("error[", "error:")):
                        nxt = le + 1
                        if nxt <= tlen and nxt not in line_starts:
                            extra.append(nxt)
                if extra:
                    line_starts.update(extra)
                    ordered_starts = sorted(line_starts)

            prev_end = -1
            lno = line_base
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

            if prev_end != tlen:
                after_panic = False
                after_error = False
            line_base += n_lines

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
        tail = _read_tail(stream, line_base - 1, ansi_sub, ctrl, long_spans)
        return ["excerpt:",*(_label(i,line) for i,line in tail)]


def _split_utf8_tail(data: bytes) -> tuple[bytes, bytes]:
    """Hold back up to 3 trailing incomplete UTF-8 lead/continuation bytes across chunk boundaries."""
    n = len(data)
    if n == 0 or data[-1] < 0x80:
        return data, b""
    i = n - 1
    limit = max(0, n - 4)
    while i > limit and (data[i] & 0xC0) == 0x80:
        i -= 1
    lead = data[i]
    need = 2 if 0xC0 <= lead <= 0xDF else (3 if 0xE0 <= lead <= 0xEF else (4 if 0xF0 <= lead <= 0xF7 else 1))
    if n - i < need:
        return data[:i], data[i:]
    return data, b""


def _stream_long_line(stream, first_piece: bytes, start_off: int, ansi_sub, ctrl):
    """Stream a single >256 KiB line in O(1) memory, falling back to exact full-line clean only if ESC appears."""
    prefix_parts: list[str] = []
    raw_prefix_parts: list[str] = []
    prefix_len = 0
    any_ctrl = False
    raw_after_prefix_non_ws = False
    all_leading_ws = True
    lead_lr = False
    has_panic = has_failed = has_test_fail = has_assertion = has_arrow = has_arrow_space = False
    arrow_space_pending = False
    overlap = b""
    utf8_carry = b""
    total_raw = 0
    piece: bytes | None = first_piece
    next_carry = b""

    while True:
        if piece is None:
            blk = stream.read(_CHUNK_BYTES)
            if not blk:
                break
            nl = blk.find(b"\n")
            if nl >= 0:
                part = blk[:nl]
                next_carry = blk[nl + 1:]
                total_raw += nl + 1
                done = True
            else:
                part = blk
                total_raw += len(blk)
                done = False
        else:
            part = piece
            piece = None
            total_raw += len(part)
            done = False

        if b"\x1b" in part:
            # Rare ANSI-bearing super-long line: fall back to exact single-line decode/clean.
            stream.seek(start_off)
            raw_line = stream.readline()
            end_off = start_off + len(raw_line)
            line = ansi_sub("", raw_line.decode(errors="replace").rstrip())
            del raw_line
            return (
                line[:512], len(line) <= 512,
                "panicked at" in line, "FAILED" in line, " ... FAILED" in line,
                "assertion" in line, "-->" in line, "--> " in line,
                bool(EVIDENCE.match(line)), b"", end_off,
            )

        part_has_ctrl = len(part.translate(None, _CTRL_BYTE_SET)) != len(part)
        any_ctrl |= part_has_ctrl
        if utf8_carry:
            part = utf8_carry + part
            utf8_carry = b""
        if not done:
            part, utf8_carry = _split_utf8_tail(part)

        # Check raw non-whitespace only when still needed (before prefix fills or pending arrow space).
        need_raw_ws = (prefix_len >= 512 and not raw_after_prefix_non_ws) or arrow_space_pending
        raw_non_ws = False
        if need_raw_ws:
            raw_non_ws = bool(part.strip()) if part.isascii() else bool(part.decode(errors="replace").strip())

        clean_part = part.translate(None, _CTRL_BYTE_SET) if part_has_ctrl else part
        if arrow_space_pending and raw_non_ws:
            has_arrow_space = True
            arrow_space_pending = False

        # Collect cleaned prefix (up to 512 chars) and track leading-whitespace + left:/right: match.
        if prefix_len < 512:
            if clean_part:
                head_bytes = clean_part[:2048]
                head_str = head_bytes.decode(errors="replace")
                take_str = head_str[:512 - prefix_len]
                prefix_parts.append(take_str)
                if any_ctrl:
                    raw_prefix_parts.append(part[:2048].decode(errors="replace"))
                prefix_len += len(take_str)
                if prefix_len >= 512:
                    if not part_has_ctrl:
                        rest_bytes = part[len(take_str.encode()):]
                        if rest_bytes:
                            raw_after_prefix_non_ws |= bool(
                                rest_bytes.strip() if rest_bytes.isascii() else rest_bytes.decode(errors="replace").strip()
                            )
                    else:
                        rest_raw = part[2048:]
                        if rest_raw:
                            raw_after_prefix_non_ws |= bool(
                                rest_raw.strip() if rest_raw.isascii() else rest_raw.decode(errors="replace").strip()
                            )
            elif any_ctrl:
                raw_prefix_parts.append(part[:2048].decode(errors="replace"))
                if len(part) > 2048:
                    raw_after_prefix_non_ws |= bool(part[2048:].strip())
        elif raw_non_ws:
            raw_after_prefix_non_ws = True

        if all_leading_ws and clean_part:
            if clean_part.isascii():
                stripped = clean_part.lstrip()
                if stripped:
                    all_leading_ws = False
                    lead_lr = stripped.startswith((b"left:", b"right:"))
            else:
                stripped_s = clean_part.decode(errors="replace").lstrip()
                if stripped_s:
                    all_leading_ws = False
                    lead_lr = stripped_s.startswith(("left:", "right:"))

        # Scan substring needles in C without copying the 256 KiB chunk: check `clean_part` + 64-byte boundary bridge.
        bridge = overlap + clean_part[:32] if overlap else b""
        if not has_panic and (b"panicked at" in clean_part or (bridge and b"panicked at" in bridge)):
            has_panic = True
        if not has_failed and (b"FAILED" in clean_part or (bridge and b"FAILED" in bridge)):
            has_failed = True
        if has_failed and not has_test_fail and (b" ... FAILED" in clean_part or (bridge and b" ... FAILED" in bridge)):
            has_test_fail = True
        if not has_assertion and (b"assertion" in clean_part or (bridge and b"assertion" in bridge)):
            has_assertion = True
        if not has_arrow and (b"-->" in clean_part or (bridge and b"-->" in bridge)):
            has_arrow = True
        if has_arrow and not has_arrow_space:
            apos = clean_part.find(b"--> ")
            if apos >= 0:
                after_a = clean_part[apos + 4:]
                if after_a and (bool(after_a.strip()) if after_a.isascii() else bool(after_a.decode(errors="replace").strip())):
                    has_arrow_space = True
                else:
                    arrow_space_pending = True
            elif bridge:
                bpos = bridge.find(b"--> ")
                if bpos >= 0:
                    after_b = bridge[bpos + 4:]
                    if after_b and (bool(after_b.strip()) if after_b.isascii() else bool(after_b.decode(errors="replace").strip())):
                        has_arrow_space = True
                    else:
                        arrow_space_pending = True
        if len(clean_part) >= 32:
            overlap = clean_part[-32:]
        else:
            overlap = (overlap + clean_part)[-32:]
        if done:
            break

    if utf8_carry:
        tail_s = utf8_carry.decode(errors="replace")
        if prefix_len < 512:
            prefix_parts.append(tail_s.translate(ctrl)[:512 - prefix_len])
            if any_ctrl:
                raw_prefix_parts.append(tail_s)
        elif tail_s.strip():
            raw_after_prefix_non_ws = True

    prefix = "".join(prefix_parts)
    if raw_after_prefix_non_ws:
        head = prefix
    elif any_ctrl and raw_prefix_parts:
        head = "".join(raw_prefix_parts).rstrip().translate(ctrl)[:512]
    else:
        head = prefix.rstrip()
    exact_full = not raw_after_prefix_non_ws
    return (
        head, exact_full, has_panic, has_failed, has_test_fail, has_assertion,
        has_arrow, has_arrow_space, lead_lr, next_carry, start_off + total_raw,
    )


def _read_tail(stream, total_lines, ansi_sub, ctrl, long_spans=()):
    """Read the last 3 non-empty cleaned lines from EOF in O(1) memory and O(N) time."""
    tail = deque(maxlen=3)
    if total_lines <= 0:
        return tail
    pos = stream.seek(0, os.SEEK_END)
    if pos == 0:
        return tail
    cur_no = total_lines
    pending: list[bytes] = []
    first_block = True
    span_idx = len(long_spans) - 1
    while pos > 0 and len(tail) < 3:
        while span_idx >= 0 and long_spans[span_idx][1] > pos:
            span_idx -= 1
        if span_idx >= 0 and not pending and pos == long_spans[span_idx][1]:
            s_off, _, lno, preview = long_spans[span_idx]
            span_idx -= 1
            if preview:
                tail.appendleft((lno, preview))
            cur_no = lno - 1
            pos = s_off
            first_block = False
            continue
        take = min(65536, pos)
        if span_idx >= 0 and pos - take < long_spans[span_idx][1] < pos:
            take = pos - long_spans[span_idx][1]
        pos -= take
        stream.seek(pos)
        block = stream.read(take)
        if first_block:
            first_block = False
            if block.endswith(b"\n"):
                block = block[:-1]
        if b"\n" not in block:
            pending.append(block)
            if pos > 0:
                continue
            rows = [b"".join(reversed(pending))]
            pending.clear()
        else:
            parts = block.split(b"\n")
            if pending:
                pending.append(parts[-1])
                parts[-1] = b"".join(reversed(pending))
                pending.clear()
            if pos > 0:
                pending.append(parts[0])
                rows = parts[1:]
            else:
                rows = parts
        for raw in reversed(rows):
            line = raw.decode(errors="replace").rstrip()
            line = ansi_sub("", line) if "\x1b" in line else line.translate(ctrl)
            if line:
                tail.appendleft((cur_no, line[:240]))
                if len(tail) == 3:
                    break
            cur_no -= 1
    return tail
