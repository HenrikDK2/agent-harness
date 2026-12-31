"""The words of a `done`: a refused one need not be typed again, and until the judge answers they can be said better."""

from task_case import CHECKED
from test_task_wait import Stage

KEPT = "leave them out: agent task done {} [--others]"


class Words(Stage):
    def slot(self):
        return self.env_cache() / str(self.one()["slot"])

    def work(self, text, number="1"):
        slot = self.slot()
        self.write("a.txt", text, slot)
        self.task("proof", number, "cp a.txt shot.png; echo shot.png", cwd=slot, who="w1")
        return slot

    def done(self, *args, cwd=None, code=0, who="w1"):
        return self.task("done", *args, cwd=cwd or self.repo, who=who, code=code)

    def test_a_refused_done_keeps_what_was_said_for_this_try_only(self):
        slot = self.slot()
        said = self.done("1", "Draw the first knight", cwd=slot, code=1)
        self.assertIn(KEPT.format("1"), said)
        self.work("pieces\n")
        self.done("1", "--others", cwd=slot)
        self.assertEqual(self.one()["message"], "Draw the first knight")

        self.verdict(1, "no", "tool: rough")
        self.task("wait", "1", who="w1")
        self.assertEqual(len(self.one()["tries"]), 2)
        slot = self.slot()
        self.assertIn("Say it in words", self.done("1.2", cwd=slot, code=1))  # Not the first try's.
        (slot / "a.txt").unlink()
        said = self.done("1.2", "Draw the second knight", cwd=slot, code=1)  # `done` runs the proof, which shows nothing.
        self.assertIn("no path of a picture", said)
        self.assertIn(KEPT.format("1.2"), said)
        self.assertIn("Another worker", self.done("1.1", cwd=slot, code=1))
        self.work("better\n", "1.2")
        self.done("1.2", "--others", cwd=slot)
        self.assertEqual(self.one()["message"], "Draw the second knight")

    def test_while_the_judge_looks_the_worker_may_say_it_better(self):
        slot = self.work("pieces\n")
        self.done("1", "An old claim", cwd=slot)
        self.assertIn("Another worker", self.done("1", "Not my work", code=1, who="w2"))

        self.done("1", "A claim before anyone looked")
        self.assertIn("A claim before anyone looked", self.task("judge", who="j"))
        self.done("1", "The claim as it is")
        refused = self.task("judge", "1", "no", "tool: rough", *CHECKED, who="j", code=1)
        self.assertIn("your verdict is not taken. Claimed now: The claim as it is", refused)
        self.assertEqual((self.one()["state"], self.one()["finished"]), ("judging", "The claim as it is"))
        self.task("judge", "1", "no", "tool: rough", *CHECKED, who="j")
        self.assertEqual(self.one()["state"], "open")
        self.assertIn("not running", self.done("1", "Too late", code=1))

    def test_the_words_stay_once_the_copy_has_changed(self):
        slot = self.work("pieces\n")
        self.done("1", "An old claim", cwd=slot)
        self.write("a.txt", "more\n", slot)
        self.assertIn("changed since you handed in", self.done("1", "A new claim", code=1))
        self.git("add", "a.txt", cwd=slot)
        self.git("commit", "-qm", "more", cwd=slot)
        self.assertIn("changed since you handed in", self.done("1", "A new claim", code=1))
        self.assertEqual(self.one()["message"], "An old claim")

    def test_a_second_try_may_say_it_better_too(self):
        self.done("1", "First", cwd=self.work("pieces\n"))
        self.verdict(1, "no", "tool: rough")
        self.task("wait", "1", who="w1")
        self.done("1.2", "Second", cwd=self.work("better\n", "1.2"))
        self.assertIn("Another worker", self.done("1.1", "Of the first", code=1))
        self.done("1.2", "Second, said better")
        self.assertEqual(self.one()["message"], "Second, said better")
