"""A proof that shows nothing is caught before a judge is paid, and a no to the proof alone leaves the work as it is."""
import unittest

from task_case import TaskCase

FIXED = 'printf "\\211PNG\\r\\n\\032\\n0000IHDRxIEND" > shot.png; echo shot.png'
SHOWS = '(printf "\\211PNG\\r\\n\\032\\n0000IHDR"; cat a.txt; printf IEND) > shot.png; cat a.txt; echo shot.png'


class Proof(TaskCase):
    def worked(self, proof, before=True):
        """A task whose work is written and not yet handed in."""
        self.task("add", "Change a", "--proof", proof)
        slot = self.begin()
        if before:
            self.task("proof", "1", cwd=slot, who="w1")
        self.write("a.txt", "two\n", slot)
        if not before:
            self.task("proof", "1", cwd=slot, who="w1")
        return slot

    def done(self, slot):
        """Opens the pictures as `done` asks, which is not what these tests are about."""
        said = self.task("done", "1", "Changed a", cwd=slot, who="w1", code=None)
        if "You did not look at these" in said:
            said = self.task("done", "1", "Changed a", cwd=slot, who="w1", code=None)
        return said

    def test_the_same_pictures_are_said_once(self):
        slot = self.worked(FIXED)
        said = self.done(slot)
        self.assertIn("byte for byte", said)
        self.assertEqual(self.one()["state"], "running")
        self.assertNotIn("byte for byte", self.done(slot))
        self.assertNotEqual(self.one()["state"], "running")

    def test_pictures_that_show_the_change_pass(self):
        self.assertNotIn("byte for byte", self.done(self.worked(SHOWS)))
        self.assertNotEqual(self.one()["state"], "running")

    def test_work_that_is_meant_to_look_the_same_is_not_asked(self):
        for kind in ("speed", "refactor", "rework"):
            with self.subTest(kind):
                self.tearDown()
                self.doCleanups()
                self.setUp()
                slot = self.worked(FIXED)
                self.book(lambda book: book["tasks"][0].update(kind=kind))
                self.assertNotIn("byte for byte", self.done(slot))

    def test_the_program_takes_a_true_before(self):
        slot = self.worked(SHOWS, before=False)
        self.assertTrue(self.one()["before"]["late"])
        said = self.done(slot)
        self.assertIn("on the version before it", said)
        before = self.one()["before"]
        self.assertFalse(before["late"])
        self.assertIn("one", before["text"])
        self.assertNotIn("byte for byte", said)
        self.assertEqual((slot / "a.txt").read_text(), "two\n")

    def test_a_no_to_the_proof_alone_keeps_the_work(self):
        self.task("add", "Change a", "--proof", SHOWS)
        slot = self.begin()
        self.task("proof", "1", cwd=slot, who="w1")
        self.write("a.txt", "two\n", slot)
        self.done(slot)
        self.assertIn("`proof:`", self.task("judge", who="j"))
        self.verdict(1, "no", "proof: the picture shows another page")
        self.assertNotIn("failed 1 time", self.task(who="lead"))  # Neither a stronger model nor more effort.
        said = self.task("start", "1", who="w2")
        self.assertIn("Repair only the proof, change no product file", said)
        self.assertTrue(self.one()["tries"][0]["proof_only"])

    def test_after_a_no_to_the_proof_the_work_gets_its_first_look(self):
        self.done(self.worked(SHOWS))
        self.verdict(1, "no", "proof: the picture shows another page")
        slot = self.begin(1, "w2")
        self.write("a.txt", "three\n", slot)
        self.task("done", "1", "Shown", cwd=slot, who="w2", code=None)
        self.task("done", "1", "Shown", cwd=slot, who="w2", code=None)
        self.verdict(1, "no", "The word is wrong")  # No number, and no `broke:`.
        slot = self.begin(1, "w3", "--why", "Another word")
        self.write("a.txt", "four\n", slot)
        self.task("done", "1", "Word", cwd=slot, who="w3", code=None)
        self.task("done", "1", "Word", cwd=slot, who="w3", code=None)
        self.assertIn("This is a second look", self.verdict(1, "no", "The colour is wrong", code=1))
        self.assertIn("This is a second look", self.verdict(1, "no", "The colour is wrong", "proof: cut off", code=1))
        self.verdict(1, "no", "1 still there", "proof: cut off")

    def test_late_pictures_stay_where_the_old_version_has_none(self):
        """The proof needs a file that the work adds."""
        self.task("add", "Change a", "--proof", f"cat new.txt && ({SHOWS})")
        slot = self.begin()
        self.write("new.txt", "n\n", slot)
        self.task("proof", "1", cwd=slot, who="w1")
        self.write("a.txt", "two\n", slot)
        self.assertNotIn("on the version before it", self.done(slot))
        before = self.one()["before"]
        self.assertTrue(before["late"] and before["pictures"])

    def test_a_no_to_the_work_too_counts_as_before(self):
        self.done(self.worked(SHOWS))
        self.verdict(1, "no", "proof: the picture shows another page", "The word is wrong")
        said = self.task("start", "1", who="w2")
        self.assertNotIn("Repair only the proof", said)
        self.assertFalse(self.one()["tries"][0]["proof_only"])


if __name__ == "__main__":
    unittest.main()
