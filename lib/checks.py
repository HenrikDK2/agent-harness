"""Capture policy shared by the runner and ledger. No shell interpretation."""
from pathlib import Path
import json
import re


_NODE_BAD_LONG = ("--require","--import","--loader","--experimental-loader",
                  "--env-file","--test-reporter","--eval","--print",
                  "--check","--conditions","--redirect-warnings","--test-reporter-destination")
_NODE_BAD_SHORT = ("-r","-e","-p","-c","-C")
_PYTEST_BAD = re.compile(r"^-[qxlfd]*[ocpsv]|^--(?:override-ini|confcutdir|rootdir|pdb|verbose|show-capture|no-header)(?:=|$)")
_PYTEST_COUNTS = r"\d{1,18} (?:passed|failed|errors?|skipped|xfailed|xpassed|deselected|warnings?)"
_PYTEST_BAR = re.compile(r"^={3,} ("+_PYTEST_COUNTS+r"(?:, "+_PYTEST_COUNTS+r")*) in "
                         r"\d+(?:\.\d+)?s(?: \(\d+:\d\d:\d\d\))? ={3,}$")
_PYTEST_BAR_M = re.compile(r"(?m)^={3,} ("+_PYTEST_COUNTS+r"(?:, "+_PYTEST_COUNTS+r")*) in "
                           r"\d+(?:\.\d+)?s(?: \(\d+:\d\d:\d\d\))? ={3,}$")
_PYTEST_HEADING = re.compile(r"^[=_]+ .* [=_]+$")
_PYTEST_HEADING_M = re.compile(r"(?m)^[=_]+ .* [=_]+$")
_PYTEST_FRAME = re.compile(r"^\s*(.+):\d+:(?:\s|$)")
_PYTEST_HEAD = re.compile(r"(?m)^(?:FAILED |ERROR )")
_NODE_LOCATION = re.compile(r"^test at .+:\d+:\d+$")
_ANSI = re.compile(r"\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b\[[0-?]*[ -/]*[@-~]|[\x00-\x08\x0b-\x1f\x7f]")
_CTRL = str.maketrans("","","".join(chr(c) for c in (*range(0,9),*range(11,32),127)))
_CTRL_BYTE_SET = bytes((*range(0,9),*range(11,32),127))
_FAIL_LINE = re.compile(r"(?i)^\s*(?:error\b|fail(?:ed|ure)?\b|not ok\b|fatal:)|\b[1-9]\d* failed\b")
_WARN_LINE_M = re.compile(r"(?m)^[^\S\r\n]*warning")
_BUILD_DONE = re.compile(r"^\s*Finished .+ in \S+")
_NEXTEST_SUM = re.compile(r"Summary\s+.*?(\d{1,18}) tests? run: (\d{1,18}) passed, 0 skipped\s*$")
_NEXTEST_HEAD_M = re.compile(r"(?m)^[^\S\r\n]*Summary")
_TAP_TOTAL_M = re.compile(r"(?m)^([#ℹ]) (tests|pass|fail|cancelled|skipped|todo) (\d{1,18})$")
_UNITTEST_OK = re.compile(r"Ran (\d{1,18}) tests? in [\d.]+s\s+OK\s*$")
_YAML_KV = re.compile(r"\w+: ")
_UT_FAIL = re.compile(r"(?:FAIL|ERROR): ")
_UT_SEP = re.compile(r"(?:FAIL|ERROR): |={20}")
_UT_FILE = re.compile(r'\s+File "')
_UT_EXC = re.compile(r"[\w.]+(?::|$)")
_UNICODE_NL = ("\x85", "\u2028", "\u2029")
_FAIL_NEEDLES = ("error", "fail", "not ok", "fatal:")


