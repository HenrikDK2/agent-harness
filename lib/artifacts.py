"""Private worktree/session artifacts. Publish only verified immutable pairs."""
import hashlib, json, os, re
from pathlib import Path

MAX_BYTES = 32*1024*1024
KEEP = 32
_HEX32, _SESSION_RE = re.compile("[a-f0-9]{32}"), re.compile(r"[a-zA-Z0-9._-]+")
_RANGE_RE, _CTRL_RE = re.compile(r"(\d{1,9})(?:-(\d{0,9}))?"), re.compile(r"[\x00-\x1f\x7f]+")


def directory(session="", *, root=None):
    top = (root if isinstance(root, bytes) else os.fsencode(os.fspath(root))) if root is not None else (
        os.fsencode(info[0]) if git is _default_git and (info := fast_git_info()) is not None
        else git("rev-parse","--show-toplevel").rstrip(b"\n"))
    return cache_home()/"agent-logs"/digest(top)/digest(session or os.environ.get("OPENCODE_SESSION_ID") or "local")


def checksum(path):
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda:f.read(65536),b""):
            h.update(chunk)
    return h.hexdigest()


def publish(raw, meta, *, verified=False):
    import fcntl, uuid
    folder = raw.parent
    if not verified and checksum(raw)!=meta["hash"]:
        raise ValueError("capture checksum mismatch")
    meta["nonce"] = uuid.uuid4().hex
    key = digest(json.dumps(meta,sort_keys=True))[:32]
    meta["id"] = key
    temporary = raw.with_suffix(".pending")
    with (folder/".lock").open("a") as lock:
        fcntl.flock(lock,fcntl.LOCK_EX)
        try:
            with temporary.open("x") as f:
                json.dump(meta,f)
                f.flush()
                os.fsync(f.fileno())
            raw.replace(folder/(key+".raw"))
            temporary.replace(folder/(key+".json"))
        except OSError:
            temporary.unlink(missing_ok=True)
            (folder/(key+".raw")).unlink(missing_ok=True)
            raise
        older = sorted((p for p in folder.glob("*.json") if p.stem!=key),
                       key=lambda p:p.stat().st_mtime_ns,reverse=True)
        for old in older[KEEP-1:]:
            old.unlink()
            old.with_suffix(".raw").unlink(missing_ok=True)
    return key


def staging(*, root=None):
    import tempfile, time
    folder = directory(root=root)
    folder.mkdir(mode=0o700,parents=True,exist_ok=True)
    # A killed run leaves its unfinished file. No run lasts two days.
    for left in (*folder.glob("tmp*"),*folder.glob("*.pending")):
        try:
            if time.time()-left.stat().st_mtime>2*86400:
                left.unlink()
        except FileNotFoundError:
            pass    # another run removed it
    return tempfile.NamedTemporaryFile(dir=folder,delete=False)


INVALID_LOG_ID = "invalid log ID (expected 32-hex ID from bin/agent log list)"


def load(folder,key,*,sealed=False):
    if not _HEX32.fullmatch(key):
        raise ValueError(INVALID_LOG_ID)
    try:
        meta = json.loads((folder/(key+".json")).read_bytes())
    except FileNotFoundError:
        raise FileNotFoundError(f"absent log {key}; bin/agent log list") from None
    except ValueError:
        raise ValueError("incomplete or changed artifact") from None
    raw = folder/(key+".raw")
    try:
        valid_hash = (isinstance(meta,dict) and meta.get("id")==key and meta.get("complete") is True
                      and type(meta.get("lines")) is int and meta["lines"]>=0
                      and checksum(raw)==meta.get("hash"))
    except FileNotFoundError:
        valid_hash = False
    if not valid_hash:
        raise ValueError("incomplete or changed artifact")
    if sealed or "nonce" in meta:
        data = {k:v for k,v in meta.items() if k!="id"}
        if digest(json.dumps(data,sort_keys=True))[:32]!=key:
            raise ValueError("changed receipt")
    return meta,raw


