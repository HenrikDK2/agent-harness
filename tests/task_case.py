"""What the tests of agent task share: a throwaway project, and how an agent works on it."""

import json
import os
from pathlib import Path
import select
import signal
import subprocess
import tempfile
import time
import unittest

ROOT = Path(__file__).resolve().parent.parent
AGENT = str(ROOT / "bin/agent")
HIDDEN = ("AGENT_", "CLAUDE", "CODEX", "T3CODE", "ANTIGRAVITY", "GEMINI", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME", "GIT_CONFIG_GLOBAL")


class TaskCase(unittest.TestCase):
    """Its check finds the word bug in any file. Claude and Google are signed in and ask the guard, Codex is not there."""

    more = ""  # More lines of its settings.

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(ignore_cleanup_errors=True)
        self.addCleanup(self.tmp.cleanup)
        base = self.home = Path(self.tmp.name).resolve()
        self.repo = base / "app"
        self.repo.mkdir()
        (base / "tmp").mkdir()  # In place of /tmp, so that no test sweeps the computer's.
        self.env = {key: value for key, value in os.environ.items() if not key.startswith(HIDDEN)}
        self.env.update(HOME=str(base), XDG_CACHE_HOME=str(base / "cache"), GIT_CONFIG_NOSYSTEM="1", GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@t",
                        GIT_COMMITTER_NAME="t", GIT_COMMITTER_EMAIL="t@t", AGENT_DOOR="1", XDG_RUNTIME_DIR="", AGENT_TEST_TMP=str(base / "tmp"))
        # As if each command came through the door of a closed room, on a computer that can make none. `walled` takes that away.
        boot = Path("/proc/sys/kernel/random/boot_id").read_text().strip()
        self.write(f"cache/agent-harness-walls/{os.stat('/proc/self/ns/user').st_ino}", f"{boot} no\n", base)
        self.write(".claude.json", "{}", base)
        self.write(".claude/settings.json", '{"hooks": "agent harness guard"}', base)
        self.write(".gemini/antigravity-cli/x", "", base)
        self.write(".gemini/config/hooks.json", '{"hooks": "agent harness guard"}', base)
        self.left(Claude=60, Google=50)
        self.git("init", "-q", "-b", "main")
        self.write("check.sh", '[ $# = 0 ] || ! grep -Hn bug -- "$@" 2>/dev/null | sed "s/^/error: /" | grep .\n')
        self.write("a.txt", "one\n")
        self.write("b.txt", "one\n")
        self.write("content/c.txt", "one\n")
        self.write(".agent.toml", f'check = "sh check.sh {{files}}"\nworkers = 2\ntimeout_minutes = 1\ndirect = ["content/"]\n{self.more}')
        self.commit("first")
        self.task("init")

    def walled(self):
        """As on the user's computer: real walls, and nothing that says who asks."""
        self.env = {name: value for name, value in self.env.items() if name == "AGENT_TEST_TMP" or not name.startswith("AGENT_")}
        for note in Path(self.env["XDG_CACHE_HOME"]).glob("agent-harness-walls/*"):
            note.unlink()

    # ---- commands and files

    def call(self, command, cwd=None, who=None, code=0, stdin=None):
        env = {**self.env, **({"T3CODE_THREAD_ID": who} if who else {})}
        run = subprocess.run(command, cwd=cwd or self.repo, env=env, capture_output=True, text=True, errors="surrogateescape", input=stdin)
        said = run.stdout + run.stderr
        if code is not None:
            self.assertEqual(run.returncode, code, f"{command}\n{said}")
        self.assertNotIn("panicked", said)
        return said

    def git(self, *args, **more):
        return self.call(["git", *args], **more)

    def commit(self, words="x", cwd=None):
        self.git("add", "-A", cwd=cwd)
        self.git("commit", "-qm", words, cwd=cwd)

    def task(self, *args, **more):
        return self.call([AGENT, "task", *args], **more)

    def background(self, *args, cwd=None, who="w1", program=AGENT):
        run = subprocess.Popen([program, "task", *args], cwd=cwd or self.copy(), env={**self.env, "T3CODE_THREAD_ID": who}, text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        self.addCleanup(lambda: (run.kill(), run.wait()))
        return run

    def write(self, name, text, cwd=None):
        file = (cwd or self.repo) / name
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(text)

    def left(self, **weeks):
        """What each provider has left of its week, as if just asked."""
        now = time.time()
        said = {name: {"asked": now, "at": now, "week": week, "hours": None} for name, week in weeks.items()}
        said.setdefault("Google", {"asked": now})  # Or the real one here would be asked.
        self.write(".local/state/agent-harness/usage.json", json.dumps(said), self.home)

    def main(self, name):
        return self.git("show", f"main:{name}")

    # ---- the list, and the way of a wish

    def book(self):
        return json.loads((self.repo / ".git/agent/tasks.json").read_text())

    def one(self, key=1):
        return next(each for each in self.book()["tasks"] if each["id"] == key)

    def copies(self):
        """The folder of all workers' copies."""
        return next((self.home / "cache/agent-harness").glob("app-*"))

    def copy(self, key=1):
        return self.copies() / str(self.one(key)["slot"])

    def new(self, *wishes):
        """Each wish in a bundle of its own."""
        for wish in wishes:
            self.task("add", f"small x: {wish}", "--new", wish, who="lead")

    def begin(self, key=1, who="w1"):
        self.task("start", str(key), who=who)
        return self.copy(key)

    def begun(self, *wishes, who="w1"):
        """One bundle of all these, with its worker."""
        self.task("add", *(f"small x: {wish}" for wish in wishes), "--new", "Shapes", who="lead")
        return self.begin(1, who)

    def item(self, number, name, text, who="w1", code=0, key=1):
        copy = self.copy(key)
        self.write(name, text, copy)
        return self.task("done", str(key), str(number), f"wrote {name}", cwd=copy, who=who, code=code)

    def land(self, key=1, who="w1", name="a.txt", text="fixed\n"):
        """Task `key`, which has a worker, goes all the way."""
        self.item(1, name, text, who, key=key)
        return self.task("pass", str(key), who="r1")

    # ---- processes

    def kill(self, pid, number):
        """Sends the signal and returns once the process is gone, not yet reaped or else. Its folder in /proc can go between
        two looks, so it is not looked at."""
        pidfd = os.pidfd_open(pid)
        try:
            signal.pidfd_send_signal(pidfd, number)
            self.assertTrue(select.select([pidfd], [], [], 60)[0], "took too long")
        finally:
            os.close(pidfd)

    def until(self, true):
        end = time.time() + 20
        while not true():
            self.assertLess(time.time(), end, "took too long")
            time.sleep(0.02)  # Without a pause each waiting test takes a processor, and slows what it waits for.
