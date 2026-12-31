"""Fewer tokens in every session: what is told after a conversation was shortened, and Codex's web tool under the
scout rule."""
import json
import subprocess
import unittest

from task_case import AGENT, TaskCase
from test_providers import PROVIDERS, Each

SHORTENED = "The conversation was shortened."


def said(out):
    """The hook's answer, where it gave one."""
    return json.loads(out) if out.strip().startswith("{") else {}


class Web(unittest.TestCase):
    setUp, write, guard, later = Each.setUp, Each.write, Each.guard, Each.later
    TOOLS = {"Claude": ("WebSearch", {"query": "q"}), "Codex": ("webrun", {"search_query": [{"q": "a"}, {"q": "b"}], "response_length": "short"}), "Google": ("search_web", {"query": "q"})}

    PAGES = {"Claude": ("WebFetch", {"url": "https://a.b/c", "prompt": "p"}), "Codex": ("webrun", {"open": [{"ref_id": "https://a.b/c"}], "response_length": "short"}), "Google": ("read_url_content", {"Url": "https://a.b/c"})}

    def searches(self, app, times, tool=None, tools=None, **more):
        name, given = (tools or self.TOOLS)[app]
        out = []
        for _ in range(times):
            self.later()
            out.append("scout" in self.guard(app, tool or name, given, **more))
        return out

    def test_only_a_scout_searches(self):
        for app in PROVIDERS:
            with self.subTest(app=app):
                self.assertEqual(self.searches(app, 3), [True] * 3)

    def test_to_open_a_page_is_a_round_of_looking(self):
        for app in PROVIDERS:
            with self.subTest(app=app):
                for note in (self.home / "cache").rglob("looks/*"):
                    note.unlink()
                self.assertEqual(self.searches(app, 7, tools=self.PAGES), [False] * 6 + [True])

    def test_each_name_of_codex_and_who_may_search(self):
        for tool in ("web__run", "web.run"):
            for note in (self.home / "cache").rglob("looks/*"):
                note.unlink()
            self.assertEqual(self.searches("Codex", 2, tool=tool), [True] * 2)
            self.assertEqual(self.searches("Codex", 7, tool=tool, tools=self.PAGES), [False] * 6 + [True])
        self.assertEqual(self.searches("Codex", 9, agent="scout"), [False] * 9)
        self.assertEqual(self.searches("Codex", 9, agent="worker"), [False] * 9)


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

    def test_claude_hears_who_it_is(self):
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

    def shortened(self, transcript, long=300_000):
        """Codex's line for a shortened conversation, longer than any one look at the end of the file."""
        line = {"timestamp": "2026-12-31T10:00:00.000Z", "ordinal": 7, "type": "compacted", "payload": {"message": "", "replacement_history": ["x" * long]}}
        with transcript.open("a") as file:
            file.write(json.dumps(line, separators=(",", ":")) + "\n")

    def codex_call(self, transcript, who, command="ls", **more):
        hook = {"session_id": "s", "turn_id": "t", "cwd": str(self.repo), "tool_name": "Bash", "tool_input": {"command": command}, "transcript_path": str(transcript), **more}
        return said(self.guard(hook, who)).get("hookSpecificOutput", {})

    def test_codex_hears_it_with_its_next_call(self):
        self.work()
        transcript = self.repo.parent / "rollout.jsonl"
        said_in_it = {"timestamp": "2026-12-31T09:00:00.000Z", "type": "response_item", "payload": {"text": '"type":"compacted","payload":'}}
        transcript.write_text(json.dumps(said_in_it, separators=(",", ":")) + "\n")
        self.assertNotIn("additionalContext", self.codex_call(transcript, "hand"))
        for long in (300_000, 10):
            self.shortened(transcript, long)
            self.assertNotIn("additionalContext", self.codex_call(transcript, "hand", agent_id="a", agent_type="scout"))  # A helper of its own.
            told = self.codex_call(transcript, "hand")
            self.assertIn("You are the worker of task 1.", told["additionalContext"])
            self.assertLess(len(told["additionalContext"]), 1500)
            self.assertNotIn("additionalContext", self.codex_call(transcript, "hand"))

    def test_codex_hears_it_with_the_wrapped_command(self):
        for note in (self.repo.parent / "cache/agent-harness-walls").glob("[0-9]*"):
            note.unlink()  # Here the commands go into the room.
        self.env = {name: value for name, value in self.env.items() if not name.startswith(("AGENT_", "CLAUDE", "CODEX", "T3CODE"))}
        self.task("add", "Fix it")
        self.task(who="lead")
        transcript = self.repo.parent / "rollout.jsonl"
        self.shortened(transcript)
        first, second = (self.codex_call(transcript, "lead", "agent find a") for _ in range(2))
        self.assertIn("You lead this project's tasks", first["additionalContext"])
        self.assertIn("agent find a", first["updatedInput"]["command"])
        self.assertNotIn("additionalContext", second)


if __name__ == "__main__":
    unittest.main()
