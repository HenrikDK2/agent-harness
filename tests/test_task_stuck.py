"""A lead that does nothing: noticed by the harness, started again once, and told of when that does not help."""

import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import time

from task_case import AGENT, ROOT
from test_task_titles import WithT3

SESSION = "5e551011-lead-session"


def user(text):
    return {"type": "user", "message": {"role": "user", "content": text}}


def call(key, name="Bash", **given):
    return {"type": "assistant", "message": {"role": "assistant", "content": [{"type": "tool_use", "id": key, "name": name, "input": given}], "stop_reason": "tool_use"}}


def result(key, **kept):
    return {"type": "user", "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": key, "content": "ok"}]}, "toolUseResult": kept}


END = {"type": "assistant", "message": {"role": "assistant", "content": [{"type": "text", "text": "done"}], "stop_reason": "end_turn"}}
# The turn is open, and its last call has ended.
HANGS = [user("go"), call("a"), result("a")]
ENDED = [*HANGS, END]


def with_walls(test):
    """A computer that has them, so none are missed."""
    boot = Path("/proc/sys/kernel/random/boot_id").read_text().strip()
    test.write(f"cache/agent-harness-walls/{os.stat('/proc/self/ns/user').st_ino}", f"{boot} yes\n", test.repo.parent)


def codex(kind, **more):
    return {"type": "event_msg", "payload": {"type": kind, **more}}


def item(kind, key, **more):
    return {"type": "response_item", "payload": {"type": kind, "call_id": key, **more}}


