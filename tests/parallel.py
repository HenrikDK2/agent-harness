#!/usr/bin/env python3
"""Run every test in its own process, several at once: parallel.py [WORDS IN THE TEST NAME...]"""

from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import subprocess
import sys
import unittest

ROOT = Path(__file__).resolve().parent.parent
LIMIT = 100
MEMORY = "/dev/shm"  # Each test makes repositories of its own, and a busy disk makes that slow.
ENV = {**os.environ, **({"TMPDIR": MEMORY} if os.access(MEMORY, os.W_OK) else {})}


def names(suite):
    for each in suite:
        yield from names(each) if isinstance(each, unittest.TestSuite) else [each.id()]


def run(name, limit=LIMIT):
    try:
        done = subprocess.run([sys.executable, "-B", "-m", "unittest", name], cwd=ROOT / "tests", capture_output=True, text=True, timeout=limit, env=ENV)
        return name, done.returncode, done.stderr
    except subprocess.TimeoutExpired:
        return name, 1, f"hangs: stopped after {limit} seconds"


def main(words):
    sys.dont_write_bytecode = True
    found = [name for name in names(unittest.defaultTestLoader.discover(str(ROOT / "tests"))) if not words or any(word in name for word in words)]
    with ThreadPoolExecutor(os.cpu_count() or 4) as pool:
        results = list(pool.map(run, found))
    # A busy computer makes some tests run out of time. A real fault also fails alone.
    again = [run(name, 3 * LIMIT) for name, code, _ in results if code]
    failed = [(name, said) for name, code, said in again if code]
    if passed := [name for name, code, _ in again if not code]:
        print(f"passed only when run alone: {', '.join(passed)}")
    for name, said in failed:
        print(f"FAIL {name}\n{said[-1800:]}\n")
    print(f"{len(found) - len(failed)} of {len(found)} tests passed")
    return 1 if failed or not found else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
