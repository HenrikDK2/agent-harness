"""What the program now does in place of a text: it still refuses the wrong step, and says it again where it is needed."""

import json
import time
import unittest

from task_case import TaskCase


class Program(TaskCase):
    def session(self, call=None, compacted=False):
        """The session file of the Claude agent that asks from here on."""
        self.env["CLAUDE_CODE_SESSION_ID"] = "session-0000-0000"
        file = self.repo.parent / ".claude/projects/app/session-0000-0000.jsonl"
        file.parent.mkdir(parents=True, exist_ok=True)
        stamp = time.strftime("%Y-%m-%dT%H:%M:%S.000Z", time.gmtime(time.time() + 1))
        lines = [{"type": "assistant", "timestamp": stamp, "message": {"model": "claude-sonnet-5", "content": []}}]
        if call:
            lines.append({"type": "assistant", "timestamp": stamp, "message": {"content": [{"type": "tool_use", "name": "Bash", "input": {"command": call}}]}})
        if compacted:
            lines.append({"type": "system", "subtype": "compact_boundary", "timestamp": stamp})
        with file.open("a") as out:
            out.write("".join(json.dumps(line, separators=(",", ":")) + "\n" for line in lines))

    def handed_in(self):
        self.task("add", "Make a right")
        self.finish()

    def finish(self):
        slot = self.begin()
        self.write("a.txt", "right\n", slot)
        self.task("done", "1", "Right", cwd=slot, who="w1")

    def test_a_yes_needs_the_change_opened(self):
        self.handed_in()
        self.session("ls")
        said = self.task("judge", who="j")
        self.assertNotIn("everything you looked at", said)
        command = f"git show {self.one()['landed'][0]}"
        self.assertIn("You did not open the change", self.task("judge", "1", "yes", who="j", code=1))
        self.assertIn("You did not open the change", self.task("judge", "1", "yes", "--checked", "all of it", who="j", code=1))
        self.session(command)
        self.task("judge", "1", "yes", who="j")
        self.assertEqual((self.one()["state"], self.one()["checked"]), ("accepted", "opened the change"))

    def test_where_the_program_cannot_see_the_judge_says_it(self):
        self.handed_in()
        self.assertIn("everything you looked at", self.task("judge", who="j"))
        self.assertIn("cannot see what you opened", self.task("judge", "1", "yes", who="j", code=1))
        self.task("judge", "1", "yes", "--checked", "the change", who="j")

    def test_the_screen_is_short_once_and_whole_again_after_compaction(self):
        self.session()
        first = self.task()
        again = self.task()
        self.assertIn("Did the user write?", first)
        self.assertNotIn("Did the user write?", again)
        self.assertIn("never edit, build or test", again)
        self.assertIn("agent task help", again)
        self.session(compacted=True)
        self.assertIn("Did the user write?", self.task())


if __name__ == "__main__":
    unittest.main()
