"""A research task: a few lines for the user, the details for the next worker, finds that become tasks, corrections."""

import unittest

from task_case import TaskCase

ANSWER = ("Take the second way.\nIt is safe to start now.\nDetails:\n" + "Because of the log. " * 500 +
          "\nThe file holds 40 entries. THE END\n"
          'Next: fix: the date is off by one day, seen right when the page shows "today"\n'
          "Next: feature: an export of the list, seen right when a file comes out")


class Answers(TaskCase):
    def after_the_intro(self, screen):
        """How long the screen is for a lead that has had the long text: then two lines stand in its place."""
        return 250 + len(screen[screen.index("Now: "):])

    def hand_in(self, words, code=0):
        self.task("add", "Which way should we take?", "--as", "answer")
        self.slot = self.begin()
        self.task(who="lead")  # What the lead is told only once.
        return self.task("done", "1", words, cwd=self.slot, who="w1", code=code)

    def judge(self, *more, code=0):
        self.task("judge", who="j")
        return self.task("judge", "1", "yes", "--checked", "tried it", *more, who="j", code=code)

    def test_the_lead_sees_the_short_part_and_where_the_rest_is(self):
        self.hand_in(ANSWER)
        self.judge()
        screen = self.task(who="lead")
        for part in ("Take the second way.", "It is safe to start now.", "agent task show 1", "as they stand"):
            self.assertIn(part, screen)
        self.assertNotIn("Because of the log", screen)
        self.assertLess(self.after_the_intro(screen), 1850, screen)
        rest = self.task("show", "1")
        self.assertIn("THE END", rest)

    def test_the_largest_answer_still_fits_the_screen(self):
        lines = "\n".join("a long line for the user " * 3 + str(n) for n in range(5))
        finds = "\n".join(f"Next: fix: {n} " + "a long find about one thing " * 5 for n in range(9))
        self.hand_in(f"{lines}\nDetails:\n{finds}")
        self.judge()
        screen = self.task(who="lead")
        self.assertIn("and 4 more", screen)
        self.assertLess(self.after_the_intro(screen), 1850, screen)

    def test_an_answer_without_the_short_part_is_refused_once(self):
        said = self.hand_in("Take the second way, because of the log.", code=1)
        self.assertIn("at most 5 plain lines", said)
        self.task("done", "1", "Take the second way, because of the log.", cwd=self.slot, who="w1")
        self.judge()
        # Written without the two parts, as older answers were, it is still read.
        self.assertIn("because of the log", self.task(who="lead"))

    def test_too_many_lines_for_the_user_are_refused(self):
        said = self.hand_in("one\ntwo\nthree\nfour\nfive\nsix\nDetails:\nx", code=1)
        self.assertIn("6 lines", said)
        # Nothing is lost: the same words are kept.
        self.task("done", "1", cwd=self.slot, who="w1")
        self.assertEqual(self.one()["state"], "judging")

    def test_a_yes_with_corrections_changes_the_kept_answer(self):
        self.hand_in(ANSWER)
        self.assertIn("Not in the answer", self.judge("--fix", "41 entries | 40 entries | list.txt", code=1))
        self.assertIn("three things", self.judge("--fix", "40 entries", code=1))
        self.judge("--fix", "40 entries | 42 entries | wc on list.txt", "--fix", "second way | second of three ways | the log")
        kept = self.one()["message"]
        self.assertIn("The file holds 42 entries [judge].", kept)
        screen = self.task(who="lead")
        self.assertIn("Take the second of three ways [judge].", screen)
        self.assertIn("The judge corrected: 40 entries -> 42 entries", screen)

    def test_a_correction_stays_when_the_answer_has_files_too(self):
        self.task("add", "Which way should we take?", "--as", "answer")
        slot = self.begin()
        self.write("notes.md", "40 entries\n", slot)
        self.task("done", "1", ANSWER, cwd=slot, who="w1")
        self.judge("--fix", "40 entries. | 42 entries. | wc")
        self.until(lambda: self.one()["state"] == "accepted")
        self.assertIn("42 entries. [judge]", self.one()["message"])

    def test_words_said_again_need_the_short_part_too(self):
        self.hand_in(ANSWER)
        said = self.task("done", "1", "Take the first after all.", cwd=self.slot, who="w1", code=1)
        self.assertIn("at most 5 plain lines", said)

    def test_a_no_takes_no_corrections(self):
        self.hand_in(ANSWER)
        self.task("judge", who="j")
        said = self.task("judge", "1", "no", "the question is open", "--fix", "a | b | c", "--checked", "x", who="j", code=1)
        self.assertIn("`--fix` goes with a yes", said)

    def test_finds_are_offered_and_added_only_on_confirmation(self):
        self.hand_in(ANSWER)
        self.judge()
        screen = self.task(who="lead")
        self.assertIn("1. agent task add \"the date is off by one day", screen)
        self.assertIn("--as fix", screen)
        self.assertIn("--as feature", screen)
        self.assertEqual(len(self.book()["tasks"]), 1)
        self.assertIn("from 1 to 2", self.task("told", "1", "--add", "3", code=1))
        self.task("told", "1", "--add", "2")
        tasks = self.book()["tasks"]
        self.assertEqual([task["kind"] for task in tasks], ["answer", "feature"])
        self.assertIn("agent task show 1", tasks[1]["words"][0])
        self.assertNotIn("Numbered finds", self.task(who="lead"))
        self.assertIn("no finds to add", self.task("told", "1", "--add", "all", code=1))

    def test_all_finds_at_once_and_none(self):
        self.hand_in(ANSWER)
        self.judge()
        self.task("told", "1", "--add", "all")
        self.assertEqual([task["kind"] for task in self.book()["tasks"]], ["answer", "fix", "feature"])

    def test_an_unknown_left_open_is_accepted(self):
        self.hand_in("Take the second way.\nHow long it takes is not known.\nDetails:\nTried once.\nNext: speed: time it, seen right with a number")
        said = self.task("judge", who="j")
        self.assertIn("Only stop for failure in normal use", said)
        self.task("judge", "1", "yes", "--checked", "tried it", who="j")
        self.assertEqual(self.one()["state"], "accepted")


if __name__ == "__main__":
    unittest.main()
