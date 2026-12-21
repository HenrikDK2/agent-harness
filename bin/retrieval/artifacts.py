"""Private worktree/session artifacts. Publish only verified immutable pairs."""
import hashlib
import json
import os
from pathlib import Path
import re
from store import digest, git
from pages import page, physical

MAX_BYTES = 32*1024*1024
KEEP = 32


def directory(session=""):
    root = git("rev-parse","--show-toplevel").rstrip(b"\n")
    cache = Path(os.environ.get("XDG_CACHE_HOME") or Path.home()/".cache")
    name = session or os.environ.get("OPENCODE_SESSION_ID") or "local"
    return cache/"agent-logs"/digest(root)/digest(name)


def checksum(path):
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda:f.read(65536),b""):
            h.update(chunk)
    return h.hexdigest()


def publish(raw, meta):
    import fcntl
    import uuid
    folder = raw.parent
    if checksum(raw)!=meta["hash"]:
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
    folder = directory()
    folder.mkdir(mode=0o700,parents=True,exist_ok=True)
    return tempfile.NamedTemporaryFile(dir=folder,delete=False)


def load(folder,key,*,sealed=False):
    if not re.fullmatch("[a-f0-9]{32}",key):
        raise ValueError("invalid log ID")
    meta = json.loads((folder/(key+".json")).read_text())
    raw = folder/(key+".raw")
    if not isinstance(meta,dict) or meta.get("id")!=key or meta.get("complete") is not True or checksum(raw)!=meta["hash"]:
        raise ValueError("incomplete or changed artifact")
    if sealed or "nonce" in meta:
        data = {k:v for k,v in meta.items() if k!="id"}
        if digest(json.dumps(data,sort_keys=True))[:32]!=key:
            raise ValueError("changed receipt")
    return meta,raw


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
    with path.open("rb") as stream:
        for raw in stream:
            # A torn unrelated row must not strand a later confirmed receipt.
            if wanted and digest(raw)[:32]!=wanted:
                continue
            row = json.loads(raw)
            if not isinstance(row,dict):
                raise ValueError("invalid archive row")
            if row.get("sessionID")!=session or row.get("worktree")!=root:
                continue
            key = wanted or digest(raw)[:32]
            text = raw.decode().strip() if profile else row["output"]
            if not isinstance(text,str):
                raise ValueError("invalid record output")
            lines = physical(text)
            partial = not profile and row.get("capture")=="partial"
            capture = "" if profile else " capture=partial" if partial else " capture=host"
            if op=="list":
                found = True
                yield f'{key} {row["ts"]} {row.get("tool","step")} lines={len(lines)}{capture}'
            elif op=="read":
                spans = []
                for span in args[1:]:
                    start,end = map(int,span.split("-"))
                    if not 1<=start<=end<=len(lines):
                        raise ValueError("range outside record")
                    spans.append((start,end))
                for i,line in enumerate(lines,1):
                    if not spans or any(start<=i<=end for start,end in spans):
                        prefix = "partial " if partial else ""
                        yield f"{prefix}{i}: {line}"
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
    if not found:
        if wanted:
            raise ValueError("absent artifact")
        yield "absent"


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
            yield from rows(part)
        return
    if op=="import" and len(args)==1:
        if a.handoff or a.kind not in ("log","profile","json","jsonl"):
            raise ValueError("import into current session; specify --kind log|profile|json|jsonl")
        from store import workfile
        data = workfile(args[0],MAX_BYTES)
        if len(data)>MAX_BYTES:
            raise ValueError("oversize import")
        text = data.decode()
        if a.kind=="json":
            json.loads(text)
        if a.kind in ("profile","jsonl"):
            for line in text.split("\n"):
                if line:
                    json.loads(line)
        with staging() as out:
            raw = Path(out.name)
            try:
                out.write(data)
                out.flush()
                key = publish(raw,dict(complete=True,hash=digest(data),status="IMPORTED",format=a.kind,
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
        spans = []
        for span in args[1:]:
            start,end = map(int,span.split("-"))
            if not 1<=start<=end<=meta["lines"]:
                raise ValueError("range outside log")
            spans.append((start,end))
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
        p.stem for p in sorted(folder.glob("*.json"),key=lambda p:(p.stat().st_mtime_ns,p.name),reverse=True)]
    needle = args[0].casefold() if op=="find" else ""
    found = 0
    for key in keys:
        meta,raw = load(folder,key)
        if getattr(a,"sha","") and meta["sha"]!=a.sha or getattr(a,"path","") and meta["argv"][0]!=a.path:
            continue
        if getattr(a,"scope","") and meta["format"]!=a.scope:
            continue
        if op=="list":
            yield f'{key} {meta["sha"]} {meta["status"]} lines={meta["lines"]} {meta["argv"]}'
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
