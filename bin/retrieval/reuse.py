"""Passing checks, keyed by their inputs. A doubt means no key, and no key means the check runs."""
import fnmatch
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
from store import cache_home, digest, git

# Read from HEAD: an uncommitted edit must not narrow what counts.
CONFIG = ".agent-checks.json"
VOLATILE = re.compile(r"PWD|OLDPWD|SHLVL|_|COLUMNS|LINES|TERM.*|SSH_.*|OPENCODE.*|CLAUDE.*|AGENT_.*|INVOCATION_ID")
TIMED = re.compile(r"(?i)bench|perf|timing")
KEEP = 500


def config():
    try:
        data = json.loads(git("show","HEAD:"+CONFIG))
    except ValueError:
        return {}
    return data if isinstance(data,dict) else {}


def bound(argv):
    """A command the project committed as a check, for any language or build tool."""
    return next((c for c in config().get("checks",[]) if c.get("run")==argv),{})


def matches(path,globs):
    return any(fnmatch.fnmatchcase(path,g) for g in globs)


def content(full):
    """What `git ls-files -s` would list, so committing a file does not change its hash."""
    if full.is_symlink():
        mode,data = "120000",os.fsencode(os.readlink(full))
    elif full.is_file():
        mode,data = "100755" if full.stat().st_mode & 0o100 else "100644",full.read_bytes()
    else:
        raise ValueError("cannot hash a directory")
    return f"{mode} {hashlib.sha1(b'blob %d\0'%len(data)+data).hexdigest()} 0"


def files(root,rule,extra):
    top = ("-C",str(root))
    if any(row[:1].islower() or row[:1]=="S" for row in git(*top,"ls-files","-v").decode().splitlines()):
        raise ValueError("git hides changes to some files")
    found = {}
    for row in git(*top,"ls-files","-s","-z").decode().split("\0"):
        if row:
            meta,path = row.split("\t",1)
            found[path] = meta
    status = git(*top,"status","--porcelain","-z","--untracked-files=all","--no-renames").decode()
    for row in status.split("\0"):
        if row:
            path = root/row[3:]
            if path.exists() or path.is_symlink():
                found[row[3:]] = content(path)
            else:
                found.pop(row[3:],None)
    for glob in extra:    # inputs that Git ignores
        for full in root.glob(glob):
            if full.is_file():
                found[full.relative_to(root).as_posix()] = content(full)
    only,ignore = rule.get("only",[]),rule.get("ignore",[])
    found = {p:v for p,v in found.items() if p==CONFIG or (not only or matches(p,only)) and not matches(p,ignore)}
    # Comment detection: the project's filter prints a file without its comments. Failure keeps the file as is.
    for glob,strip in rule.get("comments",{}).items():
        for path in found:
            full = root/path
            if path!=CONFIG and matches(path,[glob]) and full.is_file() and not full.is_symlink():
                out = subprocess.run(strip,input=full.read_bytes(),capture_output=True,cwd=root,timeout=60)
                if not out.returncode:
                    found[path] = f"{full.stat().st_mode & 0o111} stripped {digest(out.stdout)}"
    return found


def tools(argv):
    names = {argv[0]} | ({"cargo","rustc"} if "cargo" in argv else set())
    found = []
    for name in sorted(names):
        path = shutil.which(name) or name
        info = os.stat(path)
        version = subprocess.run([name,"-vV" if name=="rustc" else "--version"],
                                 capture_output=True,timeout=60).stdout if name in ("rustc","node","python3") else b""
        found.append([os.path.realpath(path),info.st_size,info.st_mtime_ns,version.decode(errors="replace")])
    return found


def fingerprint(argv,mode):
    """None: never reuse or store this request."""
    try:
        settings = config()
        if TIMED.search(" ".join(argv)) or any(argv[:len(p)]==p for p in settings.get("never",[])):
            return None
        root = Path(git("rev-parse","--show-toplevel").decode().rstrip("\n"))
        env = sorted((k,v) for k,v in os.environ.items() if not VOLATILE.fullmatch(k))
        return digest(json.dumps([mode,argv,os.path.relpath(os.getcwd(),root),env,tools(argv),settings,
                                  sorted(files(root,bound(argv),settings.get("inputs",[])).items())]))
    except (OSError,ValueError,TypeError,AttributeError,subprocess.SubprocessError):
        return None


def at(sha,clean):
    """The commit a pass is reported with; uncommitted files are not in it."""
    return sha if clean else sha+" with uncommitted changes"


def folder():
    return cache_home()/"agent-passes"/digest(git("rev-parse","--show-toplevel").rstrip(b"\n"))


def entry(key):
    try:
        data = json.loads((folder()/(key+".json")).read_bytes())
    except (OSError,ValueError):
        return {}
    return data if isinstance(data,dict) else {}


def lookup(key):
    """A pass, unless the same inputs ever failed: that check is flaky."""
    row = entry(key) if key else {}
    return row if row.get("sha") and not row.get("failed") else {}


def record(key,passed,sha,log):
    if not key:
        return
    row = entry(key)
    row.update(dict(sha=sha,log=log) if passed else dict(failed=True))
    where = folder()
    where.mkdir(mode=0o700,parents=True,exist_ok=True)
    temporary = where/f"{key}.{os.getpid()}"
    temporary.write_text(json.dumps(row))
    os.replace(temporary,where/(key+".json"))
    for old in sorted(where.glob("*.json"),key=lambda p:p.stat().st_mtime_ns,reverse=True)[KEEP:]:
        old.unlink(missing_ok=True)