def adapter(argv: list[str]) -> str:
    args = argv[1:] if argv[:1]==["bin/run"] else argv
    if args[:1]==["cargo"] and len(args)>1:
        cargo_opts = args[2:args.index("--",2)] if "--" in args[2:] else args[2:]
        for arg in cargo_opts:
            if arg in ("-h","-V") or arg.startswith(("--config","--manifest","--target-dir","--lockfile","--no-run",
                                            "--help","--version","--fix","--artifact-dir","--out-dir","--timings","-Z","-C","+","@")):
                return ""
        if args[1]=="test":
            return "cargo-test"
        if args[1] in ("build","check","clippy"):
            return "build"
        if args[1:3]==["nextest","run"]:
            return "nextest"
        if args==argv and args[1:]==["fmt","--check"]:
            return "silent"
        if args[1]=="metadata" and "--no-deps" in cargo_opts:
            return "metadata"
    if args!=argv:
        return ""
    if args in (["git","diff","--check"],["git","diff","--check","HEAD"],
                ["git","diff","--cached","--check"]):
        return "silent"
    if args[:2]==["node","--test"]:
        node_opts = args[2:args.index("--",2)] if "--" in args[2:] else args[2:]
        for arg in node_opts:
            flag = arg.split("=",1)[0].replace("_","-")
            if (arg.startswith(_NODE_BAD_SHORT)
                    or flag.startswith(("--env-file","--test-reporter"))
                    or flag in _NODE_BAD_LONG):
                return ""
        return "tap"
    if args[:3]==["python3","-m","unittest"]:
        return "unittest"
    if args[:1]==["pytest"] or args[:3]==["python3","-m","pytest"]:
        # Match the options in supportsPytest in shell-guard.ts.
        for i in range(1 if args[0]=="pytest" else 3,len(args)):
            arg = args[i]
            if arg=="--":
                break
            parts = arg.split("=",2)
            option = parts[0]
            value = parts[1] if len(parts)>1 else args[i+1] if i+1<len(args) else ""
            if (_PYTEST_BAD.match(arg) or option=="--capture" and value=="no"
                    or option=="--tb" and value in ("long","full")):
                return ""
        return "pytest"
    return ""


def spec_details(lines: list[str], at: int) -> list[int]:
    found, diff, continuation = [], [], []
    message = frame = stack = False
    for i in range(at+1,len(lines)):
        text = lines[i].strip()
        if _NODE_LOCATION.fullmatch(text) or text.startswith("ℹ "):
            break
        if text.startswith("✖ "):
            if i!=at+1 or not _NODE_LOCATION.fullmatch(lines[at]):
                break
            found.append(i)
        elif text.startswith("at "):
            stack = True
            if not frame and "node:internal/" not in text:
                found.append(i)
                frame = True
        elif text.startswith(("actual:","expected:")):
            found.append(i)
        elif text.startswith(("+ ","- ")):
            if text!="+ actual - expected" and len(diff)<6:
                diff.append(i)
        elif not message and text:
            # The reporter indents a thrown value or an error message.
            found.append(i)
            message = True
        elif not stack and text and len(continuation)<6:
            continuation.append(i)
    return sorted((found+diff+continuation)[:6])


def _find_line_starts(text: str, prefixes: tuple[str, ...]) -> list[int]:
    starts: set[int] = set()
    for p in prefixes:
        if text.startswith(p):
            starts.add(0)
        pat = "\n" + p
        pos = text.find(pat)
        while pos >= 0:
            starts.add(pos + 1)
            pos = text.find(pat, pos + len(pat))
    return sorted(starts)


def _offsets_to_lines(text: str, offsets: list[int]) -> list[int]:
    res: list[int] = []
    pos = 0
    lno = 0
    for off in offsets:
        if off > pos:
            lno += text.count("\n", pos, off)
            pos = off
        res.append(lno)
    return res


