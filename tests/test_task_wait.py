"""A worker waits for the verdict in its turn and goes on when there is more to do."""

import fcntl
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import time
import unittest

from task_case import AGENT, CHECKED, TaskCase

HELD = "goes on by itself"


class Stage(TaskCase):
    """The only worker has started a picture that is made in stages."""

    def setUp(self):
        super().setUp()
        self.write("ref.png", "wanted")
        self.write(".agent.toml", (self.repo / ".agent.toml").read_text().replace("workers = 2", "workers = 1"))
        self.git("add", ".")
        self.git("commit", "-qm", "one worker")
        self.task("add", "A knight like ref.png", "--as", "art", "--like", "ref.png")
        self.task(who="lead")
        self.task("start", "1", who="w1")

    def daemons(self):
        """This test's daemon, not those it forked for its callers, which look the same."""
        mark = [b"__daemon", os.fsencode(Path(self.env["XDG_CACHE_HOME"]) / "agent-harness")]
        found = {}
        for entry in os.scandir("/proc"):
            try:
                if entry.name.isdigit() and Path(entry.path, "cmdline").read_bytes().split(b"\0")[1:3] == mark:
                    found[int(entry.name)] = int(Path(entry.path, "stat").read_text().rsplit(") ", 1)[1].split()[1])
            except OSError:
                pass
        return [pid for pid, parent in found.items() if parent not in found]

    def stop_daemon(self):
        """As when the daemon is gone while a command waits: nothing but that command itself is left to notice its caller."""
        for pid in self.daemons():
            # Gone for good: a group that loses its parent while one in it is held still is ended by the kernel.
            self.kill(pid, signal.SIGKILL)

    def served_by_a_copy(self):
        """A daemon from a program of this test's own, which a new one can replace."""
        self.stop_daemon()
        self.program = self.repo.parent / "copy/agent"
        self.install()
        self.ask()
        (self.daemon,) = self.daemons()
        self.assertTrue(self.current())

    def install(self):
        self.program.parent.mkdir(exist_ok=True)
        shutil.copy(AGENT, f"{self.program}.new")
        os.replace(f"{self.program}.new", self.program)  # As a new version comes: another file under the same name.

    def ask(self):
        """Any request: then the daemon looks whether it is still the one."""
        self.call([self.program, "find", "one", "a.txt"], None, None, 0)

    def current(self):
        """Whether the daemon runs the program as it is now."""
        return os.stat(f"/proc/{self.daemon}/exe").st_ino == self.program.stat().st_ino


