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
    """(tokens of text beside the commands, all tokens written). Text is counted as four characters to a token."""
    text, written, first, last = 0, {}, None, None
    for entry in recent(file, since):
        message, payload = entry.get("message"), entry.get("payload")
        if entry.get("type") == "assistant" and isinstance(message, dict):  # Claude
            out = (message.get("usage") or {}).get("output_tokens", 0)  # Repeated for each part of one message.
            written[message.get("id")] = max(out, written.get(message.get("id"), 0))
            text += sum(len(each.get("text", "")) for each in message.get("content") or [] if each.get("type") == "text")
        elif isinstance(payload, dict):  # Codex
            if payload.get("type") == "message" and payload.get("role") == "assistant":
                text += sum(len(each.get("text", "")) for each in payload.get("content") or [])
            elif payload.get("type") == "token_count" and (info := payload.get("info")):
                first, last = first or info, info
    out = sum(written.values())
    if last:  # Codex counts the whole session.
        out = (last["total_token_usage"]["output_tokens"] - first["total_token_usage"]["output_tokens"]
               + first.get("last_token_usage", {}).get("output_tokens", 0))
    return text // 4, out
