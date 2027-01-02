"""Nobody's files are damaged or lost: the user's unsaved edits, odd names, links, submodules, and work that was cut off."""

import os
from pathlib import Path
import signal
import subprocess
import unittest

from task_case import TaskCase


class Files(TaskCase):
    def slow(self):
        """A check that waits until `go` is there, and says that it runs."""
        self.runs, self.go = self.home / "runs", self.home / "go"
        self.write("check.sh", f"touch {self.runs}; while [ ! -e {self.go} ]; do sleep 0.05; done\n")
        self.commit("slow")

    def test_odd_names_land_as_they_are(self):
        copy = self.begun("x")
        odd = [b"a b'c.txt", b"[x]*.txt", b"caf\xff \xc3\xa9.txt", b"two\nlines.txt"]
        live = b"content/caf\xff.txt"
        for name in odd:
            (copy / os.fsdecode(name)).write_text("new\n")
        (self.repo / os.fsdecode(live)).write_text("new\n")
        self.write("content/c.txt", "a draft of the user\n")
        self.task("done", "1", "1", "x", "--live", os.fsdecode(live), cwd=copy, who="w1")
        self.task("pass", "1", who="r1")
        listed = subprocess.run(["git", "ls-tree", "-rz", "--name-only", "main"], cwd=self.repo, env=self.env, capture_output=True, check=True).stdout.split(b"\0")
        self.assertEqual([name for name in [*odd, live] if name not in listed], [])
        self.assertEqual(self.git("status", "--porcelain"), " M content/c.txt\n")
        self.assertEqual((self.repo / "content/c.txt").read_text(), "a draft of the user\n")

    def test_what_lies_in_the_way_is_never_written_over(self):
        self.git("config", "merge.autostash", "true")
        self.write(".gitignore", "local.cfg\n")
        self.commit("ignore")
        self.write("local.cfg", "the user's settings\n")
        self.write("b.txt", "kept aside\n")
        self.git("stash", "-q")
        copy = self.begun("x")
        self.write("local.cfg", "agent\n", copy)
        self.git("add", "-f", "local.cfg", cwd=copy)
        self.item(1, "a.txt", "x\n")
        self.assertIn("local.cfg", self.task("pass", "1", who="r1", code=None))
        self.assertEqual(((self.repo / "local.cfg").read_text(), self.main("a.txt")), ("the user's settings\n", "one\n"))
        (self.repo / "local.cfg").unlink()
        self.task("land", "1", who="lead")
        self.assertEqual(self.main("local.cfg"), "agent\n")
        self.assertIn("stash@{0}", self.git("stash", "list"))

    def test_a_merge_of_the_users_that_is_half_done_is_waited_for(self):
        self.begun("x")
        self.item(1, "a.txt", "x\n")
        self.git("switch", "-qc", "side")
        self.write("b.txt", "side\n")
        self.commit()
        self.git("switch", "-q", "main")
        self.write("b.txt", "main\n")
        self.commit()
        self.git("merge", "side", code=1)
        self.task("pass", "1", who="r1", code=None)
        self.assertEqual((self.main("a.txt"), (self.repo / ".git/MERGE_HEAD").exists()), ("one\n", True))
        self.write("b.txt", "both\n")
        self.commit("merged")
        self.task("land", "1", who="lead")
        self.assertEqual((self.main("a.txt"), self.main("b.txt")), ("x\n", "both\n"))

    def test_main_may_be_checked_out_nowhere(self):
        self.begun("x")
        self.item(1, "a.txt", "x\n")
        self.git("switch", "-qc", "side")
        self.task("pass", "1", who="r1")
        self.assertEqual((self.main("a.txt"), (self.repo / "a.txt").read_text()), ("x\n", "one\n"))

    def test_a_link_on_the_way_is_never_written_through(self):
        self.write("outside/file", "nobody's to change\n", self.home)
        copy = self.begun("x")
        self.write("content/dir/file", "new\n")
        (copy / "content/dir").symlink_to(self.home / "outside")
        self.write("a.txt", "x\n", copy)
        self.task("done", "1", "1", "x", "--live", "content/dir/file", cwd=copy, who="w1", code=None)
        self.assertEqual((self.home / "outside/file").read_text(), "nobody's to change\n")
        self.assertEqual((self.repo / "content/dir/file").read_text(), "new\n")

    def test_what_is_written_while_the_check_runs_stays(self):
        self.slow()
        copy = self.begun("x")
        self.write("a.txt", "x\n", copy)
        run = self.background("done", "1", "1", "x")
        self.until(self.runs.exists)
        self.write("b.txt", "late\n", copy)
        self.go.touch()
        said = run.communicate()[0]
        if self.one()["state"] == "running":
            self.assertIn("b.txt", said)
            self.task("done", "1", cwd=copy, who="w1")
        self.task("pass", "1", who="r1")
        self.assertEqual(self.main("a.txt"), "x\n")
        kept = self.git("log", "--all", "-p", "--format=") + (copy / "b.txt").read_text() if copy.exists() else self.git("log", "--all", "-p", "--format=")
        self.assertIn("late", kept, said)

    def test_a_done_that_was_cut_off_is_simply_run_again(self):
        self.slow()
        copy = self.begun("x")
        self.write("a.txt", "x\n", copy)
        for number in (signal.SIGTERM, signal.SIGKILL):
            run = self.background("done", "1", "1", "x")
            self.until(self.runs.exists)  # The builder goes on with it, and who asks again joins.
            run.send_signal(number)
            run.wait()
        lock = self.repo / ".git/worktrees/1/index.lock"
        lock.touch()  # As a killed git leaves it.
        os.utime(lock, (1, 1))
        self.go.touch()
        self.task("done", "1", "1", "x", cwd=copy, who="w1")
        self.assertIn("is on main", self.task("pass", "1", who="r1"))
        self.assertEqual((self.main("a.txt"), self.git("status", "--porcelain")), ("x\n", ""))

    def test_dropping_ends_a_check_that_runs(self):
        self.slow()
        self.write("a.txt", "x\n", self.begun("x"))
        run = self.background("done", "1", "1", "x")
        self.until(self.runs.exists)
        self.task("drop", "1", "not wanted", who="lead")
        self.assertNotEqual(run.wait(30), 0)
        self.assertEqual((self.one()["state"], self.main("a.txt")), ("dropped", "one\n"))

    def test_submodules(self):
        self.write(".gitconfig", '[protocol "file"]\nallow = always\n', self.home)
        part = self.home / "part"
        part.mkdir()
        self.git("init", "-q", "-b", "main", cwd=part)
        self.write("f.txt", "1\n", part)
        self.commit("one", part)
        self.git("submodule", "add", "-q", str(part), "sub")
        self.commit("sub")
        copy = self.begun("x")
        self.assertEqual((copy / "sub/f.txt").read_text(), "1\n")
        self.write("f.txt", "unsaved\n", copy / "sub")
        self.assertIn("commit it there", self.item(1, "a.txt", "x\n", code=1))
        # A commit that only the worker's copy has goes along with main.
        self.write("f.txt", "2\n", copy / "sub")
        self.commit("precious", copy / "sub")
        commit = self.git("rev-parse", "HEAD", cwd=copy / "sub").strip()
        self.land(text="x\n")
        self.assertIn(commit, self.git("ls-tree", "main", "sub"))
        self.git("cat-file", "-e", commit, cwd=self.repo / "sub")

    def test_a_copy_that_somebody_deleted_is_made_again(self):
        copy = self.begun("x", "y")
        self.item(1, "a.txt", "x\n")
        subprocess.run(["rm", "-rf", str(copy)], check=True)
        self.task("gone", "1", who="lead")
        self.assertEqual((self.begin(1, "w2") / "a.txt").read_text(), "x\n")

    def test_a_list_that_cannot_be_read_is_left_alone(self):
        self.write(".git/agent/tasks.json", "{ broken")
        said = self.task("add", "small x: x", "--new", "x", who="lead", code=1)
        self.assertIn("tasks.json", said)
        self.assertEqual((self.repo / ".git/agent/tasks.json").read_text(), "{ broken")

    def test_people_may_change_main_and_agents_may_not(self):
        self.git("switch", "-qc", "side")
        self.git("commit", "-q", "--allow-empty", "-m", "next")
        move = ["git", "update-ref", "refs/heads/main", "side"]
        for mark in ("CLAUDECODE", "CODEX_THREAD_ID", "ANTIGRAVITY_CONVERSATION_ID"):
            self.env[mark] = "1"
            self.assertIn("Not allowed: agents change main", self.call(move, code=None), mark)
            del self.env[mark]
        self.call(move)


if __name__ == "__main__":
    unittest.main()
