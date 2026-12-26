"""One direct argv, merged streams, bounded disk and elapsed time."""
import hashlib
import math
import os
import re
from pathlib import Path
import selectors
import signal
import subprocess
import sys
import time
import artifacts
import cargo
import digest
import reuse
from checks import adapter, summary
from resume import clean
from store import git, workfile


def authorize(argv,fmt,*,settings=None):
    role = os.environ.get("AGENT_ROLE")
    if (role or os.environ.get("OPENCODE_SESSION_ID")) and role!="runner":
        raise ValueError("runner only")
    kind = adapter(argv) or ("bound" if reuse.bound(argv,settings) else "")
    if not kind or (fmt=="cargo-test")!=(kind=="cargo-test"):
        raise ValueError("unsupported command or format; check exact verification plan")
    return kind


def below(pid):
    """Every process started under this one, so that stopping Cargo also stops its tests."""
    rows = subprocess.run(["ps","-A","-o","pid=,ppid="],capture_output=True,text=True).stdout.split("\n")
    children = {}
    for row in rows:
        if len(pair := row.split())==2:
            children.setdefault(int(pair[1]),[]).append(int(pair[0]))
    found = [pid]
    for parent in found:
        found += children.get(parent,())
    return found[1:]


def ended(number,_frame):
    raise SystemExit(128+number)


def stop(proc):
    if proc.poll() is not None:
        return
    try:
        if os.getpgid(proc.pid)==proc.pid:
            os.killpg(proc.pid,signal.SIGKILL)
        else:
            for pid in below(proc.pid):
                try:
                    os.kill(pid,signal.SIGKILL)
                except ProcessLookupError:
                    pass
            proc.kill()
    except ProcessLookupError:
        pass
    proc.wait()


def _child_env(argv):
    cmd = os.path.basename(argv[0]) if argv else ""
    strip = ()
    if cmd=="node":
        strip = ("NODE_OPTIONS",)
    elif cmd in ("python3","python"):
        strip = ("PYTHONSTARTUP","PYTHONINSPECT","PYTHONUSERBASE")
    if not strip or not any(k in os.environ for k in strip):
        return None
    return {k:v for k,v in os.environ.items() if k not in strip}


def stream(argv,out,seconds,meta,*,own=True,echo=None):
    h = hashlib.sha256()
    size = lines = 0
    last = b""
    end = time.monotonic()+seconds
    with selectors.DefaultSelector() as selector, subprocess.Popen(
            argv,stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.STDOUT,
            start_new_session=own,env=_child_env(argv)) as proc:
        try:
            selector.register(proc.stdout,selectors.EVENT_READ)
            while True:
                left = end-time.monotonic()
                if left<=0 or not selector.select(left):
                    if meta["timeout"]:
                        raise ValueError("pipe remained open after timeout")
                    meta["timeout"] = True
                    stop(proc)
                    end = time.monotonic()+2
                    continue
                chunk = os.read(proc.stdout.fileno(),65536)
                if not chunk:
                    break
                size += len(chunk)
                if size>artifacts.MAX_BYTES or out.write(chunk)!=len(chunk):
                    raise ValueError("capture exceeded limit or short write")
                if echo:
                    echo(chunk)
                h.update(chunk)
                lines += chunk.count(b"\n")
                last = chunk[-1:]
            try:
                proc.wait(timeout=max(0,end-time.monotonic()))
            except subprocess.TimeoutExpired:
                meta["timeout"] = True
                stop(proc)
        except BaseException:
            stop(proc)
            raise
    out.flush()
    os.fsync(out.fileno())
    meta.update(exit=proc.returncode,signal=max(0,-proc.returncode),bytes=size,
                lines=lines+int(bool(last and last!=b"\n")),hash=h.hexdigest(),complete=True)


def _cached_hit(inputs,root):
    hit = reuse.lookup(inputs,root=root)
    if hit and (artifacts.directory()/(hit["log"]+".json")).is_file():
        return hit
    return {}