class Waiting(Stage):
    def hand_in(self, text):
        slot = self.env_cache() / str(self.one()["slot"])
        self.write("a.txt", text, slot)
        self.task("proof", "1", "cp a.txt shot.png; echo shot.png" + self.views(), cwd=slot, who="w1")
        return self.task("done", "1", "Draw it", cwd=slot, who="w1")

    def waiting(self):
        run = subprocess.Popen([AGENT, "task", "wait", "1"], cwd=self.repo, env={**self.env, "T3CODE_THREAD_ID": "w1"}, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        self.addCleanup(run.wait)
        self.addCleanup(run.stdout.close)
        self.addCleanup(run.kill)
        self.until(lambda: HELD in self.task("start", "1", who="w2", code=1))
        return run

    def said(self, run):
        return run.communicate(timeout=60)[0]

    def test_after_a_yes_the_same_worker_goes_on_and_gets_what_was_named(self):
        self.assertIn("agent task wait 1", self.hand_in("pieces\n"))
        run = self.waiting()
        self.verdict(1, "yes")
        said = self.said(run)
        self.assertIn("NOW: OUTLINE", said)
        self.assertIn("named: Nothing that anyone would mind here", said)
        self.assertEqual((self.one()["state"], self.one()["tries"][-1]["who"], (self.repo / "a.txt").read_text()), ("running", "w1", "one\n"))

    def test_a_second_no_brings_its_issues_to_the_same_worker(self):
        self.hand_in("pieces\n")
        self.verdict(1, "no", "tool: the trial piece is rough")
        said = self.task("wait", "1", who="w1")  # The verdict was there first.
        self.assertIn("NOW: TOOL", said)
        self.assertIn("the trial piece is rough", said)
        self.hand_in("better\n")
        self.verdict(1, "no", "tool: still rough")
        said = self.task("wait", "1", who="w1")
        self.assertIn("still rough", said)
        self.assertNotIn("--why", said)
        self.assertEqual((self.one()["state"], self.one()["tries"][-1]["who"], self.one().get("restarted")), ("running", "w1", None))
        self.assertEqual((self.env_cache() / str(self.one()["slot"]) / "a.txt").read_text(), "better\n")

    def test_the_waiter_keeps_the_task_and_frees_its_place(self):
        self.task("add", "Fix b", "--as", "small")
        self.hand_in("pieces\n")
        run = self.waiting()
        said = self.task(who="lead")
        self.assertIn("agent task start 2", said)
        self.assertNotIn("agent task start 1", said)
        self.task("start", "2", who="w3")
        self.verdict(1, "yes")
        self.assertIn("NOW: OUTLINE", self.said(run))
        self.assertEqual(self.one()["tries"][-1]["who"], "w1")

    def test_four_waits_then_stop(self):
        self.hand_in("pieces\n")
        self.env["AGENT_TEST_MINUTES"] = "0.001"
        for count in range(1, 4):
            said = self.task("wait", "1", who="w1", code=1)
            self.assertIn(f"({count}/4). Run again now: agent task wait 1", said)
            self.assertEqual(self.one()["verdict_waits"], count)
        said = self.task("wait", "1", who="w1", code=1)
        self.assertIn("No verdict after four waits. End your turn.", said)
        self.assertEqual(self.one()["verdict_waits"], 4)
        self.verdict(1, "no", "tool: rough")
        self.task("wait", "1", who="w1")
        self.assertEqual(self.one()["verdict_waits"], 0)

    def test_a_verdict_between_wait_commands_stays_with_its_worker(self):
        self.hand_in("pieces\n")
        self.env["AGENT_TEST_MINUTES"] = "0.001"
        self.assertIn("Run again now", self.task("wait", "1", who="w1", code=1))
        self.verdict(1, "no", "tool: rough")
        self.assertNotIn("agent task start 1", self.task(who="lead"))
        self.assertIn(HELD, self.task("start", "1", who="w2", code=1))
        self.assertIn("rough", self.task("wait", "1", who="w1"))

    def test_the_worker_tells_the_manager_who_then_sees_the_judges_step(self):
        said = self.hand_in("pieces\n")
        self.assertIn('t3_thread_send (thread ID lead, mode auto): "Task 1 is handed in: agent task"', said)
        self.assertIn("waiting for the judge", self.task(who="lead"))

    def test_where_no_manager_can_be_told_the_worker_stops_as_before(self):
        self.book(lambda book: book.pop("manager"))
        said = self.hand_in("pieces\n")
        self.assertIn("judge looks at it next. Stop", said)
        self.assertNotIn("agent task wait", said)

    def test_the_last_stage_waits_and_tells_the_worker_of_acceptance(self):
        self.book(lambda book: book["tasks"][0].update(stage=3))
        said = self.hand_in("done\n")
        self.assertIn("agent task wait 1", said)
        run = self.waiting()
        self.verdict(1, "yes")
        self.assertIn("Task 1 is accepted", self.said(run))
        self.assertEqual(len(self.one()["tries"]), 1)

    def test_the_last_stage_waits_and_gives_the_no_to_the_worker(self):
        self.book(lambda book: book["tasks"][0].update(stage=3))
        self.assertIn("agent task wait 1", self.hand_in("done\n"))
        run = self.waiting()
        self.verdict(1, "no", "proof: the result is unreadable")
        self.assertIn("the result is unreadable", self.said(run))
        self.assertEqual((self.one()["state"], self.one()["tries"][-1]["who"]), ("running", "w1"))


class Rooms(Stage):
    """With walls, as in real projects: the worker's commands run in the room, and `agent task` outside it."""

    def walls(self):
        if subprocess.run(["unshare", "--user", "--map-current-user", "--mount", "true"], capture_output=True).returncode:
            self.skipTest("no namespaces here")
        for note in Path(self.env["XDG_CACHE_HOME"]).glob("agent-harness-walls/*"):
            note.unlink()

    def app(self, command, who="w1"):
        """A command of the worker, started as its app starts one."""
        env = {name: value for name, value in self.env.items() if not name.startswith(("AGENT_", "CLAUDE", "CODEX", "T3CODE"))}
        env.update(T3CODE_THREAD_ID=who, CLAUDE_CODE_SESSION_ID=who, CLAUDE_PROJECT_DIR=str(self.repo))
        hook = {"tool_name": "Bash", "tool_input": {"command": command}, "session_id": who, "cwd": str(self.repo)}
        heard = subprocess.run([AGENT, "harness", "guard"], input=json.dumps(hook), env=env, cwd=self.repo, capture_output=True, text=True, check=True)
        command = json.loads(heard.stdout)["hookSpecificOutput"]["updatedInput"]["command"]
        run = subprocess.Popen(["bash", "-c", command], cwd=self.repo, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, start_new_session=True)
        self.addCleanup(run.wait)
        self.addCleanup(run.stdout.close)
        self.addCleanup(lambda: run.poll() is None and os.killpg(run.pid, signal.SIGKILL))
        return run

    def process(self, *words):
        """The one of this test whose command begins with these words."""
        wanted = [os.fsencode(word) for word in words]
        for entry in os.scandir("/proc"):
            try:
                if entry.name.isdigit() and os.readlink(f"{entry.path}/cwd").startswith(f"{self.repo.parent}/") and Path(entry.path, "cmdline").read_bytes().split(b"\0")[:len(wanted)] == wanted:
                    return int(entry.name)
            except OSError:
                pass
        return None

    def does(self, command, code=0):
        run = self.app(command)
        said = run.communicate(timeout=60)[0]
        self.assertEqual(run.returncode, code, f"{command}\n{said}")
        return said

class Walled(Rooms):
    def setUp(self):
        super().setUp()
        self.walls()
        self.slot = self.env_cache() / str(self.one()["slot"])

    def hand_in(self, text):
        return self.does(f"cd {self.slot} && echo {text} > a.txt && {AGENT} task proof 1 'cp a.txt shot.png; echo shot.png{self.views()}' && {AGENT} task done 1 'Draw it'")

    def holder(self):
        """The process that waits for the verdict, by the lock it holds."""
        lock = self.repo / ".git/agent/verdict-1.lock"
        if not lock.exists():
            return None
        inode = f":{lock.stat().st_ino}"
        held = [line.split() for line in Path("/proc/locks").read_text().splitlines()]
        return next((int(each[4]) for each in held if each[1] == "FLOCK" and each[5].endswith(inode)), None)

    def waiting(self):
        run = self.app(f"cd {self.slot} && {AGENT} task wait 1")
        self.lasting()
        return run

    def lasting(self):
        """The waiting command's process: others try the lock too, for a moment, so it is the one there look after look."""
        seen = []
        self.until(lambda: seen.append(self.holder()) or len(seen) >= 15 and seen[-1] and len(set(seen[-15:])) == 1)
        return seen[-1]

    def test_a_yes_and_a_no_come_through_the_door_to_the_same_worker(self):
        self.task("add", "Fix b", "--as", "small")
        for answer, issues, wanted in (("yes", (), "NOW: OUTLINE"), ("no", ("outline: it is too flat",), "it is too flat")):
            self.hand_in(f"{answer}-pieces")
            run = self.waiting()
            self.assertIn("agent task start 2", self.task(who="lead"))
            self.verdict(1, answer, *issues)
            said = run.communicate(timeout=60)[0]
            self.assertEqual(run.returncode, 0, said)
            self.assertIn(wanted, said)
            self.assertIn(f"cd {self.slot}\n", said)
            self.assertIn("`agent task` in your copy.", said)  # Its last line: nothing is cut off.
            self.assertEqual((self.one()["state"], self.one()["tries"][-1]["who"]), ("running", "w1"))
            self.assertIn("All 1 places", self.task("start", "2", who="w3", code=1))

    def left(self, end, daemon=True, verdict=False):
        """The worker's command ends while it waits: the one outside ends too, and nothing goes on for nobody."""
        self.hand_in("pieces")
        run = self.waiting()
        outside = self.holder()
        if not daemon:
            self.stop_daemon()
        if verdict:  # Held still, so that it finds the verdict and the end of its caller at once.
            os.kill(outside, signal.SIGSTOP)
            self.verdict(1, "yes")
        end(run)
        run.wait(60)
        self.until(lambda: not self.process(AGENT, "task", "wait", "1"))  # Nothing of it is left in the room.
        if verdict:
            os.kill(outside, signal.SIGCONT)
        run.stdout.read()  # The one outside holds it too.
        self.until(lambda: not self.holder())
        if not verdict:
            self.verdict(1, "yes")
        self.assertEqual((self.one()["state"], len(self.one()["tries"])), ("open", 1))
        self.task("start", "1", who="w2")

    def test_a_killed_command_ends_the_wait(self):
        self.left(lambda run: os.kill(self.process(AGENT, "task", "wait", "1"), signal.SIGKILL))

    def test_a_room_that_is_gone_ends_the_wait(self):
        self.left(lambda run: os.kill(self.process(AGENT, "room", "run"), signal.SIGKILL))

    def test_an_interrupted_turn_ends_the_wait(self):
        self.left(lambda run: os.killpg(run.pid, signal.SIGTERM))

    def test_a_stopped_app_ends_the_wait(self):
        self.left(lambda run: os.killpg(run.pid, signal.SIGKILL))

    def test_a_wait_whose_daemon_is_gone_still_ends_with_its_caller(self):
        self.left(lambda run: os.killpg(run.pid, signal.SIGKILL), daemon=False)

    def test_a_verdict_in_the_same_moment_as_the_end_starts_nothing(self):
        self.left(lambda run: os.killpg(run.pid, signal.SIGKILL), daemon=False, verdict=True)


class Replaced(Rooms):
    """A wait does not hold up the takeover by a new program, and goes on across it."""

    def setUp(self):
        super().setUp()
        self.write(".agent.toml", (self.repo / ".agent.toml").read_text().replace("workers = 1", "workers = 12"))
        self.git("commit", "-qam", "ten workers")
        for key in range(2, 11):  # Each its own picture: of one picture, the others would wait for the first one's outline.
            self.write(f"ref{key}.png", f"wanted {key}")
            self.task("add", f"Knight {key} like ref{key}.png", "--as", "art", "--like", f"ref{key}.png")
            self.task("start", str(key), who=f"w{key}")
        for key in range(1, 11):
            slot = self.env_cache() / str(self.one(key)["slot"])
            self.write("a.txt", f"pieces {key}\n", slot)
            self.task("proof", str(key), "cp a.txt shot.png; echo shot.png", cwd=slot, who=f"w{key}")
            self.task("done", str(key), "Draw it", cwd=slot, who=f"w{key}")
        self.walls()
        self.served_by_a_copy()

    def holds(self, key):
        lock = self.repo / f".git/agent/verdict-{key}.lock"
        return lock.exists() and f":{lock.stat().st_ino} " in Path("/proc/locks").read_text()

    def test_ten_waits_let_the_new_program_in_and_all_get_their_verdict(self):
        waits = [self.app(f"{AGENT} task wait {key}", who=f"w{key}") for key in range(1, 11)]
        self.until(lambda: all(self.holds(key) for key in range(1, 11)))
        self.task("judge", who="j")
        with open(self.repo / ".git/agent/tasks.lock", "a") as held:
            fcntl.flock(held, fcntl.LOCK_EX)  # Whatever writes the list waits for this.
            done = self.app(f"{AGENT} task done 1 'Said better'")
            verdict = subprocess.Popen([AGENT, "task", "judge", "2", "yes", *CHECKED, "--worst", "Nothing that anyone would mind here"], cwd=self.repo, env={**self.env, "T3CODE_THREAD_ID": "j"}, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
            self.addCleanup(verdict.stdout.close)
            self.until(lambda: self.children() >= 11)
            self.install()
            self.ask()
            self.assertFalse(self.current(), "taken over while a done runs")
            self.assertIsNone(done.poll())
        since = time.monotonic()
        self.until(self.current)
        self.assertLess(time.monotonic() - since, 5)
        self.assertIn("new words", done.communicate(timeout=60)[0])
        self.assertIn("Task 2: yes", verdict.communicate(timeout=60)[0])
        os.killpg(waits[9].pid, signal.SIGKILL)  # Its caller goes after the takeover: the new daemon does not know this wait.
        self.until(lambda: not self.holds(10))
        self.task("judge", who="j")  # Task 1 has new words.
        for key in (1, 3, 4, 5, 6, 7, 8, 9, 10):
            self.verdict(key, "yes")
        for key, run in enumerate(waits[:9], 1):
            said = run.communicate(timeout=60)[0]
            self.assertIn("NOW: OUTLINE", said, f"task {key}")
            self.assertEqual((run.returncode, self.one(key)["state"], len(self.one(key)["tries"])), (0, "running", 2), said)
        self.assertEqual((self.one(10)["state"], len(self.one(10)["tries"])), ("open", 1))

    def children(self):
        """How many processes the daemon runs commands in."""
        found = 0
        for entry in os.scandir("/proc"):
            try:
                found += entry.name.isdigit() and int(Path(entry.path, "stat").read_text().rsplit(") ", 1)[1].split()[1]) == self.daemon
            except OSError:
                pass
        return found

