"""A wish goes to the tasks it is about, and a start text holds only what says something for its task. All made up."""
import unittest

from task_case import TaskCase

SMOKE = "Sparks and smoke from the kiln must drift like the real thing"
OTHERS = "1 more wish, not for this: kiln. Yours after all? agent task always --for TOPIC"


class Topics(TaskCase):
    def start(self, key):
        return self.task("start", str(key), who=f"w{key}")

    def hand_in(self, key, file):
        slot = self.env_cache() / str(self.one(key)["slot"])
        self.write(file, "new\n", slot)
        self.task("done", str(key), "Changed", cwd=slot, who=f"w{key}")

    def some_tasks(self):
        for words in ("Kiln sparks drift too fast", "Paint the fence", "Sort the drawers", "Count the apples", "Fold the map", "Wax the floor",
                      "Sparks reach the kiln roof", "Empty the drawers", "Water the roses", "Mend the gate"):
            self.task("add", words)

    def test_a_wish_for_topics_goes_to_the_tasks_that_have_one_and_the_judge_gets_the_same(self):
        self.task("always", SMOKE, "--for", "Kiln,smoke puff", who="lead")
        self.assertIn(f"{SMOKE}  [kiln, smoke puff]", self.task(who="lead"))
        # A plural, another ending, and the parts of a file name, also those set apart by a capital only.
        for words in ("Two kilns stand crooked", "Tidy play/kiln_door.rs", "Rename openKilnDoor", "The smoke puffs are grey", "Sweep the yard"):
            self.task("add", words)
        for key in (1, 2, 3, 4):
            said = self.start(key)
            self.assertIn(SMOKE, said)
            self.assertNotIn("not for this", said)
            self.task("drop", str(key), "enough")
        said = self.start(5)
        self.assertNotIn(SMOKE, said)
        self.assertIn(OTHERS, said)
        # What was not passed on a worker can read, and nothing else changes by it.
        slot = self.env_cache() / str(self.one(5)["slot"])
        self.assertIn(f"  - {SMOKE}", self.task("always", "--for", "kilns", cwd=slot, who="w5"))
        self.assertIn("No wish for that", self.task("always", "--for", "apples", cwd=slot, who="w5"))
        self.assertIn("Only the manager", self.task("always", "1=all-work", "--for", "1=all-work", cwd=slot, who="w5", code=1))
        self.hand_in(5, "a.txt")
        judged = self.task("judge", who="j")
        self.assertNotIn(SMOKE, judged)
        self.assertIn(OTHERS, judged)

    def test_a_tool_for_a_task_is_about_what_that_task_is_about(self):
        self.task("always", SMOKE, "--for", "kiln", who="lead")
        self.task("add", "Kiln doors stick")
        self.task("add", "Make a hinge gauge")
        self.task("add", "Sweep the yard")
        self.book(lambda book: book["tasks"][1].update(asked_by=1))
        self.task("drop", "1", "enough")
        self.assertIn(SMOKE, self.start(2))
        self.assertNotIn(SMOKE, self.start(3))

    def test_the_topics_are_looked_at_again_when_the_words_change(self):
        self.task("always", SMOKE, "--for", "kiln", who="lead")
        self.task("add", "Sweep the yard")
        self.assertNotIn(SMOKE, self.start(1))
        self.task("tell", "1", "Around the kiln too", who="lead")
        self.assertIn(SMOKE, self.task(cwd=self.env_cache() / str(self.one()["slot"]), who="w1"))

    def test_a_new_wish_takes_its_own_topics_and_a_general_one_stays_for_all(self):
        self.some_tasks()
        said = self.task("always", "Kiln sparks want a warm glow", who="lead")
        self.assertIn("Only for tasks about: kiln, sparks. Wrong? agent task always 1 --for OTHER,WORDS or all-work", said)
        self.assertEqual(self.book()["always_for"], {"Kiln sparks want a warm glow": "kiln,sparks"})
        for wish in ("Never let kiln sparks reach the fence", "Kiln sparks, and every system like them, stay cheap", "Test kiln sparks in a small window", "Stop firing the kiln until the sparks are caught", "Say it shortly"):
            self.assertIn("pass on in the words", self.task("always", wish, who="lead"))
        self.assertEqual(len(self.book()["always_for"]), 1)
        # Nobody has marked anybody's wish, so the one who reads it is still told to leave what is not for them.
        self.assertIn("is not for you", self.start(2))
        self.assertIn("--for is", self.task("always", "1", "--for", "me", code=1))
        self.assertIn("--for is", self.task("always", "1", "--for", "looked-at", code=1))

    def test_the_manager_takes_the_topics_of_all_old_wishes_with_one_command(self):
        self.some_tasks()
        self.book(lambda book: book.update(always=["Never break the fence", "Kiln sparks want a warm glow", "Apples belong to the drawers"]))
        screen = self.task(who="lead")
        command = 'agent task always --for "2=kiln,sparks; 3=drawers"'
        self.assertNotIn("apples=", screen)
        self.assertIn(command, screen)
        self.assertNotIn(command, self.task(who="lead"))  # Once.
        self.assertIn("Never break the fence", self.start(3))
        self.assertIn("Kiln sparks want", self.start(4))  # Until it is taken, all get all.
        # A typo takes nothing.
        self.assertIn("Which wish", self.task("always", "--for", "2=kiln; 9=fence", who="lead", code=1))
        self.assertNotIn("always_for", self.book())
        # Taken with a correction.
        said = self.task("always", "--for", "2=kiln; 3=drawers,apples; 1=all-work", who="lead")
        self.assertIn("2. Kiln sparks want a warm glow  [kiln]", said)
        self.assertIn("3. Apples belong to the drawers  [drawers, apples]", said)
        self.assertIn("1. Never break the fence\n", said)

    def test_only_what_is_new_or_fell_short_is_researched(self):
        twice = lambda why: [{"who": "a", "at": 0, "why": "", "failed": why}] * 2
        forgotten = "the judge said: the proof is missing; the record does not show the file"
        ugly = "the judge said: wish: the water looks flat, at the shore"
        for words, kind, why in (("Archive the old notes", "feature", ugly), ("Add a tide", "small", ugly), ("Add a harbour", "feature", forgotten), ("Add a ferry", "feature", ugly)):
            self.task("add", words, "--as", kind)
            self.book(lambda book: book["tasks"][-1].update(tries=twice(why)))
        full, short = "falls short here, so research it first", "Research online first how the best do it today"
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
        self.assertIn("New, or to better a result that fell short? Then no dated source for the choice is a no.", judged)
        self.assertNotIn("It was to be researched first", judged)

    def test_an_answer_builds_nothing(self):
        self.task("add", "Where is the fence painted", "--as", "answer")
        said = self.start(1)
        for noise in ("quick builds", "Name each", "esearch"):
            self.assertNotIn(noise, said)


if __name__ == "__main__":
    unittest.main()
