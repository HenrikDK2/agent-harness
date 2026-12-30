"""Each kind of work has its own way. The manager chooses, and `agent task` follows it."""

from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
from task_case import AGENT, ROOT, TaskCase

sys.path.insert(0, str(ROOT / "lib/task"))
from workflows import LOOKS, kinds


class Kinds(TaskCase):
    def setUp(self):
        super().setUp()
        self.write("ref.png", "wanted")

    def draw(self, key, text, who="w1", *more):
        """One round of a worker: change it, show it, hand it in."""
        slot = self.begin(key, who, *more)
        self.write("a.txt", text, slot)
        self.task("proof", str(key), "cp a.txt shot.png; echo shot.png", cwd=slot, who=who)
        return self.task("done", str(key), "Draw it", cwd=slot, who=who)

    def main_has(self, name="a.txt"):
        return self.git("show", f"main:{name}")

    def test_every_workflow_is_complete(self):
        self.assertEqual({"small", "plan", "fix", "feature", "screen", "art", "speed", "rework", "text", "answer"}, set(kinds()))
        for name, flow in kinds().items():
            self.assertEqual(flow["name"], name)
            self.assertIn(flow["look"], LOOKS)
            self.assertTrue(flow["for"] and flow["worker"] and flow["work"], name)
            self.assertEqual(bool(flow["judge"]), flow["look"] != "none", name)

    def test_nothing_is_added_without_a_kind(self):
        said = self.call([AGENT, "task", "add", "A page for prices"], None, None, 1)
        for name in kinds():
            self.assertIn(f"  {name}", said)
        self.assertIn("Accepted: none", self.task("show"))
        self.assertNotIn(" open ", self.task("show"))
        self.assertIn("kind of work", self.task("add", "A page", "--as", "website", code=1))

    def test_older_tasks_get_a_kind_before_they_start(self):
        self.task("add", "One", "--as", "fix")
        self.book(lambda book: book["tasks"][0].pop("kind"))
        self.assertIn("Choose how each", self.task())
        self.assertIn("Nobody chose", self.task("start", "1", who="w1", code=1))
        self.task("as", "art", "1", "--like", "ref.png")
        self.assertEqual((self.one()["kind"], len(self.one()["reference"])), ("art", 1))
        self.assertIn("(art), strong model", self.task())

    def test_a_worker_gets_the_way_of_its_own_kind(self):
        self.task("add", "The command list", "--as", "feature")
        self.task("add", "The home page", "--as", "screen")
        command, page = self.task("start", "1", who="w1"), self.task("start", "2", who="w2")
        self.assertIn("thinnest version", command)
        self.assertNotIn("NOW:", command)
        self.assertIn("NOW: LAYOUT", page)

    def test_art_without_a_picture_asks_the_user_once(self):
        self.assertIn("waits for the user", self.task("add", "A knight", "--as", "art"))
        self.assertIn("What should it look like?", self.task())
        self.task("tell", "1", "You may choose")
        self.assertEqual(self.one()["state"], "open")
        self.assertIn("three quick", self.task("start", "1", who="w1"))

    def test_the_lead_can_give_the_picture(self):
        self.task("add", "A knight", "--as", "art")
        self.task("as", "art", "1", "--like", "ref.png")
        self.assertEqual((self.one()["state"], len(self.one()["reference"])), ("open", 1))

    def test_what_people_look_at_is_judged_stage_by_stage_before_it_is_built(self):
        self.task("add", "A knight like ref.png", "--as", "art")
        self.assertIn("judge looks at it next", self.draw(1, "shape\n"))
        self.assertEqual((self.one()["state"], self.main_has()), ("judging", "one\n"))
        self.assertIn("Not built and not on main yet", self.task("judge", who="j"))
        self.assertIn("its stage", self.verdict(1, "no", "the thumb is thin", code=1))
        self.assertIn("only the `shape:`", self.verdict(1, "no", "surface: too shiny", "shape: the head is too big", code=1))
        self.assertIn("three largest", self.verdict(1, "no", *(f"shape: {part}" for part in ("head", "hip", "arms", "legs")), code=1))
        self.verdict(1, "no", "shape: the head is a fifth too wide")
        self.assertIn("Send it to that one", self.task())
        self.draw(1, "better\n")
        self.verdict(1, "no", "part: the nose is flat")
        self.assertEqual([bool(each.get("failed")) for each in self.one()["tries"]], [True, False])  # The next stage is no failure.
        self.assertIn("NOW: PART", self.task("start", "1", who="w1"))
        self.draw(1, "nose\n")
        self.assertEqual(self.main_has(), "one\n")
        self.verdict(1, "yes")
        self.until(lambda: self.one()["state"] == "accepted")
        self.assertEqual(self.main_has(), "nose\n")
        self.assertIn("Accepted by the judge", self.task())

    def test_what_the_build_refuses_needs_no_second_look(self):
        self.task("add", "A page", "--as", "screen")
        self.draw(1, "a bug\n")
        self.verdict(1, "yes")
        self.until(lambda: self.one()["state"] == "open")
        self.assertIn("could not land", self.task("start", "1", who="w1"))
        slot = self.env_cache() / str(self.one()["slot"])
        self.write("a.txt", "good\n", slot)
        self.task("done", "1", "Repair it", cwd=slot, who="w1")
        self.assertEqual((self.one()["state"], self.main_has()), ("accepted", "good\n"))

    def test_the_judge_must_have_something_to_look_at(self):
        self.task("add", "A page", "--as", "screen")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        self.assertIn("has to see it", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.task("proof", "1", "true", cwd=slot, who="w1")
        self.assertIn("no path of a picture", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.assertEqual(self.one()["state"], "running")

    def test_the_user_can_send_back_what_was_seen(self):
        self.task("add", "A page", "--as", "screen")
        self.draw(1, "x\n")
        self.task("tell", "1", "The button is gone")
        self.assertEqual((self.one()["state"], self.one()["see"]), ("open", ""))
        self.assertIn("The button is gone", self.task("start", "1", who="w1"))

    def test_a_small_edit_needs_no_judge(self):
        self.task("add", "Say two", "--as", "small")
        self.finish(text="two\n")
        self.assertEqual((self.one()["state"], self.main_has()), ("accepted", "two\n"))

    def test_a_small_edit_of_the_check_is_judged(self):
        self.task("add", "Check less", "--as", "small")
        self.finish(text="exit 0\n", file="check.sh")
        self.assertEqual(self.one()["state"], "judging")

    def test_an_answer_needs_no_files(self):
        self.task("add", "Which one?", "--as", "answer")
        slot = self.begin()
        self.task("done", "1", "Take the second. " + "Because. " * 100 + "THE END", cwd=slot, who="w1")
        self.assertIn("THE END", self.task("judge", who="j"))
        self.task("judge", "1", "yes", "--checked", "tried it", who="j")
        self.assertIn("THE END", self.task())

    def test_the_lead_sees_the_kinds_and_adds_what_a_plan_names(self):
        self.assertIn("  plan ", self.task())
        self.task("add", "A shop on the web", "--as", "plan")
        slot = self.begin()
        self.task("done", "1", 'agent task add "One product can be bought" --as screen', cwd=slot, who="w1")
        self.verdict(1, "yes")
        said = self.task()
        self.assertIn("Add those tasks now", said)
        self.assertIn("One product can be bought", said)

    def test_no_general_advice_against_the_stages(self):
        self.task("add", "A page", "--as", "screen")
        self.assertNotIn("every sentence", self.task("start", "1", who="w1"))
        self.draw(1, "x\n")
        self.assertNotIn("every word", self.task("judge", who="j"))


if __name__ == "__main__":
    unittest.main()
