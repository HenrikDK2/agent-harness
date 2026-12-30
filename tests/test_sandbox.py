"""An app that runs in a sandbox of its own, as T3 Code does: a user and mount namespace below the daemon's, where nothing was mounted by the
harness. The daemon stands outside, and every caller here is in such a box, with and without a room, before and after the daemon is replaced."""

import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import unittest

from task_case import AGENT, TaskCase

# What bubblewrap makes for an app, with what `unshare` can make of it.
BOX = ["unshare", "--user", "--map-current-user", "--mount", "--", "setpriv", "--no-new-privs", "--"]

# One lookup, as the client hands it to the daemon: says whether the daemon answered it or told the caller to do it.
ASK = """
import array, os, socket, struct, sys
def pack(words): return struct.pack("<I", len(words)) + b"".join(struct.pack("<I", len(word)) + word for word in words)
body = pack([os.fsencode(os.getcwd())]) + pack([b"find", b"one", b"a.txt"]) + pack([])
files = [0, 1, 2, os.open(".", os.O_PATH), os.open("/", os.O_PATH)]
with socket.socket(socket.AF_UNIX) as stream:
    stream.connect(sys.argv[1])
    stream.sendmsg([struct.pack("<I", len(body)) + body], [(socket.SOL_SOCKET, socket.SCM_RIGHTS, array.array("i", files))])
    said = b""
    while part := stream.recv(4096):
        said += part
print(said[:1].decode(), said)
"""


