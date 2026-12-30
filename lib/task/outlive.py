"""A proof that goes on when the one who started it is gone. An app ends what an agent left running as soon as the agent stops, and many stop too early."""

import json
import os
from pathlib import Path
import subprocess
import sys
import time

from builder import of_its_own
from checks import stop_running
from repo import Stop, find, me, started


def files(repo, key):
    return [repo.home / "logs" / f"proof-{key}.{end}" for end in ("said", "code", "run", "waiter")]


def here(file):
    """Whether the process named in this file is still the same one."""
    try:
        pid, when = file.read_text().split(" ", 1)
        return started(int(pid)) == when != ""
    except (OSError, ValueError):
        return False


def pending(repo, key):
    """Whether a run goes on, or ended with nobody there to read it."""
    _, code, run, _ = files(repo, key)
    return code.exists() or here(run)


def attend(repo, args):
    """Start the proof apart from this process, or join the one that runs, and show what it said. True when that is done here."""
    with repo.book() as book:
        task = find(book, args.id)
        if task["state"] != "running" or me(book) and task["tries"][-1]["who"] not in ("", me(book)):
            return False
        key, wanted = task["id"], args.command or task["proof"]
    said, code, run, waiter = files(repo, key)
    asked = json.dumps([str(args.id), wanted, len(task["tries"])])
    said.parent.mkdir(exist_ok=True)
    same = said.exists() and said.with_suffix(".asked").exists() and said.with_suffix(".asked").read_text() == asked
    if here(run) and not same:
        raise Stop(f"Another proof of task {key} still runs. Run that one again to see its result, and then this one.")
    if same and (here(run) or code.exists()):
        print("From the run you started before. Changed something since? Then run it once more." if code.exists() else "Joined the run you started before.", flush=True)
    else:
        code.unlink(missing_ok=True)
        said.with_suffix(".asked").write_text(asked)
        keep = ["-X", f"pycache_prefix={sys.pycache_prefix}"] if sys.pycache_prefix else ["-B"]
        command = [sys.executable, "-IS", *keep, str(Path(__file__).parent), "proof", str(args.id), *([args.command] if args.command else []), "--here"]
        with open(said, "w") as out:
            child = subprocess.Popen([*of_its_own(), "sh", "-c", 'code=$1; shift; "$@"; echo $? > "$code.new"; mv "$code.new" "$code"', "sh", str(code), *command],
                                     stdin=subprocess.DEVNULL, stdout=out, stderr=out, start_new_session=True)
        run.write_text(f"{child.pid} {started(child.pid)}")
    waiter.write_text(f"{os.getpid()} {started(os.getpid())}")
    began = time.monotonic()
    while not code.exists() and here(run):
        time.sleep(0.05 if time.monotonic() - began < 5 else 1)
    result = int(code.read_text()) if code.exists() else 1
    print(said.read_text(errors="replace"), end="", flush=True)
    for file in (code, run, waiter):
        file.unlink(missing_ok=True)
    if result:
        sys.exit(result)
    return True


def leave(repo, key):
    """Stop a proof that nobody waits for any more."""
    _, _, run, waiter = files(repo, key)
    if here(run) and not here(waiter):
        stop_running(repo, key)
