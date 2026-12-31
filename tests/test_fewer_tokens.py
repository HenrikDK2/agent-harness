"""Fewer tokens in every session: lookups that come one by one, what is told after a conversation was shortened, and
Codex's web tool under the scout rule."""
import json
import os
import subprocess
import time
import unittest

from task_case import AGENT, TaskCase
from test_providers import PROVIDERS, Each

WORD = "Lookups that do not need each other go together"
SHORTENED = "The conversation was shortened."


def said(out):
    """The hook's answer, where it gave one."""
    return json.loads(out) if out.strip().startswith("{") else {}


class Lookups(unittest.TestCase):
    setUp, write, guard = Each.setUp, Each.write, Each.guard

    def later(self):
        for note in (self.home / "cache").rglob("batch/*"):
            os.utime(note, (time.time() - 5,) * 2)

    def invocation(self, **more):
        hook = {"invocationNum": 1, "conversationId": "c", "cwd": str(self.home), **more}
        done = subprocess.run([AGENT, "harness", "guard"], input=json.dumps(hook), env=self.env, cwd=self.home, capture_output=True, text=True, timeout=30)
        return said(done.stdout)

    def heard(self, app, command, tool="Bash", later=True):
        """Whether the agent hears the word with this call: beside the answer, or for Google before its model's next call."""
        if later:
            self.later()
        out = said(self.guard(app, tool, {"command": command} if tool == "Bash" else {"file_path": command}))
        if app != "Google":
            beside = out.get("hookSpecificOutput", {})
            self.assertNotIn("permissionDecision", beside)  # It decides nothing about the call.
            return WORD in beside.get("additionalContext", "")
        self.assertEqual(out, {})
        steps = self.invocation().get("injectSteps", [])
        return any(WORD in step["systemMessage"]["systemMessage"] for step in steps)

    def test_one_by_one_is_told_once(self):
        for app in PROVIDERS:
            with self.subTest(app=app):
                self.heard(app, "true")
                self.assertEqual([self.heard(app, f"agent find {word} src") for word in "abc"], [False, True, False])
                self.assertEqual(self.invocation(), {})
                # Other work ends the stretch.
                self.heard(app, "make -q")
                self.assertEqual([self.heard(app, f"cd x && agent find {word} 2>&1 | head -5") for word in "ab"], [False, True])

    def test_those_who_batch_hear_nothing(self):
        for app in PROVIDERS:
            with self.subTest(app=app):
                self.heard(app, "true")
                both = "agent find a src; agent outline b.rs"
                self.assertEqual([self.heard(app, command) for command in (both, both, "agent find c", both, "agent find d")], [False] * 5)
                self.heard(app, "true")
                # Side by side, and each step a closer look at what the one before found.
                self.assertEqual([self.heard(app, f"agent find {word}", later=False) for word in "abc"], [False] * 3)
                self.heard(app, "true")
                self.assertEqual([self.heard(app, command) for command in ("agent files src", "agent find a", "agent outline a.rs", "agent read a.rs:1-9")], [False] * 4)


class Web(unittest.TestCase):
    setUp, write, guard, later = Each.setUp, Each.write, Each.guard, Each.later
    TOOLS = {"Claude": ("WebSearch", {"query": "q"}), "Codex": ("webrun", {"search_query": [{"q": "a"}, {"q": "b"}], "response_length": "short"}), "Google": ("search_web", {"query": "q"})}

    def searches(self, app, times, tool=None, **more):
        name, given = self.TOOLS[app]
        out = []
        for _ in range(times):
            self.later()
            out.append("scout" in self.guard(app, tool or name, given, **more))
        return out

    def test_a_search_is_a_round_of_looking(self):
        for app in PROVIDERS:
            with self.subTest(app=app):
                for note in (self.home / "cache").rglob("looks/*"):
                    note.unlink()
                self.assertEqual(self.searches(app, 7), [False] * 6 + [True])

    def test_each_name_of_codex_and_who_may_search(self):
        for tool in ("web__run", "web.run"):
            for note in (self.home / "cache").rglob("looks/*"):
                note.unlink()
            self.assertEqual(self.searches("Codex", 7, tool=tool), [False] * 6 + [True])
        self.assertEqual(self.searches("Codex", 9, agent="scout"), [False] * 9)
        self.assertEqual(self.searches("Codex", 9, agent="worker"), [False] * 9)
        seen = subprocess.run([AGENT, "usage", "rounds"], env=self.env, cwd=self.home, capture_output=True, text=True, timeout=30).stdout
        self.assertIn("Codex's web tool that its hook has seen: 32", seen)