def capture(argv,seconds,fmt="cargo-test",*,force=False):
    for number in (signal.SIGTERM,signal.SIGHUP):
        signal.signal(number,ended)    # leave through stop(), not over it
    root = reuse.repo_root()
    settings = reuse.config(root)
    kind = authorize(argv,fmt,settings=settings)
    if not math.isfinite(seconds) or not 0<seconds<=86400:
        raise ValueError("timeout must be positive and at most 86400 seconds")
    snap = {}
    inputs = reuse.fingerprint(argv,"run",root=root,settings=settings,snapshot=snap)
    if not force and (hit := _cached_hit(inputs,root)):
        return 0,[f'PASS already passed at {hit["sha"]} log={hit["log"]}',
                  "not run: same files, command and environment; --force reruns"]
    meta = dict(argv=argv,cwd=os.getcwd(),sha=git("rev-parse","--verify","HEAD").decode().strip(),
                timeout=False,started=time.time(),format=kind,complete=False,clean=clean())
    out = artifacts.staging()
    raw = Path(out.name)
    try:
        with out:
            stream(argv,out,seconds,meta)
        if argv[0]=="bin/run" and not meta["timeout"] and not meta["signal"]:
            # This wrapper abbreviates output even on failure. Never parse its
            # one-line success as the child process's verification evidence.
            report = raw.read_bytes()
            match = re.search(rb" log: (target/run-logs/(\d+)-\d+\.log)\n?\Z",report)
            if match and int(meta["started"]*1000)<=int(match[2])<=time.time_ns()//1_000_000:
                log = match[1].decode()
                data = workfile(log,artifacts.MAX_BYTES)
                if len(data)>artifacts.MAX_BYTES:
                    raise ValueError("wrapper log exceeds capture limit")
                with raw.open("wb") as dest:
                    dest.write(data)
                    dest.flush()
                    os.fsync(dest.fileno())
                meta.update(wrapper_log=log,wrapper_hash=meta["hash"],hash=hashlib.sha256(data).hexdigest(),
                            bytes=len(data),lines=data.count(b"\n")+int(bool(data and not data.endswith(b"\n"))))
            elif not meta["exit"]:
                raise ValueError("missing fresh wrapper log")
        meta["clean"] = meta["clean"] and clean() and git("rev-parse","HEAD").decode().strip()==meta["sha"]
        evidence = cargo.summarize(raw,meta) if kind=="cargo-test" else summary(raw,kind,meta)
        key = artifacts.publish(raw,meta,verified=True)
    except (OSError,ValueError) as error:
        raise ValueError(f"capture incomplete exit={meta.get('exit','unknown')}: {error}") from error
    finally:
        raw.unlink(missing_ok=True)
    code = meta["exit"]
    rc = 124 if meta["timeout"] else 128-code if code<0 else code or (0 if meta["status"]=="PASS" else 3)
    if inputs and reuse.fingerprint(argv,"run",root=root,settings=settings,snapshot=snap)==inputs:    # unchanged while it ran
        reuse.record(inputs,not rc,reuse.at(meta["sha"],meta["clean"]),key,root=root)
    return rc,[f'{meta["status"]} log={key} exit={code} signal={meta["signal"]} complete=true',
               f'{meta["sha"]} passed={meta["passed"]} failed={meta["failed"]} ignored={meta["ignored"]} warnings={meta["warnings"]}',
               *evidence]


def check(argv,seconds=0,*,raw=False,force=False):
    """Run one Cargo check for a role that edits: its own exit status, a digest or the whole output, and a log."""
    if os.environ.get("OPENCODE_SESSION_ID") and os.environ.get("AGENT_ROLE") not in ("worker","runner"):
        raise ValueError("runner only")
    root = reuse.repo_root()
    settings = reuse.config(root)
    cargo_check = argv[:1]==["cargo"] and adapter(argv) in ("cargo-test","build","nextest")
    if not cargo_check and not reuse.bound(argv,settings):
        raise ValueError("takes cargo test, build, check, clippy, nextest run or a committed .agent-checks.json command")
    if not math.isfinite(seconds) or not 0<=seconds<=86400:
        raise ValueError("timeout must be at most 86400 seconds")
    # A raw call wants the output, so it always runs.
    snap = {}
    inputs = None if raw else reuse.fingerprint(argv,"check",root=root,settings=settings,snapshot=snap)
    if not (force or os.environ.get("AGENT_FORCE")) and (hit := _cached_hit(inputs,root)):
        sys.stdout.write(f'PASS already passed at {hit["sha"]} log={hit["log"]}; not run, AGENT_FORCE=1 reruns\n')
        return 0
    listening = raw
    for number in (signal.SIGTERM,signal.SIGHUP):
        signal.signal(number,ended)

    def echo(chunk):
        # A filter such as head may leave early. The check itself still has to finish.
        nonlocal listening
        while chunk and listening:
            try:
                chunk = chunk[os.write(1,chunk):]
            except BrokenPipeError:
                listening = False
    # Never a receipt: these checks run on unfinished work.
    meta = dict(argv=argv,cwd=os.getcwd(),sha="",timeout=False,started=time.time(),
                format="cargo",complete=False,clean=False,status="UNVERIFIED")
    out = artifacts.staging()
    path = Path(out.name)
    try:
        with out:
            # Without a limit of its own the check stays in the caller's process group, so a cancelled call stops it too.
            stream(argv,out,seconds or 86400,meta,own=bool(seconds),echo=echo)
        text = path.read_bytes().decode(errors="replace")
        key = artifacts.publish(path,meta,verified=True)
    finally:
        path.unlink(missing_ok=True)
    code = 124 if meta["timeout"] else 128-meta["exit"] if meta["exit"]<0 else meta["exit"]
    rows = digest.report(text,argv,code,key)
    if inputs and reuse.fingerprint(argv,"check",root=root,settings=settings,snapshot=snap)==inputs:
        try:
            head = git("rev-parse","HEAD").decode().strip()
        except ValueError:
            head = "unborn"
        reuse.record(inputs,not code,reuse.at(head,clean()),key,root=root)
    if raw:
        sys.stderr.write(f"[{' '.join(argv[:2])}: {rows[0]}]\n")
    else:
        sys.stdout.write("\n".join(rows)+"\n")
    return code
