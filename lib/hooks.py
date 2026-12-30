"""Puts the hooks into the settings of the apps: the guard, and no way to the user's screen (see `agent harness hooks`)."""

import json
import os
from pathlib import Path
import re

SCREEN = ("DISPLAY", "WAYLAND_DISPLAY")
# What an agent runs has no way to the user's screen, so it opens no window there. Drawing without a window still works.
NO_SCREEN = f'[ -z "$CLAUDE_ENV_FILE" ] || echo "unset {" ".join(SCREEN)}" >> "$CLAUDE_ENV_FILE"'


def keep_off_the_screen(file):
    """Codex has a setting for it. One that the user wrote stays."""
    text = file.read_text() if file.exists() else ""
    if file.parent.is_dir() and "shell_environment_policy" not in text:
        with open(file, "a") as out:
            out.write(("" if text.endswith("\n") or not text else "\n") + f"\n# No windows on the user's screen.\n[shell_environment_policy]\nexclude = {json.dumps(SCREEN)}\n")
        print(f"Codex opens no windows: {file}")


def write(file, settings):
    new = file.with_name(file.name + ".new")
    new.write_text(json.dumps(settings, indent=2) + "\n")
    new.replace(file)
    print(f"Hooks are in {file}")


def read(file):
    return json.loads(file.read_text()) if file.exists() and file.read_text().strip() else {}


def guard_the_others():
    """Codex and Antigravity ask the same guard. Codex asks the user to trust a hook once, by its text and place: so the text never changes and it is never moved."""
    codex = Path(os.environ.get("CODEX_HOME") or Path.home() / ".codex")
    if codex.is_dir():
        settings, line = read(codex / "hooks.json"), "agent harness guard"
        groups = settings.setdefault("hooks", {}).setdefault("PreToolUse", [])
        if not any(each.get("command") == line for group in groups for each in group.get("hooks", [])):
            groups.append({"hooks": [{"type": "command", "command": line, "timeout": 10}]})
            write(codex / "hooks.json", settings)
            print("Codex runs it only after you opened Codex once and trusted it with /hooks.")
    google = Path.home() / ".gemini/config"
    if google.is_dir():
        settings = read(google / "hooks.json")
        ours = {"PreToolUse": [{"matcher": ".*", "hooks": [{"type": "command", "command": "agent harness guard", "timeout": 10}]}]}
        if settings.get("agent-harness") != ours:
            write(google / "hooks.json", {**settings, "agent-harness": ours})


def install(command):
    """Put the hooks into the settings of the apps. What others put there stays, and what an older version put there goes."""
    keep_off_the_screen(Path(os.environ.get("CODEX_HOME") or Path.home() / ".codex") / "config.toml")
    guard_the_others()
    file = Path.home() / ".claude/settings.json"
    if not file.parent.is_dir():
        return 0
    settings = read(file)
    hooks = {}
    for event, groups in settings.get("hooks", {}).items():
        kept = [group for group in groups if not any(NO_SCREEN == each.get("command") or re.search(r"\bagent harness \w", each.get("command", "")) for each in group.get("hooks", []))]
        hooks.update({event: kept} if kept else {})
    for event, line in (("PreToolUse", f"{command} harness guard"), ("SessionStart", NO_SCREEN)):  # Every tool: a paused worker ends at any.
        hooks.setdefault(event, []).append({"hooks": [{"type": "command", "command": line, "timeout": 10}]})
    settings["hooks"] = hooks
    write(file, settings)
    return 0
