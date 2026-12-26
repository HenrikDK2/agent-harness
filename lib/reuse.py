"""Passing checks, keyed by their inputs. A doubt means no key, and no key means the check runs."""
import fcntl
import fnmatch
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
from store import cache_home, digest, git

# Read from HEAD: an uncommitted edit must not narrow what counts.
CONFIG = ".agent-checks.json"
VOLATILE = re.compile(r"PWD|OLDPWD|SHLVL|_|COLUMNS|LINES|TERM.*|SSH_.*|OPENCODE.*|CLAUDE.*|AGENT_.*|T3CODE_.*|T3_ACP_MCP_.*|ANTIGRAVITY_.*|INVOCATION_ID")
TIMED = re.compile(r"(?i)bench|perf|timing")
KEEP = 500
STRIP_KEEP = 2000
MAX_SYMLINK_TARGET = 32*1024*1024


def repo_root():
    return Path(git("rev-parse","--show-toplevel").decode().rstrip("\n"))


def config(root=None):
    try:
        args = ("-C",str(root),"show","HEAD:"+CONFIG) if root is not None else ("show","HEAD:"+CONFIG)
        data = json.loads(git(*args))
    except ValueError:
        return {}
    return data if isinstance(data,dict) else {}


def bound(argv, settings=None):
    """A command the project committed as a check, for any language or build tool."""
    data = config() if settings is None else settings
    if not isinstance(data,dict):
        raise ValueError(f"invalid {CONFIG}: expected object")
    checks = data.get("checks",[])
    if not isinstance(checks,list) or not all(isinstance(c,dict) for c in checks):
        raise ValueError(f"invalid {CONFIG}: checks must be a list of objects")
    return next((c for c in checks if c.get("run")==argv),{})


def matches(path,globs):
    return any(fnmatch.fnmatchcase(path,g) for g in globs)


def _content_with_target(full):
    link = os.fsencode(os.readlink(full))
    fd = os.open(full,os.O_RDONLY | os.O_NONBLOCK)
    try:
        info = os.fstat(fd)
        if not stat.S_ISREG(info.st_mode) or info.st_size>MAX_SYMLINK_TARGET:
            raise ValueError("cannot hash symlink target")
        h = hashlib.sha256()
        total = 0
        with os.fdopen(fd,"rb",closefd=False) as fh:
            for chunk in iter(lambda: fh.read(65536),b""):
                total += len(chunk)
                if total>MAX_SYMLINK_TARGET:
                    raise ValueError("symlink target exceeds limit")
                h.update(chunk)
    finally:
        os.close(fd)
    link_sha = hashlib.sha1(b"blob %d\0"%len(link)+link).hexdigest()
    target_mode = "100755" if info.st_mode & 0o100 else "100644"
    return f"120000 {link_sha} 0 -> {target_mode} {h.hexdigest()}"


def content(full):
    """What `git ls-files -s` would list, so committing a file does not change its hash."""
    if full.is_symlink():
        return _content_with_target(full)
    if full.is_file():
        mode,data = "100755" if full.stat().st_mode & 0o100 else "100644",full.read_bytes()
    else:
        raise ValueError("cannot hash a directory")
    return f"{mode} {hashlib.sha1(b'blob %d\0'%len(data)+data).hexdigest()} 0"


def _check_submodule(sub, oid):
    if sub.is_symlink():
        raise ValueError("symlink submodule")
    if not os.path.lexists(sub/".git"):
        return
    if git("-C",str(sub),"status","--porcelain","-z","--untracked-files=all","--ignore-submodules=none"):
        raise ValueError("dirty submodule")
    head = git("-C",str(sub),"rev-parse","--verify","HEAD").decode().strip()
    if head!=oid:
        raise ValueError("submodule HEAD mismatch")


def raw_files(root, extra):
    top = ("-C",str(root))
    found = {}
    gitlinks = {}
    symlinks = set()
    for row in git(*top,"ls-files","-s","-v","-z").decode().split("\0"):
        if not row:
            continue
        tag = row[:1]
        if tag.islower() or tag=="S":
            raise ValueError("git hides changes to some files")
        meta,path = row[2:].split("\t",1)
        found[path] = meta
        if meta.startswith("160000 "):
            gitlinks[path] = meta.split()[1]
        elif meta.startswith("120000 "):
            symlinks.add(path)
    status = git(*top,"status","--porcelain","-z","--untracked-files=all","--no-renames","--ignore-submodules=none").decode()
    for row in status.split("\0"):
        if row:
            rel = row[3:]
            path = root/rel
            symlinks.discard(rel)
            if path.exists() or path.is_symlink():
                found[rel] = content(path)
            else:
                found.pop(rel,None)
                gitlinks.pop(rel,None)
    for rel,oid in gitlinks.items():
        _check_submodule(root/rel,oid)
    for rel in symlinks:
        found[rel] = content(root/rel)
    for glob in extra:    # inputs that Git ignores
        for full in root.glob(glob):
            if full.is_file() or full.is_symlink():
                found[full.relative_to(root).as_posix()] = content(full)
    return found