def _pytest_sections(lines: list[str], clean_text: str | None = None, simple_nl: bool = False):
    """PERF: CHK1 — index pytest section headers once per summary; tests/capture_perf.py."""
    if clean_text is not None and simple_nl:
        raw_offs = _find_line_starts(clean_text, ("_", "="))
        kept_offs = []
        tlen = len(clean_text)
        for ls in raw_offs:
            le = clean_text.find("\n", ls)
            seg = clean_text[ls:tlen if le < 0 else le]
            if _PYTEST_HEADING.fullmatch(seg):
                kept_offs.append(ls)
        starts = _offsets_to_lines(clean_text, kept_offs)
    else:
        starts = [i for i, line in enumerate(lines) if _PYTEST_HEADING.fullmatch(line)]
    sections = []
    n = len(lines)
    for k, start in enumerate(starts):
        line = lines[start]
        end = starts[k + 1] if k + 1 < len(starts) else n
        sections.append((start, line.startswith("_"), line.strip("_ "), end))
    return sections


def pytest_details(lines: list[str], at: int, *, _sections=None) -> list[int]:
    target = lines[at].split(" ",1)[1].split(" - ",1)[0].split("::")
    path = target[0]
    names = {target[-1],".".join(target[1:])} if len(target)>1 else {path,"ERROR collecting "+path}
    frame_match = _PYTEST_FRAME.match
    sections = _pytest_sections(lines) if _sections is None else _sections
    candidates = []
    for start, is_under, heading, end in sections:
        if end >= at:
            break
        if not is_under:
            continue
        if heading not in names and not any(heading.endswith(" of "+name) for name in names):
            continue
        details = []
        frame = None
        for i in range(start + 1, end):
            line = lines[i]
            if line.startswith("E   "):
                details.append(i)
            elif frame_match(line):
                frame = i
        if details or frame is not None:
            matches_path = frame is not None and frame_match(lines[frame])[1].endswith(path)
            candidates.append((matches_path, details[-5:] + ([frame] if frame is not None else [])))
    return sorted(max(candidates,key=lambda pair:pair[0])[1]) if candidates else []


def details(lines: list[str], at: int, kind: str = "", *, _sections=None) -> list[int]:
    """Rows after a failure headline that say where and why it failed."""
    head = lines[at].lstrip()
    found: list[int] = []
    if head.startswith("not ok"):
        # node:test YAML: location, the message block, then expected and actual.
        block = False
        for i in range(at+1,min(len(lines),at+40)):
            text = lines[i].strip()
            if text in ("...","# Subtest:") or text.startswith(("not ok","ok ","stack:")):
                break
            if text.startswith(("location:","expected:","actual:")):
                found.append(i)
                block = False
            elif text.startswith("error:"):
                block = text in ("error: |-","error: |","error: >-")
                if not block:
                    found.append(i)
            elif _YAML_KV.match(text):
                block = False
            elif block and text:
                found.append(i)
        return found[:6]
    if kind=="tap" and (_NODE_LOCATION.fullmatch(head) or head.startswith("✖ ")):
        return spec_details(lines,at)
    if kind=="pytest" and head.startswith(("FAILED ","ERROR ")):
        return pytest_details(lines,at,_sections=_sections)
    if _UT_FAIL.match(head):
        # unittest: the innermost frame and the exception line.
        frame = None
        for i in range(at+1,min(len(lines),at+200)):
            if _UT_SEP.match(lines[i]):
                break
            if _UT_FILE.match(lines[i]):
                frame = i
            elif frame is not None and _UT_EXC.match(lines[i]):
                found = [frame,i]
        return found
    if head.startswith("error"):
        return [i for i in range(at+1,min(len(lines),at+6)) if lines[i].lstrip().startswith("--> ")][:1]
    return found


def excerpt(lines: list[str], headlines: list[int], kind: str = "", *, _sections=None) -> list[str]:
    """The first eight failures, each with its details, within 3,000 bytes."""
    rows: dict[int,str] = {}
    size = 0
    for at in headlines[:8]:
        for i in (at,*details(lines,at,kind,_sections=_sections)):
            row = f"{i+1}: {lines[i].rstrip()[:240]}"
            if i in rows or i!=at and size+len(row.encode())>3000:
                continue
            rows[i] = row
            size += len(row.encode())+1
    return [rows[i] for i in sorted(rows)]


