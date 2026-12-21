"""One direct argv, merged streams, bounded disk and elapsed time."""
import hashlib
import math
import os
import re
from pathlib import Path
import selectors
import signal
import subprocess
import time
import artifacts
import cargo
from checks import adapter, summary
from resume import clean
from store import git, workfile


def authorize(argv,fmt):
    role = os.environ.get("AGENT_ROLE")
    if (role or os.environ.get("OPENCODE_SESSION_ID")) and role!="runner":
        raise ValueError("runner only")
    kind = adapter(argv)
    if not kind or (fmt=="cargo-test")!=(kind=="cargo-test"):
        raise ValueError("unsupported command or format; check exact verification plan")
    return kind


def stop(proc):
    try:
        os.killpg(proc.pid,signal.SIGKILL)
    except ProcessLookupError:
        pass
    proc.wait()


def stream(argv,out,seconds,meta):
    h = hashlib.sha256()
    size = lines = 0
    last = b""
    end = time.monotonic()+seconds
    with selectors.DefaultSelector() as selector, subprocess.Popen(
            argv,stdout=subprocess.PIPE,stderr=subprocess.STDOUT,start_new_session=True) as proc:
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


def capture(argv,seconds,fmt="cargo-test"):
    kind = authorize(argv,fmt)
    if not math.isfinite(seconds) or not 0<seconds<=86400:
        raise ValueError("timeout must be positive and at most 86400 seconds")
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
        key = artifacts.publish(raw,meta)
    except (OSError,ValueError) as error:
        raise ValueError(f"capture incomplete exit={meta.get('exit','unknown')}: {error}") from error
    finally:
        raw.unlink(missing_ok=True)
    code = meta["exit"]
    rc = 124 if meta["timeout"] else 128-code if code<0 else code or (0 if meta["status"]=="PASS" else 3)
    return rc,[f'{meta["status"]} log={key} exit={code} signal={meta["signal"]} complete=true',
               f'{meta["sha"]} passed={meta["passed"]} failed={meta["failed"]} ignored={meta["ignored"]} warnings={meta["warnings"]}',
               *evidence]