class Stuck(WithT3):
    def setUp(self):
        super().setUp()
        self.env = {name: value for name, value in self.env.items() if name not in ("AGENT_ID",)}
        with_walls(self)
        self.task("add", "Change a")

    def thread(self, **now):
        file = self.t3 / "threads.json"
        found = json.loads(file.read_text())
        found["lead"] = {"createdBy": "user", "title": "Lead", "settled": False, "archived": False, "status": "running", "activeRunId": "r1",
                         "pendingRequestCount": 0, "projectId": "p1", "providerInstanceId": "claudeAgent", "model": "m1", **now}
        file.write_text(json.dumps(found))

    def session(self, entries):
        self.write(f".claude/projects/p/{SESSION}.jsonl", "".join(json.dumps(each) + "\n" for each in entries), self.repo.parent)

    def rollout(self, entries):
        self.write(f".codex/sessions/2026/01/01/rollout-x-{SESSION}.jsonl", "".join(json.dumps(each) + "\n" for each in entries), self.repo.parent)

    def lead(self, thread="lead", app="CLAUDE_CODE_SESSION_ID", run=()):
        env = {**self.env, **({"T3CODE_THREAD_ID": thread} if thread else {}), **({app: SESSION} if app else {})}
        done = subprocess.run([*run, AGENT, "task"], cwd=self.repo, env=env, capture_output=True, text=True)
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
        return done.stdout

    def look(self, later=0, run=()):
        """One look of the daemon, `later` seconds after now. What it asked of T3."""
        (self.t3 / "log").unlink(missing_ok=True)
        done = subprocess.run([*run, AGENT, "__watch"], env={**self.env, "AGENT_TEST_LATER": str(later)}, capture_output=True, text=True)
        self.assertIn(done.returncode, (0, 3), done.stderr)
        self.assertEqual(done.stdout + done.stderr, "")
        return self.logged()

    def quiet_for(self, seconds):
        self.assertEqual(self.acts(self.look()), [])
        return self.look(seconds)

    def acts(self, log):
        """What it did to threads."""
        return [line for line in log.splitlines() if line.startswith(("socket", "thread send", "thread settle", "thread unsettle"))]

    def said(self):
        return (self.t3 / "said").read_text() if (self.t3 / "said").exists() else ""

    def warned(self, log):
        created = [line for line in log.splitlines() if line.startswith("socket thread.create")]
        self.assertEqual(len(created), 1, log)
        self.assertIn("⚠️ LEAD STUCK: app", created[0])
        key = created[0].split()[2]
        # The text is there, and no model was asked for anything.
        self.assertIn(f"socket message.dispatch {key} defer_start", log)
        self.assertIn(f"socket run.interrupt {key} held", log)
        return key

    def begin_hanging(self):
        self.thread()
        self.session(HANGS)
        self.lead()

    def test_a_turn_that_hangs_is_stopped_and_told_once(self):
        self.begin_hanging()
        self.assertEqual(self.acts(self.quiet_for(899)), [])  # Some think for minutes.
        said = self.look(901)
        self.assertEqual(self.acts(said), ["socket run.interrupt lead r1", "thread send lead From the harness: you did nothing for 15 minutes, so your turn was started again. Run `agent task` and go on."])
        self.assertNotIn("SECRETTOKEN", said)
        self.assertIn("auth session revoke s1", said)
        self.assertEqual(self.acts(self.look(1000)), [])

    def test_still_stuck_after_the_restart_is_told(self):
        self.begin_hanging()
        self.quiet_for(901)
        self.session([*HANGS, user("From the harness: ..."), call("b"), result("b")])
        self.thread()
        warning = self.warned(self.quiet_for(901))
        for part in ("app", "since", "started it again", "send it anything", '"agent task"'):
            self.assertIn(part, self.said())
        self.assertEqual(self.acts(self.look(1300)), [])
        self.lead()  # It is back.
        self.run_job("warn", "lead")
        self.assertIn(f"thread settle {warning}", self.logged())

    def run_job(self, *words):
        done = subprocess.run([AGENT, "__titles", *words], env=self.env, capture_output=True, text=True)
        self.assertEqual((done.returncode, done.stdout, done.stderr), (0, "", ""))

    def test_once_within_an_hour(self):
        self.begin_hanging()
        self.quiet_for(901)
        self.thread()
        self.session([*HANGS, user("on"), call("b"), result("b")])
        self.lead()  # It helped.
        said = self.quiet_for(901)
        self.assertNotIn("run.interrupt lead", said)
        self.assertNotIn("thread send", said)
        self.warned(said)

    def test_after_an_hour_it_may_be_started_again(self):
        self.begin_hanging()
        self.quiet_for(901)
        self.thread()
        self.session([*HANGS, user("on"), call("b"), result("b")])
        self.lead()
        note = next((self.repo.parent / ".local/state/agent-harness/leads").glob("*.json"))
        kept = json.loads(note.read_text())
        kept["restart"]["at"] -= 3700
        note.write_text(json.dumps(kept))
        self.assertIn("thread send lead", self.quiet_for(901))

    def test_a_restart_that_fails_is_told_at_once(self):
        self.begin_hanging()
        self.write(".t3/nosend", "", self.repo.parent)
        said = self.quiet_for(901)
        self.assertIn("socket run.interrupt lead r1", said)
        self.warned(said)
        self.assertIn("could not start it again", self.said())

    def test_two_looks_at_once_restart_once(self):
        self.begin_hanging()
        self.look()
        env = {**self.env, "AGENT_TEST_LATER": "901"}
        both = [subprocess.Popen([AGENT, "__watch"], env=env) for _ in range(2)]
        for each in both:
            each.wait()
        self.assertEqual(self.logged().count("thread send lead"), 1)

    def test_a_turn_that_ended_with_work_left_is_only_sent_a_message(self):
        self.thread(status="completed", activeRunId=None)
        self.session(ENDED)
        self.lead()
        self.assertEqual(self.acts(self.quiet_for(1799)), [])  # Its wake-up comes every 20 minutes.
        self.assertEqual(self.acts(self.look(1801)), ["thread send lead From the harness: your turn ended 30 minutes ago, and there is work that only you can do. Run `agent task` and go on."])

    def test_what_is_not_stuck(self):
        over = {"type": "queue-operation", "operation": "enqueue", "content": "<task-notification>\n<tool-use-id>a</tool-use-id>\n</task-notification>"}
        idle = {"status": "completed", "activeRunId": None}
        background = [user("go"), call("a", run_in_background=True), result("a", backgroundTaskId="b1")]
        cases = {
            "a command runs": ([user("go"), call("a")], {}),
            "one runs beside the turn": (background, {}),
            "a subagent runs": ([user("go"), call("a", "Agent"), result("a", isAsync=True)], {}),
            "it ended, and one beside it wakes it": ([*background, END], idle),
            "a question waits for the user": (HANGS, {"pendingRequestCount": 1}),
            "the user stopped it": ([*HANGS, user([{"type": "text", "text": "[Request interrupted by user]"}])], idle),
            "the user put it away": (HANGS, {"settled": True}),
            "it is archived": (HANGS, {"archived": True}),
        }
        self.thread()
        self.session(HANGS)
        self.lead()
        for name, (entries, thread) in cases.items():
            with self.subTest(name):
                self.session(entries)
                self.thread(**thread)
                self.assertEqual(self.acts(self.quiet_for(2000)), [])
        with self.subTest("what ran beside it is over"):
            self.session([*background, over])
            self.thread()
            self.assertIn("thread send lead", self.quiet_for(901))

    def test_a_paused_project_and_an_empty_list_are_not_stuck(self):
        self.begin_hanging()
        self.task("pause", "stop for now")
        self.assertEqual(self.acts(self.quiet_for(2000)), [])
        self.task("resume")
        self.task("drop", "1", "never mind")
        self.session(ENDED)
        self.thread(status="completed", activeRunId=None)
        self.assertEqual(self.acts(self.quiet_for(2000)), [])

    def test_an_ended_turn_while_workers_work_is_not_stuck(self):
        self.thread(status="completed", activeRunId=None)
        self.session(ENDED)
        self.lead()
        self.task("start", "1", who="w1")
        self.assertEqual(self.acts(self.quiet_for(2000)), [])

    def test_a_fresh_context_is_no_stuck_lead(self):
        self.thread()
        self.session(ENDED)
        self.lead()
        self.assertEqual(self.acts(self.quiet_for(5000)), [])  # The new session already runs in the thread.
        self.write(".claude/projects/p/fresh-session.jsonl", json.dumps(user("go")) + "\n" + json.dumps(call("a")) + "\n", self.repo.parent)
        env = {**self.env, "T3CODE_THREAD_ID": "lead", "CLAUDE_CODE_SESSION_ID": "fresh-session"}
        subprocess.run([AGENT, "task"], cwd=self.repo, env=env, capture_output=True, check=True)
        note = next((self.repo.parent / ".local/state/agent-harness/leads").glob("*.json"))
        self.assertTrue(json.loads(note.read_text())["file"].endswith("fresh-session.jsonl"))
        self.assertEqual(self.acts(self.quiet_for(5000)), [])

    def test_a_daemon_that_started_just_now_counts_from_its_start(self):
        self.begin_hanging()
        self.look()
        # Another parent is another daemon.
        self.assertEqual(self.acts(self.look(5000, run=("sh", "-c", '"$0" "$@"; exit $?'))), [])

    def test_a_lead_outside_t3_is_told_on_top(self):
        self.session(ENDED)
        self.lead(thread=None)
        self.assertEqual(self.acts(self.quiet_for(1801)), [])
        said = self.task()
        self.assertLess(said.index("LEAD STUCK: app"), 300)
        for part in ("send it anything", '"agent task"'):
            self.assertIn(part, said)
        self.assertNotIn("LEAD STUCK", self.lead(thread=None))  # It is back.
        self.assertNotIn("LEAD STUCK", self.task())

    def test_an_app_that_was_closed_is_not_stuck(self):
        self.session(ENDED)
        self.lead(thread=None, run=(sys.executable, "-c", "import subprocess, sys; sys.exit(subprocess.run(sys.argv[1:]).returncode)"))
        self.quiet_for(5000)
        self.assertNotIn("LEAD STUCK", self.task())

    def test_a_lead_that_is_not_known_says_nothing(self):
        self.lead(thread=None, app=None)
        self.quiet_for(5000)
        self.assertNotIn("LEAD STUCK", self.task())

    def test_an_app_without_a_session_file_only_when_its_turn_has_ended(self):
        self.thread()
        self.lead(app=None)
        self.assertEqual(self.acts(self.quiet_for(5000)), [])  # A long call looks the same.
        self.thread(status="completed", activeRunId=None)
        self.assertIn("thread send lead", self.quiet_for(1801))

    def daemons(self):
        """The daemons of this test."""
        mark, found = os.fsencode(self.repo.parent / "cache/agent-harness"), []
        for entry in Path("/proc").glob("[0-9]*"):
            try:
                if (entry / "cmdline").read_bytes().split(b"\0")[1:3] == [b"__daemon", mark]:
                    found.append(int(entry.name))
            except OSError:
                pass
        return found

    def test_the_daemon_looks_by_itself(self):
        for old in self.daemons():
            os.kill(old, signal.SIGKILL)
        self.until(lambda: not self.daemons())
        self.env["AGENT_TEST_EVERY"] = "1"
        subprocess.run([AGENT, "find", "nothing_at_all"], cwd=self.repo, env=self.env, capture_output=True)  # It starts one.
        [daemon] = self.daemons()
        self.addCleanup(os.kill, daemon, signal.SIGKILL)
        self.begin_hanging()
        note = next((self.repo.parent / ".local/state/agent-harness/leads").glob("*.json"))
        self.until(lambda: "seen" in json.loads(note.read_text()))
        self.assertTrue(json.loads(note.read_text())["seen"]["daemon"].startswith(f"{daemon} "))

    def test_codex_is_read_from_its_own_file(self):
        self.thread()
        hangs = [codex("task_started"), item("function_call", "a", name="exec_command"), item("function_call_output", "a", output="Process exited with code 0")]
        self.rollout(hangs)
        self.lead(app="CODEX_THREAD_ID")
        for entries in ([*hangs, item("function_call", "b", name="exec_command"), item("function_call_output", "b", output="Process running with session ID 4")],
                        [*hangs, item("function_call", "b", name="wait")],
                        [*hangs, codex("turn_aborted", reason="interrupted")]):
            self.rollout(entries)
            self.assertEqual(self.acts(self.quiet_for(2000)), [])
        self.rollout(hangs)
        self.assertIn("socket run.interrupt lead r1", self.quiet_for(901))


