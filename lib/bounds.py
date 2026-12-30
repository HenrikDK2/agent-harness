"""What no agent may do, whatever it was told, and what the closed room (closed.py) cannot stop: an edit by the app itself, what leaves
the computer, and what git may still throw away. `agent harness guard` asks this before a command or an edit."""

import contextlib
import json
import os
from pathlib import Path
import re
import shlex
import subprocess
import tomllib

import closed

EDITS = {"Edit": "file_path", "Write": "file_path", "NotebookEdit": "notebook_path"}
COPIES = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache") / "agent-harness"
BEGINS = re.compile(r"(?:^|[;&|\n(]|\b(?:then|do|else)\s)\s*(?:[A-Za-z_]\w*=\S*\s+)*((?:git|rm)\s[^;&|\n)]*)")


def project(path):
    """The main checkout around this path when its work goes through `agent task`, else nothing. The copies of workers are no main checkout."""
    if COPIES.resolve() in path.parents:
        return None
    root = next((each for each in (path, *path.parents) if (each / ".git").exists()), None)
    return root if root and (root / ".git/agent/tasks.json").is_file() and (root / ".agent.toml").is_file() else None


def in_a_copy(command, folder):
    """In a worker's copy: nothing of what the user wants only the feel of is matched or copied."""
    top = next((each for each in (folder, *folder.parents) if COPIES.resolve() in each.parents and each.name.isdigit()), None)
    if not top:
        return ""
    with contextlib.suppress(OSError, ValueError, IndexError):
        book = json.loads((Path((top / ".git").read_text().split("gitdir: ")[1].strip()).parent.parent / "agent/tasks.json").read_text())
        if feel := [name for name in book.get("feel", {}) if name in command and not re.match(r"\s*(?:cd \S+ && )?git (?:add|rm|mv|commit)\b", command)]:
            return f"The user wants only the feel of {', '.join(feel)}: nobody matches, compares with or copies it. The words of your task say what it has to be like."
    return ""


def refuse_command(command, folder):
    """Why this command is refused, or nothing."""
    into = re.match(r"\s*cd\s+([^\s;&|]+)", command)
    if why := in_a_copy(command, (folder / into[1].strip("'\"")).resolve() if into else folder.resolve()):
        return why
    for found in BEGINS.findall(command):
        with contextlib.suppress(ValueError):
            words = shlex.split(found)
            if words[0] == "rm":
                wide = [word for word in words[1:] if not word.startswith("-") and re.search(r"[*?]|^\$", word)]
                own = all(re.search(rf"\b{re.escape(word.strip('${}').partition('/')[0].strip('}'))}=\"?\$\(mktemp", command) for word in wide)
                if wide and not own and any(re.match(r"-\w*[rR]|--recursive", word) for word in words):
                    return f"Never `rm -r` on a wildcard or a variable ({' '.join(wide)}): one wrong value deletes everything. Look at what is there, then name each folder."
                continue
            at = folder
            while len(words) > 1 and words[1].startswith("-"):
                if words[1] == "-C" and len(words) > 2:
                    at = folder / words[2]
                del words[1:3 if words[1] in ("-C", "-c") else 2]
            verb, rest = (words + [""])[1], words[2:]
            if verb == "push" and any(re.match(r"-\w*f|--force|\+", word) for word in rest):
                return "Never a forced push: it deletes what others pushed. Bring in what is there and push normally."
            if not project(at.resolve()):
                continue
            if verb == "stash" and rest and rest[0] in ("drop", "clear"):  # The files are read-only in the room, but what is stashed is not.
                return f"`git stash {rest[0]}` here throws away saved work of the user and of others. Leave it, and work in your own copy: agent task"
            wipes = {"stash": not rest or rest[0] not in ("list", "show"), "reset": "--hard" in rest, "clean": any(re.match(r"-\w*f|--force", word) for word in rest),
                     "checkout": "." in rest or "-f" in rest or "--force" in rest, "restore": "." in rest and "--staged" not in rest}
            if wipes.get(verb) and not closed.walls():  # Elsewhere the files cannot be written at all.
                return f"`git {verb}` here takes away unsaved work of the user and of others. Name the one file that is yours, or work in your own copy: agent task"
    return ""


def refuse_edit(file, given):
    root = project(file.parent.resolve())
    if not root or file.name == ".agent.toml":
        return ""
    book = json.loads((root / ".git/agent/tasks.json").read_text())
    name = str(file.resolve().relative_to(root))
    # An agent that cannot start others is manager and worker at once.
    works = any(task["state"] == "running" and task["tries"][-1]["who"] in ("", os.environ.get("T3CODE_THREAD_ID", "")) for task in book["tasks"])
    if given.get("session_id") in book.get("sessions", []) and not given.get("agent_id") and not works:
        return "You are the manager, so you edit nothing in this project. Write down what is wanted and let a worker do it: agent task add \"...\" --as KIND, then: agent task"
    if name.startswith(tuple(tomllib.loads((root / ".agent.toml").read_text()).get("direct", []))) or not subprocess.run(["git", "check-ignore", "-q", name], cwd=root, capture_output=True).returncode:
        return ""
    return f"This is the user's own checkout. Edit {name} in your copy, which `agent task start ID` made for you. You have no task? Then: agent task"


def refuse(given):
    with contextlib.suppress(OSError, ValueError, KeyError, TypeError):
        what, folder = given["tool_input"], Path(given.get("cwd") or ".")
        if given["tool_name"] == "Bash":
            return refuse_command(what["command"], folder)
        if given["tool_name"] == "apply_patch":  # Codex edits with this, outside any room.
            return next(filter(None, (refuse_edit(folder / name, given) for name in re.findall(r"^\*\*\* (?:Add File|Update File|Delete File|Move to): (.+)$", what["command"], re.M))), "")
        if given["tool_name"] in EDITS:
            return refuse_edit(folder / what[EDITS[given["tool_name"]]], given)
    return ""