class Sandboxed(TaskCase):
    def setUp(self):
        if subprocess.run([*BOX, "true"], capture_output=True).returncode:
            self.skipTest("no namespaces here")
        super().setUp()
        self.env = {name: value for name, value in self.env.items() if not name.startswith(("AGENT_", "CLAUDE", "CODEX", "T3CODE"))}
        self.env["T3CODE_THREAD_ID"] = "m"
        for note in Path(self.env["XDG_CACHE_HOME"]).glob("agent-harness-walls/*"):  # Here the walls are real.
            note.unlink()
        self.base = Path(self.tmp.name)
        self.folder = self.base / "cache/agent-harness"
        self.outside()
        self.addCleanup(self.end)

    def run_in(self, box, *command, cwd=None):
        return subprocess.run([*box, *command], env=self.env, cwd=cwd or self.repo, capture_output=True, text=True, timeout=60)

    def does(self, box, *command, cwd=None):
        done = self.run_in(box, *command, cwd=cwd)
        self.assertEqual(done.returncode, 0, f"{command}\n{done.stdout}{done.stderr}")
        return done.stdout

    def outside(self):
        """A daemon outside all boxes, started by a caller there."""
        self.does([], AGENT, "find", "one", "a.txt")

    def daemons(self):
        mark = [b"__daemon", os.fsencode(self.folder)]
        found = []
        for entry in os.scandir("/proc"):
            if entry.name.isdigit():
                try:
                    if Path(entry.path, "cmdline").read_bytes().split(b"\0")[1:3] == mark:
                        found.append(int(entry.name))
                except OSError:
                    pass
        return found

    def end(self):
        for pid in self.daemons():
            pidfd = os.pidfd_open(pid)
            signal.pidfd_send_signal(pidfd, signal.SIGTERM)
            self.until(lambda: not os.path.exists(f"/proc/{pid}") or Path(f"/proc/{pid}/stat").read_text().rsplit(") ", 1)[1][0] == "Z")
            os.close(pidfd)

    def restart(self):
        before = self.daemons()
        self.assertEqual(len(before), 1)
        self.end()
        self.outside()
        self.assertNotEqual(self.daemons(), before)

    def test_agent_task_is_not_refused(self):
        new = self.base / "new"
        new.mkdir()
        self.git("init", "-q", "-b", "main", cwd=new)
        self.git("commit", "-qm", "first", "--allow-empty", cwd=new)
        self.does(BOX, AGENT, "task", "init", cwd=new)
        for number, when in enumerate(("before", "after"), 1):
            self.assertIn(f"Added task {number}", self.does(BOX, AGENT, "task", "add", f"Fix it {when}", "--as", "small", cwd=new))
            self.assertIn(f"Fix it {when}", self.does(BOX, AGENT, "task", "show", str(number), cwd=new))
            self.assertNotIn("has ended", self.does(BOX, AGENT, "task"))
            self.restart()

    def test_the_daemon_runs_nothing_for_a_box_outside_it(self):
        """What the box hides stays hidden: the list in the box is another one, and the one outside is not written for it."""
        self.task("add", "Outside")
        book = (self.repo / ".git/agent/tasks.json").read_text()
        hidden = ["unshare", "--user", "--map-root-user", "--mount", "--", "sh", "-c", 'mount -t tmpfs none .git/agent && exec "$@"', "sh", *BOX]
        self.run_in(hidden, AGENT, "task", "add", "In the box only", "--as", "small")
        self.assertEqual((self.repo / ".git/agent/tasks.json").read_text(), book)

    def test_the_daemon_answers_the_lookups(self):
        for _ in ("before", "after"):
            said = self.does(BOX, sys.executable, "-I", "-c", ASK, str(self.folder / "daemon.sock"))
            self.assertEqual(said[0], "\x01", said)  # Its output, and not the word to do it oneself.
            self.assertIn("a.txt", said)
            self.restart()

    def test_the_guard_decides_as_outside(self):
        self.write(".claude/settings.json", json.dumps({"permissions": {"deny": ["Bash(forbidden:*)"]}}))
        self.task("add", "Fix it")  # The project now has tasks, so the hook takes its commands.
        for box in ([], BOX):
            for command, code, word in (("forbidden now", 2, "your settings deny"), ("echo hi", 0, "room run")):
                hook = {"tool_name": "Bash", "tool_input": {"command": command}, "session_id": "m", "cwd": str(self.repo), "permission_mode": "bypassPermissions"}
                done = subprocess.run([*box, AGENT, "harness", "guard"], input=json.dumps(hook), env=self.env, cwd=self.repo, capture_output=True, text=True, timeout=60)
                self.assertEqual(done.returncode, code, f"{box} {command}\n{done.stdout}{done.stderr}")
                self.assertIn(word, done.stdout + done.stderr, f"{box} {command}")

    def room(self, box, command, **more):
        return [*box, AGENT, "room", "run", str(self.repo / ".git"), "", command], dict(env=self.env, cwd=self.repo, text=True, **more)

    def test_a_room_keeps_its_door_when_the_daemon_is_replaced(self):
        for number, box in enumerate(([], BOX)):
            first, second, go = (self.base / f"{name}{number}" for name in ("first", "second", "go"))
            command = (f"{AGENT} task > {first}.part 2>&1; mv {first}.part {first}; while [ ! -e {go} ]; do sleep 0.05; done; "
                       f"{AGENT} task add 'Fix {number}' --as small > {second} 2>&1; {AGENT} find one a.txt >> {second}; echo two > a.txt")
            words, how = self.room(box, command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
            with subprocess.Popen(words, **how) as running:
                self.addCleanup(running.kill)
                self.until(first.exists)
                self.restart()
                go.touch()
                said = running.communicate(timeout=60)[0]
            self.assertNotIn("has ended", first.read_text(), box)
            self.assertIn("Added task", second.read_text(), f"{box}\n{said}")
            self.assertIn("a.txt", second.read_text().split("Added task")[1], box)
            self.assertEqual((running.returncode != 0, (self.repo / "a.txt").read_text()), (True, "one\n"), f"{box}\n{said}")  # The walls held.

    def test_a_room_says_what_to_do_from_a_folder_of_no_project(self):
        """A command that names a project runs in its room, also from a folder that has none."""
        none = self.base / "none"
        none.mkdir()
        self.git("init", "-q", "other", cwd=self.repo)  # A folder in the project that is another repository.
        for box in ([], BOX):
            for folder, said in ((none, "This is not a git repository. Go to the project"), (self.repo / "other", "Do `git init`")):
                words, how = self.room(box, f"cd {folder}; {AGENT} task as", capture_output=True)
                done = subprocess.run(words, **how, timeout=60)
                self.assertNotIn("has ended", done.stdout + done.stderr, f"{box} {folder}")
                if folder == none:
                    self.assertIn(said, done.stdout + done.stderr, f"{box} {folder}")

    def test_what_is_left_of_a_room_is_refused(self):
        for number, box in enumerate(([], BOX)):
            for restarted in (False, True):
                name = f"{number}{restarted:d}"
                go, own, daemon = (self.base / f"{each}{name}" for each in ("go", "own", "daemon"))
                # By the room's own door, which is gone with it, and past that, to the daemon.
                left = (f"while [ ! -e {go} ]; do sleep 0.05; done; {AGENT} task add own --as small > {own} 2>&1; "
                        f"env -u AGENT_ROOM {AGENT} task add daemon --as small > {daemon}.part 2>&1; mv {daemon}.part {daemon}")
                words, how = self.room(box, f"(setsid sh -c '{left}' > /dev/null 2>&1 < /dev/null &)", capture_output=True)
                done = subprocess.run(words, **how, timeout=60)
                self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
                if restarted:
                    self.restart()
                go.touch()
                self.until(daemon.exists)
                for said in (own, daemon):
                    self.assertIn("has ended", said.read_text(), f"{box} restarted={restarted} {said.name}")
        self.assertFalse((self.repo / ".git/agent/tasks.json").exists())  # Nothing was added.


if __name__ == "__main__":
    unittest.main()
