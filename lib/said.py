"""Keeps what the user wrote in a thread, and lets no agent stop while something older is open. Agents forget, so a computer remembers.

Claude Code and Codex call this at every message and at every stop (see `agent harness hooks`)."""

import contextlib
import fcntl
import json
import os
from pathlib import Path
import re
import sys
import time

HOME = Path.home() / ".local/state/agent-harness/said"
MOST, LONGEST, ASK_AGAIN = 30, 1500, 20 * 60
SCREEN = ("DISPLAY", "WAYLAND_DISPLAY")
# What an agent runs has no way to the user's screen, so it opens no window there. Drawing without a window still works.
NO_SCREEN = f'[ -z "$CLAUDE_ENV_FILE" ] || echo "unset {" ".join(SCREEN)}" >> "$CLAUDE_ENV_FILE"'
# Written by programs, not by the user.
NOT_SAID = re.compile(r"\s*(\[T3 Code: the agent in|Do what this prints|Delegated task finished|<task-notification|\[SYSTEM NOTIFICATION|You cannot stop yet|This session is being continued)")


@contextlib.contextmanager
def thread(key):
    HOME.mkdir(parents=True, exist_ok=True, mode=0o700)
    file = HOME / (re.sub(r"[^\w-]", "_", key)[:100] + ".json")
    with open(file.with_suffix(".lock"), "w") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        book = json.loads(file.read_text()) if file.exists() else {"last": 0, "open": [], "asked": 0, "asked_for": 0}
        yield book
        new = file.with_suffix(".new")
        new.write_text(json.dumps(book))
        new.chmod(0o600)
        new.replace(file)


def listed(items):
    return "\n".join(f"  {each['n']}. " + each["text"].replace("\n", "\n     ") for each in items)


def heard(key, text):
    """A new message. What is still open from before goes with it."""
    if not text.strip() or NOT_SAID.match(text):
        return ""
    with thread(key) as book:
        older = book["open"][:]
        book["last"] += 1
        book["open"] = [*older, {"n": book["last"], "at": time.time(), "text": text.strip()[:LONGEST]}][-MOST:]
    if not older:
        return ""
    return f"The user wrote this earlier, and nobody said yet that it is finished. The new message replaces none of it and is no reason to drop what you are doing. One job at a time: finish the one you are on completely, then the next, the oldest first. Only a question, a stop, or a correction of that very job goes first:\n{listed(older)}"


def stopping(key, again, reply):
    """Why this agent cannot stop yet. A single message is what it just worked on. Asked once, it may stop, or nobody could wait for anything.
    What it answers in its own words closes a message, as a command for that was not run by those who need it most."""
    with thread(key) as book:
        done = {number for number, what in re.findall(r"(?im)^\W*(\d+)\W+done\W+(.+)", reply or "") if len(what.split()) > 2}
        if book["asked_for"]:  # It has seen the numbers.
            book["open"] = [each for each in book["open"] if str(each["n"]) not in done]
        if again or len(book["open"]) < 2 or book["asked_for"] == book["last"] and time.time() - book["asked"] < ASK_AGAIN:
            return ""
        book.update(asked=time.time(), asked_for=book["last"])
        return (f"You cannot stop yet. The user had this check put in, because agents forget what was asked before. The user wrote all of this, and nobody said that it is finished:\n{listed(book['open'])}\n"
                "One job at a time, the oldest first: hold what you did against every word of it. Something missing, or did you make a simpler version? Do that now, and only then look at the next. "
                "Then end with one short line for each number, and nothing else:\n"
                "  1 done: what is there now, so that the user can check it\n  2 open: what is missing, or what it waits for")


def main():
    with contextlib.suppress(Exception):  # Never in the way of the work itself.
        given = json.loads(sys.stdin.read())
        if given["hook_event_name"] == "UserPromptSubmit":
            if text := heard(given["session_id"], given["prompt"]):
                print(text)
        elif given["hook_event_name"] == "Stop":
            if why := stopping(given["session_id"], given.get("stop_hook_active"), given.get("last_assistant_message")):
                print(json.dumps({"decision": "block", "reason": why}))
    return 0


def keep_off_the_screen(file):
    """Codex has a setting for it. One that the user wrote stays."""
    text = file.read_text() if file.exists() else ""
    if file.parent.is_dir() and "shell_environment_policy" not in text:
        with open(file, "a") as out:
            out.write(("" if text.endswith("\n") or not text else "\n") + f"\n# No windows on the user's screen.\n[shell_environment_policy]\nexclude = {json.dumps(SCREEN)}\n")
        print(f"Codex opens no windows: {file}")


def install(command, codex=False):
    """Put the hooks into the settings of Claude Code. What others put there stays, and what an older version put there goes.
    Codex runs a hook only after the user approved it there, so it is left alone unless asked for."""
    said = f"{command} harness said || exit 0"  # An older `agent` does not know it, and its error would refuse every message of the user.
    wanted = {"UserPromptSubmit": said, "Stop": said}
    keep_off_the_screen(Path(os.environ.get("CODEX_HOME") or Path.home() / ".codex") / "config.toml")
    for file, more in ((Path.home() / ".claude/settings.json", {"PreToolUse": f"{command} harness guard", "SessionStart": NO_SCREEN}),
                       (Path(os.environ.get("CODEX_HOME") or Path.home() / ".codex") / "hooks.json", {}))[:1 + codex]:
        if not file.parent.is_dir():
            continue
        settings = json.loads(file.read_text()) if file.exists() and file.read_text().strip() else {}
        hooks = {}
        for event, groups in settings.get("hooks", {}).items():
            kept = [group for group in groups if not any(NO_SCREEN == each.get("command") or re.search(r"\bagent harness \w", each.get("command", "")) for each in group.get("hooks", []))]
            hooks.update({event: kept} if kept else {})
        for event, line in {**more, **wanted}.items():
            hooks.setdefault(event, []).append({**({"matcher": "Bash"} if event == "PreToolUse" else {}), "hooks": [{"type": "command", "command": line, "timeout": 10}]})
        settings["hooks"] = hooks
        new = file.with_name(file.name + ".new")
        new.write_text(json.dumps(settings, indent=2) + "\n")
        new.replace(file)
        print(f"Hooks are in {file}")
    return 0
