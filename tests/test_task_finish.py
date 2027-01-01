"""Half done work is finished first, what a task keeps has one place outside the project, and that place tidies itself."""

import json
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
from task_case import AGENT, TaskCase


def worker(at, **more):
    return {"tries": [{"who": "old", "at": at, "model": "", "failed": "the judge said: no"}], **more}


class FinishFirst(TaskCase):
    def add(self, count):
        for number in range(1, count + 1):
            self.task("add", f"Mend the thing number {number}", "--as", "small")

    def change(self, **tasks):
        self.book(lambda book: [task.update(tasks.get(f"t{task['id']}", {})) for task in book["tasks"]])

    def offered(self, said):
        return [int(each) for each in re.findall(r"agent task start (\d+)", said)]

    def test_what_had_a_worker_comes_first_the_longest_left_before_the_rest(self):
        self.add(4)
        self.change(t3=worker(2000.0), t4=worker(1000.0, sent=0))
        self.assertEqual(self.offered(self.task(who="lead")), [4, 3])

    def test_one_sent_back_that_was_offered_and_not_started_still_comes_before_new_work(self):
        self.add(4)
        self.change(t3=worker(2000.0, sent=1.0), t4=worker(1000.0))
        self.assertEqual(self.offered(self.task(who="lead")), [4, 3])

    def test_what_the_user_spoke_of_since_its_worker_leads_the_started_ones(self):
        self.add(4)
        self.change(t2=worker(1000.0), t3=worker(2000.0, helped=3000.0), t4=worker(500.0))
        self.assertEqual(self.offered(self.task(who="lead")), [3, 4])

    def test_a_wish_put_on_top_comes_after_repairs_and_before_the_started_ones(self):
        self.add(3)
        self.change(t1=worker(1000.0), t2=worker(2000.0))
        self.task("add", "Mend the roof before all else", "--as", "small", "--top")
        self.assertEqual(self.offered(self.task(who="lead")), [4, 1])
        self.change(t4={"sent": 1.0}, t3={"fault": True})
        self.assertEqual(self.offered(self.task(who="lead")), [3, 4], "a repair first, and the wish still ahead after a while")
        self.change(t3={"fault": False}, t4=worker(3000.0, sent=0))
        self.assertEqual(self.offered(self.task(who="lead")), [1, 2], "once a worker had it, it waits its turn")

    def test_the_manager_reads_when_to_use_top(self):
        self.assertIn("must not wait: add it alone, with --top", self.task(who="lead"))

    def test_new_work_starts_where_no_started_task_can(self):
        self.add(5)
        self.change(t1=worker(1.0, state="held", waits=["a.txt"], reason="not saved"), t2=worker(2.0, state="asking", question="Oak?", only="files", put=time.time()),
                    t3=worker(3.0, needs=[5]))
        self.write("a.txt", "unsaved\n")
        self.assertEqual(self.offered(self.task(who="lead")), [5, 4], "begun work needs 5")

    def test_the_screen_counts_the_unfinished_and_names_what_cannot_go_on(self):
        self.add(3)
        self.assertNotIn("Unfinished", self.task(who="lead"))
        self.change(t1=worker(time.time() - 3 * 3600), t2=worker(time.time() - 60, state="asking", question="Oak?", only="files", put=time.time()))
        said = self.task(who="lead")
        self.assertIn("Unfinished: 2 started, oldest task 1 (3 h). Cannot go on alone: 2 asks\n", said)
        self.assertLess(said.index("Unfinished"), said.index("agent task start"))


