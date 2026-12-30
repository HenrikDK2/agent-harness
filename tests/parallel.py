#!/usr/bin/env python3
"""Run every test in its own process, several at once: parallel.py [WORDS IN THE TEST NAME...]"""

import ast
from concurrent.futures import ThreadPoolExecutor
import contextlib
import fcntl
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
import unittest

import alone

ROOT = Path(__file__).resolve().parent.parent
LIMIT = 100
MEMORY = "/dev/shm"  # Each test makes repositories of its own, and a busy disk makes that slow.
RUN = "agent-tests-"  # What one run's folder is called: all that its tests write lies in it.
STOPPED = threading.Event()  # The run is being stopped: no more tests begin.


def lock(folder):
    """An open folder that is locked, or nothing when another holds it or it is gone. The kernel lets go when the last who has it ends."""
    try:
        held = os.open(folder, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    except OSError:
        return None
    try:
        fcntl.flock(held, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except OSError:
        os.close(held)
        return None
    return held


def sweep(where):
    """Removes what earlier runs left, as one that was killed cannot. A run lives while its folder is locked, and what it started while it names it."""
    for folder in Path(where).glob(f"{RUN}*"):
        with contextlib.suppress(OSError):
            if folder.lstat().st_uid != os.getuid() or (held := lock(folder)) is None:
                continue
            if not any(alone.started_in(folder)):
                shutil.rmtree(folder, ignore_errors=True)
            os.close(held)


@contextlib.contextmanager
def run_folder(where):
    """A folder for this run, gone with all that still runs in it at the end, also when the run is stopped. Gives its name and what holds it."""
    sweep(where)
    made = tempfile.mkdtemp(prefix="agent-making-", dir=where)
    held = lock(made)
    folder = os.path.join(where, RUN + made.rsplit("-", 1)[1])
    os.rename(made, folder)  # Locked before a sweep can see it.

    def clear():
        # Again while anything is left: a test may have been starting just then.
        for _ in range(50):
            alone.end(folder)
            shutil.rmtree(folder, ignore_errors=True)
            time.sleep(0.05)
            if not os.path.exists(folder) and not any(alone.started_in(folder)):
                return

    def stopped(number, _):
        STOPPED.set()
        clear()
        os._exit(128 + number)  # Not by way of the pool, which would first wait for every test.

    before = {number: signal.signal(number, stopped) for number in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP)}
    try:
        yield folder, held
    finally:
        clear()
        os.close(held)
        for number, handler in before.items():
            signal.signal(number, handler)


def names(suite):
    for each in suite:
        yield from names(each) if isinstance(each, unittest.TestSuite) else [each.id()]


def twice(folder):
    """A name that one class defines twice: Python keeps the later one, so the earlier one never runs."""
    for file in sorted(folder.glob("*.py")):
        for each in ast.walk(ast.parse(file.read_bytes(), str(file))):
            if isinstance(each, ast.ClassDef):
                defined = [item.name for item in each.body if isinstance(item, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef))]
                defined += [target.id for item in each.body if isinstance(item, ast.Assign) for target in item.targets if isinstance(target, ast.Name)]
                for name in sorted({name for name in defined if defined.count(name) > 1}):
                    yield f"{file.name}: {each.name}.{name}"


def run(name, folder, held, limit=LIMIT):
    if STOPPED.is_set():
        return name, 1, "not run"
    try:
        done = subprocess.run([sys.executable, "-B", "-m", "unittest", name], cwd=ROOT / "tests", capture_output=True, text=True, timeout=limit,
                              env={**os.environ, "TMPDIR": f"{folder}/"}, pass_fds=(held,))  # The test holds the folder too, should this run be killed.
        return name, done.returncode, done.stderr
    except subprocess.TimeoutExpired:
        return name, 1, f"hangs: stopped after {limit} seconds"


def main(words):
    sys.dont_write_bytecode = True
    if doubled := list(twice(ROOT / "tests")):
        print(f"FAIL defined twice in one class, so only the later one runs: {', '.join(doubled)}")
        return 1
    found = [name for name in names(unittest.defaultTestLoader.discover(str(ROOT / "tests"))) if not words or any(word in name for word in words)]
    with run_folder(MEMORY if os.access(MEMORY, os.W_OK) else tempfile.gettempdir()) as (folder, held):
        with ThreadPoolExecutor(os.cpu_count() or 4) as pool:
            results = list(pool.map(lambda name: run(name, folder, held), found))
        # A busy computer makes some tests run out of time. A real fault also fails alone.
        again = [run(name, folder, held, 3 * LIMIT) for name, code, _ in results if code]
    failed = [(name, said) for name, code, said in again if code]
    if passed := [name for name, code, _ in again if not code]:
        print(f"passed only when run alone: {', '.join(passed)}")
    for name, said in failed:
        print(f"FAIL {name}\n{said[-1800:]}\n")
    print(f"{len(found) - len(failed)} of {len(found)} tests passed")
    return 1 if failed or not found else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
