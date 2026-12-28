"""Local landing policy enforced by Git's prepared reference transaction hook."""

import fcntl
import json
import os
from pathlib import Path
import re
import secrets
import shlex
import stat
import subprocess
import sys
import tempfile
from contextlib import contextmanager

MAIN = "refs/heads/main"
HOOK = "reference-transaction"
STATE = "agent-landing"
HOOK_PROGRAM = "hook.py"
RUN_LOCK = "run.lock"
USAGE = """usage: agent harness landing install GATE
       agent harness landing accept FULL_SHA REVIEW_ID
       agent harness landing gate FULL_SHA
       agent harness landing land FULL_SHA
"""


def git(*args, cwd=None, env=None):
    return subprocess.check_output(
        ["git", "--no-replace-objects", *args], stdin=subprocess.DEVNULL, cwd=cwd, env=env,
    ).removesuffix(b"\n")


def git_path(*args):
    return Path(os.fsdecode(git("rev-parse", "--path-format=absolute", *args)))


@contextmanager
def directory(path, create=False):
    if create:
        path.mkdir(mode=0o700, exist_ok=True)
    fd = os.open(path, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    try:
        yield fd
    finally:
        os.close(fd)


def read_file(folder, name):
    fd = os.open(name, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=folder)
    with os.fdopen(fd, "rb") as stream:
        if not stat.S_ISREG(os.fstat(fd).st_mode):
            raise ValueError(f"{name} must be a regular file")
        data = stream.read(65537)
        if len(data) > 65536:
            raise ValueError(f"oversized landing file {name}")
        return data


def write_file(folder, name, data, *, mode=0o600, exclusive=False):
    tmp = ".landing-" + secrets.token_hex(16)
    fd = os.open(tmp, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600, dir_fd=folder)
    try:
        with os.fdopen(fd, "wb") as stream:
            stream.write(data)
            stream.flush()
            if mode != 0o600:
                os.fchmod(fd, mode)
            os.fsync(fd)
        if exclusive:
            # Publish a complete file without replacing an existing one.
            os.link(tmp, name, src_dir_fd=folder, dst_dir_fd=folder)
        else:
            os.replace(tmp, name, src_dir_fd=folder, dst_dir_fd=folder)
            tmp = None
        os.fsync(folder)
    finally:
        if tmp is not None:
            os.unlink(tmp, dir_fd=folder)


def validate_gate(path, sha, *, cwd=None, env=None):
    relative = Path(path)
    if not relative.parts or relative.is_absolute() or ".." in relative.parts:
        raise ValueError("use a repository-relative gate path")
    path = str(relative)
    entry = git("--literal-pathspecs", "ls-tree", "-z", sha, "--", path, cwd=cwd, env=env)
    if not entry.startswith(b"100755 blob ") or not entry.endswith(b"\t" + os.fsencode(path) + b"\0"):
        raise ValueError(f"{path} must be a tracked executable in {sha}")
    executable = (cwd or Path.cwd()) / relative
    if executable.resolve(strict=True) != executable:
        raise ValueError("gate path cannot traverse symlinks")
    if not executable.is_file() or not os.access(executable, os.X_OK):
        raise ValueError(f"{path} must be an executable file in the checkout")
    if git("hash-object", "--no-filters", "--", path, cwd=cwd, env=env) != entry.split(b"\t", 1)[0].split()[-1]:
        raise ValueError(f"{path} differs from the committed gate")
    return path


def hook_path(common):
    hooks = common / "hooks"
    if git_path("--git-path", "hooks") != hooks:
        raise ValueError("landing requires the default shared hooks directory")
    return hooks


def hook_script(common):
    program = common / STATE / HOOK_PROGRAM
    return os.fsencode(
        '#!/bin/sh\n[ "${1-}" = prepared ] || exit 0\n'
        f'exec python3 -IB {shlex.quote(str(program))} hook "$@"\n'
    )


def verify_hook(common, folder):
    if read_file(folder, HOOK) != hook_script(common):
        raise ValueError(f"existing {HOOK} hook differs from the landing hook")
    if not os.access(HOOK, os.X_OK, dir_fd=folder):
        raise ValueError(f"existing {HOOK} hook is not executable")


def verify_primary_main(common):
    primary = subprocess.run(
        ["git", f"--git-dir={common}", "symbolic-ref", "--quiet", "--no-recurse", "HEAD"],
        stdin=subprocess.DEVNULL, capture_output=True,
    )
    if primary.returncode or primary.stdout != MAIN.encode() + b"\n":
        raise ValueError("keep main checked out in the primary checkout")


def provision_file(folder, name, data, mode=0o600):
    try:
        existing = read_file(folder, name)
    except FileNotFoundError:
        write_file(folder, name, data, mode=mode, exclusive=True)
    else:
        if existing != data:
            raise ValueError(f"existing {name} differs from the landing configuration")


def require_primary_checkout(common):
    if git_path("--git-dir") != common:
        raise ValueError("run this command from the primary checkout on main")
    verify_primary_main(common)


def install(common, folder, path):
    hooks = hook_path(common)
    require_primary_checkout(common)
    main_tip()
    if subprocess.run(["git", "symbolic-ref", "--quiet", MAIN], capture_output=True).returncode != 1:
        raise ValueError(f"{MAIN} must be a direct branch ref")
    gate = os.fsencode(validate_gate(path, "HEAD"))

    with directory(hooks, create=True) as hooks_fd:
        installed = True
        try:
            verify_hook(common, hooks_fd)
        except FileNotFoundError:
            installed = False
        provision_file(folder, "gate", gate)
        provision_file(folder, HOOK_PROGRAM, Path(__file__).read_bytes(), mode=0o400)
        if not installed:
            write_file(hooks_fd, HOOK, hook_script(common), mode=0o755, exclusive=True)
    print(f"Installed {HOOK} for {MAIN}")


def main_tip():
    return git("show-ref", "--verify", "--hash", MAIN).decode()


def require_candidate(sha, base):
    zero = "0" * len(base)
    if len(sha) != len(base) or not re.fullmatch("[0-9a-f]+", sha) or sha == zero:
        raise ValueError("main requires a full candidate SHA, deletion is blocked")
    # Inspect the actual commit, independent of grafts, replace refs and shallow history.
    if git("cat-file", "-t", sha) != b"commit":
        raise ValueError("candidate SHA must identify a commit")
    headers = git("cat-file", "commit", sha).partition(b"\n\n")[0].split(b"\n")
    parents = [line for line in headers if line.startswith(b"parent ")]
    if not headers[0].startswith(b"tree ") or parents != [b"parent " + base.encode()]:
        raise ValueError("candidate must have current main as its only parent")


def clean_checkout(sha, *, cwd=None, env=None):
    if git("rev-parse", "--verify", "HEAD", cwd=cwd, env=env) != sha.encode() or git(
        "-c", "core.fsmonitor=false", "-c", "core.filemode=true",
        "status", "--porcelain=v1", "--untracked-files=all", "--ignore-submodules=none",
        cwd=cwd, env=env,
    ):
        raise ValueError(f"a clean checkout of {sha} is required, including untracked files")
    # Git status omits paths marked assume-unchanged or skip-worktree.
    entries = git("ls-files", "-v", "-z", cwd=cwd, env=env).split(b"\0")
    if any(entry[:1].islower() or entry.startswith(b"S ") for entry in entries):
        raise ValueError("clear assume-unchanged and skip-worktree flags before continuing")


def evidence(common, folder, sha, base):
    require_candidate(sha, base)
    return dict(repository=str(common), base=base, candidate=sha,
                gate=os.fsdecode(read_file(folder, "gate")))


def accepted(folder, expected):
    try:
        record = json.loads(read_file(folder, expected["candidate"]))
    except FileNotFoundError:
        raise ValueError("missing ACCEPT for candidate") from None
    if not isinstance(record, dict) or not isinstance(record.get("ACCEPT"), str) or not record["ACCEPT"].strip():
        raise ValueError("invalid ACCEPT record")
    if any(record.get(key) != value for key, value in expected.items()):
        raise ValueError("stale ACCEPT, review the exact candidate against current main")
    return record


def save(folder, record):
    write_file(folder, record["candidate"], json.dumps(record).encode())


def require_pass(common, folder, sha, base):
    if accepted(folder, evidence(common, folder, sha, base)).get("passed") is not True:
        raise ValueError("missing successful gate for candidate")


@contextmanager
def locked(common, *, create=False, shared=False):
    with directory(common / STATE, create) as folder:
        # A land command holds a shared lock while Git runs hooks. Writers fail
        # promptly if called from one of those hooks.
        mode = fcntl.LOCK_SH if shared else fcntl.LOCK_EX | fcntl.LOCK_NB
        try:
            fcntl.flock(folder, mode)
        except BlockingIOError:
            raise ValueError("landing evidence is in use, retry the command") from None
        yield folder


@contextmanager
def exclusive_run(common):
    with directory(common / STATE) as folder:
        fd = os.open(RUN_LOCK, os.O_RDONLY | os.O_CREAT | os.O_NOFOLLOW | os.O_NONBLOCK,
                     0o600, dir_fd=folder)
        with os.fdopen(fd, "rb"):
            if not stat.S_ISREG(os.fstat(fd).st_mode):
                raise ValueError("landing run lock must be a regular file")
            try:
                fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                raise ValueError("a gate or land command is already running in this repository") from None
            yield fd


def run_gate(common, sha, runner):
    verify_primary_main(common)
    with locked(common) as folder:
        expected = evidence(common, folder, sha, main_tip())
        record = accepted(folder, expected)
        record.update(passed=False, attempt=secrets.token_hex(16))
        save(folder, record)

    clean_checkout(sha)
    # Local clone copies the objects, including a detached candidate. Its index,
    # refs and files are independent of every checkout of the source repository.
    env = os.environ.copy()
    for name in git("rev-parse", "--local-env-vars").decode().splitlines():
        env.pop(name, None)
    with tempfile.TemporaryDirectory(prefix="agent-landing-") as temp:
        checkout = Path(temp).resolve() / "checkout"
        git("clone", "--quiet", "--local", "--no-hardlinks", "--no-checkout", "--template=",
            "--", str(common), str(checkout), env=env)
        if git("rev-parse", "--verify", "refs/remotes/origin/main", cwd=checkout, env=env) != record["base"].encode():
            raise ValueError("main changed while preparing the gate checkout")
        git("-c", "advice.detachedHead=false", "checkout", "--quiet", "--detach", sha, cwd=checkout, env=env)
        clean_checkout(sha, cwd=checkout, env=env)
        executable = checkout / validate_gate(record["gate"], sha, cwd=checkout, env=env)
        # The gate retains the runner lock if the invoking CLI is interrupted.
        subprocess.run([str(executable)], cwd=checkout, env=env, check=True, pass_fds=(runner,))
        clean_checkout(sha, cwd=checkout, env=env)
        validate_gate(record["gate"], sha, cwd=checkout, env=env)

    verify_primary_main(common)
    with locked(common) as folder:
        if accepted(folder, evidence(common, folder, sha, main_tip())) != record:
            raise ValueError("review or gate attempt changed during the run")
        save(folder, dict(record, passed=True))
    print(f"PASS {sha}")


def land(common, sha, runner):
    require_primary_checkout(common)
    try:
        with directory(hook_path(common)) as hooks_fd:
            verify_hook(common, hooks_fd)
        with directory(common / STATE) as folder:
            if read_file(folder, HOOK_PROGRAM) != Path(__file__).read_bytes():
                raise ValueError("installed landing hook and CLI implementations differ")
    except FileNotFoundError:
        raise ValueError("landing hook is missing, run agent harness landing install GATE") from None

    with locked(common, shared=True) as folder:
        base = main_tip()
        require_pass(common, folder, sha, base)
        clean_checkout(base)
        subprocess.run(["git", "merge", "--ff-only", "--no-overwrite-ignore", sha],
                       check=True, pass_fds=(runner, folder))
        if main_tip() != sha:
            raise ValueError(f"merge completed without advancing main to {sha}")


def prunes_loose_main(common, base):
    if git("rev-parse", "--show-ref-format") != b"files":
        return False
    # The files backend locks packed-refs before preparing a real delete, even
    # when there is no packed entry to remove. A prune only locks the loose ref.
    with directory(common) as folder:
        try:
            os.stat("packed-refs.lock", dir_fd=folder, follow_symlinks=False)
        except FileNotFoundError:
            pass
        else:
            return False

        try:
            if read_file(folder, MAIN).strip() != base:
                return False
            fd = os.open("packed-refs", os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=folder)
        except FileNotFoundError:
            return False
        with os.fdopen(fd, "rb") as packed:
            if not stat.S_ISREG(os.fstat(fd).st_mode):
                return False
            entry = base + b" " + MAIN.encode() + b"\n"
            return any(line == entry for line in packed)


def hook():
    for line in sys.stdin.buffer:
        old, new, ref = line.rstrip(b"\n").split(b" ", 2)
        if ref != MAIN.encode():
            continue
        common = git_path("--git-common-dir")
        verify_primary_main(common)
        with locked(common, shared=True) as folder:
            base = main_tip()
            base_bytes = base.encode()
            zero = b"0" * len(base_bytes)
            if old not in (base_bytes, zero):
                raise ValueError("main changed since the transaction started")
            if new == base_bytes:
                continue
            if old == base_bytes and new == zero and prunes_loose_main(common, base_bytes):
                continue
            require_pass(common, folder, new.decode(), base)


def main(args):
    if args in (["--help"], ["-h"]):
        print(USAGE, end="")
        return 0
    if len(args) == 2 and args[0] == "hook":
        if args[1] == "prepared":
            hook()
        return 0
    if not args or len(args) != {"install": 2, "accept": 3, "gate": 2, "land": 2}.get(args[0]):
        sys.stderr.write(USAGE)
        return 2

    os.chdir(git_path("--show-toplevel"))
    common = git_path("--git-common-dir")
    command, value = args[:2]
    if command == "install":
        with locked(common, create=True) as folder:
            install(common, folder, value)
    elif command == "accept":
        verify_primary_main(common)
        review = args[2].strip()
        if not review or len(review) > 4096:
            raise ValueError("provide a review evidence ID of 1–4096 characters")
        with locked(common) as folder:
            save(folder, dict(evidence(common, folder, value, main_tip()), ACCEPT=review, passed=False))
        print(f"ACCEPT {value} {review}")
    else:
        with exclusive_run(common) as runner:
            if command == "gate":
                run_gate(common, value, runner)
            else:
                land(common, value, runner)
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(f"landing: {error}")
