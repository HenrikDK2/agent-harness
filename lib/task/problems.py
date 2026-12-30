"""What is wrong with the harness itself, and telling the user of it: once for each problem on this computer, in a thread of its own.
Nothing about a project's own check or work belongs here."""

import contextlib
import fcntl
import hashlib
import json
import os
from pathlib import Path
import sys
import time
import traceback

sys.path.append(str(Path(__file__).resolve().parent.parent))
import closed
from harness import NEVER_ASKS
from repo import notes, Stop
from spent import spent
import usage

ROOT = Path(__file__).resolve().parents[2]
DAY = 24 * 3600
HELD = 30 * 60  # Seconds that one lead has to report a problem, before another is asked to.
QUIET_ENOUGH = 100  # Tokens of text on one task: room for a last line. On Anima a task had 527 (middle value of 53).
APPS = {"Claude": "Claude Code", "Codex": "Codex", "Google": "Google's app (agy)"}


def folder():
    return Path.home() / ".local/state/agent-harness"


def read():
    with contextlib.suppress(OSError, ValueError):
        return json.loads((folder() / "problems.json").read_text())
    return {}


@contextlib.contextmanager
def noted():
    """What all projects and leads share. One changes it at a time."""
    folder().mkdir(parents=True, exist_ok=True)
    with open(folder() / "problems.lock", "w") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        state = read()
        before = json.dumps(state)
        yield state
        if json.dumps(state) != before:
            new = folder() / "problems.new"
            new.write_text(json.dumps(state, indent=1))
            new.replace(folder() / "problems.json")


def version():
    """Changes with every update of the harness."""
    newest = max(file.stat().st_mtime_ns for file in [ROOT / "bin/agent", *ROOT.glob("lib/**/*.py")])
    return f"{ROOT} {newest}"


def crashed(run, why):
    """An unexpected fault. Only where it happened is kept: what it says can hold the user's words or the content of a file."""
    frames = traceback.extract_tb(why.__traceback__)
    lines = [f"{Path(each.filename).name}:{each.lineno} in {each.name}" for each in frames][-4:] + [type(why).__name__]
    now = version()
    key = "crash-" + hashlib.sha1("\n".join([now, *lines]).encode()).hexdigest()[:8]
    with noted() as state:
        crashes = state.setdefault("crashes", {})
        times = crashes.pop(key, {}).get("times", 0) + 1
        crashes[key] = {"run": run, "lines": lines, "at": time.strftime("%Y-%m-%d %H:%M"), "times": times, "version": now}
        for old in list(crashes)[:-20]:
            del crashes[old]


def builder_stopped(home, log):
    """The same stop can be seen twice, so it goes by when the builder last wrote."""
    with noted() as state:
        cuts = state.setdefault("cuts", {}).setdefault(str(home), {})
        cuts.setdefault(str(log.stat().st_mtime_ns), time.time())


def talked(repo, task):
    """At the end of a try: what this worker wrote beside its commands. Said to it, and noted when it was more than a line."""
    try:
        files = notes()
        text, written = spent(files[0], task["tries"][-1]["at"]) if files else (0, 0)
    except (OSError, ValueError, KeyError, TypeError, AttributeError):
        return  # A file of another shape. Nothing is guessed, and no task fails for it.
    if text <= QUIET_ENOUGH:
        return
    print(f"You wrote about {text} tokens of text beside your commands on this task. Nobody reads it: write none from here on.")
    with noted() as state:
        talk = state.setdefault("talk", {})
        talk[f"{repo.home} {task['id']}.{len(task['tries'])}"] = [time.time(), text]
        for old in list(talk)[:-20]:
            del talk[old]


