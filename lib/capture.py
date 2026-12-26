"""One direct argv, merged streams, bounded disk and elapsed time."""
from contextlib import contextmanager
import math
import os
from pathlib import Path
import signal
import sys
import time
import artifacts
import reuse
from checks import adapter, summary
from artifacts import fast_git_info, git


def _head_sha(root=None):
    info = fast_git_info(root)
    if info is not None and info[3] is not None:
        return info[3]
    return git("rev-parse","--verify","HEAD").decode().strip()


def _is_clean(snap):
    known = snap.get("clean") if isinstance(snap, dict) else None
    if known is not None:
        return known
    from resume import clean
    return clean()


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
    import subprocess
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


def _is_cargo_cmd(argv):
    return bool(argv) and (os.path.basename(argv[0])=="cargo" or (len(argv)>=2 and argv[0]=="bin/run" and argv[1]=="cargo"))


_SCCACHE_BASEDIRS_CACHE = {}
_SCCACHE_VERBATIM_BASE = frozenset({
    "CARGO_MANIFEST_DIR",
    "CARGO_MANIFEST_PATH",
    "CARGO_TARGET_TMPDIR",
    "OUT_DIR",
    "SCCACHE_BASEDIRS_VERBATIM_ENV_DEPS",
})


def _sccache_supports_basedirs(wrapper):
    import re
    import shutil
    import subprocess

    path = wrapper if os.path.sep in wrapper else shutil.which(wrapper)
    if not path:
        return False
    real = os.path.realpath(path)
    try:
        st = os.stat(real)
    except OSError:
        return False
    cache_key = (real, st.st_mtime_ns, st.st_size)
    if cache_key in _SCCACHE_BASEDIRS_CACHE:
        return _SCCACHE_BASEDIRS_CACHE[cache_key]
    try:
        proc = subprocess.run(
            [real, "--version"],
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            timeout=5,
        )
    except (OSError, subprocess.SubprocessError):
        return False
    if proc.returncode != 0:
        return False
    match = re.match(r"^sccache\s+(\d+)\.(\d+)\.", proc.stdout.strip())
    supported = bool(match) and (int(match.group(1)), int(match.group(2))) >= (0, 21)
    _SCCACHE_BASEDIRS_CACHE[cache_key] = supported
    return supported


def _worktree_root():
    info = fast_git_info()
    if info is not None:
        raw = info[0]
    else:
        try:
            raw = git("rev-parse", "--show-toplevel").decode().rstrip("\n")
        except (OSError, ValueError):
            return None
    if not raw:
        return None
    root = os.path.realpath(raw)
    if not root or os.pathsep in root:
        return None
    try:
        cwd = os.path.realpath(os.getcwd())
    except OSError:
        return None
    prefix = root if root.endswith(os.sep) else root + os.sep
    if cwd == root or cwd.startswith(prefix):
        return root
    return None


def _basedirs_within(raw_basedirs, worktree):
    if not worktree or not raw_basedirs:
        return False
    entries = [entry for entry in raw_basedirs.split(os.pathsep) if entry]
    if not entries:
        return False
    prefix = worktree if worktree.endswith(os.sep) else worktree + os.sep
    for entry in entries:
        real = os.path.realpath(entry)
        if real != worktree and not real.startswith(prefix):
            return False
    return True


def _has_remap_for(flags, worktree):
    eq_prefix = f"--remap-path-prefix={worktree}="
    val_prefix = f"{worktree}="
    for index, flag in enumerate(flags):
        if flag.startswith(eq_prefix):
            return True
        if flag == "--remap-path-prefix" and index + 1 < len(flags) and flags[index + 1].startswith(val_prefix):
            return True
    return False


def _toml_has_rustflags(path):
    try:
        with open(path, "rb") as fh:
            raw = fh.read()
    except FileNotFoundError:
        return False
    except OSError:
        return True
    if sys.version_info >= (3, 11):
        import tomllib

        try:
            data = tomllib.loads(raw.decode("utf-8"))
        except (UnicodeDecodeError, ValueError):
            return True
        build = data.get("build")
        if isinstance(build, dict) and "rustflags" in build:
            return True
        target = data.get("target")
        if isinstance(target, dict):
            return any(isinstance(spec, dict) and "rustflags" in spec for spec in target.values())
        return False
    import re

    try:
        text = raw.decode("utf-8")
    except UnicodeDecodeError:
        return True
    section = ""
    for line in text.splitlines():
        stripped = line.split("#", 1)[0].strip()
        if not stripped:
            continue
        sec_match = re.match(r"^\[([^\]]+)\]$", stripped)
        if sec_match:
            section = sec_match.group(1).strip()
            continue
        if re.match(r"^(?:build|target\.[^=]+)\.rustflags\s*=", stripped):
            return True
        if (section == "build" or section.startswith("target.")) and re.match(r"^rustflags\s*=", stripped):
            return True
    return False


