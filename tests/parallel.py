"""Run every test of a unittest file in its own process, several at once: the same tests, sooner."""
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import re
import signal
import subprocess
import sys
import unittest


def names(suite):
    for item in suite:
        yield from names(item) if isinstance(item,unittest.TestSuite) else [item.id()]


def main(path):
    # A shell starts background jobs with SIGINT ignored, and children inherit that.
    signal.signal(signal.SIGINT,signal.default_int_handler)
    path = Path(path).resolve()
    sys.path.insert(0,str(path.parent))
    tests = [n.split(".",1)[1] for n in names(unittest.defaultTestLoader.loadTestsFromName(path.stem))]

    def run(name):
        done = subprocess.run([sys.executable,"-B",str(path),name],capture_output=True,text=True)
        return name,done.returncode,done.stdout+done.stderr

    with ThreadPoolExecutor(os.cpu_count()) as pool:
        results = list(pool.map(run,tests))
    failed = [r for r in results if r[1] or not re.search(r"^Ran 1 test",r[2],re.M)]
    for name,code,output in failed:
        print(f"--- {name} (exit {code})\n{output}")
    skipped = sum("skipped=" in r[2] for r in results)
    print(f"{path.name}: {len(tests)} tests, {len(failed)} failed, {skipped} skipped")
    return 1 if failed or not tests else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1]))
