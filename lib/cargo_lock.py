"""Shared two-slot Cargo build lock (shared gate + per-slot locks, exclusive drain)."""
import os
import sys

_USAGE = """\
usage:
  bin/agent cargo-lock [--exclusive] [--slots N] [--] CMD...
"""

_LEADING_VALUE_FLAGS = frozenset(
    {"--color", "--manifest-path", "--config", "-C", "-Z", "--target-dir", "--message-format", "--explain"}
)
_BODY_VALUE_FLAGS = frozenset(
    {
        "--color", "--manifest-path", "--config", "-C", "-Z", "--target-dir", "--message-format",
        "--features", "-F", "--target", "--profile", "--test", "--bin", "--example",
        "--jobs", "-j", "--timings", "--out-dir", "--artifact-dir",
    }
)


def default_lock_path():
    override = os.environ.get("HARNESS_CARGO_LOCK_FILE", "")
    if override:
        return override
    base = os.environ.get("XDG_CACHE_HOME", "")
    if not os.path.isabs(base):
        base = os.path.join(os.path.expanduser("~"), ".cache")
    if not os.path.isabs(base):
        raise ValueError("set HOME or XDG_CACHE_HOME to an absolute path")
    return os.path.join(base, "agent-logs", "cargo-build.lock")


def available_cpus():
    try:
        return len(os.sched_getaffinity(0))
    except (AttributeError, OSError):
        return os.cpu_count() or 1


def slot_count(explicit=None, *, strict=False):
    raw = os.environ.get("HARNESS_CARGO_SLOTS", "") if explicit is None else explicit
    if raw == "" and explicit is None:
        return 2 if available_cpus() >= 12 else 1
    text = str(raw)
    if text.isascii() and text.isdecimal() and int(text) > 0:
        return int(text)
    if strict:
        raise ValueError(f"HARNESS_CARGO_SLOTS/--slots must be a positive integer, got {text!r}")
    return 2 if available_cpus() >= 12 else 1


def is_exclusive_cargo(argv):
    if len(argv) >= 2 and argv[0] == "bin/run" and os.path.basename(argv[1]) == "cargo":
        args = argv[2:]
    elif argv and os.path.basename(argv[0]) == "cargo":
        args = argv[1:]
    else:
        return True
    subcommand = ""
    saw_exclusive_flag = False
    saw_package = False
    take_value = False
    for token in args:
        if token == "--":
            break
        if take_value:
            take_value = False
            continue
        if not subcommand:
            if token.startswith("+"):
                continue
            if token in _LEADING_VALUE_FLAGS:
                take_value = True
                continue
            if token.startswith("-") and "=" in token and token.split("=", 1)[0] in _LEADING_VALUE_FLAGS:
                continue
            if token.startswith("-"):
                continue
            subcommand = token
            continue
        if token in ("--bench", "--benches", "--workspace", "--all") or token.startswith("--bench="):
            saw_exclusive_flag = True
            if token == "--bench":
                take_value = True
            continue
        if token in ("-p", "--package"):
            saw_package = True
            take_value = True
            continue
        if token.startswith("--package=") or (len(token) > 2 and token.startswith("-p")):
            saw_package = True
            continue
        if token in _BODY_VALUE_FLAGS:
            take_value = True
            continue
    if subcommand == "bench" or saw_exclusive_flag:
        return True
    if subcommand in ("fmt", "metadata"):
        return False
    return not saw_package


def _open_regular_lock(path):
    import stat

    flags = os.O_CREAT | os.O_RDWR | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0)
    fd = os.open(path, flags, 0o600)
    try:
        if not stat.S_ISREG(os.fstat(fd).st_mode):
            raise OSError(f"lock path is not a regular file: {path}")
        return fd
    except BaseException:
        os.close(fd)
        raise


def _release_fd(fd, locked, flock_mod):
    if fd < 0:
        return
    try:
        if locked:
            flock_mod.flock(fd, flock_mod.LOCK_UN)
    finally:
        os.close(fd)


