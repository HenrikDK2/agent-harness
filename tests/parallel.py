#!/usr/bin/env python3
"""Run every test in its own process, several at once: parallel.py [WORDS IN THE TEST NAME...]"""

import ast
from concurrent.futures import ThreadPoolExecutor
import contextlib
import fcntl
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
import unittest

import alone

ROOT = Path(__file__).resolve().parent.parent
# How tests are made here: few, each with many cases through the real program, on a setup that is there. The runner holds to it.
LIMIT = 30  # Seconds a test may take. A class whose tests need more says so with a LIMIT of its own, and why.
MOST = 280  # Tests in all. Is it reached? Put the case into a test with the same setup, or merge two that share one.
MEMORY = "/dev/shm"  # Each test makes repositories of its own, and a busy disk makes that slow.
RUN = "agent-tests-"  # What one run's folder is called: all that its tests write lies in it.


def lock(folder):
    """The folder, opened and locked, or None while another holds it. The kernel lets go when the last who has it ends."""
    held = os.open(folder, os.O_RDONLY)
    try:
        fcntl.flock(held, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        os.close(held)
        return None
    return held


def sweep(where):
    """What a run that was stopped or killed left goes with the next one. A run lives while its folder is locked, and what it started while it names it."""
    for folder in Path(where).glob(f"{RUN}*"):
        with contextlib.suppress(OSError):  # Another user's, or gone meanwhile.
            if (held := lock(folder)) is not None:
                if not any(alone.started_in(folder)):
                    shutil.rmtree(folder, ignore_errors=True)
                os.close(held)


@contextlib.contextmanager
def run_folder(where):
    """A folder for this run, gone at its end with all that still runs in it. Gives its name and what holds it."""
    sweep(where)
    made = tempfile.mkdtemp(prefix="agent-making-", dir=where)
    held = lock(made)
    folder = os.path.join(where, RUN + made.rsplit("-", 1)[1])
    os.rename(made, folder)  # Locked before another run's sweep can see it.
    try:
        yield folder, held
    finally:
        alone.end(folder)
        shutil.rmtree(folder, ignore_errors=True)
        os.close(held)


def names(suite):
    for each in suite:
        yield from names(each) if isinstance(each, unittest.TestSuite) else [(each.id(), getattr(each, "LIMIT", LIMIT))]


def twice(folder):
    """A name that one class defines twice: Python keeps the later one, so the earlier one never runs."""
    for file in sorted(folder.glob("*.py")):
        for each in ast.walk(ast.parse(file.read_bytes(), str(file))):
            if isinstance(each, ast.ClassDef):
                defined = [item.name for item in each.body if isinstance(item, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef))]
                defined += [target.id for item in each.body if isinstance(item, ast.Assign) for target in item.targets if isinstance(target, ast.Name)]
                for name in sorted({name for name in defined if defined.count(name) > 1}):
                    yield f"{file.name}: {each.name}.{name}"


def run(name, folder, held, limit):
    """Its name, exit code, output and seconds."""
    began = time.monotonic()
    try:
        done = subprocess.run([sys.executable, "-B", "-m", "unittest", name], cwd=ROOT / "tests", capture_output=True, text=True, timeout=limit,
                              env={**os.environ, "TMPDIR": f"{folder}/"}, pass_fds=(held,))  # The test holds the folder too, should this run be killed.
        return name, done.returncode, done.stderr, time.monotonic() - began
    except subprocess.TimeoutExpired:
        return name, 1, f"hangs: stopped after {limit} seconds", time.monotonic() - began


def main(words):
    sys.dont_write_bytecode = True
    if doubled := list(twice(ROOT / "tests")):
        print(f"FAIL defined twice in one class, so only the later one runs: {', '.join(doubled)}")
        return 1
    found = [(name, limit) for name, limit in names(unittest.defaultTestLoader.discover(str(ROOT / "tests"))) if not words or any(word in name for word in words)]
    if not words and len(found) > MOST:
        print(f"FAIL {len(found)} tests, more than {MOST}: put new cases into a test that has the setup already, or merge two that share one")
        return 1
    with run_folder(MEMORY if os.access(MEMORY, os.W_OK) else tempfile.gettempdir()) as (folder, held):
        with ThreadPoolExecutor(os.cpu_count() or 4) as pool:
            results = list(pool.map(lambda test: run(test[0], folder, held, test[1]), found))
        # A busy computer makes some tests run out of time. A real fault also fails alone.
        again = [run(name, folder, held, limit) for (name, limit), (_, code, *_) in zip(found, results) if code]
    failed = [(name, said) for name, code, said, _ in again if code]
    if passed := [name for name, code, *_ in again if not code]:
        print(f"passed only when run alone: {', '.join(passed)}")
    if skipped := [name for name, code, said, _ in results if not code and "skipped=" in said]:
        print(f"skipped, for this computer lacks what they need: {', '.join(skipped)}")
    for name, said in failed:
        print(f"FAIL {name}\n{said[-1800:]}\n")
    slowest = sorted(results, key=lambda each: -each[3])[:5]
    print(f"slowest: {', '.join(f'{name} {seconds:.0f}s' for name, _, _, seconds in slowest)}; {sum(each[3] for each in results):.0f}s in all")
    print(f"{len(found) - len(failed)} of {len(found)} tests passed")
    return 1 if failed or not found else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
