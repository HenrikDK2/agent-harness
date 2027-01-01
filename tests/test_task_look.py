"""What is judged by its look goes from large to small, a fault that came back needs another method, and a brief gives only
the stage that is on."""

import json
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
from task_case import AGENT, BRIEF, CHECKED, TaskCase

WISH = "improving terrain tool to look as close as real life as possible"
SHOW = "cp a.txt shot.png; echo shot.png"


class Look(TaskCase):
    def setUp(self):
        super().setUp()
        self.write("ref.png", "wanted")

    def round(self, key=1, who="w1", done="Draw it", proof=SHOW, code=0):
        """One try of a worker: change it, show it, hand it in."""
        if self.one(key)["state"] != "running":
            self.begin(key, who, "--why", "another way")
        slot = self.env_cache() / str(self.one(key)["slot"])
        self.write("a.txt", f"by {who}: {done}\n", slot)
        self.task("proof", str(key), proof, cwd=slot, who=who)
        return self.task("done", str(key), done, cwd=slot, who=who, code=code)

    def judged(self, answer, *issues, key=1, code=0, worst="Nothing that anyone would mind here"):
        self.task("judge", who="j")
        said = self.task("judge", str(key), answer, *issues, *CHECKED, *(("--worst", worst) if answer == "yes" else ()), who="j", code=code)
        if "Yours is the first yes" in said:
            self.task("judge", who="j2")
            said += self.task("judge", str(key), "yes", *CHECKED, "--worst", worst, who="j2")
        return said

    def test_words_on_how_it_looks_ask_for_art_once(self):
        add = (AGENT, "task", "add", WISH, "--as", "feature")
        self.assertIn("It has to LOOK a certain way? --as art.", self.call(list(add), None, None, 1))
        self.assertNotIn(WISH, self.task("show"))
        self.assertIn("Added task 1", self.call(list(add), None, None, 0))  # Said again, so on purpose.
        for words in ("The map should look like the photo", "Make the list look beautiful"):
            self.assertIn("--as art", self.call([AGENT, "task", "add", words, "--as", "fix"], None, None, 1))
        for words in ("Look at the real file for the fault", "It looks as if the real server is down"):
            self.task("add", words, "--as", "fix")

    def test_a_feature_seen_in_pictures_goes_from_large_to_small(self):
        self.task("add", "Show the hills", "--as", "feature")
        slot = self.begin()
        order = "large shape > material and light > small detail > motion > speed and memory"
        said = self.task("proof", "1", SHOW, cwd=slot, who="w1")
        self.assertIn(order, said)
        self.assertIn("Measure speed and memory only once the look passed", said)
        self.round()

    def test_proof_only_becomes_yes_and_keeps_both_picture_looks(self):
        self.task("add", "Show the hills", "--as", "feature")
        self.round()
        self.task("judge", who="j")
        said = self.task("judge", "1", "no", "proof: no benchmark", *CHECKED, who="j")
        self.assertIn("yes (findings filed on the bug list)", said)
        self.assertIn("second judge has to say yes", said)
        self.assertEqual(self.one()["state"], "judging")
        self.assertEqual(self.one(2)["finds"], ["proof: no benchmark (seen at task 1)"])
        self.verdict(1, "yes", who="j2")
        self.until(lambda: self.one()["state"] == "accepted")

    def test_damage_stops_and_other_findings_are_ordered_by_use(self):
        self.task("add", "Count the lines", "--as", "feature")
        self.finish()
        broke = "broke: the count command crashes"
        self.verdict(1, "no", "wording: output label", broke, "seen: the header is crowded", "proof: no measurements")
        self.assertEqual(self.one()["issues"][-1], [broke])
        self.assertEqual(self.one(2)["finds"], [
            "seen: the header is crowded (seen at task 1)",
            "wording: output label (seen at task 1)",
            "proof: no measurements (seen at task 1)",
        ])
        self.assertEqual([task["id"] for task in self.book()["tasks"]], [1, 2])

    def test_a_quote_counts_whatever_its_capitals_and_marks(self):
        self.task("add", "Count the lines, and don't stop at a comma", "--as", "feature")
        self.task("always", "Numbers are never cut off")
        for at, issue in enumerate(("said: the user's wish 'count the lines' isn't met", 'said: it ignores "Don\u2019t stop at a comma"', 'said: "numbers are never cut off", and here they are')):
            self.finish(who=f"w{at}", text=f"{at}\n")
            self.verdict(1, "no", issue)
            self.assertEqual(self.one()["state"], "open", issue)
            self.book(lambda book: book["tasks"][0]["tries"][-1].pop("failed"))

    def test_said_needs_the_users_quoted_words(self):
        self.task("add", "Count the lines", "--as", "feature")
        self.task("tell", "1", "The manager, not the user: print a timestamp", who="lead")
        self.finish()
        self.verdict(1, "no", 'said: "Count the lines" is missing')
        self.assertEqual(self.one()["state"], "open")
        self.finish(who="w2")
        said = self.verdict(1, "no", 'said: "print a timestamp" is missing', 'said: "draw a dog" is missing', "said: Count the lines")
        self.assertIn("yes (findings filed on the bug list)", said)
        self.assertEqual(len(self.one(2)["finds"]), 3)

    def test_what_has_to_match_a_picture_is_looked_at_until_it_does(self):
        self.task("add", "Hills like ref.png", "--as", "feature", "--like", "ref.png", "--apart")
        self.round()
        self.assertIn("Name three mismatches at most", self.task("judge", who="j"))
        many = tuple(f"match: {each}" for each in ("rock faces are flat", "no light", "no moss", "slope"))
        self.assertIn("Name three mismatches at most", self.task("judge", "1", "no", *many, *CHECKED, who="j", code=1))
        self.judged("no", *many[:2])
        self.round(who="w2", done="Carved")
        self.judged("no", "1 still flat", "match: grass is too even")
        self.assertIn("match: grass is too even", self.one()["issues"][-1])

    def test_stage_issues_only_stop_if_they_meet_the_rule(self):
        self.task("add", "A page of all songs", "--as", "screen")
        self.round()
        self.judged("no", "layout: add a third column", "match: the title is off")
        self.assertEqual(self.one()["stage"], 1)
        self.round(who="w2", done="Works")
        self.judged("no", "broke: use: Enter does nothing")
        self.assertEqual(self.one()["issues"][-1], ["broke: use: Enter does nothing"])

    def test_an_old_no_is_sorted_on_the_next_look(self):
        self.task("add", "Count the lines", "--as", "feature")
        self.finish()
        self.book(lambda book: book["tasks"][0].update(issues=[["proof: no benchmark", "there should be a heading"]]))
        self.verdict(1, "no", "1: still missing")
        self.until(lambda: self.one()["state"] == "accepted")
        self.assertIn("proof: no benchmark (seen at task 1)", self.one(2)["finds"])
        self.assertIn("there should be a heading (seen at task 1)", self.one(2)["finds"])

    def test_a_fault_that_came_back_needs_another_method(self):
        self.task("add", "Show the hills", "--as", "feature")
        self.task(who="lead")
        self.round()
        self.judged("no", "broke: rock faces are flat", "broke: no moss")
        self.round(who="w2", done="Raised the noise")
        self.judged("no", "1 still flat")
        self.assertIn("still flat (was: broke: rock faces are flat)", self.one()["issues"][-1][0])
        said = self.task("start", "1", "--why", "another way", who="w3")
        for part in ("Named twice in a row: 1.", "a wholly different method, or `stuck` \"TOOL MISSING", "\"New 1: ...\""):
            self.assertIn(part, said)
        said = self.round(who="w3", done="Raised the noise more", code=1)
        self.assertIn("\"New 1: what is different now\"", said)
        self.round(who="w3", done="Cut the faces\nNew 1: a mesh with ledges instead of noise")
        self.assertIn("Check what changed: New 1: a mesh with ledges instead of noise", self.task("judge", who="j"))
        # Nearer, the judge says, but the worst fault is the same: a real failure all the same.
        self.task("judge", "1", "no", "1 still flat", "--closer", "a little", *CHECKED, who="j")
        self.assertTrue(self.one()["tries"][-1]["again"])
        said = self.task(who="lead")
        self.assertNotIn("came nearer", said)
        self.assertIn("failed 3 times", said)
        # The third no, so no fourth try until the user says more. Gone, so nobody is held up.
        self.assertIn("so another try will not help", said)
        self.task("tell", "1", "Keep the hills as large as they are", who="lead")
        self.round(who="w4", done="Other\nNew 1: photogrammetry of a real face")
        self.task("judge", who="j")
        self.task("judge", "1", "no", 'said: "Keep the hills as large as they are" was missed', "--closer", "the faces", *CHECKED, who="j")
        self.assertFalse(self.one()["tries"][-1]["again"])
        self.round(who="w5", done="Widened the view")  # No line about a fault that is gone.

    def test_after_a_compaction_the_fault_and_what_was_tried(self):
        self.task("add", "Show the hills", "--as", "feature")
        self.round()
        self.judged("no", "broke: rock faces are flat")
        self.round(who="w2", done="Raised the noise")
        self.judged("no", "1 still flat")
        slot = self.begin(1, "w3", "--why", "another way")
        hook = {"hook_event_name": "SessionStart", "source": "compact", "session_id": "s", "cwd": str(slot)}
        said = self.call([AGENT, "harness", "guard"], slot, "w3", 0, json.dumps(hook))
        for part in ("Still wrong, the worst first:", "1. broke: still flat (was: broke: rock faces are flat)", "a wholly different method", "Tried, and not enough:", "Raised the noise"):
            self.assertIn(part, said)
        # Long faults and reports: how to hand in is still there.
        long = "the faces at the far end of the valley stay flat and " * 5
        self.book(lambda book: [book["tasks"][0].update(issues=[[long, long, long]])] + [each.update(way="w" * 80) for each in book["tasks"][0]["tries"] * 3])
        said = json.loads(self.call([AGENT, "harness", "guard"], slot, "w3", 0, json.dumps(hook)))["hookSpecificOutput"]["additionalContext"]
        self.assertLessEqual(len(said), 1490)
        self.assertIn("Hand in: agent task done 1.3", said)

    def test_a_real_piece_passes_in_two_parts(self):
        self.task("add", "A rock wall that looks like real life", "--as", "art")
        self.task("tell", "1", "Grey granite")
        said = self.task("start", "1", who="w0")
        self.assertIn("only its form now, in one plain colour", said)
        self.task("stuck", "1", "Gone", "--ended")
        self.round()
        self.assertIn("only its form now", self.task("judge", who="j"))
        self.judged("no", "tool: it cannot make ledges, the noise only dents")
        self.assertEqual((self.one()["stage"], self.one().get("formed")), (0, None))
        self.round(who="w2")
        self.judged("yes")
        self.assertEqual((self.one()["stage"], self.one()["formed"], self.one()["state"]), (0, True, "open"))
        said = self.task("start", "1", who="w3")
        self.assertIn("The form of the piece passed: kept, and not judged again", said)
        self.round(who="w3")
        self.assertIn("kept, and not judged again", self.task("judge", who="j"))
        self.judged("no", "tool: the grain cannot be made finer than a face")
        self.round(who="w4")
        self.judged("yes")
        self.assertEqual(self.one()["stage"], 1)  # Only now the whole.

    def test_a_small_fault_passes_the_tool_and_reaches_its_stage(self):
        self.task("add", "A knight like ref.png", "--as", "art", "--like", "ref.png")
        self.round(proof=SHOW + self.views())
        said = self.task("judge", who="j")
        self.assertIn('--worst "STAGE: WHAT', said)
        self.judged("yes", worst="part: the nose tip is lumpy by 3 mm; surface: grain too coarse")
        self.assertEqual(self.one()["stage"], 1)
        outline = self.task("start", "1", who="w2")
        self.assertNotIn("lumpy", outline)
        self.round(who="w2", proof=SHOW + self.views())
        self.assertNotIn("lumpy", self.task("judge", who="j"))
        self.judged("yes")
        self.assertIn("Named before for this stage, repair it: part: the nose tip is lumpy by 3 mm", self.task("start", "1", who="w3"))
        self.round(who="w3", proof=SHOW + self.views())
        said = self.task("judge", who="j")
        self.assertIn("Named before for this stage, check it: part: the nose tip", said)
        self.assertNotIn("grain too coarse", said)

    def test_the_next_worker_at_tool_gets_the_last_numbers(self):
        self.task("add", "A knight like ref.png", "--as", "art", "--like", "ref.png")
        self.assertIn("Time each way once", self.task("start", "1", who="w1"))
        self.round(done="Way A: 400 triangles, 2 s to make. Way B: 9000, 31 s", proof=SHOW + self.views())
        self.judged("no", "tool: A cannot make the curve, its profile is straight")
        self.assertIn("The last report: Way A: 400 triangles, 2 s to make. Way B: 9000, 31 s", self.task("start", "1", who="w2"))

    def test_a_brief_gives_only_the_stage_that_is_on(self):
        brief = BRIEF + "\nParts: the figure as a whole\nsurface: the cloth has motion and changes under pressure"
        later = BRIEF.replace("Now:", "and its motion in the wind.\nNow:")
        add = (AGENT, "task", "add", "A knight like ref.png, with a cloak", "--as", "art", "--like", "ref.png", "--brief")
        said = self.call([*add, later], None, None, 1)
        self.assertIn('"motion" is for a later stage', said)
        self.assertIn("`surface: ...`", said)
        self.assertIn("Added task 1", self.call([*add, later], None, None, 0))  # A second time it is taken.
        self.task("brief", "1", brief)
        self.assertIn("with a cloak", self.task("show", "1"))
        said = self.task("start", "1", who="w1")
        self.assertIn("the figure as a whole", said)
        self.assertNotIn("changes under pressure", said)
        self.assertIn("with a cloak", said)
        self.round(proof=SHOW + self.views())
        said = self.task("judge", who="j")
        self.assertNotIn("changes under pressure", said)
        self.assertNotIn("hold the result against every word", said)
        self.book(lambda book: book["tasks"][0].update(stage=3, state="open"))
        said = self.task("start", "1", who="w2")
        self.assertIn("changes under pressure", said)
        self.round(who="w2", proof=SHOW + self.views())
        said = self.task("judge", who="j")
        self.assertIn("changes under pressure", said)
        self.assertIn("hold the result against every word the user said", said)


if __name__ == "__main__":
    unittest.main()
