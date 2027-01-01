"""Each kind of work has its own way. The manager chooses, and `agent task` follows it."""

import http.server
import json
from pathlib import Path
import sys
import threading
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
from task_case import AGENT, BRIEF, CHECKED, GOOD, TaskCase


class Kinds(TaskCase):
    def setUp(self):
        super().setUp()
        self.write("ref.png", "wanted")

    def draw(self, key, text, who="w1", *more):
        """One round of a worker: change it, show it, hand it in."""
        self.begin(key, who, *more)
        return self.draw_on(key, text, who)

    def draw_on(self, key, text, who="w1"):
        slot = self.env_cache() / str(self.one(key)["slot"])
        self.write("a.txt", text, slot)
        proof = "cp a.txt shot.png; echo shot.png" + self.views(key)
        self.task("proof", str(key), proof, cwd=slot, who=who)
        return self.task("done", str(key), "Draw it", cwd=slot, who=who)

    def main_has(self, name="a.txt"):
        return self.git("show", f"main:{name}")

    def kinds(self):
        """The kinds of work as the program read them, and when its judge can look."""
        self.env["AGENT_TEST_KINDS"] = "1"
        read = json.loads(self.task())
        del self.env["AGENT_TEST_KINDS"]
        return read["kinds"], read["looks"]

    def test_every_workflow_is_complete(self):
        kinds, looks = self.kinds()
        self.assertEqual({"small", "plan", "fix", "feature", "screen", "art", "speed", "rework", "refactor", "text", "answer"}, set(kinds))
        for name, flow in kinds.items():
            self.assertEqual(flow["name"], name)
            self.assertIn(flow["look"], looks)
            self.assertTrue(flow["for"] and flow["work"], name)
            self.assertEqual(bool(flow["judge"]), flow["look"] != "none", name)

    def test_nothing_is_added_without_a_kind(self):
        said = self.call([AGENT, "task", "add", "A page for prices"], None, None, 1)
        for name in self.kinds()[0]:
            self.assertIn(f"  {name}", said)
        self.assertIn("Accepted: none", self.task("show"))
        self.assertNotIn(" open ", self.task("show"))
        self.assertIn("kind of work", self.task("add", "A page", "--as", "website", code=1))

    def test_a_short_wish_starts_only_when_the_lead_went_deeper(self):
        wish, deeper = "Improve build time, and test time", BRIEF + ". Most of it is linking"
        self.assertIn("Goal: Parts: Now: Good: Keep: Path:", self.task("add", wish, "--as", "speed", brief=False))
        self.assertIn("Go deeper into these", said := self.task())
        self.assertIn("everything it covers", said)
        self.assertIn("everything it covers", self.task("brief", "1", "Goal: x", code=1))  # The refusal explains them.
        self.assertNotIn("agent task start 1", said)
        self.assertIn("no brief", self.task("start", "1", who="w1", code=1))
        for lazy in ("Make it fast. " * 40, BRIEF.replace("Keep:", "And:"), BRIEF.replace("Now: in a.txt", "Now: in nowhere.txt"), "Goal: x\nParts: x\nNow: a.txt\nGood: x\nKeep: x"):
            self.assertIn("Nothing saved", self.task("brief", "1", lazy, code=1))
        self.assertIn("a brief of its own", self.task("add", "Make c", "Make d", "--brief", BRIEF, code=1))
        self.task("brief", "1", "-", stdin=deeper)
        self.assertIn("agent task start 1", self.task())
        said = self.task("start", "1", who="w1")
        self.assertLess(said.index(wish), said.index("Most of it is linking"))
        self.assertEqual(self.one()["words"], [wish])

    LOCAL = "\nPath: the culling in a.txt takes 2 ms, and the shadows in a.txt take 3 ms of each frame"
    WHOLE = "\nPath: the world is opened, unknown -> all of it is built in a.txt, 900 ms -> sent whole in b.txt, 40 ms -> drawn, 9 ms. There but unused: c.txt builds only what is near"

    def test_speed_work_starts_from_the_whole_way(self):
        parts = BRIEF[:BRIEF.index("\nPath:")]
        self.task("add", "Optimize the engine", "--as", "speed", brief=False)
        self.assertIn("Path (only for speed)", self.task())
        self.assertIn("agent task as plan 2", self.task("add", "Draw faster", "--as", "speed", "--new", brief=False))
        self.task("drop", "2", "Not wanted", who="lead")
        short = "\nPath: built in a.txt, 900 ms -> drawn in b.txt, 9 ms"
        costless = self.WHOLE.replace(", unknown", "")
        nowhere = self.WHOLE.replace("a.txt", "x.txt").replace("b.txt", "y.txt").replace("c.txt", "z.txt")
        for part in ("", self.LOCAL, short, costless, nowhere, "\nPath: only the culling in a.txt, because it looks slow to everyone here"):
            said = self.task("brief", "1", parts + part, code=1)
            self.assertIn("from what causes the work", said, part)
            self.assertNotIn("Goal:", said)
        for part in ("\nPath: only the culling in a.txt, because it takes 8 of the 9 ms of a frame", self.WHOLE):
            self.task("brief", "1", parts + part)
        self.assertIn("must it be done, and all of it", self.task("start", "1", who="w1"))
        # Other work needs no path, and nobody is told of one.
        self.task("add", "Make c", "--as", "feature", brief=False)
        self.assertNotIn("Path", self.task())
        self.task("brief", "3", parts)

    def test_a_plan_for_speed_shows_the_whole_way(self):
        self.task("add", "Optimize the whole engine", "--as", "plan")
        slot = self.begin()
        self.assertIn("List every system the project has", self.task(cwd=slot, who="w1"))
        self.assertNotIn("as plan", self.task("add", "Cull faster", "--as", "speed", cwd=slot, who="w1", brief=False))
        said = self.task("done", "1", "Culling first, then shadows." + self.LOCAL, cwd=slot, who="w1", code=1)
        self.assertIn("from what causes the work", said)
        self.task("done", "1", "Build only what is near." + self.WHOLE, cwd=slot, who="w1")
        self.assertIn("is a system of the project missing", self.task("judge", who="j"))

    def test_the_judge_holds_the_work_against_the_brief_too(self):
        self.task("add", "Make it good")
        self.finish()
        said = self.task("judge", who="j")
        self.assertIn("1. The requested result appears in a.txt", said)
        self.assertIn("a second system", said)

    def test_only_simple_tasks_need_no_brief(self):
        self.task("add", "Delete a.txt", "--as", "small", brief=False)
        self.task("add", "Say more. " * 40, "--as", "fix", brief=False)
        self.task("start", "1", who="w1")
        self.assertIn("no brief", self.task("start", "2", who="w2", code=1))  # Many words are no brief yet.

    def test_older_tasks_get_a_kind_before_they_start(self):
        self.task("add", "One", "--as", "fix")
        self.book(lambda book: book["tasks"][0].pop("kind"))
        self.assertIn("Choose how each", self.task())
        self.assertIn("Nobody chose", self.task("start", "1", who="w1", code=1))
        self.task("as", "art", "1", "--like", "ref.png")
        self.assertEqual((self.one()["kind"], len(self.one()["reference"])), ("art", 1))
        self.assertIn("(art)", self.task())

    def test_a_worker_gets_the_way_of_its_own_kind(self):
        self.task("add", "The command list", "--as", "feature")
        self.task("add", "The home page", "--as", "screen")
        command, page = self.task("start", "1", who="w1"), self.task("start", "2", who="w2")
        self.assertIn("thinnest version", command)
        self.assertNotIn("NOW:", command)
        self.assertIn("NOW: LAYOUT", page)
        self.task("add", "A crash", "--as", "fix")
        self.task("drop", "1", "Not wanted", who="lead")
        fix = self.task("start", "3", who="w3")
        for words, counts in (("One system for one job", (1, 1, 1)), ("Pay only for what people can notice", (1, 1, 0))):
            self.assertEqual(tuple(each.count(words) for each in (command, page, fix)), counts)

    def test_art_without_a_picture_waits_until_the_lead_says_how_it_looks(self):
        said = self.task("add", "A knight", "--as", "art")
        self.assertIn("waits for you", said)
        self.assertIn("can be two tasks at once", said)  # The one sentence on splitting art, where the splitting is read.
        self.assertIn("What should it look like?", self.task())
        self.task("tell", "1", "Dented steel, like the gate")
        self.assertEqual(self.one()["state"], "open")
        self.assertIn("three quick", self.task("start", "1", who="w1"))

    def test_the_lead_can_give_the_picture(self):
        self.task("add", "A knight", "--as", "art")
        self.task("as", "art", "1", "--like", "ref.png")
        self.assertEqual((self.one()["state"], len(self.one()["reference"])), ("open", 1))

    def test_what_people_look_at_is_judged_stage_by_stage_before_it_is_built(self):
        self.task("add", "A knight like ref.png", "--as", "art", "--like", "ref.png")
        said = self.task("start", "1", who="w0")
        self.assertIn("NOW: TOOL", said)
        for part in ("6 to 8 clearly different ones", "something you do not vary. Name it, and vary that.", "12 to 16 small ones", "6 to 8 finer",
                     "Parts that don't touch change at once", "Over 5 s to draw one? Speed that up first"):
            self.assertIn(part, said)
        self.assertNotIn("no score or", said)  # One rule on how many variants, and none against the computer sorting first.
        self.task("stuck", "1", "Gone", "--ended")
        self.draw(1, "pieces\n")
        self.verdict(1, "yes")
        self.assertIn("judge looks at it next", self.draw(1, "outline\n"))
        self.assertEqual((self.one()["state"], self.main_has()), ("judging", "one\n"))
        shown = self.task("judge", who="j")
        self.assertIn("Not built and not on main yet", shown)
        self.assertIn("Your eye judges, not numbers", shown)
        self.assertNotIn("score", shown)  # Sorting by score is the worker's; the judge only looks.
        self.assertIn("its stage", self.verdict(1, "no", "the thumb is thin", code=1))
        self.assertIn("only the `outline:`", self.verdict(1, "no", "surface: too shiny", "outline: the head is too big", code=1))
        self.assertIn("three largest", self.verdict(1, "no", *(f"outline: {part}" for part in ("head", "hip", "arms", "legs")), code=1))
        self.verdict(1, "no", "outline: the head is a fifth too wide")
        self.assertIn("failed 1 time: start a NEW worker, same model, effort high.", self.task())  # A step up, so not the same one again.
        self.draw(1, "better\n")
        self.assertIn("only the outline yet", self.verdict(1, "no", "part: the nose is flat", code=1))
        self.verdict(1, "yes")
        self.assertEqual([bool(each.get("failed")) for each in self.one()["tries"]][-2:], [True, False])  # The next stage is no failure.
        said = self.task("start", "1", who="w1")
        self.assertIn("NOW: PART", said)
        self.assertIn("The judge passed the last stage and named: Nothing that anyone would mind here", said)
        self.draw(1, "blob\n")
        self.verdict(1, "no", "part: the nose is flat")  # The first no of a new stage: the one before it passed.
        self.assertFalse(self.one()["named"])  # Said once.
        self.assertEqual(self.one()["tries"][-1]["closer"], "the stage before it passed")
        self.assertIn("came nearer, the judge says, so no step up", self.task())
        self.draw(1, "bent\n")
        said = self.task("judge", who="j")
        self.assertIn("Beside the last try", said)
        self.assertIn("1-last-1.png", said)
        self.verdict(1, "no", "part: the nose is flat", "--closer", "it has a bridge now")
        self.assertEqual(self.one()["tries"][-1]["closer"], "it has a bridge now")
        for text in ("nose\n", "skin\n"):  # One yes is not enough for all that is left.
            self.draw(1, text)
            self.assertEqual(self.main_has(), "one\n")
            self.verdict(1, "yes")
        self.until(lambda: self.one()["state"] == "accepted")
        self.assertEqual(self.main_has(), "skin\n")
        self.assertIn("the judge accepted it", self.task())

    def test_nothing_people_see_lands_without_two_judges(self):
        self.write(".agent.toml", 'check = "true"\nseen = ["models"]\n')
        self.git("add", ".")
        self.git("commit", "-qm", "settings")
        self.task("add", "Move the door", "--as", "small")  # No kind is a way around it.
        slot, worst = self.begin(), ("--worst", "The hinge is a little too clean, which nobody minds")
        lands = lambda: self.git("ls-tree", "-r", "--name-only", "main", "models")
        self.write("models/door", "a door\n", slot)
        self.task("proof", "1", "true", cwd=slot, who="w1")
        self.assertIn("nothing of it lands before a judge saw it", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.task("proof", "1", "cp models/door shot.png; echo shot.png", cwd=slot, who="w1")
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertEqual((self.one()["state"], lands()), ("judging", ""))
        self.assertIn("in a finished PICTURE everything counts", self.task("judge", who="j"))
        self.assertIn("weakest thing", self.task("judge", "1", "yes", *CHECKED, who="j", code=1))
        self.assertIn("first yes", self.task("judge", "1", "yes", *CHECKED, *worst, who="j"))
        self.assertIn("said yes already", self.task("judge", "1", "yes", *CHECKED, *worst, who="j", code=1))
        self.assertIn("a picture needs two", self.task())
        self.verdict(1, "no", "wish: the wall behind it is flat", who="j2")  # The wall was there before.
        self.assertEqual((self.one()["state"], lands()), ("open", ""))
        slot = self.begin()
        self.write("models/door", "a better door\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.task("judge", who="j")
        self.task("judge", "1", "yes", *CHECKED, *worst, who="j")
        self.assertEqual(lands(), "")
        self.verdict(1, "yes", who="j2")
        self.until(lambda: self.one()["state"] == "accepted")
        self.assertEqual(lands(), "models/door\n")
        self.task("add", "A window", "--as", "small")  # What is new is held against what was accepted.
        slot = self.begin(2)
        self.write("models/window", "a window\n", slot)
        self.task("proof", "2", "cp models/window shot.png; echo shot.png", cwd=slot, who="w1")
        self.task("done", "2", "x", cwd=slot, who="w1")
        self.assertIn("1-after-1.png\n  Open these too", self.task("judge", who="j"))

    def test_a_long_run_is_there_for_the_list_and_for_the_end(self):
        self.task("add", "Make it fast", "--as", "speed")
        self.assertIn("one more line in that list", self.task("add", "Make the other thing fast", "--as", "speed", code=1))
        slot, runs = self.begin(), self.repo.parent / "runs"
        proof = lambda *command, code=0: self.task("proof", "1", *command, cwd=slot, who="w1", code=code)
        ran = lambda: len(runs.read_text().split())
        proof(f"echo x >> {runs}; echo one two three")
        self.assertIn("was not run again", proof())
        last = self.repo / ".git/agent/logs/1-last.json"
        long = lambda: last.write_text(json.dumps({**json.loads(last.read_text()), "seconds": 600}))
        long()
        self.write("a.txt", "faster\n", slot)
        proof()
        self.assertEqual(ran(), 2)
        long()
        self.book(lambda book: book["tasks"][0]["tries"][-1].update(full=True))  # As a run that long says itself.
        self.write("a.txt", "faster still\n", slot)
        self.assertIn("Work through ALL that it listed", proof(code=1))
        self.task("done", "1", "x\nWish: none", cwd=slot, who="w1")  # Once for the end. Neither the judge nor the builder needs another.
        self.verdict(1, "yes")
        self.until(lambda: self.one()["state"] == "accepted")
        self.assertEqual((self.main_has(), ran()), ("faster still\n", 3))

    def test_a_second_long_run_in_one_try_is_stopped(self):
        if b"AGENT_TEST_LONG" not in Path(AGENT).read_bytes():
            self.skipTest("the released program cannot be given a shorter long run; the build of tests/build can")
        self.env["AGENT_TEST_LONG"] = "1"  # A run counts as long after one second.
        self.task("add", "Change a")
        slot = self.begin()
        proof = lambda command, code=0: self.task("proof", "1", command, cwd=slot, who="w1", code=code)
        proof("sleep 1.2")
        self.assertIn("Stopped: this try had its one long run", proof("sleep 30", code=124))  # `call` also allows no Traceback.

    def test_what_was_repaired_after_its_one_long_run_can_be_handed_in(self):
        if b"AGENT_TEST_LONG" not in Path(AGENT).read_bytes():
            self.skipTest("the released program cannot be given a shorter long run; the build of tests/build can")
        self.write(".agent.toml", 'check = "true"\nqueue = true\n')
        self.git("commit", "-qam", "settings")
        self.env["AGENT_TEST_LONG"] = "1"
        runs = self.repo.parent / "runs"
        self.task("add", "Change a", "--proof", f"echo x >> {runs}; sleep 1.5; grep -q good a.txt")
        slot = self.begin()
        ran = lambda: len(runs.read_text().split())
        self.assertIn("exit 1", self.task("proof", "1", cwd=slot, who="w1", code=None))
        self.write("a.txt", "bad\n", slot)
        self.assertIn("this try had its one", self.task("proof", "1", cwd=slot, who="w1", code=1))
        self.assertEqual(ran(), 1)
        self.task("done", "1", "x", cwd=slot, who="w1", code=1)  # `done` may, and says that it still fails.
        self.assertEqual(ran(), 2)
        self.write("a.txt", "worse\n", slot)
        self.assertIn("this try had its one", self.task("proof", "1", cwd=slot, who="w1", code=1))
        self.write("a.txt", "good\n", slot)
        self.assertIn("is handed in", self.task("done", "1", "x", cwd=slot, who="w1"))

    def test_what_must_look_real_is_held_against_photos_and_never_against_the_mood(self):
        """The user: "I explicitly said not to follow it, it's purely the feel", and "why go further when he can't do a single rock"."""
        self.write("art/town.png", "a painted town")
        self.task("add", "Make the coast like art/town.png", "--as", "art", "--like", "art/town.png")
        self.assertEqual(len(self.one()["reference"]), 1)
        self.task("brief", "1", BRIEF + ". As in art/town.png")
        self.task("feel", "art")
        self.assertEqual((self.one()["reference"], self.one()["brief"]), ([], ""))
        for command in (("brief", "1", BRIEF + ". Match town.png"), ("as", "art", "1", "--like", "art/town.png"), ("proof", "1", "compare town.png"), ("always", "All like art/town.png")):
            self.assertIn("only the feel", self.task(*command, code=1), command)
        self.task("always", "Everything looks photorealistic")
        self.assertIn("a real PHOTO", self.task("as", "art", "1", "--like", "ref.png", code=1))
        self.write("stone.jpg", "a stone")
        photo = (self.repo / "stone.jpg").as_uri()
        self.task("as", "art", "1", "--photo", photo)
        self.task("brief", "1", BRIEF.replace(GOOD, "tool:\n1. A single stone is shown.\n2. The piece has the shape of a stone."))
        checked = "good 1: one piece; good 2: it has the stone shape"
        self.task("add", "Make a ship", "--as", "art", "--photo", photo)
        self.assertIn("needs 1 first", self.task("start", "2", who="w2", code=1))  # One stone comes before everything else.
        self.assertIn("how REAL it has to look", self.task("start", "1", who="w1"))
        self.draw_on(1, "a grey form\n")  # First its form alone, which is held against no photo yet.
        self.assertNotIn("which of the two is not real", self.task("judge", who="j"))
        self.verdict(1, "yes", checked=checked)
        self.assertEqual((self.one().get("stage", 0), self.one()["formed"]), (0, True))
        self.draw(1, "a grey stone\n")
        self.assertIn("which of the two is not real", self.task("judge", who="j"))
        self.verdict(1, "no", "wish: it looks like clay", checked=checked)
        self.assertIn("needs 1 first", self.task("start", "2", who="w2", code=1))
        self.draw(1, "a real stone\n")
        self.task("judge", who="j")
        self.assertIn("first yes", self.task("judge", "1", "yes", "--checked", checked, "--worst", "The shadow below it is a little soft", who="j"))
        self.assertEqual(self.one().get("stage", 0), 0)
        self.verdict(1, "yes", who="j2", checked=checked)
        self.assertEqual(self.one()["stage"], 1)
        self.task("start", "2", who="w2")
        self.write("wrong.png", "ugly")
        self.task("tell", "2", "Still wrong: wrong.png")
        self.assertEqual((len(self.one(2)["sent_pictures"]), len(self.one(2)["reference"])), (1, 1))

    def real_art(self, *which, code=0):
        return self.task("add", "Make a wall", "--new", "--as", "art", *which, code=code)

    def test_the_copy_of_a_picture_the_user_sent_is_still_theirs(self):
        self.task("always", "Everything looks photorealistic")
        self.write("attachments/wall.png", "the wall the user sent")
        self.real_art("--like", "attachments/wall.png")
        self.real_art("--like", self.one()["reference"][0])
        self.assertEqual(len(self.one(2)["reference"]), 1)

    def test_the_copy_of_a_photo_is_not_the_users_picture(self):
        self.task("always", "Everything looks photorealistic")
        self.write("stone.jpg", "a stone")
        self.real_art("--photo", (self.repo / "stone.jpg").as_uri())
        self.assertIn("a real PHOTO", self.real_art("--like", self.one()["reference"][0], code=1))

    def test_our_own_picture_is_not_the_users(self):
        self.task("always", "Everything looks photorealistic")
        self.write("stone.jpg", "a stone")
        self.real_art("--photo", (self.repo / "stone.jpg").as_uri())
        self.draw(1, "our wall\n")
        self.assertIn("a real PHOTO", self.real_art("--like", self.one()["after"]["pictures"][0], code=1))

    def test_the_order_that_the_manager_set_holds_for_art(self):
        """The user: a person and a building are to be made side by side."""
        self.task("always", "Everything looks photorealistic")
        self.write("stone.jpg", "a stone")
        photo = (self.repo / "stone.jpg").as_uri()
        for what in ("person", "building", "tree"):
            self.task("add", f"Make a {what}", "--as", "art", "--photo", photo)
        self.assertIn("needs 1 first: one picture is proven real first; side by side: agent task after 2.", self.task("start", "2", who="w2", code=1))
        self.assertIn("side by side: agent task after 2)", self.task("show"))
        self.assertIn("waits for no other task", self.task("after", "2"))
        self.assertIn("beside them", self.task("after", "3", "1"))
        self.task("start", "1", who="w1")
        self.task("start", "2", who="w2")
        self.assertNotIn("Starts after", self.task("show", "3"))  # Both places are taken now.

    def test_only_real_waits_can_make_a_circle(self):
        """The order that the harness itself put there gives way to the manager's."""
        self.task("always", "Everything looks photorealistic")
        self.write("stone.jpg", "a stone")
        photo = (self.repo / "stone.jpg").as_uri()
        for what in ("person", "building", "tree"):
            self.task("add", f"Make a {what}", "--as", "art", "--photo", photo)
        self.task("after", "3", "2", "--needs", "the shape")
        # Task 3 needs 2, and only the harness puts 2 behind 1.
        self.task("after", "1", "3")
        self.assertIn("would wait for itself", self.task("after", "2", "3", "--needs", "its colour", code=1))

    def test_a_drawing_put_after_others_is_not_the_first_to_be_proven(self):
        self.task("always", "Everything looks photorealistic")
        self.write("stone.jpg", "a stone")
        photo = (self.repo / "stone.jpg").as_uri()
        for what in ("person", "building", "tree"):
            self.task("add", f"Make a {what}", "--as", "art", "--photo", photo)
        self.task("after", "1", "3")
        self.task("start", "2", who="w2")

    def test_only_what_somebody_said_is_to_be_matched(self):
        """The user: "only if a reference exist, and I want it to match"."""
        self.assertIn("waits for you", self.task("add", "A knight like ref.png", "--as", "art"))
        self.task("add", "Make the button like ref.png", "--as", "feature")
        worker = self.task("start", "2", who="w2")
        self.task("add", "Make the tab like ref.png", "--as", "screen", "--like", "ref.png")
        self.assertEqual([(len(each.get("reference", [])), len(each.get("sent_pictures", []))) for each in self.book()["tasks"]], [(0, 1), (0, 1), (1, 0)])
        self.assertIn("They are not to be matched", worker)
        self.assertNotIn("to match", worker.replace("not to be matched", ""))
        self.assertIn("only a picture that the user wants matched", self.task("--help"))
        # A step gets the pictures of the whole, and a photo stays a photo in it.
        self.write("stone.jpg", "a stone")
        self.task("add", "A wall", "--as", "art", "--photo", (self.repo / "stone.jpg").as_uri())
        self.task("add", "The gate of it", "--as", "art", "--before", "4")
        self.assertEqual(self.one(5)["photos"], self.one(4)["photos"])

    def test_a_photo_says_only_how_real_and_the_rest_is_matched(self):
        self.write("stone.jpg", "a stone")
        photo = (self.repo / "stone.jpg").as_uri()
        real, matched = "nothing in them has to match", "small details too"
        for key, which in enumerate((("--photo", photo), ("--like", "ref.png"), ("--like", "ref.png", "--photo", photo)), 1):
            self.task("add", f"Make thing {key}", "--as", "art", *which)
            self.task("brief", str(key), BRIEF)
            worker = self.task("start", str(key), who=f"w{key}")
            self.draw_on(key, f"thing {key}\n", f"w{key}")
            judge = self.task("judge", str(key), "yes", code=1, who="j") if False else self.task("judge", who="j")
            for said in (worker, judge):
                lines = {word: [line for line in said.splitlines() if word in line and ("-photo-" in line or "-reference" in line)] for word in (real, matched)}
                self.assertEqual((len(lines[real]), len(lines[matched])), (int("--photo" in which), int("--like" in which)), f"{which}\n{said}")
                self.assertFalse([line for line in lines[matched] if "-photo-" in line], said)
            self.assertEqual("Ours beside it AND laid half see-through over a copy of it, same view and size, for EACH of these" in judge, "--like" in which, judge)
            self.task("drop", str(key), "Seen")

    def test_a_photo_comes_from_the_web_or_from_the_address_itself(self):
        asked = []

        class Web(http.server.BaseHTTPRequestHandler):
            def do_GET(self):
                asked.append((self.path, self.headers["User-Agent"]))
                self.send_response(302 if "moved" in self.path else 404 if "gone" in self.path else 200)
                self.send_header("Location", "stone.png")
                self.send_header("Content-Type", "text/html" if "page" in self.path else "image/png; x=1")
                self.end_headers()
                self.wfile.write(bytes(30_000_001) if "huge" in self.path else b"a stone")

            def log_message(self, *args):
                pass

        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Web)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.shutdown)
        web = f"http://127.0.0.1:{server.server_port}"
        self.task("add", "Make the coast")
        add = lambda url, code=0: self.task("as", "art", "1", "--photo", url, code=code)
        add(f"{web}/a/moved")
        self.assertEqual(asked, [("/a/moved", "Mozilla/5.0 (compatible; agent-task)"), ("/a/stone.png", "Mozilla/5.0 (compatible; agent-task)")])
        add("data:image/gif;base64,YSBz\ndG9uZQ==")
        self.assertEqual([Path(file).read_bytes() for file, _ in self.one()["photos"]], [b"a stone"] * 2)
        self.assertIn("HTTP Error 404", add(f"{web}/gone", 1))
        self.assertIn("gives text/html, not a picture", add(f"{web}/page", 1))
        self.assertIn("over 30 MB", add(f"{web}/huge", 1))
        self.env["http_proxy"] = web
        add("http://nowhere.invalid/stone.png")
        self.assertEqual(asked[-1][0], "http://nowhere.invalid/stone.png")
        self.env["no_proxy"] = ".invalid"
        self.assertIn("cannot be fetched", add("http://nowhere.invalid/stone.png", 1))

    def test_a_missing_tool_is_made_first(self):
        self.task("add", "A cave like ref.png", "--as", "art", "--like", "ref.png")
        self.task("start", "1", who="w1")
        self.task("stuck", "1", "TOOL MISSING: flowing layers of stone. Boxes cost 90000 triangles", cwd=self.env_cache() / str(self.one()["slot"]), who="w1")
        cave, tool = self.one(1), self.one(2)
        self.assertEqual((cave["state"], cave["needs"], tool["kind"]), ("open", [2], "feature"))
        self.assertIn("flowing layers", tool["words"][0])
        self.assertFalse(any(each.get("failed") for each in cave["tries"]))
        self.assertIn("no brief", self.task("start", "2", who="w2", code=1))  # The lead still looks into it.
        self.assertIn("agent task start 2", self.task("brief", "2", BRIEF) + self.task())
        self.assertNotIn("agent task start 1", self.task())

    def test_a_tool_that_the_judge_misses_is_made_first(self):
        self.task("add", "A cave like ref.png", "--as", "art", "--like", "ref.png")
        self.draw(1, "boxes\n")
        self.verdict(1, "no", "tool: TOOL MISSING: flowing layers of stone. Boxes cost 90000 triangles", "tool: the trial piece is no rock")
        cave, tool = self.one(1), self.one(2)
        self.assertEqual((cave["state"], cave["needs"], tool["kind"]), ("open", [2], "feature"))
        self.assertIn("flowing layers", tool["words"][0])
        self.assertEqual(cave["issues"][-1], ["tool: the trial piece is no rock"])
        self.assertFalse(any(each.get("failed") for each in cave["tries"]))
        self.assertIn("2: Task 1 cannot be made well", self.task())  # The lead sees it, and which task the tool is.
        self.task("brief", "2", BRIEF.replace(GOOD, "1. strata.py makes the layers.\n2. Existing files are unchanged."))
        slot = self.begin(2, "w2")
        self.write("strata.py", "layers\n", slot)
        self.task("done", "2", "strata.py makes the layers", cwd=slot, who="w2")
        if self.one(2)["state"] == "judging":
            self.task("judge", who="j2")
            self.task("judge", "2", "yes", "--checked", "good 1: strata.py makes layers; good 2: the old files are unchanged", who="j2")
        self.until(lambda: self.one(2)["state"] == "accepted")
        said = self.task("start", "1", who="w3")
        self.assertIn("2: the tool made for this, use it: strata.py makes the layers", said)

    def test_only_a_named_missing_tool_starts_tool_work(self):
        self.task("add", "A cave like ref.png", "--as", "art", "--like", "ref.png")
        self.draw(1, "boxes\n")
        for bare in ("TOOL MISSING", "tool: TOOL MISSING: a tool"):
            self.assertIn('"TOOL MISSING: what it must be able to do, what was tried, what it cost"', self.verdict(1, "no", bare, code=1))
        self.verdict(1, "no", "tool: a drawing was given as the photo")
        self.assertEqual([each["id"] for each in self.book()["tasks"]], [1])
        self.assertTrue(self.one()["tries"][-1]["failed"])

    def test_the_tool_task_that_is_there_gets_the_words(self):
        self.task("add", "A cave like ref.png", "--as", "art", "--like", "ref.png")
        self.draw(1, "boxes\n")
        self.task("add", "A tool for layers of rock", "--as", "feature")
        self.task("after", "1", "2", "--needs", "the tool for the layers")
        self.verdict(1, "no", "TOOL MISSING: flowing layers of stone. Boxes cost 90000 triangles")
        self.assertEqual(sorted(each["id"] for each in self.book()["tasks"]), [1, 2])
        self.assertIn("flowing layers", " ".join(self.one(2)["words"]))
        self.assertEqual(self.one()["state"], "open")
        self.assertFalse(any(each.get("failed") for each in self.one()["tries"]))

    def test_what_falls_short_is_researched_first(self):
        self.task("add", "Make the sum faster", "--as", "feature", "--brief", BRIEF)
        self.task("add", "Rename a word", "--as", "small")
        self.task("add", "It crashes on start", "--as", "fix", "--brief", BRIEF)
        first = self.task("start", "1", who="w1")
        self.assertIn("Let a scout look online first how the best do it today", first)  # Only the worker knows from the words.
        self.assertNotIn('agent task ask 1 "FINDING"', first)
        self.task("drop", "1", "enough")  # There are only so many places.
        for key, who in ((2, "w2"), (3, "w3")):
            self.assertNotIn("research", self.task("start", str(key), who=who))
            self.task("drop", str(key), "enough")
        twice = [{"who": "a", "at": 0, "why": "", "failed": "the judge said: it looks no better"}] * 2
        self.task("add", "Draw the sum", "--as", "feature", "--brief", BRIEF)
        self.task("add", "Show the sum", "--as", "feature", "--brief", BRIEF)
        self.book(lambda book: [each.update(tries=twice) for each in book["tasks"][-2:]])
        for key, who in ((4, "w4"), (5, "w5")):
            said = self.task("start", str(key), "--why", "look it up", who=who)
            self.assertIn("falls short here, so research it first", said)
            self.assertIn(f'agent task ask {key}.3 "FINDING"', said)
        self.draw_on(5, "word\n", "w5")
        self.assertIn("It was to be researched first, as what the project has falls short.", self.task("judge", who="j"))

    def test_a_tool_task_is_researched_and_may_end_without_a_tool(self):
        self.task("add", "A cave like ref.png", "--as", "art", "--like", "ref.png")
        self.task("start", "1", who="w1")
        self.task("stuck", "1", "TOOL MISSING: flowing layers of stone. Boxes cost 90000 triangles", cwd=self.env_cache() / str(self.one()["slot"]), who="w1")
        self.task("brief", "2", BRIEF)
        self.assertIn("falls short here, so research it first", self.task("start", "2", who="w2"))
        self.task("ask", "2", "A texture does it: https://example.org 2026. No tool needed.", cwd=self.env_cache() / str(self.one(2)["slot"]), who="w2")
        self.assertIn("A texture does it", self.task())
        self.task("drop", "2", "Use a texture instead")
        said = self.task("start", "1", who="w3")
        self.assertIn("(NO TOOL is made for this: Use a texture instead)", said)
        self.assertNotIn("DROPPED", said)

    def test_what_the_build_refuses_needs_no_second_look(self):
        self.task("add", "A page", "--as", "screen")
        self.assertIn("layout, use, finish", self.task("as", "screen", "1", "--from", "skin", code=1))
        self.task("as", "screen", "1", "--from", "finish")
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

    def test_the_user_hears_of_results_in_batches(self):
        self.task("add", "Say one", "Say two", "Say three", "Say four", "--as", "small")
        self.finish(1, "w1", "1\n")
        self.assertIn("every 20 minutes", self.task())
        self.finish(2, "w2", "2\n")
        self.task("start", "4", who="w4")
        self.assertNotIn("every 20 minutes", self.task())  # Just told, and others still work.
        self.finish(3, "w3", "3\n")
        self.book(lambda book: book.update(reported=book["reported"] - 21 * 60))
        said = self.task()
        self.assertTrue("- Say two" in said and "- Say three" in said, said)
        self.assertNotIn("- Say one", said)  # Told when it was shown.
        self.finish(4, "w4", "4\n", file="b.txt")
        self.assertIn("- Say four", self.task())  # Nobody works any more, so nothing would bring it later.

    def test_a_small_edit_of_the_check_is_judged(self):
        self.task("add", "Check less", "--as", "small")
        self.finish(text="exit 0\n", file="check.sh")
        self.assertEqual(self.one()["state"], "judging")

    def test_an_answer_needs_no_files(self):
        self.task("add", "Which one?", "--as", "answer")
        slot = self.begin()
        self.task("done", "1", "Take the second.\nDetails:\n" + "Because. " * 100 + "THE END", cwd=slot, who="w1")
        self.assertIn("THE END", self.task("judge", who="j"))
        self.task("judge", "1", "yes", "--checked", "tried it", who="j")
        self.assertIn("Take the second.", self.task())

    def test_a_plan_is_added_and_ordered_by_its_own_worker(self):
        self.assertRegex(self.task(), r"KINDS: [a-z, ]*\bplan\b")
        self.task("add", "An old page", "--as", "screen")
        self.task("add", "A shop on the web", "--as", "plan")
        slot = self.begin(2)
        brief = self.task(cwd=slot, who="w1")
        for part in ("One that uses what another makes", "On the list already", "1: An old page"):
            self.assertIn(part, brief)
        report = 'agent task add "One product can be bought" --as screen'
        self.assertIn("only written down, not added", self.task("done", "2", report, cwd=slot, who="w1", code=1))
        self.task("add", "One product can be bought", "--as", "screen", cwd=slot, who="w1", brief=False)
        self.task("add", "It is paid for", "--as", "screen", cwd=slot, who="w1", brief=False)
        self.task("after", "4", "3", "--needs", "its product", cwd=slot, who="w1")
        self.task("brief", "4", BRIEF, cwd=slot, who="w1")
        self.assertIn("Only the manager", self.task("after", "1", "3", cwd=slot, who="w1", code=1))  # Not one of its own.
        self.task("done", "2", report, cwd=slot, who="w1")
        self.assertIn("what one command repairs, repair yourself", self.task("judge", who="j"))
        self.task("after", "4", "3", "1", "--needs", "their page", who="j")
        self.verdict(2, "yes")
        self.assertIn("Add those not on the list yet", self.task())

    def plan_with_two(self):
        self.task("add", "A shop on the web", "--as", "plan")
        slot = self.begin()
        for wish in ("One product can be bought", "It is paid for"):
            self.task("add", wish, "--as", "screen", cwd=slot, who="w1", brief=False)
        return slot

    def test_the_tasks_of_a_plan_wait_until_it_is_accepted(self):
        slot = self.plan_with_two()
        self.assertIn("needs 1 first", self.task("start", "2", who="w2", code=1))
        self.task("done", "1", "Two tasks", cwd=slot, who="w1")
        self.assertIn("after 1 (plan 1 added it and is not accepted yet)", self.task("show"))
        self.verdict(1, "no", "The second repeats the first")
        self.assertIn("needs 1 first", self.task("start", "2", who="w2", code=1))
        slot = self.begin(1, "w3")
        brief = self.task(cwd=slot, who="w3")
        self.assertIn("Added by an earlier try of this plan", brief)
        self.task("after", "3", "2", "--needs", "its product", cwd=slot, who="w3")
        self.task("brief", "2", BRIEF, cwd=slot, who="w3")
        self.task("drop", "3", "It repeats the first", cwd=slot, who="w3")
        self.task("done", "1", "One task", cwd=slot, who="w3")
        self.verdict(1, "yes")
        self.assertNotIn("not accepted yet", self.task("show"))
        self.assertNotIn("needs 1 first", self.task("start", "2", who="w2", code=None))

    def test_a_dropped_plan_names_the_tasks_it_leaves(self):
        slot = self.plan_with_two()
        self.task("add", "An old page", "--as", "screen")
        self.assertIn("Only the user drops", self.task("drop", "4", "No", cwd=slot, who="w1", code=1))
        said = self.task("drop", "1", "Not wanted")
        self.assertIn('agent task drop 2 "its plan was dropped" && agent task drop 3 "its plan was dropped"', said)
        self.assertNotIn("not accepted yet", self.task("show"))

    def test_a_proof_that_reads_the_scratch_folder_is_no_answer(self):
        self.task("add", "Which way is faster", "--as", "answer")
        slot = self.begin()
        scratch = slot.parent / f"scratch-{slot.name}"
        self.write("try.sh", "echo 4\n", scratch)
        self.task("proof", "1", f"sh {scratch}/try.sh", cwd=slot, who="w1", code=None)
        said = "The first.\nDetails:\nit is"
        self.assertIn("deleted when you hand in", self.task("done", "1", said, cwd=slot, who="w1", code=1))
        self.task("proof", "1", "echo 4", cwd=slot, who="w1", code=None)
        self.task("done", "1", said, cwd=slot, who="w1")

    def test_no_general_advice_against_the_stages(self):
        self.task("add", "A page", "--as", "screen")
        self.assertNotIn("every sentence", self.task("start", "1", who="w1"))
        self.draw(1, "x\n")
        self.assertNotIn("every word", self.task("judge", who="j"))


if __name__ == "__main__":
    unittest.main()