class WarningThread(WithT3):
    """All that is wrong with the harness is told by the harness itself, in one thread of its own."""

    def setUp(self):
        super().setUp()
        self.env = {name: value for name, value in self.env.items() if name not in ("AGENT_ID",)}
        self.env["DISPLAY"] = ":0"
        with_walls(self)
        self.state = self.repo.parent / ".local/state/agent-harness/problems.json"
        file = self.t3 / "threads.json"
        found = json.loads(file.read_text())
        found["lead"] = {"createdBy": "user", "title": "Lead", "settled": False, "archived": False, "status": "running", "pendingRequestCount": 0,
                         "projectId": "p1", "providerInstanceId": "codex", "model": "m1"}
        found["theirs"] = dict(found["lead"], title="Somebody's work")
        file.write_text(json.dumps(found))

    def codex_hook(self, trusted):
        home = self.repo.parent
        hooks = home / ".codex/hooks.json"
        self.write(".codex/auth.json", "{}", home)
        self.write(".codex/hooks.json", json.dumps({"hooks": {"PreToolUse": [{"hooks": [{"command": "agent harness guard"}]}]}}), home)
        self.write(".codex/config.toml", f'[hooks.state."{hooks}:pre_tool_use:0:0"]\ntrusted_hash = "x"\n' if trusted else "", home)

    def screen(self):
        """The lead's screen, and then what the harness did about it in T3."""
        (self.t3 / "log").unlink(missing_ok=True)
        said = self.task(who="lead")
        done = subprocess.run([AGENT, "__titles", "warn", "lead"], env=self.env, capture_output=True, text=True)
        self.assertEqual((done.returncode, done.stdout, done.stderr), (0, "", ""))
        return said, [line for line in self.logged().splitlines() if line.startswith(("socket", "thread settle", "thread unsettle"))]

    def test_the_harness_opens_names_and_settles_its_one_thread(self):
        # An id from before, which the harness did not open.
        self.state.write_text('{"told": {"walls": ""}, "thread": "theirs", "title": "old"}')
        self.codex_hook(trusted=False)
        said, done = self.screen()
        for part in ("Something is wrong", "agent task reported", "t3_thread"):
            self.assertNotIn(part, said)
        key = done[0].split()[2]
        self.assertEqual(done, [f"socket thread.create {key} ⚠️ HARNESS BROKEN: Codex not guarded", f"socket message.dispatch {key} defer_start", f"socket run.interrupt {key} held"])
        self.assertNotIn("theirs", self.logged() + self.state.read_text())
        self.assertIn("type /hooks", (self.t3 / "said").read_text())
        self.assertEqual(self.screen()[1], [])  # Told once.

        self.write(".claude.json", "{}", self.repo.parent)  # A second one: the same thread.
        done = self.screen()[1]
        self.assertEqual(done, [f"socket message.dispatch {key} defer_start", f"socket run.interrupt {key} held", f"socket thread.metadata.update {key} ⚠️ HARNESS BROKEN (2): Claude, Codex"])

        (self.repo.parent / ".claude.json").unlink()
        self.codex_hook(trusted=True)
        self.assertEqual(self.screen()[1], [f"thread settle {key}"])
        self.assertEqual(self.screen()[1], [])

        self.codex_hook(trusted=False)  # It comes back, in the same thread.
        done = self.screen()[1]
        self.assertEqual(done[0], f"thread unsettle {key}")
        self.assertIn(f"socket message.dispatch {key} defer_start", done)

    def test_crashes_send_one_message_a_day(self):
        self.codex_hook(trusted=False)
        self.screen()
        state = json.loads(self.state.read_text())
        newest = (ROOT / "bin/agent").stat().st_mtime_ns
        state["crashes"] = {"crash-1": {"run": "agent task", "lines": ["x"], "at": "now", "times": 1, "version": f"{ROOT} {newest}"}}
        for sent, told in ((time.time(), False), (time.time() - 25 * 3600, True)):
            state["sent"] = sent
            self.state.write_text(json.dumps(state))
            (self.t3 / "said").unlink(missing_ok=True)
            self.screen()
            said = (self.t3 / "said").read_text() if (self.t3 / "said").exists() else ""
            self.assertEqual("The harness crashed" in said, told)

    def test_a_thread_that_is_gone_is_opened_anew(self):
        self.codex_hook(trusted=False)
        first = self.screen()[1][0].split()[2]
        file = self.t3 / "threads.json"
        found = json.loads(file.read_text())
        del found[first]
        file.write_text(json.dumps(found))
        self.write(".claude.json", "{}", self.repo.parent)
        done = self.screen()[1]
        self.assertIn("socket thread.create", done[0])
        self.assertNotIn(first, " ".join(done))
