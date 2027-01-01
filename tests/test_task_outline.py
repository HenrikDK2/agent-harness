"""With a picture to be matched, the outline comes first: no way round it, every view proven, two judges."""

import hashlib
from pathlib import Path
import random
import re
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
from task_case import TaskCase

# Makes a comparison and an overlay per picture, from the model in a.txt. `how` breaks the last one.
PROOF = r"""
import os, sys
def png(path, text):
    open(path, "wb").write(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR" + text.encode() + b"IEND\xaeB`\x82")
how, pictures = sys.argv[1], sys.argv[2:]
model = open("a.txt").read()
png("shot.png", model)
print("shot.png")
for number, picture in enumerate(pictures, 1):
    beside, overlay = f"beside{number}.png", f"overlay{number}.png"
    png(beside, f"beside {number} {model}")
    png(overlay, f"overlay {number} {model}")
    if number == len(pictures):
        if how == "missing":
            continue
        if how == "twice":
            overlay = beside
        if how == "broken":
            open(overlay, "w").write("not a picture")
        if how == "old":
            os.utime(overlay, (1, 1))
    print(f"compare: {picture} | {beside} | {overlay}")
"""
SAID = "silhouette, proportions, curves, gaps and transitions meet"


class Outline(TaskCase):
    def setUp(self):
        super().setUp()
        self.proof = self.repo.parent / "proof.py"
        self.proof.write_text(PROOF)
        for name in ("front", "side", "back"):
            (self.repo / f"{name}.png").write_bytes(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR" + name.encode() + b"IEND\xaeB`\x82")

    def add(self, words="A knight", kind="art", *pictures, **more):
        liked = ["--like", *(f"{name}.png" for name in pictures or ("front",))]
        if before := more.pop("before", None):
            liked += ["--before", before]
        return self.task("add", words, "--as", kind, *liked, **more)

    def older(self, change):
        """A list from before it was kept who makes and who approved an outline: state and tries are all it tells."""
        self.book(lambda book: (change(book), book.pop("outlined", None)))

    def shoot(self, key, text, who="w1", how="good", *more):
        """One round of a worker up to `done`."""
        slot = self.begin(key, who, *more)
        self.write("a.txt", text, slot)
        pictures = self.one(key)["reference"]
        self.task("proof", str(key), f"python3 {self.proof} {how} {' '.join(pictures)}", cwd=slot, who=who)
        return slot

    def draw(self, key, text, who="w1", how="good", code=0):
        why = ["--why", "told"] if sum(bool(each.get("failed")) for each in self.one(key).get("tries", [])) > 1 else []
        slot = self.shoot(key, text, who, how, *why)
        return self.task("done", str(key), "Draw it", cwd=slot, who=who, code=code)

    def judge(self, key, answer, *issues, who="j", views=1, code=0):
        self.task("judge", who=who)
        said = "; ".join(f"{number}: {SAID}" for number in range(1, views + 1))
        return self.task("judge", str(key), answer, *issues, "--checked", said or "looked at it", "--worst", "Nothing that anyone would mind here", who=who, code=code)

    def stage(self, key=1):
        return self.one(key).get("stage", 0)

    def to_outline(self, key=1, views=1):
        self.draw(key, "tool\n")
        self.judge(key, "yes", views=views, who="t")

    def approve(self, key=1, views=1):
        self.to_outline(key, views)
        self.draw(key, "outline\n", "w2")
        self.judge(key, "yes", views=views, who="a")
        self.judge(key, "yes", views=views, who="b")

    def test_1_no_kind_goes_round_the_outline(self):
        said = self.add("Paint the knight", "fix", code=1)
        self.assertIn("Nothing added", said)
        self.assertIn("with --as art", said)
        self.add()
        self.assertIn("Nothing added", self.task("add", "Paint it as front.png shows", "--as", "feature", code=1))
        self.task("add", "Mend the exporter that writes front.png wrong", "--as", "fix", "--apart")
        self.task("add", "Mend the sound", "--as", "fix")
        self.assertIn("agent task as art 1", self.task("as", "rework", "1", code=1))
        self.assertIn("No judge passed this outline", self.task("as", "art", "1", "--from", "surface", code=1))
        # One from before the rule: the lead hears it, and it does not start.
        self.book(lambda book: book["tasks"][0].update(kind="fix"))
        self.assertIn("agent task as art 1", self.task(who="lead"))
        self.assertIn("agent task as art 1", self.task("start", "1", who="w1", code=1))

    def test_1_detail_work_waits_for_the_outline_and_then_starts_by_itself(self):
        self.add()
        self.add("Cloth texture of the knight")
        self.task("add", "Draw the knight of front.png faster", "--as", "speed")
        self.task("add", "A page for prices", "--as", "fix")
        for key in ("2", "3"):
            said = self.task("start", key, who="w9", code=1)
            self.assertIn("needs 1 first", said)
            self.assertIn("outline is not approved", said)
        self.begin(4, "w8")
        self.approve()
        self.assertEqual(self.stage(), 2)
        self.book(lambda book: book["tasks"][1].update(first=1.0))  # Or it waits behind the begun one.
        self.begin(2, "w9")

    def faster(self, key, who):
        """A worker of a task that waits for outlines, up to `done`."""
        slot = self.env_cache() / str(self.one(key)["slot"])
        self.write("b.txt", "faster\n", slot)
        self.task("proof", str(key), "cp b.txt quick.png; echo quick.png", cwd=slot, who=who)
        return self.task("done", str(key), "Faster\nWish: none", cwd=slot, who=who)

    def test_1_an_outline_sent_back_holds_the_details_again(self):
        self.add()
        self.task("add", "Draw the knight of front.png faster", "--as", "speed")
        self.task("add", "Time the shield of front.png and make it cheap", "--as", "speed", "--new")
        self.approve()
        self.begin(2, "s2")
        self.draw(1, "part\n", "w3")
        self.judge(1, "no", "outline: the back is rounder now", who="c")
        self.assertIn("needs 1 first", self.task("start", "3", who="s3", code=1))
        self.assertIn("waits for the outline of task 1", self.faster(2, "s2"))
        self.assertEqual(self.one(2)["state"], "judging")
        self.assertFalse(any(each.get("failed") for each in self.one(2)["tries"]))
        self.assertNotIn("TASK 2", self.task("judge", who="j2"))
        self.task("judge", "2", "yes", "--checked", "looked at it", who="j2", code=1)
        self.draw(1, "outline again\n", "w4")
        self.judge(1, "yes", who="d")
        self.judge(1, "yes", who="e")
        self.begin(3, "s3")
        self.assertIn("TASK 2", self.task("judge", who="j3"))

    def test_1_a_task_that_begins_the_outline_anew_holds_them_too(self):
        self.add()
        self.task("add", "Draw the knight of front.png faster", "--as", "speed")
        self.approve()
        self.add("The knight anew")
        said = self.task("as", "art", "3", "--from", "outline")
        self.assertIn("opens the approved outline again: tasks 1, 2 wait until it is approved", said)
        self.assertIn("needs 3 first", self.task("start", "2", who="s2", code=1))
        self.begin(3, "w5")
        self.assertEqual(self.stage(3), 1)

    def figure(self):
        """A real list: body and head of one figure worked on, five parts never started, three put past their outline
        before there was a gate."""
        self.write(".agent.toml", (self.repo / ".agent.toml").read_text().replace("workers = 2", "workers = 12"))
        self.git("commit", "-qam", "twelve workers")
        views = ("front", "side", "back", "left", "top")
        for name in views[3:]:
            (self.repo / f"{name}.png").write_bytes(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR" + name.encode() + b"IEND\xaeB`\x82")
        said = [self.add(words, "art", *views) for words in ("Clothed body", "Head and hair")]
        self.older(lambda book: [task.update(stage=1, tries=[{"who": "old", "at": 1.0}]) for task in book["tasks"]])
        said = [self.add(f"{part} of the figure", "art", *views) for part in ("Head", "Face", "Skin", "Hair", "Clothes")]
        self.assertIn("waits for the outline of 1, 2. Is it an outline of its own", said[0])
        self.assertIn("agent task as art 3 --from outline", said[0])
        for part in ("Locks", "Eyes", "Freckles"):
            self.add(f"{part} of the figure", "art", *views)
        self.book(lambda book: [task.update(stage=stage) for task, stage in zip(book["tasks"][7:], (2, 3, 3))])

    def outline_of(self, key, who):
        """From the outline stage, which it is at, to a yes of two judges."""
        self.draw(key, f"outline {who}\n", who)
        self.judge(key, "yes", views=5, who=f"{who}a")
        self.judge(key, "yes", views=5, who=f"{who}b")

    def waits(self, first, *keys):
        for key in keys or range(3, 11):
            said = self.task("start", str(key), who=f"d{key}", code=1)
            self.assertIn(f"needs {first} first", said)
            self.assertIn("every outline of its pictures", said)

    def test_1_only_who_makes_the_outline_runs_and_all_others_follow(self):
        self.figure()
        self.waits("1, 2")
        body = self.begin(1, "body")  # Both outlines at once.
        self.outline_of(2, "head")
        self.waits("1")
        self.hand_in(1, body, "body")
        self.judge(1, "yes", views=5, who="t1")
        self.judge(1, "yes", views=5, who="t2")
        self.assertEqual(self.stage(1), 2)
        for key in range(3, 11):
            self.begin(key, f"e{key}")
        self.assertEqual([self.stage(key) for key in range(3, 11)], [2, 2, 2, 2, 2, 2, 3, 3])

    def test_1_an_outline_sent_back_later_holds_the_others(self):
        self.figure()
        self.outline_of(1, "b")
        self.outline_of(2, "h")
        slots = {key: self.begin(key, f"e{key}") for key in (3, 8)}
        self.draw(1, "part\n", "b3")
        self.judge(1, "no", "outline: the back is rounder now", views=5, who="c")
        self.assertIn("waits for the outline of task 1", self.hand_in(3, slots[3], "e3"))
        self.waits("1", 4, 9)

    def hand_in(self, key, slot, who):
        """Of a worker who is at it already."""
        self.write("a.txt", f"{who}\n", slot)
        self.task("proof", str(key), f"python3 {self.proof} good {' '.join(self.one(key)['reference'])}", cwd=slot, who=who)
        return self.task("done", str(key), "Draw it", cwd=slot, who=who)

    def test_9_the_users_words_never_send_a_task_back_before_its_outline(self):
        self.add()
        self.task("tell", "1", "Broader shoulders")
        self.assertEqual(self.stage(1), 0)  # Its tool is not proven yet.
        self.approve()
        self.task("tell", "1", "Broader shoulders still")
        self.assertEqual(self.stage(1), 1)
        self.add("Cloth of the knight")
        self.begin(2, "cloth")  # The approval stands: who waited for nobody still does not.
        self.assertIn("NOW: OUTLINE", self.task("start", "1", who="again"))
        self.assertEqual(self.stage(1), 1)  # Its maker is not put past what the words may be about.

    def test_9_words_about_a_maker_from_before_the_gate_keep_its_approval(self):
        self.add()
        passed = {"who": "old", "at": 1.0, "ended": "All before part is right. Now part."}
        self.older(lambda book: book["tasks"][0].update(state="accepted", checked="seen", stage=3, tries=[passed]))
        self.task("tell", "1", "The back is flat")
        self.assertEqual(self.stage(1), 1)
        self.add("Cloth of the knight")
        self.begin(2, "cloth")
        self.assertEqual(self.stage(2), 2)

    def test_9_words_never_change_who_makes_the_outline(self):
        self.add()
        self.add("Hair of the knight")
        self.older(lambda book: [task.update(stage=stage, tries=[{"who": "old", "at": 1.0}]) for task, stage in zip(book["tasks"], (1, 2))])
        self.task("tell", "2", "Longer hair")
        self.assertEqual(self.stage(2), 2)
        self.assertIn("needs 1 first", self.task("start", "2", who="hair", code=1))

    def test_9_remarks_of_a_later_stage_stay_out_after_the_users_words(self):
        self.add()
        self.approve()
        self.book(lambda book: book["tasks"][0].update(stage=3, issues=[["surface: the lashes are missing"]]))
        self.task("tell", "1", "Broader shoulders")
        said = self.task("start", "1", who="again")
        self.assertNotIn("lashes", said)

    def parts(self):
        """Head (1) and body (2), two outlines of one picture, both worked on."""
        self.add("Head of the knight")
        self.add("Body of the knight")
        self.older(lambda book: [task.update(stage=1, tries=[{"who": "old", "at": 1.0}]) for task in book["tasks"]])

    def test_10_a_detail_waits_for_the_outline_that_its_order_names(self):
        self.parts()
        self.task("add", "Mend the sound", "--as", "fix")
        for key, (part, named) in enumerate((("Eyes", 1), ("Belt", 2), ("Teeth", 3), ("Nose", None)), 4):
            said = self.add(f"{part} of the knight")
            self.assertIn(f"agent task after {key} ID --needs", said)
            if named:
                self.task("after", str(key), str(named), "--needs", "its outline")
        self.draw(1, "outline\n", "h")
        self.judge(1, "yes", who="a")
        self.judge(1, "yes", who="b")
        self.begin(4, "eyes")  # The head is not accepted: its outline is what it waited for.
        self.assertEqual(self.stage(4), 2)
        for key in (5, 7):
            self.assertIn("needs 2", self.task("start", str(key), who=f"d{key}", code=1))
        self.assertIn("first", self.task("start", "6", who="teeth", code=1))  # The sound makes no outline.

    def test_10_parts_of_a_whole_are_waited_for_until_they_are_finished(self):
        self.add("The knight as a whole")
        for part in ("Head", "Body"):
            self.add(f"{part} of the knight", "art", "front", before="1")
        self.task("as", "art", "3", "--from", "outline")
        self.older(lambda book: [task.update(stage=1, tries=[{"who": "old", "at": 1.0}]) for task in book["tasks"] if task["id"] > 1])
        for key in (2, 3):
            self.draw(key, "outline\n", f"w{key}")
            self.judge(key, "yes", who=f"a{key}")
            self.judge(key, "yes", who=f"b{key}")
        self.assertIn("needs 2, 3 first", self.task("start", "1", who="whole", code=1))

    def steps(self):
        """Two in a row on one picture, the first with its outline approved."""
        self.task("add", "The head", "Skin on the face", "--steps", "--as", "art", "--like", "front.png")
        self.to_outline()
        self.draw(1, "outline\n", "h")
        self.judge(1, "yes", who="a")
        self.judge(1, "yes", who="b")

    def test_12_the_next_step_waits_until_the_one_before_is_finished(self):
        self.steps()
        self.assertIn("needs 1 first", self.task("start", "2", who="skin", code=1))

    def test_12_only_words_that_name_the_outline_release_at_its_yes(self):
        self.steps()
        self.task("after", "2", "1", "--needs", "its accepted mesh")
        self.assertIn("needs 1 first", self.task("start", "2", who="skin", code=1))
        self.task("after", "2", "1", "--needs", "its Outline")
        self.begin(2, "skin")

    def test_11_a_view_added_after_the_yes_opens_the_outline_again(self):
        self.add()
        self.approve()
        said = self.task("as", "art", "1", "--like", "side.png")
        self.assertIn("opens the approved outline again", said)
        self.assertEqual(self.stage(1), 1)
        self.add("Cloth of the knight")
        self.task("after", "2", "1", "--needs", "its outline")
        self.assertIn("needs 1 first", self.task("start", "2", who="cloth", code=1))
        self.draw(1, "outline\n", "w3")
        self.judge(1, "yes", views=2, who="b")
        self.judge(1, "yes", views=2, who="c")
        self.begin(2, "cloth")
        self.assertEqual(self.stage(2), 2)

    def test_11_a_recorded_yes_of_another_leaves_what_the_tries_tell(self):
        self.add("Head of the knight")
        self.add("Body of the knight")
        passed = {"who": "old", "at": 1.0, "ended": "All before part is right. Now part."}
        self.older(lambda book: book["tasks"][0].update(state="accepted", checked="seen", stage=3, tries=[passed]))
        front = hashlib.sha1((self.repo / "front.png").read_bytes()).hexdigest()
        self.older(lambda book: book.update(outlines={front: {"2": True}}))
        self.add("Eyes of the knight")
        self.task("after", "3", "1", "--needs", "its outline")
        self.begin(3, "eyes")

    def test_11_the_yes_of_one_maker_neither_takes_nor_gives_anothers(self):
        for part in ("Head", "Body", "Belt"):
            self.add(f"{part} of the knight")
        worked = {"stage": 1, "tries": [{"who": "old", "at": 1.0}]}
        self.older(lambda book: [task.update(worked) for task in book["tasks"]])
        self.older(lambda book: book["tasks"][0].update(state="accepted", checked="seen", stage=3, tries=[]))  # From before the gate.
        self.draw(3, "outline\n", "belt")
        self.judge(3, "yes", who="a")
        self.judge(3, "yes", who="b")
        self.add("Eyes of the knight")
        self.task("after", "4", "1", "--needs", "its outline")
        self.begin(4, "eyes")  # The head's approval is still its own.
        self.book(lambda book: book["tasks"][3].update(state="accepted", checked="seen", slot=None))
        self.add("Lashes of the knight")
        self.task("after", "5", "4", "--needs", "its outline")
        self.assertIn("needs 2 first", self.task("start", "5", who="lashes", code=1))  # The eyes made no outline.

    def test_10_a_named_outline_that_is_opened_again_or_dropped_frees_nothing(self):
        self.parts()
        self.draw(1, "outline\n", "h")
        self.judge(1, "yes", who="a")
        self.judge(1, "yes", who="b")
        for part in ("Eyes", "Nose"):
            self.add(f"{part} of the knight")
        for key in (3, 4):
            self.task("after", str(key), "1", "--needs", "its outline")
        self.task("as", "art", "1", "--from", "outline")
        self.assertIn("needs 1 first", self.task("start", "3", who="eyes", code=1))
        self.task("drop", "1", "no longer wanted")
        self.assertIn("needs 2 first", self.task("start", "4", who="nose", code=1))

    def test_1_a_record_of_the_first_release_is_read(self):
        self.figure()
        sums = [hashlib.sha1(Path(each).read_bytes()).hexdigest() for each in self.one(2)["reference"]]
        for approved, first in ((False, "1, 2"), (True, "1")):
            self.older(lambda book: book.update(outlines={each: [2, approved] for each in sums}))
            self.book(lambda book: book["tasks"][1].update(stage=2 if approved else 1))
            self.waits(first, 3, 8)

    def test_1_art_on_an_approved_picture_begins_after_the_outline_side_by_side(self):
        self.write(".agent.toml", (self.repo / ".agent.toml").read_text().replace("workers = 2", "workers = 6"))
        self.git("commit", "-qam", "six workers")
        self.add()
        self.approve()
        for part in ("Skin", "Eyes", "Hair"):
            self.add(f"{part} of the knight")
        for key in (2, 3, 4):
            self.assertIn("NOW: PART", self.task("start", str(key), who=f"w{key}"))
            self.assertEqual(self.stage(key), 2)
        self.add("Boots of the knight")
        self.add("Belt of the knight")
        self.assertIn("NOW: PART", self.task("start", "5", who="w5"))
        slot = self.env_cache() / str(self.one(2)["slot"])
        self.write("a.txt", "skin\n", slot)
        self.task("proof", "2", f"python3 {self.proof} missing {self.one(2)['reference'][0]}", cwd=slot, who="w2")
        self.assertIn("View 1 is missing", self.task("done", "2", "Skin", cwd=slot, who="w2", code=1))
        self.task("proof", "2", f"python3 {self.proof} good {self.one(2)['reference'][0]}", cwd=slot, who="w2")
        self.task("done", "2", "Skin", cwd=slot, who="w2")
        self.judge(2, "no", "broke: outline: the back is rounder now", who="c")
        self.assertEqual(self.stage(2), 1)
        self.assertIn("needs 2 first", self.task("start", "6", who="w6", code=1))
        slot = self.env_cache() / str(self.one(3)["slot"])
        self.write("b.txt", "eyes\n", slot)
        self.task("proof", "3", f"python3 {self.proof} good {self.one(3)['reference'][0]}", cwd=slot, who="w3")
        self.assertIn("byte for byte", self.task("done", "3", "Eyes", cwd=slot, who="w3", code=1))  # This model has no eyes.
        self.assertIn("waits for the outline of task 2", self.task("done", "3", "Eyes", cwd=slot, who="w3"))

    def test_1_of_two_pictures_the_one_not_approved_is_waited_for(self):
        self.add()
        self.add("The knight from the side", "art", "side")
        self.approve()
        self.add("Cloth of the knight", "art", "front", "side")
        self.assertIn("needs 2 first", self.task("start", "3", who="w3", code=1))

    def test_2_handing_in_no_change_passes_no_stage_without_its_views(self):
        self.add()
        slot = self.begin(1, "n0")
        self.task("proof", "1", "true", cwd=slot, who="n0")
        self.task("done", "1", "Nothing to change", cwd=slot, who="n0")  # No view is asked for at `tool`.
        self.judge(1, "yes", who="t")
        self.assertEqual(self.stage(), 1)
        slot = self.begin(1, "n1")
        self.task("proof", "1", "true", cwd=slot, who="n1")
        self.assertIn("View 1 is missing", self.task("done", "1", "Nothing to change", cwd=slot, who="n1", code=1))
        self.assertEqual((self.one()["state"], self.stage()), ("running", 1))
        # With its comparisons it goes to the judges, though no file of the project changed.
        self.task("proof", "1", f"python3 {self.proof} good {self.one()['reference'][0]}", cwd=slot, who="n1")
        self.task("done", "1", "It matches as it is", cwd=slot, who="n1")
        self.assertEqual((self.one()["state"], len(self.one()["after"]["views"])), ("judging", 2))
        self.judge(1, "yes", who="a")
        self.judge(1, "yes", who="b")
        self.assertEqual(self.stage(), 2)
        for stage in (2, 3):  # And through to the end.
            slot = self.begin(1, f"n{stage}")
            self.task("proof", "1", f"python3 {self.proof} good {self.one()['reference'][0]}", cwd=slot, who=f"n{stage}")
            self.task("done", "1", "It matches as it is", cwd=slot, who=f"n{stage}")
            self.judge(1, "yes", who=f"c{stage}")
            if self.one()["state"] == "judging":
                self.judge(1, "yes", who=f"d{stage}")
        self.until(lambda: self.one()["state"] == "accepted")

    def test_1_a_screen_has_its_layout_as_outline(self):
        self.add("A start page", "screen")
        said = self.task("start", "1", who="w1")
        self.assertIn("From `layout` on", said)

    def test_2_every_view_is_proven_at_every_later_hand_in(self):
        self.add("A knight", "art", "front", "side", "back")
        self.to_outline(views=3)
        for who, how, why in (("w2", "missing", "View 3 is missing"), ("w3", "twice", "the same file"), ("w4", "broken", "cannot be opened"), ("w5", "old", "not made by this run")):
            self.assertIn(why, self.draw(1, f"{how}\n", who, how, code=1))
            self.book(lambda book: book["tasks"][0].update(state="open", slot=None))
        self.draw(1, "outline\n", "w6")
        self.assertEqual(len(self.one()["after"]["views"]), 6)
        self.judge(1, "yes", views=3, who="a")
        self.judge(1, "yes", views=3, who="b")
        self.assertIn("View 3 is missing", self.draw(1, "part\n", "w7", "missing", code=1))

    def test_3_two_judges_see_each_view_at_the_outline(self):
        self.add("A knight", "art", "front", "side")
        self.to_outline(views=2)
        self.draw(1, "outline\n", "w2")
        self.assertIn("View 2 is not said", self.judge(1, "yes", views=1, who="a", code=1))
        self.assertIn("first yes", self.judge(1, "yes", views=2, who="a"))
        self.assertEqual(self.stage(), 1)
        self.judge(1, "no", "outline: the shoulder is too wide in view 2", who="b")
        self.assertEqual(self.stage(), 1)
        self.draw(1, "better\n", "w3")
        self.assertIn("first yes", self.judge(1, "yes", views=2, who="c"))
        self.judge(1, "yes", views=2, who="d")
        self.assertEqual(self.stage(), 2)

    def test_4_to_7_what_worker_and_judge_are_told(self):
        self.add()
        start = self.task("start", "1", who="w1")
        for part in (
            "Largest difference first",
            "all views after every change",
            "makes another view worse is taken back",
            "Show the same point in both and `agent task ask`",
            "form and cost only, in one colour",
            "compare: PICTURE | BESIDE | OVERLAY",
        ):
            self.assertTrue(part in start, f"the worker is not told: {part}")
        self.assertNotIn("the clearest or first named wins", start)
        self.task("stuck", "1", "Never mind, a test", who="w1")
        self.book(lambda book: book["tasks"][0].update(state="open", stage=1))
        start = self.task("start", "1", "--why", "a test", who="w3")
        for part in ("flat shades may tell hair, face and clothes apart", "large silhouette parts such as hair match too"):
            self.assertIn(part, start)
        self.task("stuck", "1", "Never mind, a test", who="w3")
        self.book(lambda book: book["tasks"][0].update(stage=0))
        self.book(lambda book: book["tasks"][0].update(state="open"))
        self.draw(1, "tool\n", "w2")
        said = self.task("judge", who="j")
        for part in ("Assume nothing", "silhouette and each shape", "in one view is a no, the largest first", "is no yes", "at most three mismatches, largest first"):
            self.assertIn(part, said)

    def test_8_a_moved_outline_goes_back(self):
        self.add()
        self.approve()
        for who, issue in (("c", "broke: outline: the back is rounder now"), ("f", "outline: the back is rounder now")):
            self.draw(1, f"part {who}\n", f"w-{who}")
            self.judge(1, "no", issue, who=who)
            self.assertEqual(self.stage(), 1)
            self.draw(1, f"outline {who}\n", f"v-{who}")
            self.judge(1, "yes", who=f"{who}1")
            self.judge(1, "yes", who=f"{who}2")
            self.assertEqual(self.stage(), 2)

    # ---- the six of the review

    def yes(self, key, who):
        """Two judges say yes to what it hands in now, at its outline."""
        views = len(self.one(key)["reference"])
        self.draw(key, f"outline {who}\n", who)
        self.judge(key, "yes", views=views, who=f"{who}a")
        self.judge(key, "yes", views=views, who=f"{who}b")

    def refuses(self, key, *said, who="late"):
        text = self.task("start", str(key), who=f"{who}{key}", code=1)
        for each in said:
            self.assertIn(each, text)

    def test_13_a_view_added_closes_no_circle(self):
        self.add("Head of the knight")
        self.add("Body of the knight", "art", "side")
        self.add("Eyes of the knight")
        self.add("Belt of the knight", "art", "side")
        self.approve()
        self.task("after", "1", "4", "--needs", "the belt mesh")
        self.task("after", "2", "3", "--needs", "the eyes mesh")
        self.task("as", "art", "1", "--like", "back.png")
        begun = [key for key in range(1, 5) if self.task("start", str(key), who=f"c{key}", code=None).startswith(f"TASK {key}")]
        self.assertTrue(begun)
        for key in begun:  # Let go without the approval, it makes that outline itself.
            self.assertLessEqual(self.stage(key), 1)

    def test_13_a_follower_never_becomes_a_maker(self):
        self.add("Head of the knight")
        self.approve()
        self.add("Hair of the knight")
        self.begin(2, "hair")
        self.book(lambda book: next(task for task in book["tasks"] if task["id"] == 2).update(state="accepted", checked="seen", stage=3, slot=None))
        self.add("Locks of the knight")
        self.task("after", "3", "2", "--needs", "its outline")
        self.task("as", "art", "1", "--from", "outline")
        self.refuses(3, "needs 1 first")
        self.task("tell", "2", "Longer hair")
        self.assertEqual([each.get("2") for each in self.book()["outlines"].values()], [None])
        self.assertEqual(self.stage(2), 2)

    def test_13_no_stage_goes_past_an_outline_of_its_own_that_has_no_yes(self):
        self.add("Head of the knight")
        self.approve()
        self.add("Body of the knight")
        self.task("as", "art", "2", "--from", "outline")
        self.assertIn("No judge passed this outline", self.task("as", "art", "2", "--from", "surface", code=1))
        self.add("Belt of the knight")
        self.refuses(3, "needs 2 first")

    def test_13_a_view_added_after_the_users_words_holds_all_others(self):
        self.add("Head of the knight")
        self.approve()
        self.task("tell", "1", "See the other side")
        self.task("as", "art", "1", "--like", "side.png")
        self.add("Eyes of the knight")
        self.add("Belt of the knight")
        self.task("after", "3", "1", "--needs", "its outline")
        self.refuses(2, "needs 1 first")
        self.refuses(3, "needs 1 first")

    def test_13_remarks_of_a_later_stage_reach_nobody_at_the_outline(self):
        self.add("Head of the knight")
        self.approve()
        self.book(lambda book: book["tasks"][0].update(stage=3))
        self.draw(1, "surface\n", "s1")
        self.judge(1, "no", "surface: the lashes are missing; and sparse", "broke: surface: the brows are gone", "broke: the freckles too", who="c")
        self.draw(1, "surface 2\n", "s2")
        self.judge(1, "no", "surface: the lips are pale", who="d")
        self.assertIn("lashes", self.task("start", "1", "--why", "told", who="s3"))
        self.book(lambda book: book["tasks"][0].update(state="open", slot=None))
        self.task("tell", "1", "Broader shoulders")
        said = self.task("start", "1", "--why", "told", who="again")
        self.assertIn("NOW: OUTLINE", said)
        for word in ("lashes", "sparse", "brows", "freckles", "lips"):
            self.assertNotIn(word, said)

    def test_13_a_view_that_cannot_be_read_is_not_approved(self):
        self.add("Head of the knight", "art", "front", "side")
        self.add("Eyes of the knight")
        self.task("after", "2", "1", "--needs", "its outline")
        self.approve(views=2)
        side = next(Path(each) for each in self.one(1)["reference"] if b"side" in Path(each).read_bytes())
        kept = side.read_bytes()
        side.unlink()
        self.refuses(2, "needs 1 first")
        self.refuses(1, str(side), "cannot be read")
        side.write_bytes(kept)
        self.begin(2, "eyes")

    def test_13_a_view_given_to_a_follower_opens_that_view_alone(self):
        self.add("Head of the knight")
        self.approve()
        self.add("Hair of the knight")
        self.begin(2, "hair")
        self.book(lambda book: next(task for task in book["tasks"] if task["id"] == 2).update(state="open", slot=None))
        self.task("as", "art", "2", "--like", "side.png")
        self.assertEqual(self.stage(2), 1)
        self.add("Eyes of the knight")
        self.add("Belt of the knight", "art", "side")
        self.refuses(4, "needs 2 first")
        self.book(lambda book: next(task for task in book["tasks"] if task["id"] == 3).update(first=1.0))  # Or it waits behind the begun ones.
        self.begin(3, "eyes")  # The front has the yes of its maker still.
        self.assertEqual(self.stage(3), 2)

    def test_15_an_older_list_gives_no_yes_to_who_followed_an_outline_that_is_open_again(self):
        self.add("Head of the knight")
        self.add("Hair of the knight")
        front = hashlib.sha1((self.repo / "front.png").read_bytes()).hexdigest()
        self.older(lambda book: (book["tasks"][0].update(stage=1, tries=[{"who": "old", "at": 1.0}]), book["tasks"][1].update(state="accepted", checked="seen", stage=3),
                                 book.update(outlines={front: {"1": False}})))
        self.add("Locks of the knight")
        self.task("after", "3", "2", "--needs", "its outline")
        self.refuses(3, "needs 1 first")
        self.assertEqual(self.book()["outlines"], {front: {"1": False}})

    def test_15_an_older_list_that_kept_the_yes_of_one_view_keeps_that_of_the_other(self):
        self.add("Head of the knight", "art", "front", "side")
        front = hashlib.sha1((self.repo / "front.png").read_bytes()).hexdigest()
        passed = {"who": "old", "at": 1.0, "ended": "All before part is right. Now part."}
        self.older(lambda book: (book["tasks"][0].update(stage=2, tries=[passed]), book.update(outlines={front: [1, True]})))
        self.add("Brow of the knight", "art", "side")
        self.begin(2, "brow")
        self.assertEqual(self.stage(2), 2)

    def test_15_a_view_that_opens_the_outline_leaves_later_remarks_for_later(self):
        self.add("Head of the knight")
        self.approve()
        self.draw(1, "part\n", "p1")
        self.judge(1, "no", "part: the left boot buckle is missing", who="c")
        self.task("as", "art", "1", "--like", "side.png")
        said = self.task("start", "1", who="p2")
        self.assertIn("NOW: OUTLINE", said)
        self.assertNotIn("buckle", said)
        self.assertNotIn("what is most wrong", said)
        self.book(lambda book: book["tasks"][0].update(state="open", slot=None))
        self.draw(1, "outline again\n", "p3")
        self.assertNotIn("buckle", self.task("judge", who="d"))
        self.judge(1, "yes", views=2, who="d")
        self.judge(1, "yes", views=2, who="e")
        said = self.task("start", "1", who="p4")
        self.assertIn("NOW: PART", said)
        self.assertIn("buckle", said)

    def test_15_a_picture_gone_between_the_two_judges_gets_no_yes(self):
        self.add("Head of the knight", "art", "front", "side")
        self.add("Brow of the knight")
        self.task("after", "2", "1", "--needs", "its outline")
        self.to_outline(views=2)
        self.draw(1, "outline\n", "w2")
        self.judge(1, "yes", views=2, who="a")
        next(Path(each) for each in self.one(1)["reference"] if b"side" in Path(each).read_bytes()).unlink()
        self.judge(1, "yes", views=2, who="b")
        front = hashlib.sha1((self.repo / "front.png").read_bytes()).hexdigest()
        self.assertEqual([picture for picture, said in self.book()["outlines"].items() if said["1"]], [front])
        self.refuses(2, "needs 1 first")

    # ---- small lists at random

    def shown_waits(self):
        """What each open task waits for, as the program says it."""
        found = re.findall(r"(?m)^ *(\d+) open .*?(?: after ([\d, ]+))?(?: \(.*)?$", self.task("show"))
        return {int(key): [int(each) for each in after.split(", ") if each] for key, after in found}

    def histories(self, dice, views, said):
        """Makes the list one from before the record, each task with a past of its own, and fills `said` with what a judge
        or the older program said of each outline. What the list still kept of that is all of it, a part, or nothing."""
        old = {"who": "old", "at": 1.0}
        passed = {**old, "ended": "All before part is right. Now part."}
        past = {"fresh": {}, "worked": {"tries": [old]}, "passed": {"stage": 2, "tries": [passed]}, "taken back": {"tries": [passed, old]},
                "follows": {"stage": 2, "tries": [old]}, "followed": {"stage": 3, "state": "accepted", "checked": "seen", "tries": [old]}}
        was = {key: dice.choice(list(past)) for key in views}
        truth = {"worked": False, "passed": True, "taken back": False}
        first, much = dice.random() < 0.3, dice.choice((0, 0.5, 1))  # The first release kept the last task alone of each picture.
        kept = {}
        for key, seen in views.items():
            for name in sorted(seen):
                if was[key] in truth and dice.random() < much:
                    kept[name] = {**({} if first else kept.get(name, {})), key: truth[was[key]]}
        for key, seen in views.items():
            own = [kept.get(name, {}).get(key) for name in seen]
            for name in seen:
                if (yes := kept.get(name, {}).get(key)) is not None:
                    said[key, name] = yes
                elif was[key] == "passed" or was[key] == "followed" and name not in kept:
                    said[key, name] = True
                elif was[key] in ("worked", "taken back") and own == [None] * len(own):
                    said[key, name] = False
        record = {self.sums[name]: list(*each.items()) if first else {str(key): yes for key, yes in each.items()} for name, each in kept.items()}
        self.older(lambda book: (book.update(outlines=record), [task.update(past[was[task["id"]]]) for task in book["tasks"]]))
        return was, kept

    def at_random(self, seed, older):
        """One list: steps at random, and after each the three rules. `said` is kept here, from the verdicts alone."""
        dice, log, said, views, parts = random.Random(seed), [], {}, {}, ["Head", "Body", "Eyes", "Belt", "Hair"]
        names = ("front", "side", "back")[: dice.randint(1, 3)]

        def do(*args, **more):
            log.append(args)
            return self.task(*args, code=None, **more)

        def add():
            key = len(views) + 1
            views[key] = set(dice.sample(names, dice.randint(1, len(names))))
            do("add", f"{parts[key - 1]} of the knight", "--as", "art", "--like", *(f"{name}.png" for name in sorted(views[key])))

        def state():
            return {task["id"]: task for task in self.book()["tasks"]}

        def note(key, approved, pictures=None):
            said.update({(key, name): approved for name in (views[key] if pictures is None else pictures)})

        def allowed(key, tasks):
            """A task past the outline needs a yes for each picture, and no open outline of it that it has to wait for."""
            task, behind = tasks[key], [each for each in tasks[key].get("behind", []) if tasks[each]["state"] not in ("accepted", "dropped")]
            for each in behind:
                whole = all(said.get((each, name)) for name in views[each]) and views[each] & views[key]
                self.assertTrue(whole and "outline" in task["uses"], f"{key} did not wait for {each}")
            for name in views[key] if task.get("stage", 0) > 1 else ():
                self.assertIsNot(said.get((key, name)), False, f"{key} went past its own outline of {name}")
                self.assertTrue(any(yes for (_, seen), yes in said.items() if seen == name), f"nobody approved {name} for {key}")
                makers = [each for (each, seen), yes in said.items() if seen == name and not yes and tasks[each]["state"] not in ("accepted", "dropped")]
                ordered = [each for each in task.get("behind", []) if (each, name) in said and tasks[each]["state"] != "dropped"]
                if not said.get((key, name)):  # With a yes of its own it may be let go out of a circle.
                    self.assertFalse(set(makers) & set(ordered) if ordered else makers, f"{key} began while {name} was open")

        def start(key):
            self.assertIn(f"TASK {key}", do("start", str(key), "--why", "told", who=f"w{len(log)}"))
            tasks = state()
            allowed(key, tasks)
            if tasks[key].get("stage", 0) < 2:  # It makes what nobody approved for it.
                kept = self.book().get("outlines", {})
                note(key, False, [name for name in views[key] if kept.get(self.sums[name], {}).get(str(key)) is False])

        def judged(key, yes):
            """What it hands in goes to the judges. The try is taken as a clean one, so nothing is given up here."""
            def hand(book):
                task = next(task for task in book["tasks"] if task["id"] == key)
                task.update(state="judging", slot=None, finished="")
            self.book(hand)
            tasks = state()
            if self.shown_held(key):
                return
            stage = tasks[key].get("stage", 0)
            wrong = "tool" if stage < 1 else dice.choice(("outline", ("tool", "outline", "part", "surface")[stage]))
            for judge in ("a", "b") if yes else ("a",):
                if state()[key]["state"] != "judging" or state()[key].get("stage", 0) != stage:
                    break
                who = f"{judge}{len(log)}"
                self.task("judge", who=who)
                words = "; ".join(f"{number}: {SAID}" for number in range(1, len(tasks[key]["reference"]) + 1))
                do("judge", str(key), *(("yes", "--worst", "Nothing that anyone would mind here") if yes else ("no", f"{wrong}: it is off")), "--checked", words, who=who)
            now = state()[key]
            self.assertTrue(now["state"] == "accepted" or now["state"] == "open", log[-1])
            if yes and stage == 1 or not yes and stage >= 1 and now.get("stage", 0) <= 1:
                note(key, yes)
            self.book(lambda book: next(task for task in book["tasks"] if task["id"] == key).update(tries=[{"who": "w", "at": 1.0}], issues=[]))

        def step():
            tasks = state()
            there = [each for each in tasks if tasks[each]["state"] != "dropped"]
            key = dice.choice(there)
            what = dice.choice(("work", "work", "work", "work", "after", "after", "after", "tell", "from", "from", "like", "like", "add", "drop"))
            if what == "work":
                ready = [each for each, waits in self.shown_waits().items() if not waits]
                running = [each for each in tasks if tasks[each]["state"] == "running"]
                if running and dice.random() < 0.6:
                    judged(dice.choice(running), dice.random() < 0.8)
                elif ready:
                    key = dice.choice(ready)
                    start(key)
                    if dice.random() < 0.7:
                        judged(key, dice.random() < 0.8)
            elif what == "after":
                others = dice.sample([each for each in tasks if each != key], dice.randint(0, 1))
                do("after", str(key), *map(str, others), *(("--needs", dice.choice(("its outline", "its outline", "the mesh"))) if others else ()))
            elif what == "tell":
                do("tell", str(key), "Broader shoulders")
            elif what in ("from", "like") and (free := [each for each in there if tasks[each]["state"] == "open"]):
                key = dice.choice(free)
            if what == "from":
                stage = dice.choice(("tool", "outline", "outline", "surface"))
                if "Now run" in do("as", "art", str(key), "--from", stage) and stage != "surface":
                    note(key, False)
            elif what == "like":
                name, makes = dice.choice(names), any(each == key for each, _ in said)
                if "Now run" in do("as", "art", str(key), "--like", f"{name}.png") and name not in views[key]:
                    views[key].add(name)
                    if makes:
                        note(key, False)
            elif what == "add" and len(tasks) < 5:
                add()
            elif what == "drop" and len(tasks) > 2 and dice.random() < 0.4:
                do("drop", str(key), "no longer wanted")

        def rules():
            tasks = state()
            if tasks and not any(task["state"] in ("running", "judging") for task in tasks.values()):
                waits = self.shown_waits()
                self.assertTrue(not waits or not all(waits.values()), f"nothing can start: {waits}")
            given = {(int(key), name) for name in names for key, yes in self.book().get("outlines", {}).get(self.sums[name], {}).items() if yes}
            self.assertEqual(given, {each for each, yes in said.items() if yes}, "a yes that nobody gave, or one lost")

        try:
            for _ in range(dice.randint(2, 4)):
                add()
            self.book(lambda book: [task.update(stage=1) for task in book["tasks"]])  # Each tool is good: it is about the outlines.
            if older:
                log.append([str(each) for each in self.histories(dice, views, said)])
                waits = self.shown_waits()
                do("name", "1", "The old knight")  # The first change writes down what only reading it guessed.
                self.assertEqual(self.shown_waits(), waits)
                rules()
            for _ in range(24):
                step()
                rules()
            for _ in range(60):  # And with only yes from here on, all of it gets done.
                tasks = state()
                if running := [key for key in tasks if tasks[key]["state"] in ("running", "judging") and not self.shown_held(key)]:
                    judged(running[0], True)
                elif ready := [key for key, waits in self.shown_waits().items() if not waits]:
                    start(ready[0])
                rules()
            self.assertEqual({task["state"] for task in state().values()} - {"accepted", "dropped"}, set())
        except AssertionError as why:
            raise AssertionError(f"seed {seed}: {why}\n" + "\n".join(" ".join(args)[:120] for args in log)) from None

    def shown_held(self, key):
        """Whether what it handed in waits for the outline of another: no judge gets it."""
        return self.one(key)["state"] == "judging" and f"TASK {key} " not in self.task("judge", who=f"held{key}")

    def lists(self, seeds, older=False):
        self.write(".agent.toml", (self.repo / ".agent.toml").read_text().replace("workers = 2", "workers = 12"))
        self.git("commit", "-qam", "twelve workers")
        self.sums = {name: hashlib.sha1((self.repo / f"{name}.png").read_bytes()).hexdigest() for name in ("front", "side", "back")}
        for seed in seeds:
            with self.subTest(seed=seed):
                for name in ("tasks.json", "tasks.bak"):
                    (self.repo / ".git/agent" / name).unlink(missing_ok=True)
                self.at_random(seed, older)

    # Two for each test, as they run side by side. The first of each once failed, each by another of the rules.

    def test_14_lists_at_random_1(self):
        self.lists((5, 0))

    def test_14_lists_at_random_2(self):
        self.lists((11, 7))

    def test_14_lists_at_random_3(self):
        self.lists((19, 15))

    def test_14_lists_at_random_4(self):
        self.lists((22, 21))

    def test_14_older_lists_at_random_1(self):
        self.lists((3, 12), older=True)

    def test_14_older_lists_at_random_2(self):
        self.lists((14, 18), older=True)

    def test_without_a_picture_to_match_all_is_as_before(self):
        self.task("add", "A knight with the mood of front.png", "--as", "art")
        self.book(lambda book: book["tasks"][0].update(state="open", question="", asked_picture=False))
        slot = self.begin(1, "w1")
        for stage, who in enumerate(("w1", "w2")):
            if stage:
                slot = self.begin(1, who)
            self.write("a.txt", f"{who}\n", slot)
            self.task("proof", "1", "cp a.txt shot.png; echo shot.png", cwd=slot, who=who)
            self.task("done", "1", "Draw it", cwd=slot, who=who)
            self.assertNotIn("first yes", self.judge(1, "yes", views=0, who=f"j{stage}"))
        self.assertEqual(self.stage(), 2)


if __name__ == "__main__":
    unittest.main()
