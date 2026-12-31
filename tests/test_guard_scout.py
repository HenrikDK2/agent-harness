"""One that looks around for long, or reads several files, is told to send a scout. Once, then ever less often."""
import json
import os
import subprocess
import tempfile
import time
import unittest
from pathlib import Path

AGENT = str(Path(__file__).resolve().parent.parent / "bin/agent")
SONNET, HAIKU, SOL, LUNA = "claude-sonnet-9-2", "claude-haiku-9", "gpt-9.1-sol", "gpt-9-luna"


class Scout(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.home = Path(tmp.name)
        self.env = {**os.environ, "HOME": str(self.home), "XDG_CACHE_HOME": str(self.home / "cache"), "CODEX_HOME": str(self.home / ".codex")}
        self.env.pop("CLAUDE_PROJECT_DIR", None)
        self.lines([{"type": "assistant", "message": {"model": SONNET}}])

    def lines(self, lines):
        (self.home / "notes.jsonl").write_text("".join(json.dumps(line, separators=(",", ":")) + "\n" for line in lines))

    def call(self, tool, given, later=True, **more):
        """What the guard says, a while after the call before or side by side with it."""
        for note in (self.home / "cache").rglob("looks/*") if later else ():
            os.utime(note, (time.time() - 5,) * 2)
        hook = {"session_id": "s", "cwd": str(self.home), "tool_name": tool, "tool_input": given, "transcript_path": str(self.home / "notes.jsonl"), **more}
        done = subprocess.run([AGENT, "harness", "guard"], input=json.dumps(hook), env=self.env, cwd=self.home, capture_output=True, text=True, timeout=30)
        self.assertNotIn("panic", done.stderr)
        return done.stdout + done.stderr

    def look(self, command="agent find 'a|b' src", **more):
        return self.call("Bash", {"command": command}, **more)

    def told(self, times, **more):
        return ["scout" in self.look(**more) for _ in range(times)]

    def test_rounds_of_looking_around(self):
        self.assertEqual(self.told(20), [False] * 6 + [True] + [False] * 12 + [True])

    def test_side_by_side_is_one_round(self):
        self.assertEqual(self.told(12, later=False), [False] * 12)

    def test_the_fourth_file(self):
        self.assertEqual(self.look("agent read a.rs:1-20 b.rs c.rs:5-9 1-40"), "")
        self.assertEqual(self.look("agent read a.rs:30-40"), "")
        self.assertIn("Agent, subagent_type `scout`, else `Explore`", self.look("cd x && agent outline d.rs"))
        self.assertEqual(self.look("cd x && agent outline d.rs"), "")  # Its own to read: the same again passes.

    def test_files_read_by_the_apps_own_tool_and_pages(self):
        for name in "abc":
            self.assertEqual(self.call("Read", {"file_path": f"/x/{name}"}, later=False), "")
        self.assertIn("scout", self.call("WebFetch", {"url": "https://example.org", "prompt": "p"}, later=False))

    def test_work_in_between_begins_anew(self):
        for more in (("Edit", {"file_path": str(self.home / "a"), "old_string": "a", "new_string": "b"}), ("Agent", {"prompt": "Look", "subagent_type": "Explore", "model": "haiku"})):
            self.assertEqual(self.told(5), [False] * 5)
            self.call(*more)
        self.assertEqual(self.told(6), [False] * 6)

    def test_what_builds_or_tests_is_no_looking_around(self):
        for _ in range(9):
            self.assertEqual(self.look("make -C x test && agent read out.log"), "")

    def test_a_helper_and_a_small_model_look_themselves(self):
        self.assertEqual(self.told(9, agent_id="helper"), [False] * 9)
        self.lines([{"type": "assistant", "message": {"model": HAIKU}}])
        self.assertEqual(self.told(9), [False] * 9)

    def test_codex(self):
        turn = {"type": "turn_context", "payload": {"model": SOL}}
        self.lines([turn])
        self.assertEqual([("explorer" in self.look(turn_id="t")) for _ in range(7)], [False] * 6 + [True])
        for lines in ([{"type": "session_meta", "payload": {"thread_source": "subagent"}}, turn], [{"type": "turn_context", "payload": {"model": LUNA}}]):
            self.lines(lines)
            self.assertEqual(["scout" in self.look(turn_id="t") for _ in range(20)], [False] * 20)


if __name__ == "__main__":
    unittest.main()
