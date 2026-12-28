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
from contextlib import contextmanager

MAIN = "refs/heads/main"
HOOK = "reference-transaction"
STATE = "agent-landing"
RUN_LOCK = "run.lock"
USAGE = """usage: agent harness landing install GATE
       agent harness landing accept FULL_SHA REVIEW_ID
       agent harness landing gate FULL_SHA
       agent harness landing land FULL_SHA
"""


def git(*args):
    return subprocess.check_output(
        ["git", "--no-replace-objects", *args], stdin=subprocess.DEVNULL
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


def write_file(folder, name, data, *, install=False):
    tmp = ".landing-" + secrets.token_hex(16)
    fd = os.open(tmp, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600, dir_fd=folder)
    try:
        with os.fdopen(fd, "wb") as stream:
            stream.write(data)
            stream.flush()
            if install:
                os.fchmod(fd, 0o755)
            os.fsync(fd)
        if install:
            # Publish a complete executable without replacing another hook.
            os.link(tmp, name, src_dir_fd=folder, dst_dir_fd=folder)
        else:
            os.replace(tmp, name, src_dir_fd=folder, dst_dir_fd=folder)
            tmp = None
        os.fsync(folder)
    finally:
        if tmp is not None:
            os.unlink(tmp, dir_fd=folder)


def validate_gate(path, sha):
    relative = Path(path)
    if not relative.parts or relative.is_absolute() or ".." in relative.parts:
        raise ValueError("use a repository-relative gate path")
    path = str(relative)
    entry = git("--literal-pathspecs", "ls-tree", "-z", sha, "--", path)
    if not entry.startswith(b"100755 blob ") or not entry.endswith(b"\t" + os.fsencode(path) + b"\0"):
        raise ValueError(f"{path} must be a tracked executable in {sha}")
    if relative.resolve(strict=True) != Path.cwd() / relative:
        raise ValueError("gate path cannot traverse symlinks")
    if not relative.is_file() or not os.access(relative, os.X_OK):
        raise ValueError(f"{path} must be an executable file in the checkout")
    if git("hash-object", "--no-filters", "--", path) != entry.split(b"\t", 1)[0].split()[-1]:
        raise ValueError(f"{path} differs from the committed gate")
    return path


def hook_path(common):
    hooks = common / "hooks"
    if git_path("--git-path", "hooks") != hooks:
        raise ValueError("landing requires the default shared hooks directory")
    return hooks


def hook_script():
    agent = Path(__file__).resolve().parents[1] / "bin" / "agent"
    return os.fsencode(
        '#!/bin/sh\n[ "${1-}" = prepared ] || exit 0\n'
        f'exec {shlex.quote(str(agent))} harness landing hook "$@"\n'
    )


def verify_hook(folder):
    if read_file(folder, HOOK) != hook_script():
        raise ValueError(f"existing {HOOK} hook differs from the landing hook")
    if not os.access(HOOK, os.X_OK, dir_fd=folder):
        raise ValueError(f"existing {HOOK} hook is not executable")


def install(common, folder, path):
    hooks = hook_path(common)
    main_tip()
    if subprocess.run(["git", "symbolic-ref", "--quiet", MAIN], capture_output=True).returncode != 1:
        raise ValueError(f"{MAIN} must be a direct branch ref")
    gate = os.fsencode(validate_gate(path, "HEAD"))
    try:
        existing = read_file(folder, "gate")
    except FileNotFoundError:
        existing = None
    if existing is not None and existing != gate:
        raise ValueError("a different gate is already configured")

    with directory(hooks, create=True) as hooks_fd:
        try:
            verify_hook(hooks_fd)
        except FileNotFoundError:
            write_file(hooks_fd, HOOK, hook_script(), install=True)
    if existing is None:
        write_file(folder, "gate", gate)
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


def clean_checkout(sha):
    if git("rev-parse", "--verify", "HEAD") != sha.encode() or git(
        "-c", "core.fsmonitor=false", "-c", "core.filemode=true",
        "status", "--porcelain=v1", "--untracked-files=all", "--ignore-submodules=none",
    ):
        raise ValueError(f"a clean checkout of {sha} is required, including untracked files")
    # Git status omits paths marked assume-unchanged or skip-worktree.
    entries = git("ls-files", "-v", "-z").split(b"\0")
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
    with locked(common) as folder:
        expected = evidence(common, folder, sha, main_tip())
        record = accepted(folder, expected)
        record.update(passed=False, attempt=secrets.token_hex(16))
        save(folder, record)

    # Don't hold the evidence lock over a gate which may itself use Git.
    clean_checkout(sha)
    validate_gate(record["gate"], sha)
    # The gate retains the runner lock if the invoking CLI is interrupted.
    subprocess.run([str(Path.cwd() / record["gate"])], check=True, pass_fds=(runner,))
    clean_checkout(sha)
    validate_gate(record["gate"], sha)
    with locked(common) as folder:
        if accepted(folder, evidence(common, folder, sha, main_tip())) != record:
            raise ValueError("review or gate attempt changed during the run")
        save(folder, dict(record, passed=True))
    print(f"PASS {sha}")


def land(common, sha, runner):
    branch = subprocess.run(["git", "symbolic-ref", "--quiet", "--no-recurse", "HEAD"],
                            capture_output=True, check=False)
    if branch.returncode or branch.stdout != MAIN.encode() + b"\n":
        raise ValueError("check out main before landing a candidate")
    try:
        with directory(hook_path(common)) as hooks_fd:
            verify_hook(hooks_fd)
    except FileNotFoundError:
        raise ValueError("landing hook is missing, run agent harness landing install GATE") from None

    with locked(common, shared=True) as folder:
        base = main_tip()
        require_pass(common, folder, sha, base)
        clean_checkout(base)
        subprocess.run(["git", "merge", "--ff-only", sha], check=True, pass_fds=(runner, folder))
        if main_tip() != sha:
            raise ValueError(f"merge completed without advancing main to {sha}")


def hook():
    for line in sys.stdin.buffer:
        old, new, ref = line.rstrip(b"\n").split(b" ", 2)
        if ref != MAIN.encode():
            continue
        common = git_path("--git-common-dir")
        with locked(common, shared=True) as folder:
            base = main_tip()
            if old not in (base.encode(), b"0" * len(base)):
                raise ValueError("main changed since the transaction started")
            if new == base.encode():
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
