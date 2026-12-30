"""The harness's own problems reach the user once for the whole computer."""

from datetime import datetime, timezone
import json
import os
from pathlib import Path
import shutil
import subprocess
import unittest

from task_case import AGENT, ROOT, TaskCase

CODEX = "Harness: Codex is not guarded"


class Problems(TaskCase):
    def setUp(self):
        super().setUp()
        self.home = self.repo.parent
        self.env = {name: value for name, value in self.env.items() if name not in ("AGENT_ID", "CODEX_HOME")}
        self.state = self.home / ".local/state/agent-harness/problems.json"

    def codex(self, trusted):
        hooks = self.home / ".codex/hooks.json"
        self.write(".codex/auth.json", "{}", self.home)
        self.write(".codex/hooks.json", json.dumps({"hooks": {"PreToolUse": [{"hooks": [{"command": "agent harness guard"}]}]}}), self.home)
        self.write(".codex/config.toml", f'[hooks.state."{hooks}:pre_tool_use:0:0"]\ntrusted_hash = "x"\n' if trusted else "", self.home)

    def test_no_problem_adds_nothing(self):
        self.state.unlink()
        self.codex(trusted=True)
        self.write(f"cache/agent-harness-walls-{os.stat('/proc/self/ns/user').st_ino}", f"{Path('/proc/sys/kernel/random/boot_id').read_text().strip()} yes\n", self.home)
        self.assertNotIn("Harness:", self.task(who="lead"))
        self.assertFalse(self.state.exists())

    def test_the_screen_gives_the_step_until_it_is_reported(self):
        self.codex(trusted=False)
        said = self.task(who="lead")
        for part in (CODEX, "type /hooks", "t3_thread_launch", "agent task reported hook-codex", "word for word"):
            self.assertIn(part, said)
        self.assertIn(CODEX, self.task(who="lead"))  # Not reported yet.
        self.assertIn("Noted", self.task("reported", "hook-codex", who="lead"))
        self.assertNotIn(CODEX, self.task(who="lead"))
        self.assertNotIn(CODEX, self.task(who="other"))

    def test_two_leads_at_once_open_one_thread(self):
        self.codex(trusted=False)
        env = lambda who: {**self.env, "T3CODE_THREAD_ID": who}
        both = [subprocess.Popen([AGENT, "task"], cwd=self.repo, env=env(who), stdout=subprocess.PIPE, text=True) for who in ("one", "two")]
        self.assertEqual(sum(CODEX in each.communicate()[0] for each in both), 1)
        state = json.loads(self.state.read_text())
        state["claims"]["hook-codex"][1] = 0  # The first one never did it.
        self.state.write_text(json.dumps(state))
        self.assertIn(CODEX, self.task(who="three"))

    def test_a_problem_that_comes_back_is_reported_again(self):
        self.codex(trusted=False)
        self.task(who="lead")
        self.task("reported", "hook-codex", who="lead")
        self.codex(trusted=True)
        self.assertNotIn(CODEX, self.task(who="lead"))
        self.codex(trusted=False)
        self.assertIn(CODEX, self.task(who="lead"))

    def test_no_walls(self):
        self.state.unlink()
        self.assertIn("Harness: No walls around agents", self.task(who="lead"))
        self.task("reported", "walls", who="lead")
        self.assertNotIn("Harness:", self.task(who="lead"))
        note = f"cache/agent-harness-walls-{os.stat('/proc/self/ns/user').st_ino}"
        self.assertEqual(json.loads(self.state.read_text())["told"]["walls"], str(self.home / note))  # Where `walls` itself looks.
        boot = Path("/proc/sys/kernel/random/boot_id").read_text().strip()
        for can, news in (("yes", False), ("no", True)):
            self.write(note, f"{boot} {can}\n", self.home)
            self.assertEqual("Harness: No walls" in self.task(who="lead"), news)
        self.env.update(AGENT_ROOM="door", AGENT_ROOM_PATHS="/nowhere:/nowhere")  # Inside a room, another cannot be tried, and there is no need.
        self.assertNotIn("Harness:", self.task(who="lead"))

    def test_a_codex_that_asks_is_told_apart_and_once(self):
        self.codex(trusted=True)
        note = self.home / "cache/agent-harness/codex-asks"
        hook = lambda policy: subprocess.run([AGENT, "harness", "guard"], env=self.env, cwd=self.repo, capture_output=True, text=True, input=json.dumps(
            {"session_id": "s", "turn_id": "t", "cwd": str(self.repo), "tool_name": "Bash", "tool_input": {"command": "true"}, "permission_mode": policy}))
        self.task("add", "Fix it")  # So the hook takes the project's commands.
        hook("default")
        said = self.task(who="lead")
        for part in ("Harness: Codex asks about commands", "Run Codex without such questions", "danger-full-access -a never", "agent task reported codex-asks"):
            self.assertIn(part, said)
        self.assertNotIn("trust the hook", said)
        self.task("reported", "codex-asks", who="lead")
        os.utime(note, (0, 0))  # The hour is over, and nothing shows that Codex stopped asking.
        self.assertNotIn("Harness:", self.task(who="lead"))
        hook("default")
        self.assertNotIn("Harness:", self.task(who="lead"))
        hook("bypassPermissions")  # It worked inside the walls.
        hook("default")
        self.assertIn("Harness: Codex asks about commands", self.task(who="lead"))

    def test_a_worker_sees_nothing(self):
        self.task("add", "Change a")
        slot = self.begin(1, "w1")
        self.codex(trusted=False)
        self.assertNotIn("Harness:", self.task(cwd=slot, who="w1"))
        self.env["AGENT_ID"] = "sub"
        self.assertNotIn("Harness:", self.task(who="lead"))
        self.assertIn("Only the lead", self.task("reported", "hook-codex", code=1))

    def test_a_crash_is_reported_without_private_words_and_again_after_an_update(self):
        copy = self.home / "harness"
        for folder in ("bin", "lib"):
            shutil.copytree(ROOT / folder, copy / folder, ignore=shutil.ignore_patterns("__pycache__"))
        code = copy / "lib/task/manager.py"
        code.write_text(code.read_text().replace("def show(repo, args):\n", 'def show(repo, args):\n    raise ValueError("PRIVATEWORD")\n'))
        agent = lambda *words: subprocess.run([copy / "bin/agent", "task", *words], cwd=self.repo, env={**self.env, "T3CODE_THREAD_ID": "lead"}, capture_output=True, text=True)
        for _ in range(2):
            self.assertIn("Traceback", agent("show").stderr)
        said = agent().stdout
        self.assertIn("Harness: The harness crashed", said)
        self.assertIn("`agent task show`, 2 times", said)
        self.assertNotIn("PRIVATEWORD", said + self.state.read_text())
        agent("reported", said.split("agent task reported ")[1].split()[0])
        self.assertNotIn("Harness:", agent().stdout)
        os.utime(copy / "lib/task/repo.py")  # An update.
        self.assertNotIn("Harness:", agent().stdout)  # The old crash says nothing about the new one.
        agent("show")
        self.assertIn("Harness: The harness crashed", agent().stdout)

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
        for key in (3, 4, 5):
            self.assertIn("about 500 tokens of text beside your commands", self.handed_in(key, 2000 + key % 4))
        said = self.task(who="lead")
        self.assertIn("Harness: Agents write text nobody reads", said)
        self.assertIn("In 3 tasks within a day", said)
        self.task("reported", "talk", who="lead")
        self.assertNotIn("Agents write text", self.task(who="lead"))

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

    def test_doctor_shows_the_same_list(self):
        self.codex(trusted=False)
        said = self.call([AGENT, "harness", "doctor"], None, None, 0)
        self.assertIn("Codex does not run the harness's safety check", said)
        self.assertIn("type /hooks", said)


if __name__ == "__main__":
    unittest.main()
