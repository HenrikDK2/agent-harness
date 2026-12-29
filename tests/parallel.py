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


def names(suite):
    for each in suite:
        yield from names(each) if isinstance(each, unittest.TestSuite) else [each.id()]


def run(name):
    try:
        done = subprocess.run([sys.executable, "-B", "-m", "unittest", name], cwd=ROOT / "tests", capture_output=True, text=True, timeout=LIMIT)
        return name, done.returncode, done.stderr
    except subprocess.TimeoutExpired:
        return name, 1, f"hangs: stopped after {LIMIT} seconds"


def main(words):
    sys.dont_write_bytecode = True
    found = [name for name in names(unittest.defaultTestLoader.discover(str(ROOT / "tests"))) if not words or any(word in name for word in words)]
    with ThreadPoolExecutor(max(2, (os.cpu_count() or 4) // 2)) as pool:
        results = list(pool.map(run, found))
    failed = [(name, said) for name, code, said in results if code]
    for name, said in failed:
        print(f"FAIL {name}\n{said[-1800:]}\n")
    print(f"{len(found) - len(failed)} of {len(found)} tests passed")
    return 1 if failed or not found else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
