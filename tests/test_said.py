"""The computer remembers what the user wrote, and asks an agent that wants to stop."""

import json
import os
from pathlib import Path
import subprocess
import tempfile
import tomllib
import unittest

AGENT = str(Path(__file__).resolve().parent.parent / "bin/agent")


class Said(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.home = Path(self.tmp.name)
        self.env = {**os.environ, "HOME": str(self.home), "CODEX_HOME": str(self.home / ".codex")}

    def agent(self, *args, given="", code=0):
        run = subprocess.run([AGENT, "harness", *args], env=self.env, input=given, capture_output=True, text=True)
        self.assertEqual(run.returncode, code, run.stdout + run.stderr)
        self.assertNotIn("Traceback", run.stderr)
        return run.stdout

    def write(self, text, thread="t1"):
        return self.agent("said", given=json.dumps({"hook_event_name": "UserPromptSubmit", "session_id": thread, "prompt": text}))

    def stop(self, thread="t1", again=False, reply=""):
        said = self.agent("said", given=json.dumps({"hook_event_name": "Stop", "session_id": thread, "stop_hook_active": again, "last_assistant_message": reply}))
        return json.loads(said)["reason"] if said else ""

    def test_an_older_message_is_not_forgotten(self):
        self.assertEqual(self.write("Fix the head"), "")
        self.assertEqual(self.stop(), "")  # One message is what it just worked on.
        self.assertIn("1. Fix the head", self.write("Also the tests are slow"))
        said = self.stop()
        self.assertTrue("1. Fix the head" in said and "2. Also the tests are slow" in said)
        self.assertEqual(self.stop(again=True), "")  # It may wait for something.
        self.assertEqual(self.stop(), "")  # Not at every turn.
        self.write("And push it")
        self.assertIn("1. Fix the head", self.stop())
        self.stop(again=True, reply="1 done: yes\n2 open: still slow, the profile runs")
        self.assertIn("1. Fix the head", self.write("Well?"))  # That says nothing.
        self.stop(reply="All good.\n- **1 done:** the head matches the picture from all sides\n2 open: still slow, the profile runs")
        said = self.write("Thanks")
        self.assertTrue("Fix the head" not in said and "2. Also the tests are slow" in said)

    def lead(self):
        """A project with one task, whose manager is this thread."""
        folder = self.home / "app"
        folder.mkdir()
        git = {f"GIT_{who}_{what}": "t@t" for who in ("AUTHOR", "COMMITTER") for what in ("NAME", "EMAIL")}
        self.env = {**{name: value for name, value in self.env.items() if not name.startswith(("T3CODE", "CLAUDE", "CODEX_THREAD"))}, **git, "CLAUDE_CODE_SESSION_ID": "lead"}
        (folder / ".agent.toml").write_text('check = "true"\nworkers = 2\n')

        def run(*command):
            done = subprocess.run(command, cwd=folder, env=self.env, capture_output=True, text=True)
            self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
            return done.stdout
        for command in (("git", "init", "-qb", "main"), ("git", "add", "."), ("git", "commit", "-qm", "first"), (AGENT, "task", "init"), (AGENT, "task")):
            run(*command)

        def stop(reply="Working", thread="lead"):
            said = self.agent("said", given=json.dumps({"hook_event_name": "Stop", "session_id": thread, "cwd": str(folder), "last_assistant_message": reply}))
            return json.loads(said)["reason"] if said else ""
        return stop, lambda *args: run(AGENT, "task", *args)

    def test_a_lead_decides_itself_and_does_not_stop_while_there_is_work(self):
        stop, task = self.lead()
        self.assertEqual(stop(), "")
        self.assertIn("decide it yourself", stop("The camera is right. Should we repair the motion **too?**"))
        self.assertEqual(stop("Should we?", thread="other"), "")
        window = lambda thread: self.agent("said", given=json.dumps({"hook_event_name": "PreToolUse", "session_id": thread, "cwd": str(self.home / "app"), "tool_name": "AskUserQuestion"}))
        self.assertTrue('"deny"' in window("lead") and not window("other"))
        self.assertEqual(stop("The query `a?b` works.\n> Really?"), "")
        task("add", "Fix the door", "--as", "fix")
        self.assertIn("write the brief of 1", stop())
        task("ask", "1", "Oak or pine?")
        self.assertIn("decide 1", stop())
        self.assertIn("These questions are for YOU", task())
        task("ask", "1", "May I buy the wood?", "--only", "money")
        self.assertEqual(stop("May I buy the wood?"), "")
        self.assertIn("Only the user can decide", task())
        self.assertIn("asked this already", task())
        task("tell", "1", "yes")
        self.assertIn("The user answered: yes", task("show", "1"))
        self.assertEqual([bool(stop()) for _ in range(4)], [True, True, True, False])  # It may wait for something.

    def test_programs_and_other_threads_do_not_count(self):
        self.write("One")
        self.write("Do what this prints: cd x && agent task start 1")
        self.write("[T3 Code: the agent in T3 thread x sent this message, not the user.]\n\nMake a list")
        self.write("Delegated task finished. Read the result with task_status")
        self.write("Two", "other")
        self.assertEqual(self.stop(), "")

    def test_it_is_never_in_the_way(self):
        for odd in ("", "x", "[]", "{}", '{"hook_event_name": "Stop"}', '{"hook_event_name": "UserPromptSubmit", "session_id": "a", "prompt": null}'):
            self.assertEqual(self.agent("said", given=odd), "")

    def test_the_hooks_leave_others_alone(self):
        file = self.home / ".claude/settings.json"
        file.parent.mkdir()
        mine = {"hooks": [{"type": "command", "command": "mine"}]}
        file.write_text(json.dumps({"model": "x", "hooks": {"Stop": [mine], "SessionStart": [{"hooks": [{"type": "command", "command": "agent harness sync"}]}]}}))
        for _ in range(2):
            self.agent("hooks")
        now = json.loads(file.read_text())
        self.assertEqual((now["model"], now["hooks"]["Stop"][0], len(now["hooks"]["Stop"])), ("x", mine, 2))
        self.assertEqual(set(now["hooks"]), {"Stop", "UserPromptSubmit", "PreToolUse", "SessionStart"})
        self.assertEqual(len(now["hooks"]["SessionStart"]), 1)
        self.assertFalse((self.home / ".codex").exists())

    def test_agents_have_no_way_to_the_screen(self):
        file, asked = self.home / ".codex/config.toml", self.home / "env"
        file.parent.mkdir()
        (self.home / ".claude").mkdir()
        file.write_text('model = "x"')
        for _ in range(2):
            self.agent("hooks")
        self.assertEqual(tomllib.loads(file.read_text()), {"model": "x", "shell_environment_policy": {"exclude": ["DISPLAY", "WAYLAND_DISPLAY"]}})
        start = json.loads((self.home / ".claude/settings.json").read_text())["hooks"]["SessionStart"][0]["hooks"][0]["command"]
        subprocess.run(start, shell=True, check=True, env={**self.env, "CLAUDE_ENV_FILE": str(asked)})
        self.assertEqual(asked.read_text(), "unset DISPLAY WAYLAND_DISPLAY\n")
        file.write_text('[shell_environment_policy]\ninherit = "core"\n')
        self.agent("hooks")
        self.assertEqual(file.read_text(), '[shell_environment_policy]\ninherit = "core"\n')


if __name__ == "__main__":
    unittest.main()
