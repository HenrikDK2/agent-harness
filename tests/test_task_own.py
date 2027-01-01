"""Live files over several tries: what a try left unsaved stays the task's to hand in, and the manager can give a task
live files whose beginning nobody knows any more."""
import unittest

from task_case import TaskCase


class Own(TaskCase):
    def setUp(self):
        super().setUp()
        self.write("content/old.md", "main\n")
        self.git("add", ".")
        self.git("commit", "-qm", "content")

    def listed(self, *names):
        self.write("tmp/list", "".join(f"{self.git('hash-object', name).strip()} {name}\n" for name in names), self.repo.parent)
        return str(self.repo.parent / "tmp/list")

    def refused_try(self):
        """A try that wrote live files, handed in nothing, and got a no."""
        self.task("add", "Story", "--proof", "true")
        self.begin()
        self.write("content/old.md", "story\n")
        self.write("content/new.md", "story\n")
        said = self.task("done", "1", "x", "--others", who="w1", code=1)
        self.assertIn("You hand in NOTHING", said)
        self.assertIn("content/new.md", said)
        self.task("done", "1", "x", "--others", who="w1")
        self.verdict(1, "no", 'said: "Story" was missed: attach the files')

    def test_a_later_try_can_hand_in_what_an_earlier_one_left(self):
        self.refused_try()
        self.write("content/user.md", "the user's\n")  # Between the tries, so never this task's.
        self.begin(1, "w2")
        self.assertIn("someone else's", self.task("done", "1", "x", "content/user.md", who="w2", code=1))
        self.assertNotIn("user.md", self.task("done", "1", "x", "content/old.md", "content/new.md", who="w2"))
        self.assertEqual(self.git("show", "main:content/old.md") + self.git("show", "main:content/new.md"), "story\nstory\n")
        self.assertEqual(self.git("status", "--porcelain"), "?? content/user.md\n")

    def lost(self):
        """As tasks were before: nothing tells that the edits are its own."""
        self.refused_try()
        self.book(lambda book: book["tasks"][0].pop("waved"))

    def test_the_manager_gives_live_files_as_they_stand(self):
        self.lost()
        self.write("content/user.md", "the user's\n")
        said = self.task("own", "1", self.listed("content/old.md", "content/new.md"))
        self.assertIn("owns these 2 live files", said)
        slot = self.begin(1, "w2")
        self.assertIn("only the manager", self.task("own", "1", "x", cwd=slot, who="w2", code=1).lower())
        self.task("done", "1", "x", who="w2")
        self.assertEqual(self.git("show", "main:content/old.md") + self.git("show", "main:content/new.md"), "story\nstory\n")
        self.assertEqual(self.git("status", "--porcelain"), "?? content/user.md\n")
        self.assertEqual((self.repo / "content/user.md").read_text(), "the user's\n")
        self.assertFalse(self.one().get("claimed"))

    def test_without_it_the_files_are_refused(self):
        self.lost()
        self.begin(1, "w2")
        self.assertIn("agent task own", self.task("done", "1", "x", "content/old.md", who="w2", code=1))

    def test_what_changed_since_is_refused(self):
        self.lost()
        names = ("content/old.md", "content/new.md")
        before = self.listed(*names)
        self.write("content/old.md", "drift\n")
        self.assertIn("is not as listed", self.task("own", "1", before, code=1))
        self.assertFalse(self.one().get("claimed"))
        self.task("own", "1", self.listed(*names))
        self.write("content/new.md", "drift\n")  # Before the worker began.
        self.begin(1, "w2")
        self.assertIn("before you began", self.task("done", "1", "x", "content/new.md", who="w2", code=1))
        self.task("own", "1", self.listed(*names))
        self.write("content/new.md", "the worker's\n")  # Its own edit has to be said.
        self.assertIn("changed since you began", self.task("done", "1", "x", who="w2", code=1))
        self.task("done", "1", "x", "content/new.md", who="w2")
        self.assertEqual(self.git("show", "main:content/old.md") + self.git("show", "main:content/new.md"), "drift\nthe worker's\n")

    def test_another_task_s_work_is_taken_only_when_said(self):
        self.lost()
        self.task("add", "Other")
        self.book(lambda book: book["tasks"][1].update(files=["content/old.md"]))
        listed = self.listed("content/old.md")
        self.assertIn("--with 2", self.task("own", "1", listed, code=1))
        self.assertFalse(self.one().get("claimed"))
        self.assertIn("tasks 2 may have left in them", self.task("own", "1", listed, "--with", "2"))
        slot = self.begin(2, "w2")
        self.write("content/new.md", "someone's\n")
        self.assertIn("while tasks 2 ran", self.task("own", "1", self.listed("content/new.md")))  # No proof that it was task 2, so said and not refused.
        self.write("content/old.md", "other\n")
        self.assertIn("lands with task 1", self.task("done", "2", "x", "content/old.md", cwd=slot, who="w2", code=1))

    def test_a_file_given_on_has_one_owner_and_the_rest_stays(self):
        self.lost()
        self.task("add", "Other", "--proof", "true")
        self.task("own", "1", self.listed("content/old.md", "content/new.md"))
        listed = self.listed("content/old.md")
        self.assertIn("--with 1", self.task("own", "2", listed, code=1))
        self.assertEqual(len(self.one()["claimed"]), 2)
        self.assertIn("1 from task 1, which keeps 1", self.task("own", "2", listed, "--with", "1"))
        self.assertEqual((list(self.one()["claimed"]), list(self.one(2)["claimed"])), (["content/new.md"], ["content/old.md"]))
        self.assertEqual((self.repo / "content/old.md").read_text(), "story\n")
        self.begin(2, "w2")
        self.task("done", "2", "x", who="w2")  # It names nothing, and is not refused.
        self.assertEqual(self.git("show", "main:content/old.md"), "story\n")
        self.begin(1, "w3")
        self.task("done", "1", "y", who="w3")
        self.assertEqual(self.git("show", "main:content/new.md"), "story\n")

    def test_a_bad_list_gives_nothing(self):
        self.lost()
        for line, why in (("", "empty"), ("abc content/old.md", "Not an object"), (f"{'a' * 40} ../x", "Paths begin"), (f"{self.git('hash-object', 'a.txt').strip()} a.txt", "no unsaved edit")):
            self.write("tmp/list", line, self.repo.parent)
            self.assertIn(why, self.task("own", "1", str(self.repo.parent / "tmp/list"), code=1))
        self.assertFalse(self.one().get("claimed"))

    def test_a_deleted_file_can_be_given(self):
        self.lost()
        (self.repo / "content/old.md").unlink()
        self.write("tmp/list", "deleted content/old.md\n", self.repo.parent)
        self.task("own", "1", str(self.repo.parent / "tmp/list"))
        self.begin(1, "w2")
        self.task("done", "1", "x", "--others", who="w2")
        self.git("cat-file", "-e", "main:content/old.md", code=128)


if __name__ == "__main__":
    unittest.main()
