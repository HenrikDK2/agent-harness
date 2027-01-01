"""Begun work gets free places first, "now" goes before it, the judge's third no ends a way, a brief does not repeat the rules,
a matter of taste is asked about once, and one command shows what came in."""

from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
from task_case import BRIEF, TaskCase
import test_task_finish
from test_task_finish import worker

NO = {"who": "old", "at": 1.0, "model": "", "failed": "the judge said: no"}
RULE = "Never open any window while you test the application."
REPEATS = "Keep: the saved files of the user stay as they are now.\nNever open a window while you test the application."


class Finish(TaskCase):
    add, change, offered = (test_task_finish.FinishFirst.add, test_task_finish.FinishFirst.change, test_task_finish.FinishFirst.offered)

    def test_free_places_are_filled_begun_work_first_and_the_lead_hears_of_the_new_wish_once(self):
        self.add(4)
        self.change(t3=worker(1000.0), t4=worker(2000.0))
        said = self.task(who="lead")
        self.assertEqual(self.offered(said), [3, 4])
        self.assertIn("task 1, 2 waits until begun work has its workers", said)
        self.assertNotIn("waits until begun work", self.task(who="lead"))

    def test_a_new_task_starts_when_the_begun_ones_are_busy_or_waiting(self):
        self.add(4)
        self.begin(1, "w1")
        self.change(t2=worker(1.0, state="asking", question="Oak?", only="files"))
        self.assertEqual(self.offered(self.task(who="lead")), [3])

    def test_now_goes_first(self):
        self.add(4)
        self.change(t1=worker(1000.0), t2=worker(2000.0))
        self.task("tell", "4", "now", who="lead")
        self.assertEqual(self.offered(self.task(who="lead"))[0], 4)

    def test_the_third_no_shows_the_ways_out_and_a_first_stage_pass_starts_anew(self):
        self.add(2)
        nearer = {**NO, "closer": True}
        self.change(t1={"tries": [NO, nearer, nearer]}, t2={"tries": [NO, NO, {**NO, "failed": "", "ended": "All before strike passed"}, NO]})
        said = self.task(who="lead")
        for way in ("agent task tell 1", "Cut it smaller", "Try another method", "Ask the user ONE question", "agent task drop 1"):
            self.assertIn(way, said)
        self.assertNotIn(1, self.offered(said))
        self.assertIn("Trying again will not help", self.task("start", "1", "--why", "again", who="w1", code=1))
        self.task("start", "2", "--why", "again", who="w2")

    def test_many_stopped_tasks_are_named_in_one_block(self):
        self.add(7)
        self.change(**{f"t{number}": {"tries": [NO, NO, NO]} for number in range(1, 8)})
        said = self.task(who="lead")
        self.assertEqual(said.count("another try will not help"), 5)
        self.assertIn("and 2 more after that", said)
        self.assertEqual(said.count("Cut it smaller"), 1)
        self.assertIn("agent task drop ID", said)

    def test_a_brief_that_repeats_a_rule_is_refused_once(self):
        self.write("AGENTS.md", f"# Rules\n- {RULE}\n")
        self.add(1)
        brief = BRIEF.split("Keep:")[0] + REPEATS
        said = self.task("brief", "1", brief, code=1)
        self.assertIn("The worker gets the rules anyway", said)
        self.assertIn("Never open a window", said)
        self.task("brief", "1", brief)

    def test_a_long_brief_is_refused_once(self):
        self.add(1)
        brief = BRIEF + " Also the little red barn number." * 40
        self.assertIn("about 1200 do", self.task("brief", "1", brief, code=1))
        self.task("brief", "1", brief)

    def test_a_new_screen_nobody_said_the_use_of_is_asked_about_once(self):
        said = self.task("add", "Make a settings screen for the app", "--as", "screen", brief=False)
        self.assertIn("who uses it, and for what", said)
        self.task("tell", "1", "Only me, to pick the colors", who="lead")
        self.assertNotIn("who uses it", self.task(who="lead"))
        self.assertNotEqual(self.one()["state"], "asking")
        said = self.task("add", "Make a login screen so that users can sign in", "--as", "screen", brief=False)
        self.assertNotIn("who uses it", said)

    def test_one_call_shows_both_workers_that_finished(self):
        self.add(3)
        self.task()
        self.finish(1, "w1")
        self.finish(2, "w2", file="b.txt")
        self.begin(3, "w3")
        said = self.task()
        self.assertIn("Came in", said)
        for key in (1, 2):
            self.assertRegex(said, rf"(?m)^ +{key} [a-z]")
        self.assertLess(len(said), 1850)
        self.assertNotIn("Came in", self.task())


if __name__ == "__main__":
    unittest.main()
