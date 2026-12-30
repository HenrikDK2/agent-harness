"""What is wrong with the harness itself, and telling the user of it: all of it on this computer in one thread.
Nothing about a project's own check or work belongs here."""

import contextlib
import fcntl
import hashlib
import json
import os
from pathlib import Path
import re
import sys
import time
import traceback

sys.path.append(str(Path(__file__).resolve().parent.parent))
import closed
from harness import NEVER_ASKS
from repo import notes, Stop
from spent import spent
import titles
import usage

ROOT = Path(__file__).resolve().parents[2]
DAY = 24 * 3600
HELD = 30 * 60  # Seconds that one lead has to report a problem, before another is asked to.
QUIET_ENOUGH = 100  # Tokens of text on one task: room for a last line. On Anima a task had 527 (middle value of 53).
APPS = {"Claude": "Claude Code", "Codex": "Codex", "Google": "Google's app (agy)"}
BLIND = {"claude": ("Claude Code", "Claude"), "codex": ("Codex", "Codex"), "agy": ("Google's app (agy)", "Google"), "app": ("one of your apps", "")}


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


def cache():
    return Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache") / "agent-harness"


def watch():
    """An agent's command that went through the guard runs in a room, and `agent task` in it reaches out through the door. Neither
    that, nor did the guard ever see a command of this session: the app does not call it, whatever its settings say. Said the
    second time only, as a false alarm is worse than a late one."""
    if "AGENT_ROOM" in os.environ or "AGENT_DOOR" in os.environ:
        return
    sessions = [(app, key) for app, variable in (("claude", "CLAUDE_CODE_SESSION_ID"), ("codex", "CODEX_THREAD_ID"))
                if re.fullmatch(r"[\w-]{8,}", key := os.environ.get(variable, ""))]
    if len(sessions) != 1:  # One app's agent inside another's: nobody knows whose command this is.
        return
    app, session = sessions[0]
    with contextlib.suppress(OSError):
        if not (cache() / f"seen-{session}").exists():
            cache().mkdir(parents=True, exist_ok=True)
            missed = cache() / f"missed-{session}"
            (cache() / f"unseen-{app}" if missed.exists() else missed).touch()


def talked(repo, task):
    """At the end of a try: what this worker wrote beside its commands. Said to it, and noted when it was more than a line."""
    try:
        files = notes()
        text = spent(files[0], task["tries"][-1]["at"]) if files else 0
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
        if not usage.used(name) or not (why := usage.unguarded(name) or ("hook" if (cache() / f"unseen-{name.lower()}").exists() else "")):
            continue
        if why == "asks" and (cache() / "codex-asks").read_text(errors="replace") == "unread":
            found.append(("codex-unread", "The harness cannot read how Codex was started", "Codex keeps its own notes in a new form, so the harness cannot tell whether it may ask you, and runs none of its commands in a project.",
                          "Nothing to do but pass this on to whoever looks after the harness."))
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
    for who, (app, _) in BLIND.items():
        note = cache() / f"blind-{who}"
        with contextlib.suppress(OSError):
            if time.time() - note.stat().st_mtime < DAY:  # One that still cannot be read notes it again.
                found.append((f"blind-{who}", f"The safety check cannot read {app}", f"What {app} hands the harness's safety check has changed, so commands of its agents can run unguarded.",
                              "Nothing to do but pass this on to whoever looks after the harness."))
    with contextlib.suppress(OSError, ValueError, KeyError, TypeError, AttributeError):
        known = json.loads((folder() / "usage.json").read_text())
        for name, each in known.items():
            if usage.used(name) and "at" in each and time.time() - each.get("failing", time.time()) > DAY:
                found.append((f"usage-{name.lower()}", f"What is left of {APPS[name]} cannot be read",
                              f"For a day the harness has not been able to read how much of your {name} limit is left, so it may send work to the wrong one.",
                              f"If you are signed in to {APPS[name]}, pass this on to whoever looks after the harness."))
    if refusing := titles.refused():
        found.append(("t3", "Threads are not named or cleared away", f"T3 Code {refusing} answers the harness otherwise than expected, so it no longer names the threads of its workers or clears them away. No work is harmed.",
                      "Nothing to do but pass this on to whoever looks after the harness. It tries again by itself once a day."))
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


def name(key, alone):
    """A problem in the few words of the thread's title. One that stands alone says more."""
    if key.startswith(("hook-", "blind-")):
        short = BLIND[key[6:]][1] if key.startswith("blind-") else key[5:].title()
        if not short:
            return "guard blind" if alone else "guard"
        return short + (" not guarded" if alone else "")
    if key.startswith("usage-"):
        return key[6:].title() + (" usage unknown" if alone else " usage")
    if key == "talk":
        return "agents talk"
    if key == "t3":
        return "T3 answers wrong" if alone else "T3"
    if key == "codex-unread":
        return "Codex blocked" if alone else "Codex"
    if alone:
        return {"codex-asks": "Codex asks", "walls": "no walls", "builder": "work stuck"}.get(key, "crash")
    return {"codex-asks": "Codex", "walls": "walls", "builder": "stuck work"}.get(key, "crash")


