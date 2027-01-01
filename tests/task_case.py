"""What the tests of agent task share."""

import json
import os
from pathlib import Path
import re
import select
import signal
import subprocess
import tempfile
import time
import unittest

ROOT = Path(__file__).resolve().parent.parent
AGENT = str(ROOT / "bin/agent")
CHECKED = ("--checked", "the output and the change; 1: the whole outline meets")
GOOD = "1. The requested result appears in a.txt.\n2. The existing result in b.txt still reads one."
BRIEF = "\n".join(f"{name}: in a.txt, and here is enough about that for someone who knows nothing yet" for name in ("Goal", "Parts", "Now"))
BRIEF += f"\nGood:\n{GOOD}\nKeep: all files outside the work keep their existing behavior."
BRIEF += "\nPath: only a.txt, because reading it takes 9 of the 10 seconds"


class TaskCase(unittest.TestCase):
    """A throwaway project whose check finds the word bug, in any kind of file."""

    check = "sh check.sh {files}"
    brief_text = BRIEF

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(ignore_cleanup_errors=True)  # A builder may still write its log as the test ends.
        self.addCleanup(self.tmp.cleanup)
        base = Path(self.tmp.name)
        self.repo = base / "app"
        self.repo.mkdir()
        (base / "tmp").mkdir()  # In place of /tmp, so that no test sweeps the computer's.
        self.env = {key: value for key, value in os.environ.items() if key not in ("XDG_DATA_HOME", "XDG_CONFIG_HOME", "T3CODE_THREAD_ID", "CLAUDECODE", "CLAUDE_CODE_SESSION_ID", "CODEX_THREAD_ID", "CODEX_HOME")}
        self.env.update(HOME=str(base), XDG_CACHE_HOME=str(base / "cache"), GIT_CONFIG_NOSYSTEM="1",
                        GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@t", GIT_COMMITTER_NAME="t", GIT_COMMITTER_EMAIL="t@t",
                        AGENT_DOOR="1", XDG_RUNTIME_DIR="", AGENT_TEST_TMP=str(base / "tmp"))  # As if each command came through the closed room, which test_break_in.py tries for real.
        # Without walls, as in a cloud that has none: many checks here stand in for the user and write to main.
        boot = Path("/proc/sys/kernel/random/boot_id").read_text().strip()
        self.write(f"cache/agent-harness-walls/{os.stat('/proc/self/ns/user').st_ino}", f"{boot} no\n", base)
        self.write(".local/state/agent-harness/problems.json", '{"told": {"walls": ""}}', base)  # The lead heard of it, or every screen would say so.
        self.git("init", "-q", "-b", "main")
        # The "project": every line that says bug is a problem, whatever the language.
        # One grep for all the files: one for each made a test with thousands of them wait for thousands of programs.
        self.write("check.sh", '{ [ $# = 0 ] || grep -Hn bug -- "$@" | sed "s/^/error: /"; } | { ! grep . ; }\n')
        self.write("a.txt", "one\n")
        self.write("b.txt", "one\n")
        self.write(".agent.toml", f'check = "{self.check}"\nworkers = 2\ntimeout_minutes = 1\ndirect = ["content/"]\n')
        self.git("add", ".")
        self.git("commit", "-qm", "first")
        self.task("init")

    # ---- helpers

    def standalone_briefs(self):
        """For tests that need separate workers, give their fixtures only a shared documentation path."""
        self.write("README.md", "The project overview.\n")
        self.git("add", "README.md")
        self.git("commit", "-qm", "project overview")
        self.brief_text = BRIEF.replace("a.txt", "README.md").replace("b.txt", "README.md")

    def git(self, *args, cwd=None, who=None, code=0):
        return self.call(["git", *args], cwd, who, code)

    def task(self, *args, cwd=None, who=None, code=0, stdin=None, brief=True):
        plain = args[:1] == ("add",) and "--as" not in args
        if plain:  # Most tests are about something else, so theirs lands before the judge looks, as it was before work had kinds.
            args += ("--as", "fix")
        said = self.call([AGENT, "task", *args], cwd, who, code, stdin)
        if args[:1] == ("add",) and brief and (added := re.search(r"Added task ([\d, ]+)", said)):
            keys = added[1].split(", ")
            for key in keys:
                self.call([AGENT, "task", "brief", key, self.brief_text], cwd, who, 0)
            # Keep unrelated verdict tests on the original workflow. Tests of a
            # new Good list supply their own brief through the command line.
            self.book(lambda book: [task.pop("numbered_good", None) for task in book["tasks"] if str(task["id"]) in keys])
        if plain and "Added task" in said:
            self.book(lambda book: [task.update(kind="plain") for task in book["tasks"] if task["words"] == [args[1]] or f" {task['id']}" in said and task.get("kind") == "fix"])
        return said

    def call(self, command, cwd, who, code, stdin=None):
        env = {**self.env, **({"T3CODE_THREAD_ID": who} if who else {})}
        run = subprocess.run(command, cwd=cwd or self.repo, env=env, capture_output=True, text=True, input=stdin)
        said = run.stdout + run.stderr
        if code is not None:
            self.assertEqual(run.returncode, code, f"{command}\n{said}")
        self.assertNotIn("Traceback", said)
        return said

    def write(self, name, text, cwd=None):
        file = (cwd or self.repo) / name
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(text)

    def book(self, change=None):
        file = self.repo / ".git/agent/tasks.json"
        book = json.loads(file.read_text())
        if change:
            change(book)
            file.write_text(json.dumps(book))
        return book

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
        end = time.time() + 60
        while not true():
            self.assertLess(time.time(), end, "took too long")
            time.sleep(0.02)  # Without a pause each waiting test takes a processor, and slows what it waits for.

    def left(self, **weeks):
        """What each provider has left of its week, as if just asked."""
        now = time.time()
        self.write(".local/state/agent-harness/usage.json", json.dumps({name: {"asked": now, "at": now, "week": week, "hours": None} for name, week in weeks.items()}), self.repo.parent)

    def named(self):
        """The provider the manager is told to start workers on, if any."""
        return re.findall(r"On (\w+), others are refused", self.task(who="lead"))

    def one(self, key=1):
        return next(each for each in self.book()["tasks"] if each["id"] == key)

    def begin(self, key=1, who="w1", *more):
        self.task("start", str(key), *more, who=who)
        return self.env_cache() / str(self.one(key)["slot"])

    def views(self, key=1):
        """What a proof adds for each picture to be matched, asked for from the outline on. No single quotes, so it fits in them."""
        command = ""
        for number, picture in enumerate(self.one(key).get("reference", []), 1):
            command += "".join(f'; (printf "\\211PNG\\r\\n\\032\\n0000IHDR{number}{name}"; cat a.txt; printf IEND) > {name}{number}.png' for name in ("beside", "over"))
            command += f'; echo "compare: {picture} | beside{number}.png | over{number}.png"'
        return command

    def env_cache(self):
        return next(each for each in (Path(self.env["XDG_CACHE_HOME"]) / "agent-harness").iterdir() if each.is_dir() and not each.name.startswith("."))

    def finish(self, key=1, who="w1", text="fixed\n", *more, file="a.txt"):
        slot = self.begin(key, who, *more)
        self.write(file, text, slot)
        self.task("done", str(key), "Fix it", cwd=slot, who=who)

    def verdict(self, key, answer, *issues, code=0, who="j", checked=CHECKED[1]):
        self.task("judge", who=who)
        said = self.task("judge", str(key), answer, *issues, "--checked", checked, *(("--worst", "Nothing that anyone would mind here") if answer == "yes" else ()), who=who, code=code)
        if "Yours is the first yes" in said:  # A picture needs two.
            said += self.verdict(key, answer, who=f"{who}-too", checked=checked)
        return said
