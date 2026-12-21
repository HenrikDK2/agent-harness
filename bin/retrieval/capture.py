"""One direct argv, merged streams, bounded disk and elapsed time."""
import hashlib
import math
import os
from pathlib import Path
import selectors
import signal
import subprocess
import time
import artifacts
import cargo
from resume import clean
from store import git


def authorize(argv):
    role = os.environ.get("AGENT_ROLE")
    if (role or os.environ.get("OPENCODE_SESSION_ID")) and role!="runner":
        raise ValueError("runner only")
    if argv[:2]!=["cargo","test"]:
        raise ValueError("only cargo test is supported")
    # Never accept Cargo config overrides, toolchain switches or foreign manifests.
    for arg in argv[2:]:
        if arg=="--":
            break
        if arg.startswith(("--config","--manifest","--target-dir","--lockfile","-Z","-C","+","@")):
            raise ValueError("unsupported Cargo option; request exact direct verification")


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


def capture(argv,seconds):
    authorize(argv)
    if not math.isfinite(seconds) or not 0<seconds<=86400:
        raise ValueError("timeout must be positive and at most 86400 seconds")
    meta = dict(argv=argv,cwd=os.getcwd(),sha=git("rev-parse","--verify","HEAD").decode().strip(),
                timeout=False,started=time.time(),format="cargo-test",complete=False,clean=clean())
    out = artifacts.staging()
    raw = Path(out.name)
    try:
        with out:
            stream(argv,out,seconds,meta)
        meta["clean"] = meta["clean"] and clean() and git("rev-parse","HEAD").decode().strip()==meta["sha"]
        evidence = cargo.summarize(raw,meta)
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
