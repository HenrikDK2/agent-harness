"""Nothing new is made beside the project: each agent has a folder of its own for that."""

import json
from pathlib import Path
import subprocess
import tempfile
import unittest

from task_case import AGENT, TaskCase


class Beside(TaskCase):
    def setUp(self):
        super().setUp()
        self.base = Path(self.tmp.name)
        self.new("Mend the saw")
        self.write("neighbour/notes.txt", "the user's\n", self.base)
        own = tempfile.TemporaryDirectory()  # The project does not lie in or above this home folder.
        self.addCleanup(own.cleanup)
        self.user = Path(own.name) / "me"
        self.user.mkdir()
        self.env["HOME"] = str(self.user)

    def guard(self, tool, given, cwd=None):
        hook = {"tool_name": tool, "tool_input": given, "session_id": "s", "agent_id": "a", "cwd": str(cwd or self.repo), "permission_mode": "bypassPermissions"}
        return self.answer(hook)

    def answer(self, hook):
        run = subprocess.run([AGENT, "harness", "guard"], input=json.dumps(hook), env=self.env, cwd=self.repo, capture_output=True, text=True, timeout=30)
        if "conversationId" not in hook and run.returncode == 2:
            return run.stderr
        return run.stdout if '"deny"' in run.stdout else ""

    def bash(self, command, cwd=None):
        return self.guard("Bash", {"command": command}, cwd)

    def test_nothing_new_is_made_beside_the_project(self):
        new = self.base / "app-qa-313"
        commands = [f"mkdir -p {new}/shots", "mkdir ../app-preserved", f"cd .. && cp -r app/a.txt app-copy", "echo x > ../app-note.txt", "git worktree add ../app-feature",
                    "git clone https://example.com/x/tool.git ../tool", "nice -n 19 tar -czf ../backup.tgz .", "bash -c 'mkdir ../inner'", "mv a.txt ../moved.txt"]
        for command in commands:
            said = self.bash(command)
            self.assertIn("nothing new goes beside the project", said, command)
            self.assertIn(f"{self.user}/.local/share/agent-harness/app/TASK-ID/", said)
        for tool, given in (("Write", {"file_path": f"{new}/report.md", "content": ""}), ("apply_patch", {"command": "*** Begin Patch\n*** Add File: ../new.md\n+x\n*** End Patch"})):
            self.assertIn("beside the project", self.guard(tool, given), tool)

    def test_the_same_call_again_passes_for_every_app(self):
        said = self.bash("git clone https://example.com/x/tool.git ../tool")
        self.assertIn("The user wants it exactly there? Run it again.", said)
        self.assertEqual(self.bash("git clone https://example.com/x/tool.git ../tool"), "")
        self.assertIn("beside the project", self.bash("mv a.txt ../other"), "another call is refused in its turn")
        write = {"file_path": str(self.base / "report.md"), "content": "one"}
        self.assertIn("beside the project", self.guard("Write", write))
        self.assertEqual(self.guard("Write", {**write, "content": "two"}), "")
        # Codex and Google, as they call the hook.
        for hook in ({"tool_name": "Bash", "tool_input": {"command": "mkdir ../by-codex"}, "session_id": "c", "turn_id": "t1", "cwd": str(self.repo), "permission_mode": "bypassPermissions"},
                     {"toolCall": {"name": "run_command", "args": {"CommandLine": "mkdir ../by-google", "Cwd": str(self.repo)}}, "conversationId": "g", "workspacePaths": [str(self.repo)]}):
            self.assertIn("Run it again", self.answer(hook), hook)
            self.assertNotIn("beside the project", self.answer(hook), hook)

    def test_a_worker_is_told_its_own_folder(self):
        self.env["XDG_DATA_HOME"] = str(self.base / "data")
        slot = self.begin()
        self.assertIn(f"{self.base}/data/agent-harness/app/1/", self.bash(f"mkdir {self.base}/app-qa", slot))
        self.assertEqual(self.bash("mkdir ../made-among-the-copies", slot), "")

    def test_what_is_there_already_and_what_is_elsewhere_stays_usable(self):
        commands = ["echo x >> ../neighbour/notes.txt", "mkdir ../neighbour/more", "cp a.txt ../neighbour/", "mkdir new && touch new/file", "cp a.txt b2.txt 2>&1",
                    "mkdir /tmp/agent-scratch-of-a-test", "ls ../not-there", "mkdir ../$NAME", "echo 'mkdir ../quoted'", "cat < ../not-there",
                    "(cd ..; ls); mkdir built", "rsync -t a.txt ../neighbour/"]
        for command in commands:
            self.assertNotIn("beside the project", self.bash(command), command)
        self.assertEqual(self.guard("Write", {"file_path": str(self.base / "neighbour/new.md"), "content": ""}), "")

    def test_a_project_in_the_home_folder_or_inside_another_repository_is_left_alone(self):
        self.env["HOME"] = str(self.base)
        self.assertNotIn("beside the project", self.bash("mkdir ../new-in-home"))
        self.env["HOME"] = str(self.user)
        (self.base / ".git").mkdir()
        self.assertNotIn("beside the project", self.bash("mkdir ../part-of-the-outer-one"))


if __name__ == "__main__":
    unittest.main()