def problems(state=None):
    """What is really wrong now: a fixed key, a title, what it means for the user, and what they can do."""
    state = read() if state is None else state
    found = []
    for name, app in APPS.items():
        if not (Path.home() / usage.ASKED[name][1]).exists() or not (why := usage.unguarded(name)):
            continue
        if why == "asks":
            found.append(("codex-asks", "Codex asks about commands", "Codex was started so that it asks about commands, so it can run nothing in a project that uses the harness.",
                          f"{NEVER_ASKS[0].upper()}{NEVER_ASKS[1:]}."))
            continue
        todo = "Run `agent harness hooks` in a terminal, then close the app and open it again."
        if name == "Codex":
            hooks = Path(os.environ.get("CODEX_HOME") or Path.home() / ".codex") / "hooks.json"
            todo = "Open Codex, type /hooks, and trust the hook that runs `agent harness guard`."
            if not hooks.is_file() or "harness guard" not in hooks.read_text(errors="replace"):
                todo = "Run `agent harness hooks` in a terminal. Then open Codex, type /hooks, and trust the hook."
        found.append((f"hook-{name.lower()}", f"{app} is not guarded",
                      f"{app} does not run the harness's safety check, so its agents are not guarded and get no work from the harness.", todo))
    if "AGENT_ROOM" not in os.environ and not closed.walls():  # Inside a room they are there, and no second one can be tried.
        found.append(("walls", "No walls around agents", "This computer cannot wall agents off, so their commands can reach your screen and the main copy of your projects.",
                      "Nothing to do but pass this on to whoever looks after the harness."))
    if any(sum(time.time() - at < DAY for at in cuts.values()) > 1 for cuts in state.get("cuts", {}).values()):
        found.append(("builder", "Finished work gets stuck", "The part that checks and saves finished work stopped in the middle twice within a day. It starts again by itself, but work arrives late.",
                      "Nothing to do but pass this on to whoever looks after the harness."))
    talk = [text for at, text in state.get("talk", {}).values() if time.time() - at < DAY]
    if len(talk) > 2:
        found.append(("talk", "Agents write text nobody reads", f"In {len(talk)} tasks within a day, workers wrote about {sum(talk)} tokens of text beside their commands. Nobody reads it, and it uses up your limits.",
                      "Nothing to do but pass this on to whoever looks after the harness. Workers are told to write only commands, and each is told when it did not. No app can forbid it."))
    if crashes := state.get("crashes"):
        now = version()
        for key, each in crashes.items():
            if each["version"] == now:
                found.append((key, "The harness crashed", "The harness itself crashed, so a step of the work may not have happened.",
                              f"Nothing to do but pass this on to whoever looks after the harness: `{each['run']}`, {each['times']} times, last {each['at']}: " + " | ".join(each["lines"])))
    return found


def place(key):
    """Walls can be there in one sandbox and not in another, so only the one that missed them can say that they are back."""
    return closed.walls_note(closed.walls_folder()) if key == "walls" else ""


def forget(key):
    """For what only the one who saw it end can say: an hour without a refusal does not mean that Codex stopped asking."""
    if key in read().get("told", {}):
        with noted() as state:
            state["told"].pop(key, None)


def step(repo, who):
    """The lead's step for one problem that nobody has reported, or nothing."""
    found = problems()
    if not found and not (folder() / "problems.json").exists():
        return []
    who = f"{repo.home} {who}"
    with noted() as state:
        told, claims = state.setdefault("told", {}), state.setdefault("claims", {})
        present = {each[0] for each in found}
        for key in [*told, *claims]:
            if key not in present and not key.startswith("crash-") and told.get(key, "") in ("", place(key)):  # It went away, so next time it is news.
                claims.pop(key, None)
                if key not in ("codex-asks", "talk"):  # See `forget`. Talk is told once: a quiet day does not cure it.
                    told.pop(key, None)
        for key, title, wrong, todo in found:
            holder, since = claims.get(key, (who, 0))
            if key in told or holder != who and time.time() - since < HELD:
                continue
            claims[key] = [who, time.time()]
            return ["Something is wrong with the harness itself, and the user must hear of it. Open ONE new top-level thread with your app's tool for that "
                    f"(in T3 Code `t3_thread_launch`), on the cheapest model, with `title` \"Harness: {title}\" and as `message`, word for word:\n"
                    "     The agent harness found a problem with itself. Tell me about it in plain words, as I do not program, and answer my questions. "
                    "Change nothing by yourself, and do not run `agent task`.\n"
                    f"     What is wrong: {wrong}\n     What to do: {todo}\n"
                    "   No such tool here? Put what is wrong and what to do on its own line at the top of your next reply.\n"
                    f"   Only after one of the two: agent task reported {key}\n   Do not wait for that thread. Go on with the work."]
    return []


def reported(repo, args):
    if repo.worker_slot or os.environ.get("AGENT_ID"):
        raise Stop("Only the lead reports problems of the harness.")
    with noted() as state:
        state.setdefault("told", {})[args.key] = place(args.key)
        state.get("claims", {}).pop(args.key, None)
    print("Noted. Now run: agent task")
