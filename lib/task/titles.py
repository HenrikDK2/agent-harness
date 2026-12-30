"""The names of the workers' threads in an app that lists them, as T3 Code does, so the user can follow along. Its own threads of
this kind it takes off the active list by itself, when they end. A worker that gets a further task keeps its name."""

import os

from repo import short
from workflows import kind


def listed():
    """Whether this agent works in an app with such a list."""
    return bool(os.environ.get("T3CODE_THREAD_ID"))


def title(task):
    words = " ".join(short(task["words"][0].partition("\n")[0], 48).replace('"', "'").split())
    return f"#{task['id']} {kind(task)}: {words}"