def _strip_cmd_id(root, strip, all_files):
    if not strip:
        return ""
    exe = shutil.which(strip[0]) or strip[0]
    try:
        info = os.stat(exe)
        exe_meta = [os.path.realpath(exe),info.st_size,info.st_mtime_ns]
    except OSError:
        exe_meta = [exe]
    parts = [strip,exe_meta]
    for arg in strip[1:]:
        if not arg or arg.startswith("-"):
            continue
        if arg in all_files:
            parts.append([arg,all_files[arg]])
        else:
            candidate = root/arg
            if candidate.is_file() or candidate.is_symlink():
                parts.append([arg,content(candidate)])
    return digest(json.dumps(parts))


def _load_strip_cache(path):
    try:
        data = json.loads(path.read_bytes())
        return data if isinstance(data,dict) else {}
    except (OSError,ValueError):
        return {}


def _save_strip_cache(path, data):
    if len(data)>STRIP_KEEP:
        for k in list(data.keys())[:-STRIP_KEEP]:
            data.pop(k,None)
    path.parent.mkdir(mode=0o700,parents=True,exist_ok=True)
    tmp = path.with_name(f"{path.name}.{os.getpid()}.tmp")
    try:
        with (path.parent/".strips.lock").open("a") as lock:
            fcntl.flock(lock,fcntl.LOCK_EX)
            merged = _load_strip_cache(path)
            merged.update(data)
            if len(merged)>STRIP_KEEP:
                for k in list(merged.keys())[:-STRIP_KEEP]:
                    merged.pop(k,None)
            with tmp.open("w",encoding="utf-8") as fh:
                json.dump(merged,fh,separators=(",",":"))
                fh.flush()
                os.fsync(fh.fileno())
            os.replace(tmp,path)
    finally:
        tmp.unlink(missing_ok=True)


def files(root,rule,extra,*,all_files=None):
    all_raw = raw_files(root,extra) if all_files is None else all_files
    only,ignore = rule.get("only",[]),rule.get("ignore",[])
    found = {p:v for p,v in all_raw.items() if p==CONFIG or (not only or matches(p,only)) and not matches(p,ignore)}
    comments = rule.get("comments",{})
    if not comments:
        return found
    # PERF: REUSE1 — cache comment-strip digests by (strip tool + script + file blob SHA); tests/reuse.py.
    cache_path = cache_home()/"agent-passes"/"strips"/(digest(os.fsencode(str(root)))+".json")
    strip_cache = _load_strip_cache(cache_path)
    dirty = False
    for glob,strip in comments.items():
        cmd_id = _strip_cmd_id(root,strip,all_raw)
        pending = []
        for path in found:
            if path==CONFIG or not matches(path,[glob]):
                continue
            full = root/path
            if not full.is_file() or full.is_symlink():
                continue
            raw_sig = found[path]
            entry_key = f"{cmd_id}:{raw_sig}"
            cached = strip_cache.get(entry_key)
            if isinstance(cached,str):
                found[path] = cached
                continue
            pending.append((path,full,entry_key))
        def run_strip(item):
            _path,full,_key = item
            out = subprocess.run(strip,input=full.read_bytes(),capture_output=True,cwd=root,timeout=60)
            if out.returncode:
                return None
            return f"{full.stat().st_mode & 0o111} stripped {digest(out.stdout)}"
        if len(pending)>1:
            from concurrent.futures import ThreadPoolExecutor
            with ThreadPoolExecutor(max_workers=min(4,os.cpu_count() or 1)) as pool:
                results = list(pool.map(run_strip,pending))
        else:
            results = [run_strip(item) for item in pending]
        for (path,_full,entry_key),stripped in zip(pending,results):
            if stripped is not None:
                found[path] = stripped
                strip_cache[entry_key] = stripped
                dirty = True
    if dirty:
        _save_strip_cache(cache_path,strip_cache)
    return found


