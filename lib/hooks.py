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


def install(command):
    """Put the hooks into the settings of Claude Code. What others put there stays, and what an older version put there goes."""
    keep_off_the_screen(Path(os.environ.get("CODEX_HOME") or Path.home() / ".codex") / "config.toml")
    file = Path.home() / ".claude/settings.json"
    if not file.parent.is_dir():
        return 0
    settings = json.loads(file.read_text()) if file.exists() and file.read_text().strip() else {}
    hooks = {}
    for event, groups in settings.get("hooks", {}).items():
        kept = [group for group in groups if not any(NO_SCREEN == each.get("command") or re.search(r"\bagent harness \w", each.get("command", "")) for each in group.get("hooks", []))]
        hooks.update({event: kept} if kept else {})
    for event, only, line in (("PreToolUse", "Bash|Edit|Write|NotebookEdit", f"{command} harness guard"), ("SessionStart", "", NO_SCREEN)):
        hooks.setdefault(event, []).append({**({"matcher": only} if only else {}), "hooks": [{"type": "command", "command": line, "timeout": 10}]})
    settings["hooks"] = hooks
    new = file.with_name(file.name + ".new")
    new.write_text(json.dumps(settings, indent=2) + "\n")
    new.replace(file)
    print(f"Hooks are in {file}")
    return 0