class _LockContext:
    def __init__(self, lock_path, exclusive, slots, fail_open):
        self._lock_path = lock_path
        self._exclusive = exclusive
        self._slots = slots
        self._fail_open = fail_open
        self._gate_fd = -1
        self._gate_locked = False
        self._slot_fd = -1
        self._slot_locked = False
        self._fcntl = None

    def _release_all(self):
        fcntl = self._fcntl
        slot_fd, slot_locked = self._slot_fd, self._slot_locked
        gate_fd, gate_locked = self._gate_fd, self._gate_locked
        self._slot_fd = self._gate_fd = -1
        self._slot_locked = self._gate_locked = False
        try:
            _release_fd(slot_fd, slot_locked, fcntl)
        finally:
            _release_fd(gate_fd, gate_locked, fcntl)

    def __enter__(self):
        import fcntl
        import stat

        self._fcntl = fcntl
        lock_dir = os.path.dirname(self._lock_path) or "."
        n_slots = 1 if self._exclusive else (slot_count() if self._slots is None else self._slots)
        try:
            if os.path.islink(lock_dir):
                raise OSError(f"lock directory must not be a symlink: {lock_dir}")
            os.makedirs(lock_dir, mode=0o700, exist_ok=True)
            dir_stat = os.lstat(lock_dir)
            if os.path.islink(lock_dir) or not stat.S_ISDIR(dir_stat.st_mode):
                raise OSError(f"lock directory is not a directory: {lock_dir}")
            self._gate_fd = _open_regular_lock(self._lock_path)
            if n_slots <= 1:
                fcntl.flock(self._gate_fd, fcntl.LOCK_EX)
                self._gate_locked = True
                return self
            fcntl.flock(self._gate_fd, fcntl.LOCK_SH)
            self._gate_locked = True
            first = 1 + (os.getpid() % n_slots)
            for offset in range(n_slots):
                index = 1 + ((first - 1 + offset) % n_slots)
                cand_fd = _open_regular_lock(f"{self._lock_path}.{index}")
                try:
                    fcntl.flock(cand_fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
                except BlockingIOError:
                    os.close(cand_fd)
                    continue
                except BaseException:
                    os.close(cand_fd)
                    raise
                self._slot_fd = cand_fd
                self._slot_locked = True
                return self
            slot_fd = _open_regular_lock(f"{self._lock_path}.{first}")
            try:
                fcntl.flock(slot_fd, fcntl.LOCK_EX)
            except BaseException:
                os.close(slot_fd)
                raise
            self._slot_fd = slot_fd
            self._slot_locked = True
            return self
        except OSError:
            self._release_all()
            if self._fail_open:
                return self
            raise
        except BaseException:
            self._release_all()
            raise

    def __exit__(self, _exc_type, _exc, _tb):
        self._release_all()
        return False


def acquire_lock(lock_path, *, exclusive=False, slots=None, fail_open=False):
    return _LockContext(lock_path, exclusive, slots, fail_open)


def main(argv=None):
    args = list(sys.argv[1:] if argv is None else argv)
    exclusive = False
    explicit_slots = None
    cmd = []
    index = 0
    while index < len(args):
        token = args[index]
        if token in ("-h", "--help"):
            sys.stdout.write(_USAGE)
            return 0
        if token == "--exclusive":
            exclusive = True
            index += 1
            continue
        if token == "--slots":
            if index + 1 >= len(args):
                sys.stderr.write("cargo-lock: --slots requires a positive integer\n")
                return 2
            explicit_slots = args[index + 1]
            index += 2
            continue
        if token.startswith("--slots="):
            explicit_slots = token.split("=", 1)[1]
            index += 1
            continue
        if token == "--":
            cmd = args[index + 1:]
            break
        if token.startswith("-"):
            sys.stderr.write(f"cargo-lock: unknown option: {token}\n{_USAGE}")
            return 2
        cmd = args[index:]
        break

    if not cmd:
        sys.stderr.write(_USAGE)
        return 2

    try:
        slots = slot_count(explicit_slots, strict=True)
        lock_path = default_lock_path()
    except ValueError as error:
        sys.stderr.write(f"cargo-lock: {error}\n")
        return 2

    import signal
    import subprocess

    try:
        ctx = acquire_lock(lock_path, exclusive=exclusive, slots=slots, fail_open=False)
        with ctx:
            child = None
            child_pid = None
            pending = []

            def _forward(signum, _frame):
                pid = child_pid
                if pid is None:
                    pending.append(signum)
                    return
                try:
                    os.kill(pid, signum)
                except ProcessLookupError:
                    return

            prev_term = signal.signal(signal.SIGTERM, _forward)
            prev_int = signal.signal(signal.SIGINT, _forward)
            try:
                try:
                    child = subprocess.Popen(cmd, close_fds=True)
                except FileNotFoundError:
                    sys.stderr.write(f"cargo-lock: command not found: {cmd[0]}\n")
                    return 127
                except PermissionError:
                    sys.stderr.write(f"cargo-lock: permission denied: {cmd[0]}\n")
                    return 126
                child_pid = child.pid
                while pending:
                    sig = pending.pop(0)
                    try:
                        os.kill(child_pid, sig)
                    except ProcessLookupError:
                        break
                try:
                    returncode = child.wait()
                finally:
                    child_pid = None
            finally:
                signal.signal(signal.SIGTERM, prev_term)
                signal.signal(signal.SIGINT, prev_int)
    except OSError as error:
        sys.stderr.write(f"cargo-lock: {error}\n")
        return 1

    return 128 + (-returncode) if returncode < 0 else returncode


if __name__ == "__main__":
    sys.exit(main())