def tools(argv):
    import sys
    names = {argv[0]} | ({"cargo","rustc"} if "cargo" in argv else set())
    found = []
    self_py = os.path.realpath(sys.executable)
    for name in sorted(names):
        path = shutil.which(name) or name
        info = os.stat(path)
        real = os.path.realpath(path)
        if name=="python3" and real==self_py:
            ver = f"Python {sys.version_info[0]}.{sys.version_info[1]}.{sys.version_info[2]}\n"
        elif name in ("rustc","node","python3"):
            ver = subprocess.run([name,"-vV" if name=="rustc" else "--version"],
                                 capture_output=True,timeout=60).stdout.decode(errors="replace")
        else:
            ver = ""
        found.append([real,info.st_size,info.st_mtime_ns,ver])
    return found


def fingerprint(argv,mode,*,root=None,settings=None,snapshot=None):
    """None: never reuse or store this request. If snapshot is a dict, reuse/populate raw state."""
    try:
        if root is None:
            root = repo_root()
        if settings is None:
            settings = config(root)
        never = settings.get("never",[])
        if not isinstance(never,list):
            return None
        if TIMED.search(" ".join(argv)) or any(argv[:len(p)]==p for p in never):
            return None
        rel_cwd = os.path.relpath(os.getcwd(),root)
        env = sorted((k,v) for k,v in os.environ.items() if not VOLATILE.fullmatch(k))
        extra = settings.get("inputs",[])
        if not isinstance(extra,list) or not all(isinstance(g,str) for g in extra):
            return None
        all_raw = raw_files(root,extra)
        # Fast post-run verification: if raw files, cwd, env, and settings are identical, the key is identical.
        if (snapshot is not None and snapshot.get("key")
                and snapshot.get("raw")==all_raw and snapshot.get("env")==env
                and snapshot.get("cwd")==rel_cwd and snapshot.get("settings")==settings):
            return snapshot["key"]
        rule = bound(argv,settings)
        tool_info = snapshot["tools"] if (snapshot is not None and "tools" in snapshot) else tools(argv)
        hashed = sorted(files(root,rule,extra,all_files=all_raw).items())
        key = digest(json.dumps([mode,argv,rel_cwd,env,tool_info,settings,hashed]))
        if snapshot is not None:
            snapshot.update(key=key,raw=all_raw,env=env,cwd=rel_cwd,settings=settings,tools=tool_info,root=root)
        return key
    except (OSError,ValueError,TypeError,AttributeError,subprocess.SubprocessError):
        return None


def at(sha,clean):
    """The commit a pass is reported with; uncommitted files are not in it."""
    return sha if clean else sha+" with uncommitted changes"


def folder(root=None):
    top = os.fsencode(str(root)) if root is not None else git("rev-parse","--show-toplevel").rstrip(b"\n")
    return cache_home()/"agent-passes"/digest(top)


def entry(key,root=None):
    try:
        data = json.loads((folder(root)/(key+".json")).read_bytes())
    except (OSError,ValueError):
        return {}
    return data if isinstance(data,dict) else {}


def lookup(key,*,root=None):
    """A pass, unless the same inputs ever failed: that check is flaky."""
    row = entry(key,root) if key else {}
    return row if row.get("sha") and not row.get("failed") else {}


def record(key,passed,sha,log,*,root=None):
    if not key:
        return
    where = folder(root)
    where.mkdir(mode=0o700,parents=True,exist_ok=True)
    temporary = where/f"{key}.{os.getpid()}.tmp"
    try:
        with (where/".lock").open("a") as lock:
            fcntl.flock(lock,fcntl.LOCK_EX)
            row = entry(key,root)
            row.update(dict(sha=sha,log=log) if passed else dict(failed=True))
            with temporary.open("w",encoding="utf-8") as fh:
                json.dump(row,fh)
                fh.flush()
                os.fsync(fh.fileno())
            os.replace(temporary,where/(key+".json"))
            entries = list(where.glob("*.json"))
            if len(entries)>KEEP:
                stamped = []
                for p in entries:
                    try:
                        stamped.append((p.stat().st_mtime_ns,p))
                    except FileNotFoundError:
                        continue
                stamped.sort(reverse=True)
                for _,old in stamped[KEEP:]:
                    old.unlink(missing_ok=True)
    finally:
        temporary.unlink(missing_ok=True)
