"""The threads of workers and judges in an app that lists them, as T3 Code does, so the user can follow along. The harness names a
thread for its work, and takes it off the active list when that work is over. Only threads that an agent started, never the lead's.

As a program of its own, outside all rooms and waited for by nobody: titles.py name THREAD TITLE | settle THREAD...
It goes through the `t3` of the running app, and for the name, which that has no command for, through the server's own socket on
this computer, with a sign-in of one minute that is ended at once. What T3 refuses or answers in a new form is tried once more,
and then noted. While that note stands, it is tried again once a day."""

import base64
import contextlib
import json
import os
from pathlib import Path
import socket
import struct
import subprocess
import sys
import time

if __package__ is None:
    sys.path.append(str(Path(__file__).resolve().parent))


def listed():
    return bool(os.environ.get("T3CODE_THREAD_ID"))


def title(task):
    from repo import short
    from workflows import kind
    words = " ".join(short(task["words"][0].partition("\n")[0], 48).replace('"', "'").split())
    return f"#{task['id']} {kind(task)}: {words}"


# In the harness: who gets which name, and when a thread's work is over.

def take(book, ids, name, judge=False):
    """This agent took work. A subagent shares its thread's ID, so that thread is not its own to name."""
    thread = os.environ.get("T3CODE_THREAD_ID", "")
    if not thread or os.environ.get("AGENT_ID") or "AGENT_ROOM" in os.environ or thread == book.get("manager", thread):
        return
    book.setdefault("threads", {})[thread] = {"ids": ids, "judge": judge}
    apart("name", thread, name)


def put_away(book):
    """For the lead: settle the threads whose work is over, where T3 did not do that itself."""
    if not listed() or "AGENT_ROOM" in os.environ:
        return
    states = {task["id"]: task["state"] for task in book["tasks"]}
    over = [thread for thread, work in book.get("threads", {}).items()
            if all(states.get(key, "dropped") != "judging" if work["judge"] else states.get(key, "dropped") in ("accepted", "dropped") for key in work["ids"])]
    for thread in over:
        del book["threads"][thread]
    if over := [thread for thread in over if thread != os.environ["T3CODE_THREAD_ID"]]:
        apart("settle", *over)


def apart(*words):
    with contextlib.suppress(OSError):
        subprocess.Popen([sys.executable, "-I", __file__, *words], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)


# Toward T3.

PAUSE = 3  # Seconds before the second try: a busy T3 refuses once.
DAY = 24 * 3600


class Refused(Exception):
    """T3 is there, and does not do or say what it did."""


def home():
    return Path.home() / ".t3"


def runtime():
    """What the running server says of itself."""
    return json.loads((home() / "userdata/server-runtime.json").read_text())


def note():
    return Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache") / "agent-harness/t3-refused"


def refused():
    """The version of T3 that refused, when that one still runs and no later try got through. Else empty."""
    with contextlib.suppress(OSError, ValueError, KeyError, TypeError):
        if (version := note().read_text()) == str(runtime()["serverVersion"]):
            return version
    return ""


class Server:
    def __init__(self, said):
        """The program and its files are those of the running process. No server here: OSError, and nothing is said."""
        origin, self.pid = str(said["origin"]), int(said["pid"])
        if not origin.startswith("http://127.0.0.1:"):
            raise OSError("not on this computer")
        self.port = int(origin.rsplit(":", 1)[1])
        words = Path(f"/proc/{self.pid}/cmdline").read_bytes().decode().split("\0")
        self.program = [os.readlink(f"/proc/{self.pid}/exe"), next(word for word in words if word.endswith("/bin.mjs"))]
        self.env = {**os.environ, "ELECTRON_RUN_AS_NODE": "1"}
        socket.create_connection(("127.0.0.1", self.port), timeout=5).close()

    def command(self, *words):
        done = subprocess.run([*self.program, *words, "--base-dir", str(home())], env=self.env, capture_output=True, text=True, timeout=30)
        if done.returncode:
            raise Refused(words[0])  # Never what it printed: that can hold the sign-in.
        return done.stdout

    def thread(self, key):
        return json.loads(self.command("thread", "show", key, "--json"))["thread"]

    def rename(self, key, name):
        issued = json.loads(self.command("auth", "session", "issue", "--scope", "orchestration:operate", "--ttl", "1m", "--label", "agent harness", "--json"))
        try:
            self.send(issued["token"], {"type": "thread.metadata.update", "commandId": f"agent-harness:{os.urandom(16).hex()}", "threadId": key, "title": name})
        finally:
            self.command("auth", "session", "revoke", issued["sessionId"])

    def send(self, token, command):
        """One command over the server's WebSocket, and its answer."""
        with socket.create_connection(("127.0.0.1", self.port), timeout=15) as connection, connection.makefile("rb") as answer:
            connection.sendall((f"GET /ws?orchestrationProtocol=2 HTTP/1.1\r\nHost: 127.0.0.1:{self.port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
                                f"Sec-WebSocket-Key: {base64.b64encode(os.urandom(16)).decode()}\r\nSec-WebSocket-Version: 13\r\nAuthorization: Bearer {token}\r\n\r\n").encode())
            if b" 101 " not in answer.readline():
                raise Refused("socket")
            while answer.readline().strip():
                pass
            body = json.dumps({"_tag": "Request", "id": "1", "tag": "orchestration.dispatchCommand", "payload": command, "headers": []}).encode()
            mask = os.urandom(4)
            size = bytes([0x80 | len(body)]) if len(body) < 126 else bytes([0x80 | 126]) + struct.pack(">H", len(body))
            connection.sendall(b"\x81" + size + mask + bytes(byte ^ mask[at % 4] for at, byte in enumerate(body)))
            text = b""
            while len(head := answer.read(2)) == 2:
                length = head[1] & 0x7F
                if length > 125:
                    length = int.from_bytes(answer.read(2 if length == 126 else 8), "big")
                part = answer.read(length)
                if head[0] & 0x0F > 2:  # A ping or a close.
                    continue
                text += part
                if head[0] & 0x80:
                    said, text = json.loads(text), b""
                    for each in said if isinstance(said, list) else [said]:
                        if each.get("_tag") == "Exit" and each["exit"]["_tag"] == "Success":
                            return
                        if each.get("_tag") in ("Exit", "Defect"):
                            raise Refused("command")
        raise Refused("no answer")


def work(said, mode, words):
    server = Server(said)
    if mode == "name":
        key, name = words
        thread = server.thread(key)
        if thread["createdBy"] == "agent" and thread["title"] != name:  # Never one that the user started.
            server.rename(key, name)
            note().unlink(missing_ok=True)
    else:
        for key in words:
            with contextlib.suppress(Refused):  # One that is gone says nothing about T3.
                thread = server.thread(key)
                if thread["createdBy"] == "agent" and not thread["settled"]:
                    server.command("thread", "settle", key)


def main(mode, *words):
    version = ""
    try:
        said = runtime()
        version = str(said["serverVersion"])
        if refused() and time.time() - note().stat().st_mtime < DAY:
            return
        for last in (False, True):
            try:
                return work(said, mode, words)
            except (Refused, KeyError, TypeError, ValueError, AttributeError, StopIteration):
                if last:
                    raise
                time.sleep(PAUSE)
    except (Refused, KeyError, TypeError, ValueError, AttributeError, StopIteration):
        if version:
            with contextlib.suppress(OSError):
                note().parent.mkdir(parents=True, exist_ok=True)
                note().write_text(version)
    except (OSError, subprocess.TimeoutExpired):  # No server, or a slow one.
        pass


if __name__ == "__main__":
    main(*sys.argv[1:])
