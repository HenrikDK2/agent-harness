"""A place of its own for what a test starts: its own folders and sockets, never the user's, and nothing of it left running."""

import os
from pathlib import Path
import shutil
import signal

HIDDEN = ("AGENT", "CLAUDE", "T3CODE", "XDG_", "GIT_", "DBUS_", "RIPGREP_", "CODEX", "GEMINI")


def command(word):
    """The full path of an `agent` command. A link stays a link, as that is how agents call it."""
    found = shutil.which(word)
    if not found:
        raise SystemExit(f"not a command: {word}")
    return os.path.abspath(found)


def environment(base):
    """What a program started here may know. Its daemon, if it has one, listens under `base`."""
    base = Path(base)
    for name in ("home", "cache", "tmp"):
        (base / name).mkdir(parents=True, exist_ok=True)
    env = {name: value for name, value in os.environ.items() if not name.startswith(HIDDEN)}
    env.update(HOME=str(base / "home"), XDG_CACHE_HOME=str(base / "cache"), XDG_RUNTIME_DIR="", TMPDIR=str(base / "tmp"), AGENT_TEST_TMP=str(base / "tmp"), LANG="C.UTF-8", LC_ALL="C.UTF-8",
               GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_COUNT="1", GIT_CONFIG_KEY_0="maintenance.auto", GIT_CONFIG_VALUE_0="false",  # None of git's own work in the back.
               GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@t", GIT_COMMITTER_NAME="t", GIT_COMMITTER_EMAIL="t@t")
    return env


def started_in(base):
    """The processes that were started for `base`, a daemon that left its parent included: each was given a folder in it."""
    mark = os.fsencode(str(base)) + b"/"
    for entry in os.scandir("/proc"):
        if entry.name.isdigit() and int(entry.name) != os.getpid():
            for what in ("cmdline", "environ"):  # The second is shut for a process that guards itself against being looked into.
                try:
                    if mark in Path(entry.path, what).read_bytes():
                        yield int(entry.name)
                        break
                except OSError:
                    pass


def end(base):
    """Stop all of them."""
    for pid in list(started_in(base)):
        try:
            os.kill(pid, signal.SIGKILL)
        except OSError:
            pass
