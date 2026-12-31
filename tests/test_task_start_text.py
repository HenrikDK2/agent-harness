"""A start text holds only what says something for its task. All made up."""
import unittest

from task_case import TaskCase


class StartText(TaskCase):
    def start(self, key):
        return self.task("start", str(key), who=f"w{key}")

    def hand_in(self, key, file):
        slot = self.env_cache() / str(self.one(key)["slot"])
        self.write(file, "new\n", slot)
        self.task("done", str(key), "Changed", cwd=slot, who=f"w{key}")

    def test_only_what_is_new_or_fell_short_is_researched(self):
        twice = lambda why: [{"who": "a", "at": 0, "why": "", "failed": why}] * 2
        forgotten = "the judge said: the proof is missing; the record does not show the file"
        ugly = "the judge said: wish: the water looks flat, at the shore"
        for words, kind, why in (("Archive the old notes", "feature", ugly), ("Add a tide", "small", ugly), ("Add a harbour", "feature", forgotten), ("Add a ferry", "feature", ugly)):
            self.task("add", words, "--as", kind)
            self.book(lambda book: book["tasks"][-1].update(tries=twice(why)))
        full, short = "falls short here, so research it first", "Let a scout look online first how the best do it today"
        for key, has, lacks in ((1, "", "esearch"), (2, "", "esearch"), (3, short, full), (4, full, short)):
            said = self.task("start", str(key), "--why", "again", who=f"w{key}")
            self.assertIn(has, said)
            self.assertNotIn(lacks, said)
            # What builds nothing new needs no word on building it well, and a small change no word on a long run.
            self.assertEqual("One system for one job" in said, key > 2, said)
            self.assertEqual("One run gets every fault" in said, key > 2, said)
            self.task("drop", str(key), "enough")

    def test_the_judge_is_told_of_research_as_the_worker_was(self):
        self.task("add", "Add a harbour", "--as", "feature")
        self.start(1)
        self.hand_in(1, "a.txt")
        judged = self.task("judge", who="j")
        self.assertIn("Was it to better something that fell short? Then no dated source for the choice is a no.", judged)
        self.assertNotIn("It was to be researched first", judged)

    def test_an_answer_builds_nothing(self):
        self.task("add", "Where is the fence painted", "--as", "answer")
        said = self.start(1)
        for noise in ("quick builds", "Name each", "esearch"):
            self.assertNotIn(noise, said)


if __name__ == "__main__":
    unittest.main()
