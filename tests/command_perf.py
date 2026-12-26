"""Compare command latency and output between a commit and the working tree.

Runs both versions alternately in one disposable repository. Each version has its own
index and bytecode cache, so a parser change does not make one arm re-index the other's.
Every command must return identical stdout, stderr and exit status. Medians are
wall-clock and include process startup; run it on an otherwise idle machine.

python3 tests/command_perf.py [--base REF] [--runs N] [--only TEXT]
"""
import argparse
import io
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import sys
import tarfile
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
BASE = "ab9769e2522de907f5573c66125a9ba2781fa0c1"
COMMANDS = (
    "agent --help",
    "agent read docs/README.md 1-20",
    "agent find Python docs/README.md",
    "agent outline lib/store.py",
    "agent index refresh bin",
    "agent index status bin",
    "agent symbol git bin",
    "agent symbol git bin --source",
    "agent section Cache docs",
    "agent get Store --scope bin",
    "agent context git bin --budget 2000",
    "agent log list",
    "agent log find diff",
    "agent log resume",
    "agent tools search models",
    "agent tools load opencode_models",
    "agent symbol",
    "agent log bogus",
    "agent index refresh missing",
    "agent branch status",
    "agent branch list",
    "agent branch metrics",
)


def extract(ref, target, *paths):
    data = subprocess.check_output(["git", "archive", ref, *paths], cwd=ROOT)
    with tarfile.open(fileobj=io.BytesIO(data)) as tar:
        tar.extractall(target, filter="data")


def has_path(ref, path):
    return bool(subprocess.check_output(["git", "ls-tree", "--name-only", ref, path], cwd=ROOT).strip())


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--base", default=BASE)
    parser.add_argument("--runs", type=int, default=15)
    parser.add_argument("--only", default="", help="substring of the commands to run")
    parser.add_argument("--allow-diff", action="append", default=[], help="command whose output intentionally changed")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        # Same path length, and fresh copies: no bytecode left over from other runs.
        bins = {"base": tmp/"old/bin", "new": tmp/"new/bin"}
        base_dirs = ("bin", "lib") if has_path(args.base, "lib") else ("bin",)
        extract(args.base, tmp/"old", *base_dirs)
        shutil.copytree(ROOT/"bin", bins["new"], ignore=shutil.ignore_patterns("__pycache__"))
        shutil.copytree(ROOT/"lib", tmp/"new/lib", ignore=shutil.ignore_patterns("__pycache__"))
        repo = tmp/"repo"
        repo.mkdir()
        extract(args.base, repo, *base_dirs, "docs", "README.md")
        env = dict(os.environ, HOME=str(tmp), GIT_CONFIG_NOSYSTEM="1",
                   AGENT_AVAILABLE="opencode_models")
        env.pop("OPENCODE_SESSION_ID", None)
        env.pop("PYTHONDONTWRITEBYTECODE", None)

        def run(which, command, check=False):
            name, *rest = command.split()
            if name == "agent" and rest[:1] == ["branch"] and (bins[which]/"branch").exists():
                name, rest = "branch", rest[1:]
            return subprocess.run([bins[which]/name, *rest], cwd=repo, env=dict(env, XDG_CACHE_HOME=str(tmp/"cache"/which)), capture_output=True, check=check)

        for git in (["init", "-q"], ["add", "."],
                    ["-c", "user.email=t@example.com", "-c", "user.name=t", "commit", "-qm", "fixture"]):
            subprocess.run(["git", *git], cwd=repo, env=env, check=True)
        run("base", "agent run --format check -- git diff --check", check=True)
        shutil.copytree(tmp/"cache/base", tmp/"cache/new", dirs_exist_ok=True)
        for which in bins:
            for command in ("agent index refresh bin", "agent index refresh docs"):
                run(which, command, check=True)
        for name in ("a", "b", "c", "d"):
            run("base", f"agent branch --branch {name} init --items 5 --owner t --paths {name} claim check", check=True)
        base_branch = [bins["base"]/"branch"] if (bins["base"]/"branch").exists() else [bins["base"]/"agent", "branch"]
        subprocess.run([*base_branch, "init", "--items", "5", "--owner", "t", "--paths", "x", "claim",
                        "git diff --check"], cwd=repo, env=env, check=True, capture_output=True)

        failed = False
        print(f"{'command':38} {'base ms':>8} {'cold ms':>8} {'warm ms':>8} {'saved':>7}")
        for command in COMMANDS:
            if command == "agent outline lib/store.py" and not (repo/"lib/store.py").exists():
                command = "agent outline bin/retrieval/store.py"
            if args.only not in command:
                continue
            times = {"base": [], "cold": [], "warm": []}
            differs = False
            for _ in range(args.runs):
                if differs:
                    break
                for kind in times:
                    if kind == "cold":
                        shutil.rmtree(tmp/"cache/new/agent-peek/pyc", ignore_errors=True)
                    start = time.perf_counter()
                    result = run("base" if kind == "base" else "new", command)
                    times[kind].append((time.perf_counter()-start)*1000)
                    seen = (result.returncode, *(out.replace(b"/new/bin", b"/old/bin") for out in (result.stdout, result.stderr)))
                    if kind == "base":
                        expected = seen
                    elif seen != expected and command not in args.allow_diff:
                        failed = differs = True
                        print(f"DIFFERS {command}\n  base {expected}\n  {kind} {seen}"[:900])
                        break
            base, cold, warm = (statistics.median(times[k]) if times[k] else float("nan") for k in times)
            print(f"{command:38} {base:8.1f} {cold:8.1f} {warm:8.1f} {100*(1-warm/base):6.0f}%", flush=True)
        return failed


if __name__ == "__main__":
    sys.exit(main())
