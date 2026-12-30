"""The hooks in the apps: the guard that keeps agents inside their bounds, and no way to the user's screen."""

import json
import os
from pathlib import Path
import subprocess
import tempfile
import tomllib
import unittest

AGENT = str(Path(__file__).resolve().parent.parent / "bin/agent")


class Hooks(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.home = Path(self.tmp.name)
        self.env = {**os.environ, "HOME": str(self.home), "CODEX_HOME": str(self.home / ".codex")}

    def install(self):
        run = subprocess.run([AGENT, "harness", "hooks"], env=self.env, capture_output=True, text=True)
        self.assertEqual(run.returncode, 0, run.stdout + run.stderr)
        self.assertNotIn("Traceback", run.stderr)

    def lead(self):
        """A project whose manager is this thread."""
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
        return lambda *args: run(AGENT, "task", *args)

    def test_nobody_edits_where_others_work(self):
        task = self.lead()
        app = self.home / "app"

        def guard(tool, session="w", **given):
            run = subprocess.run([AGENT, "harness", "guard"], env=self.env, cwd=app, capture_output=True, text=True,
                                 input=json.dumps({"tool_name": tool, "tool_input": given, "session_id": session, "cwd": str(app)}))
            self.assertNotIn("Traceback", run.stderr)
            return run.stderr if run.returncode == 2 else ""
        self.assertIn("You are the manager", guard("Write", "lead", file_path=str(app / "a.py")))
        self.assertIn("in your copy", guard("Edit", file_path="a.py"))
        self.assertEqual(guard("Edit", file_path=str(self.home / "elsewhere.py")), "")
        for command in ("git stash", "git reset --hard", "git checkout .", "git clean -fd"):
            self.assertIn("unsaved work", guard("Bash", command=command), command)
        self.assertEqual(guard("Bash", command="git checkout -b mine && git stash list"), "")
        task("add", "Fix the door", "--as", "small")
        copy = next(Path(line.split()[-1]) for line in task("start", "1").splitlines() if "/agent-harness/" in line and Path(line.split()[-1]).is_dir())
        self.assertEqual(guard("Edit", file_path=str(copy / "a.py")), "")
        self.assertEqual(guard("Bash", command=f"git -C {copy} checkout ."), "")
        (copy / ".agent.toml").write_text('check = "bin/check {files}"\ndaily = "make all"\n')
        for command in (f"cd {copy} && bin/check a.py", f"cd {copy}; time bin/check", f"cd {copy} && make all"):
            self.assertIn("whole check", guard("Bash", command=command), command)
        for command in (f"cd {copy} && bin/checker", f"cd {copy} && make all-of-it", f"cd {copy} && agent read bin/check", "bin/check a.py"):
            self.assertEqual(guard("Bash", command=command), "", command)

    def test_the_hooks_leave_others_alone(self):
        file = self.home / ".claude/settings.json"
        file.parent.mkdir()
        mine = {"hooks": [{"type": "command", "command": "mine"}]}
        old = lambda command: {"hooks": [{"type": "command", "command": command}]}
        file.write_text(json.dumps({"model": "x", "hooks": {"Stop": [mine, old("agent harness said || exit 0")], "SessionStart": [old("agent harness sync")]}}))
        for _ in range(2):
            self.install()
        now = json.loads(file.read_text())
        self.assertEqual((now["model"], now["hooks"]["Stop"]), ("x", [mine]))
        self.assertEqual(set(now["hooks"]), {"Stop", "PreToolUse", "SessionStart"})
        self.assertEqual((len(now["hooks"]["PreToolUse"]), len(now["hooks"]["SessionStart"])), (1, 1))
        self.assertFalse((self.home / ".codex").exists())

    def test_agents_have_no_way_to_the_screen(self):
        file, asked = self.home / ".codex/config.toml", self.home / "env"
        file.parent.mkdir()
        (self.home / ".claude").mkdir()
        file.write_text('model = "x"')
        for _ in range(2):
            self.install()
        self.assertEqual(tomllib.loads(file.read_text()), {"model": "x", "shell_environment_policy": {"exclude": ["DISPLAY", "WAYLAND_DISPLAY"]}})
        start = json.loads((self.home / ".claude/settings.json").read_text())["hooks"]["SessionStart"][0]["hooks"][0]["command"]
        subprocess.run(start, shell=True, check=True, env={**self.env, "CLAUDE_ENV_FILE": str(asked)})
        self.assertEqual(asked.read_text(), "unset DISPLAY WAYLAND_DISPLAY\n")
        file.write_text('[shell_environment_policy]\ninherit = "core"\n')
        self.install()
        self.assertEqual(file.read_text(), '[shell_environment_policy]\ninherit = "core"\n')


if __name__ == "__main__":
    unittest.main()