class Shortened(TaskCase):
    def guard(self, given, who=None):
        env = {**{name: value for name, value in self.env.items() if name != "CLAUDE_PROJECT_DIR"}, **({"T3CODE_THREAD_ID": who} if who else {})}
        done = subprocess.run([AGENT, "harness", "guard"], input=json.dumps(given), env=env, cwd=self.repo, capture_output=True, text=True, timeout=30)
        self.assertEqual(done.returncode, 0, done.stderr)
        return done.stdout

    def anew(self, who, source="compact", cwd=None):
        hook = {"hook_event_name": "SessionStart", "source": source, "session_id": "s", "cwd": str(cwd or self.repo)}
        return said(self.guard(hook, who)).get("hookSpecificOutput", {}).get("additionalContext", "")

    def copy(self, key):
        return next((self.repo.parent / "cache/agent-harness").glob(f"app-*/{self.book()['tasks'][key - 1]['slot']}"))

    def work(self):
        self.task(who="lead")  # The list on the screen says who leads.
        self.task("add", "make a.txt say two " + "and much more of it " * 200, who="lead")
        self.task("start", "1", who="hand")

    def test_claude_and_codex_hear_who_they_are(self):
        self.work()
        for who, cwd in (("hand", self.repo), (None, self.copy(1))):
            text = self.anew(who, cwd=cwd)
            self.assertIn("You are the worker of task 1.", text)
            for part in (SHORTENED, str(self.copy(1)), "make a.txt say two", "agent task proof 1", "agent task done 1", "agent task"):
                self.assertIn(part, text)
            self.assertLess(len(text), 1500)
        self.assertEqual(self.anew("lead"), f"{SHORTENED} You lead this project's tasks: `agent task` shows their state.")
        self.assertEqual(self.anew("someone"), "")
        for source in ("startup", "resume", "clear"):
            self.assertEqual(self.anew("hand", source=source), "")

    def test_google_hears_it_after_its_checkpoint(self):
        self.work()
        transcript = self.repo.parent / "transcript.jsonl"
        transcript.write_text('{"step_index":1,"type":"PLANNER_RESPONSE","content":"a \\"type\\":\\"CHECKPOINT\\" said"}\n')
        hook = {"invocationNum": 3, "conversationId": "c", "cwd": str(self.repo), "transcriptPath": str(transcript)}
        self.assertEqual(said(self.guard(hook, "hand")), {})
        for step in (7, 90):
            with transcript.open("a") as file:
                file.write(f'{{"step_index":{step},"source":"SYSTEM","type":"CHECKPOINT","status":"DONE","content":"Resuming"}}\n')
            [told] = said(self.guard(hook, "hand"))["injectSteps"]
            self.assertIn("You are the worker of task 1.", told["systemMessage"]["systemMessage"])
            self.assertEqual(said(self.guard(hook, "hand")), {})

    def test_in_a_project_the_word_goes_with_the_wrapped_command(self):
        for note in (self.repo.parent / "cache/agent-harness-walls").glob("[0-9]*"):
            note.unlink()  # Here the commands go into the room.
        self.env = {name: value for name, value in self.env.items() if not name.startswith(("AGENT_", "CLAUDE", "CODEX", "T3CODE"))}
        self.task("add", "Fix it")
        for app in ("Claude", "Codex"):
            hook = {"session_id": app, "cwd": str(self.repo), "tool_name": "Bash", "tool_input": {"command": "agent find a"}}
            answers = []
            for _ in range(2):
                for note in (self.repo.parent / "cache").rglob("batch/*"):
                    os.utime(note, (time.time() - 5,) * 2)
                answers.append(said(self.guard({**hook, **({"turn_id": "t"} if app == "Codex" else {})})).get("hookSpecificOutput", {}))
            self.assertEqual([WORD in each.get("additionalContext", "") for each in answers], [False, True])
            self.assertIn("agent find a", answers[1]["updatedInput"]["command"])


if __name__ == "__main__":
    unittest.main()
