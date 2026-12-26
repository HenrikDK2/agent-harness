"""Private worktree/session artifacts. Publish only verified immutable pairs."""
import errno
import hashlib
import json
import os
from pathlib import Path
import re
import stat
from store import cache_home, digest, git
from pages import page, physical

MAX_BYTES = 32*1024*1024
KEEP = 32


def directory(session=""):
    root = git("rev-parse","--show-toplevel").rstrip(b"\n")
    name = session or os.environ.get("OPENCODE_SESSION_ID") or "local"
    return cache_home()/"agent-logs"/digest(root)/digest(name)


def checksum(path):
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda:f.read(65536),b""):
            h.update(chunk)
    return h.hexdigest()


def publish(raw, meta, *, verified=False):
    import fcntl
    import uuid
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


def staging():
    import tempfile
    import time
    folder = directory()
    folder.mkdir(mode=0o700,parents=True,exist_ok=True)
    # A killed run leaves its unfinished file. No run lasts two days.
    for left in (*folder.glob("tmp*"),*folder.glob("*.pending")):
        try:
            if time.time()-left.stat().st_mtime>2*86400:
                left.unlink()
        except FileNotFoundError:
            pass    # another run removed it
    return tempfile.NamedTemporaryFile(dir=folder,delete=False)


def load(folder,key,*,sealed=False):
    if not re.fullmatch("[a-f0-9]{32}",key):
        raise ValueError("invalid log ID")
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
        match = re.fullmatch(r"(\d{1,9})(?:-(\d{0,9}))?",text)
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
    session = a.handoff or os.environ.get("OPENCODE_SESSION_ID")
    if not session or not re.fullmatch(r"[a-zA-Z0-9._-]+",session):
        raise ValueError("use --handoff SESSION")
    if not (op=="list" and not args or op=="find" and len(args) in (1,2) and args[0]
            or op=="read" and args):
        raise ValueError("expected list, find QUERY [ID], or read ID [A-B...]")
    root = git("rev-parse","--show-toplevel").decode().strip()
    common = Path(git("rev-parse","--git-common-dir").decode().strip()).resolve().parent
    profile = a.kind=="profile"
    path = common/"target"/("agent-metrics/steps.jsonl" if profile else f"agent-records/{session}.jsonl")
    wanted = args[0] if op=="read" else args[1] if len(args)==2 else ""
    if (op=="read" or len(args)==2) and not re.fullmatch("[a-f0-9]{32}",wanted):
        raise ValueError("invalid log ID")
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
            text = text.encode("utf-8","replace").decode("utf-8")
            lines = physical(text)
            partial = not profile and row.get("capture")=="partial"
            capture = "" if profile else " capture=partial" if partial else " capture=host"
            if op=="list":
                found = True
                tool_raw = row.get("tool","step")
                tool = re.sub(r"[\x00-\x1f\x7f]+"," ",(tool_raw if isinstance(tool_raw,str) else str(tool_raw)).encode("utf-8","replace").decode("utf-8"))
                ts_out = re.sub(r"[\x00-\x1f\x7f]+"," ",ts.encode("utf-8","replace").decode("utf-8")) if isinstance(ts,str) else ts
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
                    if needle in line.casefold():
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
    yield from page(rows(a),a.offset,a.limit,getattr(a,"budget",8000),
                    getattr(a,"json",False),getattr(a,"column",0))


def rows(a):
    if not a.args:
        raise ValueError("log list | find QUERY [ID] | read ID [A-B...]")
    op,*args = a.args
    if op=="batch" and args:
        from copy import copy
        if len(args)>32:
            raise ValueError("at most 32 IDs")
        for key in args:
            part = copy(a)
            part.args = ["read",*key.split(":")]
            yield "@ "+key
            try:
                yield from rows(part)
            except (OSError,ValueError) as error:
                yield f"error: {error}"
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
    folder = directory(a.handoff)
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
        raise ValueError("log list | find QUERY [ID] | read ID [A-B...]")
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
                text = line.removesuffix(b"\n").decode(errors="replace")
                if needle in text.casefold():
                    found += 1
                    yield f"{key}:{i} {text}"
    if not found:
        yield "absent"
