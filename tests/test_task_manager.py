"""Any thread can become the manager: what the user wants is in the project, not in a conversation."""

from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
from task_case import TaskCase


class Manager(TaskCase):
    def test_the_dearest_model_only_after_a_middle_one_failed(self):
        def start(key, who, name, code=0):
            session = f"{who}-0000-0000"
            note = self.repo.parent / f".claude/projects/app/{session}.jsonl"
            note.parent.mkdir(parents=True, exist_ok=True)
            note.write_text(f'{{"message":{{"model":"{name}"}}}}\n')
            self.env["CLAUDE_CODE_SESSION_ID"] = session
            return self.task("start", str(key), who=who, code=code)
        self.env.pop("CODEX_THREAD_ID", None)
        self.task("add", "Change a", "Change b")
        self.task(who="lead")
        self.assertIn("middle model", start(1, "w1", "claude-opus-5-6", code=1))
        self.assertEqual(self.one()["tries"], [])
        for who in ("w2", "w3"):  # Once can be an excuse.
            self.assertIn("middle model", start(1, "w1", "gpt-6.3-astra", code=1))
            start(1, who, "claude-sonnet-5-6")
            self.task("stuck", "1", "It does not work", who=who, cwd=self.env_cache() / str(self.one()["slot"]))
        self.assertNotIn("middle model", start(1, "w1", "claude-opus-5-6", code=1))  # Only a reason is missing now.
        start(2, "lead", "claude-opus-5-6")  # Who works alone is not held up.

    def test_a_new_manager_needs_no_explanation(self):
        self.task("goal", "A shop that sells", who="old")
        self.task("always", "Never push", who="old")
        self.task("always", "Leads on the light model", who="old")
        said = self.task(who="new")
        for part in ("GOAL: A shop that sells", "- Never push", "- Leads on the light model", '"you are the manager"'):
            self.assertIn(part, said)

    def test_work_goes_on_until_the_goal_is_reached(self):
        self.assertIn("Ask them once what they want", self.task())
        self.task("goal", "A shop that sells")
        self.assertIn("Compare the project with the goal", self.task())
        self.task("add", "A page")
        self.assertNotIn("Compare the project with the goal", self.task())
        self.task("drop", "1", "no")
        self.assertIn("Compare the project with the goal", self.task())
        self.task("goal", "--reached")
        said = self.task()
        self.assertNotIn("GOAL", said)
        self.assertIn("Nothing for you to do", said)

    def test_standing_wishes_can_be_seen_and_dropped(self):
        self.task("always", "One")
        self.task("always", "One")
        self.assertIn("2. Two", self.task("always", "Two"))
        self.assertIn("Which one", self.task("always", "--drop", "3", code=1))
        self.assertEqual("1. Two", self.task("always", "--drop", "1").strip())
        self.assertIn("at most", self.task("goal", "x" * 1001, code=1))

    def test_a_worker_cannot_change_them(self):
        self.task("add", "A page")
        slot = self.begin()
        self.assertIn("Only the manager", self.task("goal", "Mine", cwd=slot, who="w1", code=1))


if __name__ == "__main__":
    unittest.main()
