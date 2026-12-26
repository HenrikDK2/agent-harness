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
_NODE_LOCATION = re.compile(r"^test at .+:\d+:\d+$")
_ANSI = re.compile(r"\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b\[[0-?]*[ -/]*[@-~]|[\x00-\x08\x0b-\x1f\x7f]")
_CTRL = str.maketrans("","","".join(chr(c) for c in (*range(0,9),*range(11,32),127)))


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


def pytest_details(lines: list[str], at: int) -> list[int]:
    target = lines[at].split(" ",1)[1].split(" - ",1)[0].split("::")
    path = target[0]
    names = {target[-1],".".join(target[1:])} if len(target)>1 else {path,"ERROR collecting "+path}
    frame_re = re.compile(r"^\s*(.+):\d+:(?:\s|$)")
    candidates = []
    details = []
    frame = None
    active = False
    for i in range(at):
        line = lines[i]
        if re.fullmatch(r"[=_]+ .* [=_]+",line):
            if active and (details or frame is not None):
                matches_path = frame is not None and frame_re.match(lines[frame])[1].endswith(path)
                candidates.append((matches_path,details[-5:]+([frame] if frame is not None else [])))
            heading = line.strip("_ ")
            active = line.startswith("_") and (
                heading in names or any(heading.endswith(" of "+name) for name in names))
            details = []
            frame = None
        elif active:
            if line.startswith("E   "):
                details.append(i)
            elif frame_re.match(line):
                frame = i
    return sorted(max(candidates,key=lambda pair:pair[0])[1]) if candidates else []


def details(lines: list[str], at: int, kind: str = "") -> list[int]:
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
            elif re.match(r"\w+: ",text):
                block = False
            elif block and text:
                found.append(i)
        return found[:6]
    if kind=="tap" and (_NODE_LOCATION.fullmatch(head) or head.startswith("✖ ")):
        return spec_details(lines,at)
    if kind=="pytest" and head.startswith(("FAILED ","ERROR ")):
        return pytest_details(lines,at)
    if re.match(r"(?:FAIL|ERROR): ",head):
        # unittest: the innermost frame and the exception line.
        frame = None
        for i in range(at+1,min(len(lines),at+200)):
            if re.match(r"(?:FAIL|ERROR): |={20}",lines[i]):
                break
            if re.match(r'\s+File "',lines[i]):
                frame = i
            elif frame is not None and re.match(r"[\w.]+(?::|$)",lines[i]):
                found = [frame,i]
        return found
    if head.startswith("error"):
        return [i for i in range(at+1,min(len(lines),at+6)) if lines[i].lstrip().startswith("--> ")][:1]
    return found


def excerpt(lines: list[str], headlines: list[int], kind: str = "") -> list[str]:
    """The first eight failures, each with its details, within 3,000 bytes."""
    rows: dict[int,str] = {}
    size = 0
    for at in headlines[:8]:
        for i in (at,*details(lines,at,kind)):
            row = f"{i+1}: {lines[i].rstrip()[:240]}"
            if i in rows or i!=at and size+len(row.encode())>3000:
                continue
            rows[i] = row
            size += len(row.encode())+1
    return [rows[i] for i in sorted(rows)]


def summary(path: Path, kind: str, meta: dict[str,object]) -> list[str]:
    raw_text = path.read_bytes().decode(errors="replace")
    clean_text = _ANSI.sub("",raw_text) if "\x1b" in raw_text else raw_text.translate(_CTRL)
    lines = clean_text.splitlines()
    failures = [i for i,s in enumerate(lines)
                if re.search(r"(?i)^\s*(?:error\b|fail(?:ed|ure)?\b|not ok\b|fatal:)|\b[1-9]\d* failed\b",s)]
    count = 0
    failed = 0
    warnings = sum(s.lstrip().startswith("warning") for s in lines)
    if kind=="bound":    # the project's own command: the exit status is the result
        failures,count = failures if meta["exit"] else [],1
    elif kind=="silent":
        count = int(not raw_text)
    elif kind=="build":
        last_nonempty = next((s for s in reversed(lines) if s.strip()),"")
        count = int(bool(re.match(r"^\s*Finished .+ in \S+",last_nonempty)))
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
        match = re.search(r"Summary\s+.*?(\d{1,18}) tests? run: (\d{1,18}) passed, 0 skipped\s*$",clean_text)
        if match and match[1]==match[2] and sum(s.lstrip().startswith("Summary") for s in lines)==1:
            count = int(match[1])
    elif kind=="tap":
        totals = re.findall(r"(?m)^([#ℹ]) (tests|pass|fail|cancelled|skipped|todo) (\d{1,18})$",clean_text)
        values = {name:value for _,name,value in totals}
        valid = len(totals)==len(values)==6 and len({prefix for prefix,_,_ in totals})==1
        spec = "✖ failing tests:" in lines
        if spec:
            start = lines.index("✖ failing tests:")+1
            failures = [i-1 if i>start and _NODE_LOCATION.fullmatch(lines[i-1]) else i
                        for i in range(start,len(lines)) if lines[i].startswith("✖ ")]
        else:
            failures = sorted(set(failures) | {i for i,s in enumerate(lines) if s.startswith("✖ ")})
        if valid:
            failed = int(values["fail"])
        if valid and not spec and all(values[k]=="0" for k in ("fail","cancelled","skipped","todo")):
            if values["tests"]==values["pass"]:
                count = int(values["pass"])
                if not meta["exit"]:
                    failures = [i for i in failures if lines[i].lstrip().startswith(("not ok","✖ "))]
    elif kind=="pytest":
        totals = [m[1] for line in lines if (m := _PYTEST_BAR.fullmatch(line))]
        headlines = [i for i,s in enumerate(lines) if s.startswith(("FAILED ","ERROR "))]
        if len(totals)==1:
            counts = [field.split() for field in totals[0].split(", ")]
            values = {word.removesuffix("s") if word in ("errors","warnings") else word:int(num)
                      for num,word in counts}
            if len(values)==len(counts):
                warnings = values.get("warning",0)
                failed = values.get("failed",0)+values.get("error",0)
                if not failed and not any(values.get(k,0) for k in ("skipped","xfailed","xpassed","deselected")):
                    count = values.get("passed",0)
        failures = headlines or ([] if not meta["exit"] and count else failures)
    elif kind=="unittest":
        match = re.search(r"Ran (\d{1,18}) tests? in [\d.]+s\s+OK\s*$",clean_text)
        if match and len(re.findall(r"(?m)^Ran ",clean_text))==1:
            count = int(match[1])
    failed = max(failed,len(failures))
    status = "TIMEOUT" if meta["timeout"] else "FAILED" if meta["exit"] or failed else "PASS" if count else "UNKNOWN"
    meta.update(status=status,passed=count,failed=failed,ignored=0,warnings=warnings)
    return excerpt(lines,failures,kind) or ([s[:240] for s in lines[-3:]] if status!="PASS" else [])
