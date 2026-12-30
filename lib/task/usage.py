"""What each provider has left, and so which one works next. The week decides. One with hardly anything left of its five hours rests, unless no other has any.

Every provider is asked through its own program, which costs no tokens."""

from concurrent.futures import ThreadPoolExecutor
import contextlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time
import tomllib

FRESH, OLD = 5 * 60, 2 * 3600  # Seconds. An older answer is asked for again, and a much older one no longer counts.
RESTS = 10                     # Percent of the five hours.
NAMES = {"Claude": r"claude", "Codex": r"gpt|codex", "Google": r"gemini"}  # How the names of their models begin.


def ask(command, given=""):
    """Without the marks of the agent that runs this, or the program believes to be a part of it."""
    env = {name: value for name, value in os.environ.items() if not re.match("CLAUDE|CODEX_THREAD|T3CODE", name) or name.endswith("_HOME") or name == "CLAUDE_CONFIG_DIR"}
    return subprocess.run(command, input=given, capture_output=True, text=True, timeout=25, cwd=Path.home(), env=env).stdout


def claude():
    said = ask(["claude", "-p", "/usage", "--no-session-persistence", "--settings", '{"disableAllHooks":true}'])
    used = lambda name: next((100 - float(number) for number in re.findall(rf"(?im)^\W*current {name}[^:\n]*: *([\d.]+)% used", said)), None)
    return used(r"week \(all"), used("session")


def codex():
    """Its server answers for as long as it is spoken to, so it is stopped after the answer."""
    lines = [{"id": 1, "method": "initialize", "params": {"clientInfo": {"name": "agent", "version": "1"}}}, {"method": "initialized"}, {"id": 2, "method": "account/rateLimits/read"}]
    server = subprocess.Popen(["timeout", "25", "codex", "app-server"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, cwd=Path.home())
    try:
        server.stdin.write("".join(json.dumps(line) + "\n" for line in lines))
        server.stdin.flush()
        limits = next(answer["result"]["rateLimits"] for answer in map(json.loads, server.stdout) if answer.get("id") == 2)
    finally:
        server.terminate()
        server.communicate()
    windows = [each for each in (limits.get("primary"), limits.get("secondary")) if each]
    left = lambda fits: next((100 - each["usedPercent"] for each in windows if fits(each["windowDurationMins"])), None)
    return left(lambda minutes: minutes > 1440), left(lambda minutes: minutes <= 1440)


def google():
    said = ask(["agy", "--mode", "plan", "--output-format", "json", "-p", "/usage"])
    own = next(group for group in json.loads(said)["command"]["data"]["groups"] if "gemini" in group["name"].lower())
    left = {each["window"]: 100 * each["remaining_fraction"] for each in own["buckets"] if not each.get("disabled")}
    return left.get("weekly"), left.get("5h")


ASKED = {"Claude": (claude, ".claude.json"), "Codex": (codex, ".codex/auth.json"), "Google": (google, ".gemini/antigravity-cli")}


def used(name):
    """Whether the app of this provider is used on this computer."""
    sign = ASKED[name][1]
    if name == "Codex" and os.environ.get("CODEX_HOME"):
        return (Path(os.environ["CODEX_HOME"]) / Path(sign).name).exists()
    return (Path.home() / sign).exists()


def left():
    """Percent left of the week and of the five hours, for each provider that is used on this computer. None: it has no such limit now."""
    file = Path.home() / ".local/state/agent-harness/usage.json"
    known = {}
    with contextlib.suppress(OSError, ValueError):
        known = json.loads(file.read_text())
    wanted = [name for name in ASKED if used(name) and time.time() - known.get(name, {}).get("asked", 0) > FRESH]

    def answer(name):
        new = {**known.get(name, {}), "asked": time.time()}  # One that does not answer is not asked again at once.
        with contextlib.suppress(Exception):
            week, hours = ASKED[name][0]()
            if week is not None:
                new.update(at=time.time(), week=round(week), hours=None if hours is None else round(hours))
                new.pop("failing", None)
                return name, new
        new.setdefault("failing", time.time())  # Since when it could not be read.
        return name, new
    if wanted:
        with ThreadPoolExecutor() as pool:
            known.update(pool.map(answer, wanted))
        with contextlib.suppress(OSError):
            file.parent.mkdir(parents=True, exist_ok=True)
            new = file.with_suffix(f".{os.getpid()}")
            new.write_text(json.dumps(known))
            new.replace(file)
    return {name: each for name, each in known.items() if time.time() - each.get("at", 0) < OLD}


def guarded(name):
    """Whether the app of this provider asks the harness before its agents run a command, and can then run it. Without that, none of its workers can start."""
    return not unguarded(name)


def unguarded(name):
    """Why not: "hook", as the app does not run the guard, or "asks", as the guard runs and has to refuse. Empty when all is well."""
    codex = Path(os.environ.get("CODEX_HOME") or Path.home() / ".codex")
    file = {"Claude": Path.home() / ".claude/settings.json", "Codex": codex / "hooks.json", "Google": Path.home() / ".gemini/config/hooks.json"}[name]
    with contextlib.suppress(OSError, ValueError, KeyError, TypeError, AttributeError):
        text = file.read_text()
        if name != "Codex":
            return "" if "harness guard" in text else "hook"
        # Codex skips a hook until the user has trusted it, and notes that in its settings.
        trusted = tomllib.loads((codex / "config.toml").read_text())["hooks"]["state"]
        if any(trusted.get(f"{file}:pre_tool_use:{group}:{number}", {}).get("trusted_hash")
               for group, each in enumerate(json.loads(text)["hooks"]["PreToolUse"]) for number, hook in enumerate(each["hooks"]) if "harness guard" in hook.get("command", "")):
            # The guard notes when it had to refuse a Codex that asks: its workers could run nothing. After an hour it is tried again.
            asked = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache") / "agent-harness/codex-asks"
            return "asks" if asked.exists() and time.time() - asked.stat().st_mtime < 3600 else ""
    return "hook"


def best(known, but=()):
    """The provider with the most left of its week, of those whose agents are guarded. Nothing when nobody knows."""
    some = [name for name, each in known.items() if name not in but and guarded(name) and each["week"] > 0 and each["hours"] != 0]
    return max([name for name in some if known[name]["hours"] is None or known[name]["hours"] >= RESTS] or some, key=lambda name: known[name]["week"], default="")


def provider(model):
    return next((name for name, begins in NAMES.items() if re.match(begins, model)), "")


def told(known):
    return ", ".join(f"{name} {each['week']}%" + ("" if each["hours"] is None else f" and {each['hours']}% of its 5 hours")
                     for name, each in sorted(known.items(), key=lambda item: -item[1]["week"]))


if __name__ == "__main__":
    known = left()
    print(f"Use {best(known) or 'any'}. Left of the week: {told(known) or 'unknown'}")
    sys.exit(0)