class Kept(TaskCase):
    def setUp(self):
        super().setUp()
        self.base = Path(self.tmp.name)
        self.kept = self.base / ".local/share/agent-harness/app"

    def closed(self, files, key=1):
        """A dropped task that left these in its folder."""
        self.task("add", f"Mend the thing number {key}", "--as", "small")
        for name, text in files.items():
            self.write(f"{key}/{name}", text, self.kept)
        self.task("drop", str(key), "not wanted")

    def test_the_worker_and_the_manager_are_told_the_place(self):
        self.task("add", "Mend the saw", "--as", "small")
        self.assertIn("Keep files in ~/.local/share/agent-harness/app/ID/, not beside the project.", self.task(who="lead"))
        self.assertIn(f"files to keep in {self.kept}/1/", self.task("start", "1", who="w1"))

    def test_data_home_moves_the_place(self):
        self.env["XDG_DATA_HOME"] = str(self.base / "data")
        self.task("add", "Mend the saw", "--as", "small")
        self.assertIn(f"{self.base}/data/agent-harness/app/1/", self.task("start", "1", who="w1"))

    def test_what_is_also_elsewhere_goes_and_what_is_not_stays(self):
        self.write("models/big.bin", "weights")  # Not in git, only in the project.
        self.write("old.txt", "was on main\n")
        self.git("add", "old.txt")
        self.git("commit", "-qm", "old")
        self.git("rm", "-q", "old.txt")
        self.git("commit", "-qm", "gone")
        self.closed({"copy/renamed.bin": "weights", "history.txt": "was on main\n"})
        self.closed({"only.txt": "nowhere else", "also.txt": "weights"}, 2)
        self.write(".git/agent/left-out/1/a.txt", "one\n")
        self.task("sweep")
        self.assertFalse((self.kept / "1").exists())
        self.assertFalse((self.repo / ".git/agent/left-out/1").exists())
        self.assertEqual((self.kept / "2/only.txt").read_text(), "nowhere else")
        self.assertTrue((self.kept / "2/also.txt").exists(), "a folder goes whole or not at all")
        self.assertTrue((self.repo / "models/big.bin").exists())

    def test_a_repository_left_in_a_folder_is_looked_through_too(self):
        self.closed({"clone/a.txt": "one\n", "clone/.git/objects/x": "a commit that is nowhere else"})
        self.task("sweep")
        self.assertTrue((self.kept / "1/clone/a.txt").exists())
        self.assertTrue((self.kept / "1/clone/.git/objects/x").exists())

    def test_no_link_is_followed(self):
        self.write("outside/precious.txt", "mine", self.base)
        self.closed({"a.txt": "one\n"})
        (self.kept / "1/out").symlink_to(self.base / "outside")
        self.task("add", "Mend the axe", "--as", "small")
        (self.kept / "2").symlink_to(self.base / "outside")
        self.task("drop", "2", "no")
        self.task("sweep")
        self.assertFalse((self.kept / "1").exists())
        self.assertEqual((self.base / "outside/precious.txt").read_text(), "mine")
        self.assertTrue((self.kept / "2").is_symlink())

    def test_what_an_open_task_names_or_still_uses_stays(self):
        self.closed({"a.txt": "one\n"})
        self.task("add", f"Use the files in {self.kept}/1 again", "--as", "small")
        self.write("2/a.txt", "one\n", self.kept)  # Task 2 is open.
        self.task("sweep")
        self.assertTrue((self.kept / "1/a.txt").exists())
        self.assertTrue((self.kept / "2/a.txt").exists())
        self.task("drop", "2", "no")
        self.task("sweep")
        self.assertEqual(list(self.kept.glob("[0-9]*")), [])

    def test_the_manager_decides_once_about_all_of_it_and_hand_made_folders_just_stay(self):
        self.closed({"one.txt": "first only"})
        self.closed({"two.txt": "second only"}, 2)
        self.write("models-backup/model.bin", "by hand", self.kept)
        self.task(who="lead")  # The screen starts the look by itself.
        self.until(lambda: "keeping" in self.book() and len(self.book()["keeping"]) == 3)
        said = self.task(who="lead")
        for part in ("Decide yourself, now, and never ask the user", "task 1: ", "task 2: ", "one.txt", "--kept"):
            self.assertIn(part, said)
        self.assertNotIn("models-backup", said)
        self.assertNotIn("Decide yourself, now", self.task(who="lead"))
        self.task("sweep")
        self.assertNotIn("Decide yourself, now", self.task(who="lead"))
        self.assertTrue((self.kept / "1/one.txt").exists())
        self.assertTrue((self.kept / "models-backup/model.bin").exists())

    def test_the_managers_choice_deletes_one_closed_tasks_files_and_nothing_else(self):
        self.closed({"one.txt": "first only"})
        self.task("add", "Mend the axe", "--as", "small")
        self.write("2/two.txt", "open", self.kept)
        self.write("models-backup/model.bin", "by hand", self.kept)
        self.assertIn("not closed", self.task("drop", "2", "delete them", "--kept", code=1))
        self.assertEqual(self.one(2)["state"], "open")
        self.assertIn("Deleted", self.task("drop", "1", "delete them", "--kept"))
        self.assertFalse((self.kept / "1").exists())
        self.assertTrue((self.kept / "2/two.txt").exists())
        self.assertTrue((self.kept / "models-backup/model.bin").exists())


class Beside(TaskCase):
    def setUp(self):
        super().setUp()
        self.base = Path(self.tmp.name)
        self.task("add", "Mend the saw", "--as", "small")
        self.write("neighbour/notes.txt", "the user's\n", self.base)
        own = tempfile.TemporaryDirectory()  # The project does not lie in or above this home folder.
        self.addCleanup(own.cleanup)
        self.home = Path(own.name) / "me"
        self.home.mkdir()
        self.env["HOME"] = str(self.home)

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
            self.assertIn(f"{self.home}/.local/share/agent-harness/app/TASK-ID/", said)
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
        self.env["HOME"] = str(self.home)
        (self.base / ".git").mkdir()
        self.assertNotIn("beside the project", self.bash("mkdir ../part-of-the-outer-one"))


if __name__ == "__main__":
    unittest.main()
