"""Capture policy shared by the runner and ledger. No shell interpretation."""
from pathlib import Path
import json
import re


_NODE_BAD_LONG = ("--require","--import","--loader","--experimental-loader",
                  "--env-file","--test-reporter","--eval","--print",
                  "--check","--conditions","--redirect-warnings","--test-reporter-destination")
_NODE_BAD_SHORT = ("-r","-e","-p","-c","-C")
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
    return ""


def details(lines: list[str], at: int) -> list[int]:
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


def excerpt(lines: list[str], headlines: list[int]) -> list[str]:
    """The first eight failures, each with its details, within 3,000 bytes."""
    rows: dict[int,str] = {}
    size = 0
    for at in headlines[:8]:
        for i in (at,*details(lines,at)):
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
        totals = re.findall(r"(?m)^# (tests|pass|fail|cancelled|skipped|todo) (\d{1,18})$",clean_text)
        values = dict(totals)
        if len(totals)==len(values)==6 and all(values[k]=="0" for k in ("fail","cancelled","skipped","todo")):
            if values["tests"]==values["pass"]:
                count = int(values["pass"])
                if not meta["exit"]:
                    failures = [i for i in failures if lines[i].lstrip().startswith("not ok")]
    elif kind=="unittest":
        match = re.search(r"Ran (\d{1,18}) tests? in [\d.]+s\s+OK\s*$",clean_text)
        if match and len(re.findall(r"(?m)^Ran ",clean_text))==1:
            count = int(match[1])
    status = "TIMEOUT" if meta["timeout"] else "FAILED" if meta["exit"] or failures else "PASS" if count else "UNKNOWN"
    meta.update(status=status,passed=count,failed=len(failures),ignored=0,
                warnings=sum(s.lstrip().startswith("warning") for s in lines))
    return excerpt(lines,failures) or ([s[:240] for s in lines[-3:]] if status!="PASS" else [])