def bounds(spans,last,what):
    """A-B, A- or A as line numbers, all inside the text."""
    result = []
    for text in spans:
        match = _RANGE_RE.fullmatch(text)
        if not match:
            raise ValueError(f"expected a range such as 20-30, got {text[:40]}")
        start = int(match[1])
        end = last if match[2]=="" else int(match[2] or start)
        if not 1<=start<=end<=last:
            raise ValueError(f"range outside {what}: {text}; it has {last} lines")
        result.append((start,end))
    return result


def archived(a,op,args):
    """Look up already-captured plugin rows, scoped even in a linked worktree."""
    import errno, stat
    from pages import physical
    session = a.handoff or os.environ.get("OPENCODE_SESSION_ID")
    if not session or not _SESSION_RE.fullmatch(session):
        raise ValueError("use --handoff SESSION")
    if not (op=="list" and not args or op=="find" and len(args) in (1,2) and args[0]
            or op=="read" and args):
        raise ValueError("expected list, find QUERY [ID], or read ID [A-B...]")
    if git is _default_git and (info := fast_git_info()) is not None:
        root, common = info[0], Path(info[1]).parent
    else:
        root = git("rev-parse","--show-toplevel").decode().strip()
        common = Path(git("rev-parse","--git-common-dir").decode().strip()).resolve().parent
    profile = a.kind=="profile"
    path = common/"target"/("agent-metrics/steps.jsonl" if profile else f"agent-records/{session}.jsonl")
    wanted = args[0] if op=="read" else args[1] if len(args)==2 else ""
    if (op=="read" or len(args)==2) and not _HEX32.fullmatch(wanted):
        raise ValueError(INVALID_LOG_ID)
    needle = args[0].casefold() if op=="find" else ""
    found = False
    torn = 0
    try:
        fd = os.open(path,os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    except OSError as error:
        if error.errno==errno.ELOOP:
            raise ValueError("not a regular file") from None
        raise
    try:
        if not stat.S_ISREG(os.fstat(fd).st_mode):
            raise ValueError("not a regular file")
    except BaseException:
        os.close(fd)
        raise
    with os.fdopen(fd,"rb") as stream:
        for raw in stream:
            # A torn unrelated row must not strand a later confirmed receipt.
            if wanted and digest(raw)[:32]!=wanted:
                continue
            try:
                row = json.loads(raw)
                if not isinstance(row,dict):
                    raise ValueError("invalid archive row")
            except (ValueError,RecursionError):
                if wanted:
                    raise ValueError("invalid archive row") from None
                torn += 1    # a stopped host leaves half a row
                continue
            if row.get("sessionID")!=session or row.get("worktree")!=root:
                continue
            key = wanted or digest(raw)[:32]
            text = raw.decode(errors="replace").strip() if profile else row.get("output")
            ts = row.get("ts")
            bad_ts = op=="list" and (isinstance(ts,bool) or not isinstance(ts,(int,float,str)))
            if not isinstance(text,str) or bad_ts:
                if wanted:
                    raise ValueError("invalid record output")
                torn += 1
                continue
            if not text.isascii():
                text = text.encode("utf-8","replace").decode("utf-8")
            lines = physical(text)
            partial = not profile and row.get("capture")=="partial"
            capture = "" if profile else " capture=partial" if partial else " capture=host"
            if op=="list":
                found = True
                tool_raw = row.get("tool","step")
                tool_s = tool_raw if isinstance(tool_raw,str) else str(tool_raw)
                tool = _CTRL_RE.sub(" ",tool_s if tool_s.isascii() else tool_s.encode("utf-8","replace").decode("utf-8"))
                ts_out = _CTRL_RE.sub(" ",ts if ts.isascii() else ts.encode("utf-8","replace").decode("utf-8")) if isinstance(ts,str) else ts
                yield f'{key} {ts_out} {tool} lines={len(lines)}{capture}'
            elif op=="read":
                spans = bounds(args[1:],len(lines),"record")
                if partial:
                    yield "[partial capture]"
                for i,line in enumerate(lines,1):
                    if not spans or any(start<=i<=end for start,end in spans):
                        yield f"{i}: {line}"
                return
            else:
                for i,line in enumerate(lines,1):
                    if needle in (line.lower() if line.isascii() else line.casefold()):
                        found = True
                        yield f"{key}:{i} "+("[partial] " if partial else "")+line
                if wanted:
                    if not found:
                        yield "absent"
                    return
    if torn:
        yield f"{torn} unreadable rows skipped"
    if not found:
        if wanted:
            raise ValueError("absent artifact")
        yield "absent"


def entries(folder):
    try:
        with os.scandir(folder) as found:
            for entry in found:
                if entry.name.endswith(".json"):
                    try:
                        entry.stat()
                    except FileNotFoundError:
                        continue
                    yield entry
    except FileNotFoundError:
        return


def lookup(a):
    from pages import page
    yield from page(rows(a),a.offset,a.limit,getattr(a,"budget",8000),getattr(a,"json",False),getattr(a,"column",0))


LOG_LOOKUP_USAGE = "log list | find QUERY [ID] | read ID [A-B...]"
LOG_USAGE = LOG_LOOKUP_USAGE + " | batch ID:A-B ... | import FILE | resume [ID]"


def rows(a, *, _folder=None):
    if not a.args:
        raise ValueError(LOG_USAGE)
    op,*args = a.args
    if op=="batch" and args:
        from copy import copy
        if len(args)>32:
            raise ValueError("at most 32 IDs")
        shared, shared_err = _batch_dir(a.handoff) if not a.kind else (None, None)
        for key in args:
            part = copy(a); part.args = ["read",*key.split(":")]
            yield "@ "+key
            if shared_err is not None: yield f"error: {shared_err}"; continue
            try: yield from rows(part, _folder=shared)
            except (OSError,ValueError) as error: yield f"error: {error}"
        return
    if op=="import" and len(args)==1:
        kind = a.kind or {".log":"log",".txt":"log",".out":"log",".json":"json",
                          ".jsonl":"jsonl",".ndjson":"jsonl"}.get(Path(args[0]).suffix.lower())
        if a.handoff or kind not in ("log","profile","json","jsonl"):
            raise ValueError("import into current session; specify --kind log|profile|json|jsonl")
        from store import workfile
        data = workfile(args[0],MAX_BYTES)
        if len(data)>MAX_BYTES:
            raise ValueError("oversize import")
        text = data.decode()
        if kind=="json":
            json.loads(text)
        if kind in ("profile","jsonl"):
            for line in text.split("\n"):
                if line:
                    json.loads(line)
        with staging() as out:
            raw = Path(out.name)
            try:
                out.write(data)
                out.flush()
                key = publish(raw,dict(complete=True,hash=digest(data),status="IMPORTED",format=kind,
                                      sha=git("rev-parse","HEAD").decode().strip(),argv=[args[0]],
                                      lines=data.count(b"\n")+int(bool(data and not data.endswith(b"\n"))),
                                      bytes=len(data)))
            finally:
                raw.unlink(missing_ok=True)
        yield "IMPORTED log="+key
        return
    # PERF: CAP1 — archived lookup resolves the worktree without a run-artifact directory; tests/capture_perf.py.
    if a.kind in ("record","profile"):
        yield from archived(a,op,args)
        return
    if a.kind:
        raise ValueError("log --kind record|profile or omit for runs")
    folder = _folder if _folder is not None else directory(a.handoff)
    if op=="resume" and len(args)<=1:
        from resume import packet
        yield from packet(folder,args[0] if args else "")
        return
    if op=="read" and args:
        meta,raw = load(folder,args[0])
        if not args[1:]:
            yield json.dumps(meta,ensure_ascii=False)
            return
        spans = bounds(args[1:],meta["lines"],"log")
        # PERF: CAP1 — bound the range scan, not the full verification above; tests/capture_perf.py.
        last = max(end for _,end in spans)
        with raw.open("rb") as f:
            for i,line in enumerate(f,1):
                if any(start<=i<=end for start,end in spans):
                    yield f"{i}: "+line.removesuffix(b"\n").decode(errors="replace")
                if i==last:
                    break
        return
    if not (op=="list" and not args or op=="find" and 1<=len(args)<=33 and args[0]):
        usage = LOG_USAGE if op in ("list", "find", "read", "batch", "import", "resume") else LOG_LOOKUP_USAGE
        raise ValueError(usage)
    keys = args[1:] if len(args)>=2 else [
        name for _,name in sorted(((e.stat().st_mtime_ns,e.name[:-5]) for e in entries(folder)),reverse=True)]
    needle = args[0].casefold() if op=="find" else ""
    found = 0
    for key in keys:
        try:
            meta,raw = load(folder,key)
        except (OSError,ValueError) as error:
            if len(args)>=2:
                raise
            # One damaged log must not hide the others. A missing one was replaced by a newer run.
            if not isinstance(error,FileNotFoundError):
                found += 1
                yield f"{key} skipped: {error}"
            continue
        sha = meta.get("sha")
        argv = meta.get("argv")
        fmt = meta.get("format")
        bad_list = op=="list" and (not isinstance(sha,str) or not isinstance(argv,list) or not argv
                                   or not isinstance(meta.get("status"),str) or type(meta.get("lines")) is not int)
        bad_path = bool(getattr(a,"path","")) and (not isinstance(argv,list) or not argv)
        if bad_list or bad_path:
            if len(args)>=2:
                raise ValueError("incomplete or changed artifact")
            found += 1
            yield f"{key} skipped: incomplete or changed artifact"
            continue
        if getattr(a,"sha","") and sha!=a.sha or getattr(a,"path","") and argv[0]!=a.path:
            continue
        if getattr(a,"scope","") and fmt!=a.scope:
            continue
        if op=="list":
            yield f'{key} {sha} {meta["status"]} lines={meta["lines"]} {argv}'
            found += 1
            continue
        with raw.open("rb") as f:
            for i,line in enumerate(f,1):
                if line.isascii():
                    text = line[:-1].decode("ascii") if line.endswith(b"\n") else line.decode("ascii")
                    if needle in text.lower():
                        found += 1
                        yield f"{key}:{i} {text}"
                else:
                    text = line.removesuffix(b"\n").decode(errors="replace")
                    if needle in text.casefold():
                        found += 1
                        yield f"{key}:{i} {text}"
    if not found:
        yield "absent"


_GIT_ENV_OVERRIDES = (
    "GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR", "GIT_CEILING_DIRECTORIES",
    "GIT_INDEX_FILE", "GIT_OBJECT_DIRECTORY", "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_DISCOVERY_ACROSS_FILESYSTEM",
)


def digest(value):
    return hashlib.sha256(value if isinstance(value, bytes) else value.encode()).hexdigest()


def _default_git(*args, data=None, max_output=0):
    from store import git as _store_git
    return _store_git(*args, data=data, max_output=max_output)


git = _default_git


def cache_home():
    """XDG ignores a relative path; following it would write inside the checkout."""
    base = os.environ.get("XDG_CACHE_HOME", "")
    if not os.path.isabs(base):
        base = os.path.join(os.path.expanduser("~"), ".cache")
    if not os.path.isabs(base):
        raise ValueError("set HOME or XDG_CACHE_HOME to an absolute path")
    return Path(base)


def _batch_dir(handoff):
    try:
        return directory(handoff), None
    except (OSError, ValueError) as error:
        return None, error


def _is_hex_sha_bytes(data):
    return len(data) == 40 and all(48 <= b <= 57 or 97 <= b <= 102 for b in data)


def _read_regular_bytes(path, limit=65536):
    try:
        st = os.lstat(path)
    except OSError:
        return None
    if (st.st_mode & 0o170000) != 0o100000 or st.st_size > limit:
        return None
    try:
        with open(path, "rb") as fh:
            return fh.read(limit + 1)
    except OSError:
        return None


def _read_single_line_bytes(path, limit=8192):
    raw = _read_regular_bytes(path, limit)
    if raw is None or len(raw) > limit:
        return None
    line = raw.rstrip(b"\r\n")
    if not line or b"\n" in line or b"\r" in line or b"\0" in line:
        return None
    return line


def _is_bare_git_dir(path):
    return (
        os.path.isfile(os.path.join(path, "HEAD"))
        and os.path.isdir(os.path.join(path, "objects"))
        and os.path.isdir(os.path.join(path, "refs"))
    )


def _valid_fast_git_config(common_dir, git_dir):
    if not (os.path.isdir(os.path.join(common_dir, "objects")) and os.path.isdir(os.path.join(common_dir, "refs"))):
        return False
    if git_dir != common_dir and os.path.lexists(os.path.join(git_dir, "config.worktree")):
        return False
    raw = _read_regular_bytes(os.path.join(common_dir, "config"), 65536)
    if raw is None or len(raw) > 65536:
        return False
    for raw_line in raw.splitlines():
        line = raw_line.strip().lower()
        if not line or line[0] in (35, 59):
            continue
        if line.startswith((b"[include", b"[extensions")):
            return False
        if b"=" in line:
            key, val = line.split(b"=", 1)
            key = key.strip()
            val = val.split(b"#", 1)[0].split(b";", 1)[0].strip()
            if key == b"bare" and val != b"false":
                return False
            if key == b"worktree":
                return False
            if key == b"repositoryformatversion" and val != b"0":
                return False
        else:
            key_only = line.split(b"#", 1)[0].split(b";", 1)[0].strip()
            if key_only == b"bare":
                return False
    return True


def _read_ref_sha_and_ambiguous(git_dir, common_dir, ref_bytes):
    if not ref_bytes or b".." in ref_bytes or b"\0" in ref_bytes:
        return None, True
    bases = (git_dir, common_dir) if common_dir != git_dir else (git_dir,)
    sha_bytes = None
    ref_fs = os.fsdecode(ref_bytes)
    for base in bases:
        loose = os.path.join(base, ref_fs)
        if os.path.lexists(loose):
            line = _read_single_line_bytes(loose, 256)
            if line is not None and _is_hex_sha_bytes(line):
                sha_bytes = line
                break
            return None, True
    short = ref_bytes[11:] if ref_bytes.startswith(b"refs/heads/") else None
    ambiguous = False
    conflict_refs = None
    if short is not None:
        if not short or short == b"HEAD" or short.startswith((b"heads/", b"tags/", b"remotes/", b"refs/")):
            ambiguous = True
        else:
            short_fs = os.fsdecode(short)
            for base in bases:
                if (
                    os.path.lexists(os.path.join(base, short_fs))
                    or os.path.lexists(os.path.join(base, "refs", short_fs))
                    or os.path.lexists(os.path.join(base, "refs", "tags", short_fs))
                    or os.path.lexists(os.path.join(base, "refs", "remotes", short_fs))
                    or os.path.lexists(os.path.join(base, "refs", "remotes", short_fs, "HEAD"))
                ):
                    ambiguous = True
                    break
            if not ambiguous:
                conflict_refs = (
                    b"refs/" + short,
                    b"refs/tags/" + short,
                    b"refs/remotes/" + short,
                    b"refs/remotes/" + short + b"/HEAD",
                )
    if sha_bytes is None or conflict_refs is not None:
        for base in bases:
            packed = os.path.join(base, "packed-refs")
            if not os.path.isfile(packed):
                continue
            try:
                with open(packed, "rb") as fh:
                    for line in fh:
                        if not line or line[0] in (35, 94):
                            continue
                        parts = line.rstrip(b"\r\n").split(b" ", 1)
                        if len(parts) != 2 or not _is_hex_sha_bytes(parts[0]):
                            continue
                        rname = parts[1]
                        if sha_bytes is None and rname == ref_bytes:
                            sha_bytes = parts[0]
                        if conflict_refs is not None and rname in conflict_refs:
                            ambiguous = True
            except OSError:
                return None, True
    return (sha_bytes.decode("ascii") if sha_bytes is not None else None), ambiguous


def fast_git_info(start_dir=None):
    """Pure-Python git root/common-dir/branch/HEAD discovery (falls back to git on overrides or unusual layouts)."""
    for var in _GIT_ENV_OVERRIDES:
        if var in os.environ:
            return None
    try:
        cur = os.path.realpath(start_dir) if start_dir is not None else os.getcwd()
    except OSError:
        return None
    while True:
        if os.path.basename(cur) == ".git" or _is_bare_git_dir(cur):
            return None
        dotgit = os.path.join(cur, ".git")
        try:
            st = os.lstat(dotgit)
        except OSError:
            parent = os.path.dirname(cur)
            if parent == cur:
                return None
            cur = parent
            continue
        mode = st.st_mode & 0o170000
        if mode == 0o120000:
            return None
        if mode == 0o040000:
            if os.path.lexists(os.path.join(dotgit, "commondir")):
                return None
            git_dir = common_dir = dotgit
        elif mode == 0o100000:
            raw_ptr = _read_regular_bytes(dotgit, 8192)
            if raw_ptr is None or len(raw_ptr) > 8192:
                return None
            if raw_ptr.endswith(b"\n"):
                raw_ptr = raw_ptr[:-1]
                if raw_ptr.endswith(b"\r"):
                    raw_ptr = raw_ptr[:-1]
            if not raw_ptr.startswith(b"gitdir: "):
                return None
            target_b = raw_ptr[8:]
            if (
                not target_b
                or b"\n" in target_b
                or b"\r" in target_b
                or b"\0" in target_b
                or target_b[:1].isspace()
                or target_b[-1:].isspace()
            ):
                return None
            raw_dir = os.fsdecode(target_b)
            git_dir = os.path.realpath(raw_dir if os.path.isabs(raw_dir) else os.path.join(cur, raw_dir))
            if not os.path.isdir(git_dir):
                return None
            cpath = os.path.join(git_dir, "commondir")
            if os.path.lexists(cpath):
                craw_b = _read_single_line_bytes(cpath)
                if craw_b is None:
                    return None
                craw = os.fsdecode(craw_b.strip())
                common_dir = os.path.realpath(craw if os.path.isabs(craw) else os.path.join(git_dir, craw))
                if not os.path.isdir(common_dir):
                    return None
            else:
                common_dir = git_dir
            if os.path.basename(common_dir) != ".git":
                return None
        else:
            return None
        if not _valid_fast_git_config(common_dir, git_dir):
            return None
        head = _read_single_line_bytes(os.path.join(git_dir, "HEAD"), 1024)
        if head is None:
            return None
        branch = None
        head_sha = None
        if head.startswith(b"ref: "):
            ref_bytes = head[5:].strip()
            if not ref_bytes.startswith(b"refs/"):
                return None
            head_sha, ambiguous = _read_ref_sha_and_ambiguous(git_dir, common_dir, ref_bytes)
            if head_sha is not None and not ambiguous and ref_bytes.startswith(b"refs/heads/"):
                try:
                    branch = ref_bytes[11:].decode("utf-8")
                except UnicodeDecodeError:
                    branch = None
        elif _is_hex_sha_bytes(head):
            branch = "HEAD"
            head_sha = head.decode("ascii")
        else:
            return None
        return cur, common_dir, branch, head_sha
