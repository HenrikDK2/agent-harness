"""Capture policy shared by the runner and ledger. No shell interpretation."""
from pathlib import Path
import json
import re


def adapter(argv: list[str]) -> str:
    args = argv[1:] if argv[:1]==["bin/run"] else argv
    if args[:1]==["cargo"] and len(args)>1:
        for arg in args[2:]:
            if arg=="--":
                break
            if arg.startswith(("--config","--manifest","--target-dir","--lockfile","--no-run",
                               "--help","--version","-h","-Z","-C","+","@")):
                return ""
        if args[1]=="test":
            return "cargo-test"
        if args[1] in ("build","check","clippy"):
            return "build"
        if args[1:3]==["nextest","run"]:
            return "nextest"
        if args==argv and args[1:]==["fmt","--check"]:
            return "silent"
        if args[1]=="metadata" and "--no-deps" in args:
            return "metadata"
    if args!=argv:
        return ""
    if args in (["git","diff","--check"],["git","diff","--check","HEAD"],
                ["git","diff","--cached","--check"]):
        return "silent"
    if args[:2]==["node","--test"]:
        return "tap"
    if args[:2]==["python3","-m"] and args[2:3]==["unittest"]:
        return "unittest"
    return ""


def summary(path: Path, kind: str, meta: dict[str,object]) -> list[str]:
    text = path.read_bytes().decode(errors="replace")
    lines = re.sub(r"\x1b\[[\d;]*m","",text).splitlines()
    failures = [f"{i}: {s[:240]}" for i,s in enumerate(lines,1)
                if re.search(r"(?i)^\s*(?:error\b|fail(?:ed|ure)?\b|not ok\b|fatal:)|\b[1-9]\d* failed\b",s)]
    count = 0
    if kind=="silent":
        count = int(not text)
    elif kind=="build":
        count = int(bool(lines and re.match(r"^\s*Finished .+ in \S+",lines[-1])))
    elif kind=="metadata":
        try:
            value: object = json.loads(text)
            if isinstance(value,dict) and value.get("version")==1 and isinstance(value.get("packages"),list):
                count = len(value["packages"])
        except (ValueError,RecursionError):
            count = 0
    elif kind=="nextest":
        match = re.search(r"Summary\s+.*?(\d+) tests? run: (\d+) passed, 0 skipped\s*$","\n".join(lines))
        if match and match[1]==match[2] and sum(s.lstrip().startswith("Summary") for s in lines)==1:
            count = int(match[1])
    elif kind=="tap":
        totals = re.findall(r"(?m)^# (tests|pass|fail|cancelled|skipped|todo) (\d+)$",text)
        values = dict(totals)
        if len(totals)==len(values)==6 and all(values[k]=="0" for k in ("fail","cancelled","skipped","todo")):
            if values["tests"]==values["pass"]:
                count = int(values["pass"])
    elif kind=="unittest":
        match = re.search(r"Ran (\d+) tests? in [\d.]+s\s+OK\s*$",text)
        if match and len(re.findall(r"(?m)^Ran ",text))==1:
            count = int(match[1])
    status = "TIMEOUT" if meta["timeout"] else "FAILED" if meta["exit"] or failures else "PASS" if count else "UNKNOWN"
    meta.update(status=status,passed=count,failed=len(failures),ignored=0,
                warnings=sum(s.lstrip().startswith("warning") for s in lines))
    return failures[:8] or ([s[:240] for s in lines[-3:]] if status!="PASS" else [])
