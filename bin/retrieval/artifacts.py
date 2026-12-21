"""Private worktree/session artifacts. Publish only verified immutable pairs."""
import fcntl
import hashlib
import json
import os
from pathlib import Path
import re
import tempfile
import uuid
from store import digest, git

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
    folder = raw.parent
    if checksum(raw)!=meta["hash"]:
        raise ValueError("capture checksum mismatch")
    key = uuid.uuid4().hex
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
    folder = directory()
    folder.mkdir(mode=0o700,parents=True,exist_ok=True)
    return tempfile.NamedTemporaryFile(dir=folder,delete=False)


def load(folder,key):
    if not re.fullmatch("[a-f0-9]{32}",key):
        raise ValueError("invalid log ID")
    meta = json.loads((folder/(key+".json")).read_text())
    raw = folder/(key+".raw")
    if meta["id"]!=key or not meta["complete"] or checksum(raw)!=meta["hash"]:
        raise ValueError("incomplete or changed artifact")
    return meta,raw


def lookup(a):
    folder = directory(a.handoff)
    if not a.args:
        raise ValueError("log list | find QUERY [ID] | read ID [A-B...]")
    op,*args = a.args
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
        with raw.open("rb") as f:
            for i,line in enumerate(f,1):
                if any(start<=i<=end for start,end in spans):
                    yield f"{i}: "+line.removesuffix(b"\n").decode(errors="replace")
        return
    if not (op=="list" and not args or op=="find" and 1<=len(args)<=2 and args[0]):
        raise ValueError("log list | find QUERY [ID] | read ID [A-B...]")
    keys = [args[1]] if len(args)==2 else [
        p.stem for p in sorted(folder.glob("*.json"),key=lambda p:p.stat().st_mtime_ns,reverse=True)]
    found = 0
    for key in keys:
        meta,raw = load(folder,key)
        if op=="list":
            yield f'{key} {meta["sha"]} {meta["status"]} lines={meta["lines"]} {meta["argv"]}'
            found += 1
            continue
        with raw.open("rb") as f:
            for i,line in enumerate(f,1):
                text = line.removesuffix(b"\n").decode(errors="replace")
                if args[0].casefold() in text.casefold():
                    found += 1
                    if found>a.offset+a.limit:
                        yield f"next --offset {a.offset+a.limit}"
                        return
                    if found>a.offset:
                        yield f"{key}:{i} {text}"
    if not found:
        yield "absent"
