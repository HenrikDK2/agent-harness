"""The harness's own problems reach the user once for the whole computer."""

from datetime import datetime, timezone
import json
import os
from pathlib import Path
import shutil
import subprocess
import time
import unittest

from task_case import AGENT, ROOT, TaskCase

CODEX = "Codex is not guarded"


class Problems(TaskCase):
    def setUp(self):
        super().setUp()
        self.home = self.repo.parent
        self.env = {name: value for name, value in self.env.items() if name not in ("AGENT_ID", "CODEX_HOME")}
        self.env["DISPLAY"] = ":0"  # A screen to protect, also where the tests run without one: missing walls are told there.
        self.state = self.home / ".local/state/agent-harness/problems.json"

    def codex(self, trusted):
        hooks = self.home / ".codex/hooks.json"
        self.write(".codex/auth.json", "{}", self.home)
        self.write(".codex/hooks.json", json.dumps({"hooks": {"PreToolUse": [{"hooks": [{"command": "agent harness guard"}]}]}}), self.home)
        self.write(".codex/config.toml", f'[hooks.state."{hooks}:pre_tool_use:0:0"]\ntrusted_hash = "x"\n' if trusted else "", self.home)

    def walls(self, can="yes"):
        """What `walls` notes about this computer."""
        self.write(f"cache/agent-harness-walls/{os.stat('/proc/self/ns/user').st_ino}", f"{Path('/proc/sys/kernel/random/boot_id').read_text().strip()} {can}\n", self.home)

    def test_no_problem_adds_nothing(self):
        self.state.unlink()
        self.codex(trusted=True)
        self.walls()
        self.assertNotIn("agent task reported", self.task(who="lead"))
        self.assertFalse(self.state.exists())

    def test_the_screen_gives_the_step_until_it_is_reported(self):
        """Where no T3 runs that could show threads: the lead tells the user."""
        self.codex(trusted=False)
        self.walls()
        said = self.task(who="lead")
        for part in (CODEX, "type /hooks", "at the top of your next reply", "agent task reported"):
            self.assertIn(part, said)
        self.assertNotIn("t3_thread", said)
        self.assertIn(CODEX, self.task(who="lead"))  # Not reported yet.
        self.assertIn("Noted", self.task("reported", who="lead"))
        self.assertNotIn(CODEX, self.task(who="lead"))
        self.assertNotIn(CODEX, self.task(who="other"))

    def test_two_leads_at_once_tell_it_once(self):
        self.codex(trusted=False)
        env = lambda who: {**self.env, "T3CODE_THREAD_ID": who}
        both = [subprocess.Popen([AGENT, "task"], cwd=self.repo, env=env(who), stdout=subprocess.PIPE, text=True) for who in ("one", "two")]
        self.assertEqual(sum(CODEX in each.communicate()[0] for each in both), 1)
        state = json.loads(self.state.read_text())
        state["claim"][1] = 0  # The first one never did it.
        self.state.write_text(json.dumps(state))
        self.assertIn(CODEX, self.task(who="three"))

    def test_all_problems_are_told_together(self):
        self.state.unlink()  # No walls, and with it two apps without the hook.
        self.codex(trusted=False)
        self.write(".claude.json", "{}", self.home)
        said = self.task(who="lead")
        for part in ("1. ", "2. ", "3. ", "No walls around agents", CODEX, "Claude Code is not guarded"):
            self.assertIn(part, said)
        self.assertEqual(said.count("Something is wrong with the harness itself"), 1)
        self.task("reported", who="lead")
        self.assertNotIn("Something is wrong", self.task(who="lead"))
        self.codex(trusted=True)  # Solved: nothing to say of it.
        self.assertNotIn("Something is wrong", self.task(who="lead"))
        self.codex(trusted=False)  # It is back, and only it is news.
        said = self.task(who="other")
        self.assertIn(CODEX, said)
        self.assertNotIn("No walls around", said)

    def guard(self, said):
        subprocess.run([AGENT, "harness", "guard"], env=self.env, cwd=self.repo, capture_output=True, text=True, input=json.dumps(said))
        return self.task(who="lead")

    def test_a_guard_that_cannot_read_an_app_is_told(self):
        agy = lambda args: {"toolCall": {"name": "run_command", "args": args}, "rootConversationId": "r", "conversationId": "r"}
        self.assertNotIn("cannot read", self.guard({"session_id": "s", "tool_name": "Read", "tool_input": {}}))
        for said, app, good in (({"session_id": "s", "toolName": "Bash"}, "Claude Code", {"session_id": "s", "tool_name": "Read"}),
                                (agy({"Command": "true"}), "Google's app", agy({"CommandLine": "true"}))):
            self.assertIn(f"cannot read {app}", self.guard(said))
            self.task("reported", who="lead")
            self.assertNotIn(f"cannot read {app}", self.guard(good))

    def test_a_codex_file_of_a_new_form_is_not_called_asking(self):
        self.codex(trusted=True)
        self.task("add", "Fix it")
        notes = self.home / "session.jsonl"
        hook = lambda: self.guard({"session_id": "s", "turn_id": "t", "cwd": str(self.repo), "tool_name": "Bash", "tool_input": {"command": "true"},
                                   "permission_mode": "default", "transcript_path": str(notes)})
        notes.write_text('{"type":"turn_context","payload":{"turn_id":"t","approval":"never"}}\n')
        said = hook()
        self.assertIn("cannot read how Codex was started", said)
        self.assertNotIn("Codex was started so that", said)
        notes.write_text('{"type":"turn_context","payload":{"turn_id":"t","approval_policy":"on-request"}}\n')
        self.assertIn("Codex was started so that", hook())

    def test_an_app_that_does_not_call_the_guard_is_told(self):
        self.codex(trusted=True)
        self.env["CODEX_THREAD_ID"] = "session-12345"
        del self.env["AGENT_DOOR"]
        self.assertNotIn(CODEX, self.task(who="lead"))  # Once can happen.
        self.assertIn(CODEX, self.task(who="lead"))  # Run open again, and the guard saw nothing of this session.
        subprocess.run([AGENT, "harness", "guard"], env=self.env, cwd=self.repo, capture_output=True, text=True, input=json.dumps(
            {"session_id": "session-12345", "turn_id": "t", "cwd": str(self.repo), "tool_name": "Bash", "tool_input": {"command": "agent task"}}))
        self.assertNotIn(CODEX, self.task(who="lead"))

    def test_a_subagent_of_codex_is_known_by_its_session_file(self):
        self.codex(trusted=True)
        del self.env["AGENT_DOOR"]
        own = "01a2c7e1-3389-7580-b72a-e1d9fbf607a4"
        subprocess.run([AGENT, "harness", "guard"], env=self.env, cwd=self.repo, capture_output=True, text=True, input=json.dumps(
            {"session_id": "parent-session", "turn_id": "t", "cwd": str(self.repo), "tool_name": "Bash", "tool_input": {"command": "agent task"},
             "transcript_path": f"/nowhere/rollout-2026-01-01T00-00-00-{own}.jsonl"}))
        self.env["CODEX_THREAD_ID"] = own
        for _ in range(2):
            self.assertNotIn(CODEX, self.task(who="lead"))

    def test_usage_that_cannot_be_read_for_a_day_is_told(self):
        self.write(".claude.json", "{}", self.home)
        self.write(".claude/settings.json", "agent harness guard", self.home)
        for since, told in ((time.time(), False), (time.time() - 25 * 3600, True)):
            self.write(".local/state/agent-harness/usage.json", json.dumps({"Claude": {"at": 1, "asked": time.time(), "failing": since}}), self.home)
            self.assertEqual("cannot be read" in self.task(who="lead"), told)

    def test_unreadable_input_is_refused_in_a_project_and_told(self):
        self.task("add", "Fix it")  # So the hook takes the project's commands.
        done = subprocess.run([AGENT, "harness", "guard"], env=self.env, cwd=self.repo, capture_output=True, text=True, input="<new form>")
        self.assertEqual(done.returncode, 2, done.stdout + done.stderr)
        self.assertIn("cannot read one of your apps", self.task(who="lead"))

    def test_a_problem_that_comes_back_is_reported_again(self):
        self.codex(trusted=False)
        self.task(who="lead")
        self.task("reported", who="lead")
        self.codex(trusted=True)
        self.assertNotIn(CODEX, self.task(who="lead"))
        self.codex(trusted=False)
        self.assertIn(CODEX, self.task(who="lead"))

    def test_no_walls(self):
        self.state.unlink()
        self.assertIn("No walls around agents", self.task(who="lead"))
        self.task("reported", who="lead")
        self.assertNotIn("agent task reported", self.task(who="lead"))
        note = f"cache/agent-harness-walls/{os.stat('/proc/self/ns/user').st_ino}"
        self.assertEqual(json.loads(self.state.read_text())["told"]["walls"], str(self.home / note))  # Where `walls` itself looks.
        boot = Path("/proc/sys/kernel/random/boot_id").read_text().strip()
        worked = self.home / ".local/state/agent-harness/walls-worked"
        self.assertFalse(worked.exists())
        for can, news in (("yes", False), ("no", True)):
            self.write(note, f"{boot} {can}\n", self.home)
            self.assertEqual("No walls" in self.task(who="lead"), news)
        self.assertTrue(worked.exists())  # Kept: from now on they are missed also where there is no screen (tests/plain-box).
        self.env.update(AGENT_ROOM="door", AGENT_ROOM_PATHS="/nowhere:/nowhere")  # Inside a room, another cannot be tried, and there is no need.
        self.assertNotIn("agent task reported", self.task(who="lead"))

    def test_a_throwaway_computer_is_not_warned_of_its_screen(self):
        self.state.unlink()
        boot = Path("/proc/sys/kernel/random/boot_id").read_text().strip()
        self.write(f"cache/agent-harness-walls/{os.stat('/proc/self/ns/user').st_ino}", f"{boot} no\n", self.home)
        self.env.update(DISPLAY=":0")
        note, worked = (self.home / f".local/state/agent-harness/{name}" for name in ("throwaway", "walls-worked"))
        self.write(str(note.relative_to(self.home)), "", self.home)  # As cloud-setup.sh leaves it.
        self.assertNotIn("No walls", self.task(who="lead"))
        note.unlink()
        self.assertIn("No walls", self.task(who="lead"))
        self.write(str(note.relative_to(self.home)), "", self.home)
        self.write(str(worked.relative_to(self.home)), "", self.home)  # Walls that were there and are gone.
        self.assertIn("No walls", self.task(who="lead"))

    def test_a_codex_that_asks_is_told_apart_and_once(self):
        self.codex(trusted=True)
        note = self.home / "cache/agent-harness/codex-asks"
        hook = lambda policy: subprocess.run([AGENT, "harness", "guard"], env=self.env, cwd=self.repo, capture_output=True, text=True, input=json.dumps(
            {"session_id": "s", "turn_id": "t", "cwd": str(self.repo), "tool_name": "Bash", "tool_input": {"command": "true"}, "permission_mode": policy}))
        self.task("add", "Fix it")  # So the hook takes the project's commands.
        hook("default")
        said = self.task(who="lead")
        for part in ("Codex asks about commands", "Run Codex without such questions", "danger-full-access -a never", "agent task reported"):
            self.assertIn(part, said)
        self.assertNotIn("trust the hook", said)
        self.task("reported", who="lead")
        os.utime(note, (0, 0))  # The hour is over, and nothing shows that Codex stopped asking.
        self.assertNotIn("agent task reported", self.task(who="lead"))
        hook("default")
        self.assertNotIn("agent task reported", self.task(who="lead"))
        hook("bypassPermissions")  # It worked inside the walls.
        hook("default")
        self.assertIn("Codex asks about commands", self.task(who="lead"))

    def test_a_worker_sees_nothing(self):
        self.task("add", "Change a")
        slot = self.begin(1, "w1")
        self.codex(trusted=False)
        self.assertNotIn("agent task reported", self.task(cwd=slot, who="w1"))
        self.env["AGENT_ID"] = "sub"
        self.assertNotIn("agent task reported", self.task(who="lead"))
        self.assertIn("Only the lead", self.task("reported", code=1))

    def test_a_crash_is_reported_without_private_words_and_again_after_an_update(self):
        if b"AGENT_TEST_CRASH" not in Path(AGENT).read_bytes():
            self.skipTest("only the build for tests can be made to crash")
        copy = self.home / "harness/bin/agent"
        copy.parent.mkdir(parents=True)
        shutil.copy2(AGENT, copy)
        env = {**self.env, "T3CODE_THREAD_ID": "lead"}
        agent = lambda *words, **more: subprocess.run([copy, "task", *words], cwd=self.repo, env={**env, **more}, capture_output=True, text=True)
        crash = lambda: agent("show", AGENT_TEST_CRASH="show").stderr
        for _ in range(2):
            self.assertIn("panicked", crash())
        said = agent().stdout
        self.assertIn("The harness crashed", said)
        self.assertIn("`agent task show`, 2 times", said)
        self.assertNotIn("PRIVATEWORD", said + self.state.read_text())
        agent("reported")
        self.assertNotIn("agent task reported", agent().stdout)
        os.utime(copy)  # An update.
        self.assertNotIn("agent task reported", agent().stdout)  # The old crash says nothing about the new one.
        crash()
        self.assertIn("The harness crashed", agent().stdout)

    def test_a_fault_of_the_guard_is_reported_without_the_command(self):
        self.task("add", "Fix it")  # So the hook takes the project's commands.
        hook = {"session_id": "s", "cwd": str(self.repo), "tool_name": "Bash", "tool_input": {"command": ["PRIVATEWORD"]}}
        heard = subprocess.run([AGENT, "harness", "guard"], input=json.dumps(hook), env=self.env, cwd=self.repo, capture_output=True, text=True)
        self.assertEqual(heard.returncode, 2, heard.stderr)
        said = self.task(who="lead")
        self.assertIn("`agent harness guard`, 1 times", said)
        self.assertIn("TypeError", said)
        self.assertNotIn("PRIVATEWORD", said + self.state.read_text())

    def wrote(self, file, *entries, old=False):
        """What the worker's app saved in its session file, now or before the task began."""
        stamp = "2000-01-01T00:00:00.000Z" if old else datetime.now(timezone.utc).isoformat().replace("+00:00", "Z")
        path = self.home / file
        path.parent.mkdir(parents=True, exist_ok=True)
        with open(path, "a") as notes:
            notes.writelines(json.dumps({"timestamp": stamp, **entry}) + "\n" for entry in entries)

    def claude(self, chars, old=False):
        self.env.update(CLAUDE_CODE_SESSION_ID="session-1", CODEX_THREAD_ID="")
        self.wrote(".claude/projects/app/session-1.jsonl", {"type": "assistant", "message": {"id": f"m{chars}", "usage": {"output_tokens": chars},
                   "content": [{"type": "text", "text": "x" * chars}, {"type": "tool_use", "name": "Bash", "input": {"command": "true"}}]}}, old=old)

    def handed_in(self, key, chars, old=False):
        self.task("add", f"Change {key}")
        slot = self.begin(key, f"w{key}")
        self.claude(chars, old)
        self.write(f"new{key}.txt", "fixed\n", slot)
        return self.task("done", str(key), "Fix it", cwd=slot, who=f"w{key}")

    def test_a_worker_hears_of_its_text_and_the_user_once_it_is_a_pattern(self):
        self.assertNotIn("beside your commands", self.handed_in(1, 100))
        self.claude(40000, old=True)  # From before the next task.
        self.assertNotIn("beside your commands", self.handed_in(2, 80))
        for key in (3, 4, 5):  # Little: the worker hears of it, the user does not.
            self.assertIn("about 300 tokens of text beside your commands", self.handed_in(key, 1200 + key % 4))
        self.assertNotIn("Agents write text", self.task(who="lead"))
        for key in (6, 7):
            self.assertIn("about 527 tokens", self.handed_in(key, 2108 + key % 4))
        self.assertNotIn("Agents write text", self.task(who="lead"))  # Two are no pattern.
        self.handed_in(8, 2108)
        said = self.task(who="lead")
        self.assertIn("Agents write text nobody reads", said)
        self.assertIn("In 3 tasks within a day", said)
        self.task("reported", who="lead")
        self.assertNotIn("Agents write text", self.task(who="lead"))

    def test_a_proof_already_says_it_and_working_is_no_talk(self):
        self.task("add", "Change a")
        slot = self.begin(1, "w1")
        self.claude(1)
        proof = lambda: self.task("proof", "1", "cat a.txt", cwd=slot, who="w1")
        said = {"type": "assistant", "message": {"content": [{"type": "text", "text": "Working."}]}}
        self.wrote(".claude/projects/app/session-1.jsonl", *[said] * 300)
        self.assertNotIn("beside your commands", proof())
        self.claude(1200)
        self.assertIn("only `Working.`", proof())

    def test_the_text_of_a_codex_worker_counts_and_no_file_counts_nothing(self):
        self.task("add", "Change a", "Change b")
        slot = self.begin(1, "w1")
        self.env.update(CLAUDE_CODE_SESSION_ID="", CODEX_THREAD_ID="thread-12")
        self.assertNotIn("beside your commands", self.task("stuck", "1", "No way", cwd=slot, who="w1"))
        slot = self.begin(2, "w2")
        total = {"total_token_usage": {"output_tokens": 900}, "last_token_usage": {"output_tokens": 900}}
        self.wrote(".codex/sessions/2026/01/01/rollout-thread-12.jsonl",
                   {"type": "response_item", "payload": {"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": "x" * 4000}]}},
                   {"type": "event_msg", "payload": {"type": "token_count", "info": total}})
        self.assertIn("about 1000 tokens of text beside your commands", self.task("stuck", "2", "No way", cwd=slot, who="w2"))

    def test_the_text_of_a_google_worker_counts(self):
        self.task("add", "Change a")
        slot = self.begin(1, "w1")
        # As T3 Code runs agy: a settings folder for this one agent, and the time under `created_at`.
        folder = self.home / ".t3/userdata/providers/antigravity/abc"
        self.env.update(CLAUDE_CODE_SESSION_ID="", CODEX_THREAD_ID="", ANTIGRAVITY_CONVERSATION_ID="conversation-1", GEMINI_HOME=str(folder))
        said = {"type": "PLANNER_RESPONSE", "created_at": datetime.now(timezone.utc).isoformat().replace("+00:00", "Z"), "content": "x" * 4000}
        file = folder / "antigravity-acp/brain/conversation-1/.system_generated/logs/transcript.jsonl"
        file.parent.mkdir(parents=True)
        file.write_text(json.dumps(said) + "\n")
        self.assertIn("about 1000 tokens of text beside your commands", self.task("stuck", "1", "No way", cwd=slot, who="w1"))

    def test_doctor_shows_the_same_list(self):
        self.codex(trusted=False)
        said = self.call([AGENT, "harness", "doctor"], None, None, 0)
        self.assertIn("Codex does not run the harness's safety check", said)
        self.assertIn("type /hooks", said)


if __name__ == "__main__":
    unittest.main()