def _cargo_config_has_rustflags():
    if os.environ.get("CARGO_BUILD_RUSTFLAGS"):
        return True
    if any(k.startswith("CARGO_TARGET_") and k.endswith("_RUSTFLAGS") and v for k, v in os.environ.items()):
        return True
    try:
        cur = os.path.realpath(os.getcwd())
    except OSError:
        return True
    candidates = []
    while True:
        candidates.append(os.path.join(cur, ".cargo", "config.toml"))
        candidates.append(os.path.join(cur, ".cargo", "config"))
        parent = os.path.dirname(cur)
        if parent == cur:
            break
        cur = parent
    cargo_home = os.environ.get("CARGO_HOME") or os.path.join(os.path.expanduser("~"), ".cargo")
    candidates.append(os.path.join(cargo_home, "config.toml"))
    candidates.append(os.path.join(cargo_home, "config"))
    return any(_toml_has_rustflags(path) for path in candidates)


def _cargo_auto_env():
    import shutil
    add = {}
    drop = set()
    if "RUSTC_WRAPPER" not in os.environ and "CARGO_BUILD_RUSTC_WRAPPER" not in os.environ:
        found = shutil.which("sccache")
        if found:
            add["RUSTC_WRAPPER"] = found
    if "RUSTC_WRAPPER" in add:
        wrapper = add["RUSTC_WRAPPER"]
    elif "RUSTC_WRAPPER" in os.environ:
        wrapper = os.environ["RUSTC_WRAPPER"]
    else:
        wrapper = os.environ.get("CARGO_BUILD_RUSTC_WRAPPER","")
    if "sccache" not in os.path.basename(wrapper):
        return add, drop
    if "CARGO_INCREMENTAL" not in os.environ:
        add["CARGO_INCREMENTAL"] = "0"
    if not os.environ.get("SCCACHE_CACHE_SIZE"):
        base = Path(os.environ.get("SCCACHE_DIR") or artifacts.cache_home()/"sccache")
        probe = base
        while not probe.exists() and probe.parent!=probe:
            probe = probe.parent
        free_gib = None
        try:
            free_gib = shutil.disk_usage(probe).free // (1024**3)
        except OSError:
            free_gib = None
        if free_gib is not None:
            add["SCCACHE_CACHE_SIZE"] = f"{min(50, max(2, free_gib // 2))}G"
    worktree = _worktree_root()
    inherited_basedirs = os.environ.get("SCCACHE_BASEDIRS", "")
    basedirs_ok = _basedirs_within(inherited_basedirs, worktree) if inherited_basedirs else False
    if inherited_basedirs and not basedirs_ok:
        drop.add("SCCACHE_BASEDIRS")
    if worktree and _sccache_supports_basedirs(wrapper):
        if not basedirs_ok:
            add["SCCACHE_BASEDIRS"] = worktree
            drop.discard("SCCACHE_BASEDIRS")
        remap = f"--remap-path-prefix={worktree}=/workspace"
        if "CARGO_ENCODED_RUSTFLAGS" in os.environ:
            existing_encoded = os.environ["CARGO_ENCODED_RUSTFLAGS"]
            flags = [flag for flag in existing_encoded.split("\x1f") if flag]
            if not _has_remap_for(flags, worktree):
                add["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join([*flags, remap])
        elif "RUSTFLAGS" in os.environ:
            flags = os.environ["RUSTFLAGS"].split()
            if not _has_remap_for(flags, worktree):
                add["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join([*flags, remap])
                drop.add("RUSTFLAGS")
        elif not _cargo_config_has_rustflags():
            add["CARGO_ENCODED_RUSTFLAGS"] = remap
        final_keys = (set(os.environ) - drop) | set(add)
        existing_raw = os.environ.get("SCCACHE_BASEDIRS_VERBATIM_ENV_DEPS", "")
        existing_entries = {part for part in existing_raw.split(",") if part}
        verbatim = ",".join(sorted(_SCCACHE_VERBATIM_BASE | final_keys | existing_entries))
        if verbatim != existing_raw:
            add["SCCACHE_BASEDIRS_VERBATIM_ENV_DEPS"] = verbatim
    return add, drop


def _child_env(argv):
    cmd = os.path.basename(argv[0]) if argv else ""
    strip = ()
    if cmd=="node":
        strip = ("NODE_OPTIONS",)
    elif cmd in ("python3","python"):
        strip = ("PYTHONSTARTUP","PYTHONINSPECT","PYTHONUSERBASE")
    add, drop = _cargo_auto_env() if _is_cargo_cmd(argv) else ({}, set())
    drop_keys = drop | set(strip)
    if not any(k in os.environ for k in drop_keys) and not add:
        return None
    env = {k:v for k,v in os.environ.items() if k not in drop_keys}
    env.update(add)
    return env


def _wants_cargo_lock(argv):
    if not _is_cargo_cmd(argv):
        return False
    override = os.environ.get("HARNESS_CARGO_LOCK","")
    if override=="0":
        return False
    if override=="1":
        return True
    cloud = os.environ.get("HARNESS_CLOUD","")
    if cloud=="1" or (cloud!="0" and os.environ.get("CLAUDE_CODE_REMOTE")=="true"):
        return False
    return True


@contextmanager
def _cargo_lock(argv):
    if not _wants_cargo_lock(argv):
        yield
        return
    import cargo_lock
    try:
        lock_path = cargo_lock.default_lock_path()
    except ValueError:
        yield
        return
    exclusive = cargo_lock.is_exclusive_cargo(argv)
    with cargo_lock.acquire_lock(lock_path, exclusive=exclusive, fail_open=True):
        yield


def stream(argv,out,seconds,meta,*,own=True,echo=None):
    with _cargo_lock(argv):
        _stream_unlocked(argv,out,seconds,meta,own=own,echo=echo)


def _stream_unlocked(argv,out,seconds,meta,*,own=True,echo=None):
    import hashlib
    import selectors
    import subprocess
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
    if hit and (artifacts.directory(root=root)/(hit["log"]+".json")).is_file():
        return hit
    return {}


def capture(argv,seconds,fmt="cargo-test",*,force=False):
    for number in (signal.SIGTERM,signal.SIGHUP):
        signal.signal(number,ended)    # leave through stop(), not over it
    root = reuse.repo_root()
    head_info = fast_git_info(root)
    head_before = head_info[3] if head_info is not None else None
    settings = reuse.config(root, head=head_before)
    kind = authorize(argv,fmt,settings=settings)
    if not math.isfinite(seconds) or not 0<seconds<=86400:
        raise ValueError("timeout must be positive and at most 86400 seconds")
    snap = {}
    inputs = reuse.fingerprint(argv,"run",root=root,settings=settings,snapshot=snap)
    if not force and (hit := _cached_hit(inputs,root)):
        return 0,[f'PASS already passed at {hit["sha"]} log={hit["log"]}',
                  "not run: same files, command and environment; --force reruns"]
    meta = dict(argv=argv,cwd=os.getcwd(),sha=head_before or _head_sha(root),
                timeout=False,started=time.time(),format=kind,complete=False,clean=_is_clean(snap))
    out = artifacts.staging(root=root)
    raw = Path(out.name)
    try:
        with out:
            stream(argv,out,seconds,meta)
        if argv[0]=="bin/run" and not meta["timeout"] and not meta["signal"]:
            import hashlib, re
            from store import workfile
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
        post_inputs = reuse.fingerprint(argv,"run",root=root,settings=settings,snapshot=snap) if inputs else None
        meta["clean"] = meta["clean"] and _is_clean(snap if inputs else None) and _head_sha(root)==meta["sha"]
        if kind=="cargo-test":
            import cargo
            evidence = cargo.summarize(raw,meta)
        else:
            evidence = summary(raw,kind,meta)
        key = artifacts.publish(raw,meta,verified=True)
    except (OSError,ValueError) as error:
        raise ValueError(f"capture incomplete exit={meta.get('exit','unknown')}: {error}") from error
    finally:
        raw.unlink(missing_ok=True)
    code = meta["exit"]
    rc = 124 if meta["timeout"] else 128-code if code<0 else code or (0 if meta["status"]=="PASS" else 3)
    if inputs and post_inputs==inputs:    # unchanged while it ran
        reuse.record(inputs,not rc,reuse.at(meta["sha"],meta["clean"]),key,root=root)
    return rc,[f'{meta["status"]} log={key} exit={code} signal={meta["signal"]} complete=true',
               f'{meta["sha"]} passed={meta["passed"]} failed={meta["failed"]} ignored={meta["ignored"]} warnings={meta["warnings"]}',
               *evidence]


def check(argv,seconds=0,*,raw=False,force=False):
    """Run one Cargo check for a role that edits: its own exit status, a digest or the whole output, and a log."""
    if os.environ.get("OPENCODE_SESSION_ID") and os.environ.get("AGENT_ROLE") not in ("worker","runner"):
        raise ValueError("runner only")
    root = reuse.repo_root()
    head_info = fast_git_info(root)
    head_before = head_info[3] if head_info is not None else None
    settings = reuse.config(root, head=head_before)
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
    out = artifacts.staging(root=root)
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
    import digest
    rows = digest.report(text,argv,code,key)
    if inputs and reuse.fingerprint(argv,"check",root=root,settings=settings,snapshot=snap)==inputs:
        try:
            head = _head_sha(root)
        except ValueError:
            head = "unborn"
        reuse.record(inputs,not code,reuse.at(head,_is_clean(snap)),key,root=root)
    if raw:
        sys.stderr.write(f"[{' '.join(argv[:2])}: {rows[0]}]\n")
    else:
        sys.stdout.write("\n".join(rows)+"\n")
    return code
