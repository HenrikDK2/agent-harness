"""The text an agent wrote beside its commands, counted from the file its own app writes. Nobody reads that text.
Only what was written since the task began is read, and nothing is guessed: an app without such a file is left out."""

from datetime import datetime
import json

BLOCK = 256 * 1024


def stamp(line):
    try:
        return datetime.fromisoformat(json.loads(line)["timestamp"].replace("Z", "+00:00")).timestamp()
    except (KeyError, TypeError, ValueError, AttributeError):
        return None


def recent(file, since):
    """The entries from `since` on. The file is read from its end, so an old session costs no more than a new one."""
    with open(file, "rb") as notes:
        start = notes.seek(0, 2)
        data = b""
        while start:
            step = min(BLOCK, start)
            start -= step
            notes.seek(start)
            data = notes.read(step) + data
            first = data.split(b"\n", 2)  # The first line of this piece may be cut, so the second one tells.
            if len(first) > 2 and (at := stamp(first[1])) and at < since:
                break
    for line in data.split(b"\n"):
        if (at := stamp(line)) and at >= since:
            yield json.loads(line)


def spent(file, since):
    """Tokens of text beside the commands, counted as four characters to a token."""
    text = 0
    for entry in recent(file, since):
        message, payload = entry.get("message"), entry.get("payload")
        if entry.get("type") == "assistant" and isinstance(message, dict):  # Claude
            text += sum(len(each.get("text", "")) for each in message.get("content") or [] if each.get("type") == "text")
        elif isinstance(payload, dict) and payload.get("type") == "message" and payload.get("role") == "assistant":  # Codex
            text += sum(len(each.get("text", "")) for each in payload.get("content") or [])
    return text // 4