def title(keys):
    """The title of the one thread. It is read in a narrow list, so the worst comes first and it stays short."""
    if not keys:
        return ""  # Nothing is wrong, so there is no thread to see.
    ranks = (("hook-", "blind-"), "codex-", "t3", "walls", "builder", "usage-", "crash-", "talk")
    keys = sorted(keys, key=lambda key: (next((at for at, start in enumerate(ranks) if key.startswith(start)), 9), key))
    names = list(dict.fromkeys(name(key, len(keys) == 1) for key in keys))
    text = f"⚠️ HARNESS BROKEN{f' ({len(names)})' if len(names) > 1 else ''}: {', '.join(names)}"
    return text if len(text) <= 60 else text[:59] + "…"


def step(repo, who):
    """The lead's step about the harness's own problems, or nothing. All of them share one thread on this computer, whose title says
    what is wrong now."""
    found = problems()
    if not found and not (folder() / "problems.json").exists():
        return []
    who = f"{repo.home} {who}"
    with noted() as state:
        told = state.setdefault("told", {})
        state.pop("claims", None)  # Of the time when each problem had a thread.
        present = {each[0] for each in found}
        for key in [*told]:
            if key not in present and not key.startswith("crash-") and told[key] in ("", place(key)):  # It went away, so next time it is news.
                if key not in ("codex-asks", "talk"):  # See `forget`. Talk is told once: a quiet day does not cure it.
                    del told[key]
        news = [each for each in found if each[0] not in told]
        thread = state.get("thread") if os.environ.get("T3CODE_THREAD_ID") else None
        now_title = title([*present, *(key for key in told if not key.startswith("crash-") and key != "talk")])
        # A crash that keeps coming back in new forms sends one message a day. All else is told at once, as is what brings a thread back.
        if thread and state.get("title") != "" and time.time() - state.get("sent", 0) < DAY:
            news = [each for each in news if not each[0].startswith("crash-")]
        holder, since, _, _ = state.get("claim", (who, 0, [], None))
        if not news and (not thread or state.get("title") == now_title) or holder != who and time.time() - since < HELD:
            return []
        state["claim"] = [who, time.time(), [each[0] for each in news], now_title]
    pin = "`t3_thread_organize` with action"
    if not news and not now_title:
        return [f'Nothing is wrong with the harness any more, so put its warning thread {thread} away: {pin} "unpin", then "archive". Say nothing about it.\n'
                "   Then: agent task reported"]
    if not news:
        return [f'What is wrong with the harness changed. Rename the thread {thread} (`t3_thread_update`) to "{now_title}" and pin it ({pin} "pin").\n'
                "   Then: agent task reported"]
    message = ("     The agent harness found problems with itself. Tell me about them in plain words, as I do not program, and answer my questions. "
               "Change nothing by yourself, and do not run `agent task`.\n"
               + "".join(f"     {number}. {headline}. {wrong}\n        What to do: {todo}\n" for number, (_, headline, wrong, todo) in enumerate(news, 1)))
    new = ("open ONE new top-level thread with your app's tool for that (in T3 Code `t3_thread_launch`), on the cheapest model, with `title` "
           f'"{now_title}" and as `message`')
    if thread:
        how = (f'Bring the thread {thread}, which has the earlier ones, back if it was put away ({pin} "unarchive"), send this to it (in T3 Code `t3_thread_send`), '
               f'rename it (`t3_thread_update`) to "{now_title}" and pin it ({pin} "pin"). Only if it cannot be brought back: {new}, and pin that one')
    else:
        how = new[0].upper() + new[1:]
    return [f"Something is wrong with the harness itself, and the user must hear of it. {how}, word for word:\n{message}"
            + ("" if thread else f'   Then pin it ({pin} "pin").\n')
            + "   No such tool here? Put all of it, what is wrong and what to do, at the top of your next reply.\n"
            "   Only after that: agent task reported THREAD_ID   (the id of the thread that has it now; with no such tool: agent task reported)\n"
            "   Do not wait for that thread. Go on with the work."]


def reported(repo, args):
    if repo.worker_slot or os.environ.get("AGENT_ID"):
        raise Stop("Only the lead reports problems of the harness.")
    with noted() as state:
        _, _, keys, said = state.pop("claim", (None, 0, [], None))
        for key in keys:
            state.setdefault("told", {})[key] = place(key)
        if args.thread:
            state["thread"] = args.thread
        if keys:
            state["sent"] = time.time()
        if said is not None:
            state["title"] = said
    print("Noted. Now run: agent task")