def summary(path: Path, kind: str, meta: dict[str,object]) -> list[str]:
    # PERF: CHK1 — prefilter TAP/unittest/pytest checks before regexes; tests/capture_perf.py.
    raw_bytes = path.read_bytes()
    raw_text = raw_bytes.decode(errors="replace")
    if len(raw_bytes.translate(None, _CTRL_BYTE_SET)) == len(raw_bytes):
        clean_text = raw_text
    else:
        clean_text = _ANSI.sub("",raw_text) if "\x1b" in raw_text else raw_text.translate(_CTRL)
    is_ascii = clean_text.isascii()
    simple_nl = is_ascii or not any(ch in clean_text for ch in _UNICODE_NL)
    lines_cache: list[str] | None = None

    def get_lines() -> list[str]:
        nonlocal lines_cache
        if lines_cache is None:
            if simple_nl:
                lines_cache = clean_text[:-1].split("\n") if clean_text.endswith("\n") else (
                    clean_text.split("\n") if clean_text else []
                )
            else:
                lines_cache = clean_text.splitlines()
        return lines_cache

    def scan_failures() -> list[int]:
        if not clean_text:
            return []
        if not is_ascii:
            return [i for i,s in enumerate(get_lines()) if _FAIL_LINE.search(s)]
        lo = clean_text.lower()
        present = [n for n in _FAIL_NEEDLES if n in lo]
        if not present:
            return []
        cand_offs: set[int] = set()
        tlen = len(clean_text)
        for needle in present:
            pos = lo.find(needle)
            while pos >= 0:
                ls = clean_text.rfind("\n", 0, pos) + 1
                cand_offs.add(ls)
                ne = clean_text.find("\n", pos)
                if ne < 0:
                    break
                pos = lo.find(needle, ne + 1)
        matched_offs = []
        fail_search = _FAIL_LINE.search
        for ls in sorted(cand_offs):
            le = clean_text.find("\n", ls)
            if fail_search(clean_text[ls:tlen if le < 0 else le]):
                matched_offs.append(ls)
        return _offsets_to_lines(clean_text, matched_offs)

    def count_warnings() -> int:
        if "warning" not in clean_text:
            return 0
        if simple_nl:
            return sum(1 for _ in _WARN_LINE_M.finditer(clean_text))
        return sum(s.lstrip().startswith("warning") for s in get_lines())

    count = 0
    failed = 0
    warnings = -1
    failures: list[int] | None = None
    sections = None
    if kind=="bound":    # the project's own command: the exit status is the result
        failures,count = (scan_failures() if meta["exit"] else []),1
    elif kind=="silent":
        count = int(not raw_text)
    elif kind=="build":
        last_nonempty = next((s for s in reversed(get_lines()) if s.strip()),"")
        count = int(bool(_BUILD_DONE.match(last_nonempty)))
    elif kind=="metadata":
        try:
            value: object = json.loads(clean_text)
            if isinstance(value,dict) and value.get("version")==1 and isinstance(value.get("packages"),list):
                count = len(value["packages"])
                if not meta["exit"]:
                    failures = []
        except (ValueError,RecursionError):
            count = 0
    elif kind=="nextest":
        match = _NEXTEST_SUM.search(clean_text)
        if match and match[1]==match[2]:
            sum_count = sum(1 for _ in _NEXTEST_HEAD_M.finditer(clean_text)) if simple_nl else sum(
                s.lstrip().startswith("Summary") for s in get_lines()
            )
            if sum_count==1:
                count = int(match[1])
    elif kind=="tap":
        if "#" in clean_text or "ℹ" in clean_text:
            if simple_nl:
                totals = []
                tlen = len(clean_text)
                for ls in _find_line_starts(clean_text, ("# ", "ℹ ")):
                    le = clean_text.find("\n", ls)
                    m = _TAP_TOTAL_M.match(clean_text, ls, tlen if le < 0 else le)
                    if m:
                        totals.append(m.groups())
            else:
                totals = _TAP_TOTAL_M.findall(clean_text)
        else:
            totals = []
        values = {name:value for _,name,value in totals}
        valid = len(totals)==len(values)==6 and len({prefix for prefix,_,_ in totals})==1
        spec = "✖ failing tests:" in clean_text and "✖ failing tests:" in get_lines()
        if spec:
            lines = get_lines()
            start = lines.index("✖ failing tests:")+1
            failures = [i-1 if i>start and _NODE_LOCATION.fullmatch(lines[i-1]) else i
                        for i in range(start,len(lines)) if lines[i].startswith("✖ ")]
        else:
            failures = scan_failures()
            if "✖ " in clean_text:
                crosses = _offsets_to_lines(clean_text, _find_line_starts(clean_text, ("✖ ",))) if simple_nl else [
                    i for i,s in enumerate(get_lines()) if s.startswith("✖ ")
                ]
                if crosses:
                    failures = sorted(set(failures) | set(crosses))
        if valid:
            failed = int(values["fail"])
        if valid and not spec and all(values[k]=="0" for k in ("fail","cancelled","skipped","todo")):
            if values["tests"]==values["pass"]:
                count = int(values["pass"])
                if not meta["exit"] and failures:
                    lines = get_lines()
                    failures = [i for i in failures if lines[i].lstrip().startswith(("not ok","✖ "))]
    elif kind=="pytest":
        if "===" in clean_text:
            if simple_nl:
                totals = []
                tlen = len(clean_text)
                for ls in _find_line_starts(clean_text, ("===",)):
                    le = clean_text.find("\n", ls)
                    m = _PYTEST_BAR.fullmatch(clean_text[ls:tlen if le < 0 else le])
                    if m:
                        totals.append(m[1])
            else:
                totals = [m[1] for line in get_lines() if (m := _PYTEST_BAR.fullmatch(line))]
        else:
            totals = []
        if "FAILED " in clean_text or "ERROR " in clean_text:
            headlines = _offsets_to_lines(clean_text, _find_line_starts(clean_text, ("FAILED ", "ERROR "))) if simple_nl else [
                i for i,s in enumerate(get_lines()) if s.startswith(("FAILED ","ERROR "))
            ]
        else:
            headlines = []
        if len(totals)==1:
            counts = [field.split() for field in totals[0].split(", ")]
            values = {word.removesuffix("s") if word in ("errors","warnings") else word:int(num)
                      for num,word in counts}
            if len(values)==len(counts):
                warnings = values.get("warning",0)
                failed = values.get("failed",0)+values.get("error",0)
                if not failed and not any(values.get(k,0) for k in ("skipped","xfailed","xpassed","deselected")):
                    count = values.get("passed",0)
        failures = headlines or ([] if not meta["exit"] and count else scan_failures())
        if failures:
            sections = _pytest_sections(get_lines(), clean_text, simple_nl)
    elif kind=="unittest":
        if simple_nl:
            ran_count = clean_text.count("\nRan ") + int(clean_text.startswith("Ran "))
            if ran_count == 1:
                rpos = 0 if clean_text.startswith("Ran ") else clean_text.find("\nRan ") + 1
                match = _UNITTEST_OK.search(clean_text, rpos)
                if match:
                    count = int(match[1])
        else:
            match = _UNITTEST_OK.search(clean_text)
            if match and len(re.findall(r"(?m)^Ran ", clean_text)) == 1:
                count = int(match[1])
    if failures is None:
        failures = scan_failures()
    if warnings < 0:
        warnings = count_warnings()
    failed = max(failed,len(failures))
    status = "TIMEOUT" if meta["timeout"] else "FAILED" if meta["exit"] or failed else "PASS" if count else "UNKNOWN"
    meta.update(status=status,passed=count,failed=failed,ignored=0,warnings=warnings)
    if failures:
        return excerpt(get_lines(),failures,kind,_sections=sections)
    if status=="PASS":
        return []
    return [s[:240] for s in get_lines()[-3:]]
