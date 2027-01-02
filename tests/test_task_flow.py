"""The whole way of a wish: added, worked on, checked, reviewed, on main. And what happens when a step fails."""

import json
import os
import re
import shutil
import time
import unittest
from pathlib import Path

from task_case import AGENT, TaskCase


class Flow(TaskCase):
    def test_a_bundle_goes_all_the_way(self):
        said = self.task("add", "small x: make a", "small x: make b", "--new", "Shapes", who="lead")
        self.assertIn("Claude, model sonnet, effort medium", said)
        self.assertIn("agent task start 1", said)
        said = self.task("start", "1", who="w1")
        self.assertIn("1. make a", said)
        self.assertIn("2. make b", said)
        self.assertIn("run `agent task art` before you begin", said)
        guide = self.task("art", who="w1")  # The outline comes first, and holds nothing up.
        self.assertLess(guide.index("1. OUTLINE"), guide.index("2. PARTS"))
        self.assertLess(guide.index("2. PARTS"), guide.index("3. SURFACE"))
        self.assertIn("At most 2 rounds, then go on", guide)
        self.assertIn("Still open:\n  2. make b", self.item(1, "a.txt", "new\n"))
        self.assertIn("1 of 2 items done", self.task(who="lead"))
        self.assertIn("Handed in", self.item(2, "b.txt", "new\n"))
        self.assertEqual(self.main("a.txt"), "one\n")
        said = self.task(who="lead")
        self.assertIn("reviewer", said)
        self.assertIn("Google, model neon", said)
        self.task("pass", "1", who="w1", code=1)
        said = self.task("review", "1", who="r1")
        self.assertIn("The worker: wrote a.txt", said)
        self.assertIn("Small differences you report, they fail nothing", said)
        self.assertIn("is on main", self.task("pass", "1", who="r1"))
        self.assertEqual(self.main("a.txt") + self.main("b.txt"), "new\nnew\n")
        self.assertEqual((self.repo / "a.txt").read_text(), "new\n")
        self.assertEqual(self.git("status", "--porcelain"), "")
        self.assertEqual(self.git("rev-list", "--count", "main").strip(), "2")
        self.assertEqual(self.git("branch", "--list", "agent-work/*"), "")
        self.assertEqual((self.one()["state"], self.one()["slot"]), ("accepted", None))
        self.assertIn("Nothing is open", self.task(who="lead"))

    def test_a_small_change_needs_no_review(self):
        said = self.task("quick", "fix a", who="lead")
        self.assertIn(str(self.copy()), said)
        self.assertIn("agent task art", said)
        self.write("a.txt", "fixed\n", self.copy())
        self.assertIn("On main", self.task("done", "1", "fixed a", cwd=self.copy(), who="lead"))
        self.assertEqual(self.main("a.txt"), "fixed\n")
        self.assertIn("fixed a", self.git("log", "-1", "--format=%s", "main"))

    def test_wishes_find_their_bundle(self):
        """By their size and what they are about, and anew with each that comes in, until a worker has begun."""
        def add(*args):
            said = self.task("add", *args, who="lead")
            return [int(line.split("-> bundle ")[1].split()[0]) for line in said.splitlines() if "-> bundle " in line]

        def all_of(*states):
            return {each["id"]: [item["words"] for item in each["items"]] for each in self.book()["tasks"] if each["state"] in states}
        for args, bundles in (
            (["small door: a", "Small Hair: b"], [1, 1]),  # The little there is shares a worker.
            (["small doors: c", "small character hair: d"], [1, 1]),
            (["small doors: e"], [1]),  # Now there is enough of both, and hair goes on its own.
            (["large doors: f", "large doors: g"], [3, 4]),
            (["medium sky: h", "medium sky: i"], [5, 5]),
            (["small doors: j", "--after", "3", "--after", "4,2"], [6]),
            (["small doors: k", "--new", "Mine"], [7]),
            (["small doors: l", "--to", "7"], [7]),
            ([f"small x: {n}" for n in range(11)] + ["--new", "Many"], [8] * 10 + [9]),
        ):
            self.assertEqual(add(*args), bundles, args)
        self.assertEqual(all_of("waiting"), {1: ["a", "c", "e"], 2: ["b", "d"], 3: ["f"], 4: ["g"], 5: ["h", "i"], 6: ["j"], 7: ["k", "l"], 8: [str(n) for n in range(10)], 9: ["10"]})
        said = self.task(who="lead")
        self.assertIn('6 "j" after 2', said)
        self.assertIn("Open wishes are about: character hair, door, doors, hair, sky, x", said)
        for args, why in ((["a"], "Each wish begins with its size"), (["huge doors: a"], "Open now: character hair, door"), (["small: a"], "Nothing was added"), (["small doors: a", "b"], "Nothing was added"),
                          (["small x: a", "--to", "3"], "takes no more"), (["small x: a", "--to", "1", "--after", "2"], "does not go with"), (["small x: a", "--after", "99"], "no bundle 99"), (["small x: a", "--after", "b"], "no number")):
            self.assertIn(why, self.task("add", *args, who="lead", code=1))
        self.assertEqual(len(self.book()["tasks"]), 9)
        # One that is at work stays as it is, and takes more about the same until it is handed in.
        self.begin(2)
        said = self.task("add", "small hair: m", who="lead")
        self.assertIn("There is nothing to start", said)
        self.assertIn("3. m", self.item(1, "a.txt", "new\n", key=2))
        self.item(2, "b.txt", "new\n", key=2)
        self.assertIn("Handed in", self.item(3, "b.txt", "newer\n", key=2))
        # One about two things makes one of their bundles, and who waited for the one that is gone still waits.
        for args, bundles in ((["small hair: n"], [1]), (["medium lake: o"], [10]), (["medium pond: p"], [11]), (["small x: q", "--after", "11"], [12]), (["small lake pond: r"], [10])):
            self.assertEqual(add(*args), bundles, args)
        self.assertEqual((all_of("waiting")[10], all_of("dropped")), (["o", "p", "r"], {11: []}))
        self.assertIn('12 "q" after 10', self.task(who="lead"))
        self.assertIn("in bundle 10 now", self.task("show", "11"))
        self.assertIn("is dropped", self.task("start", "11", who="w9", code=1))

    def test_only_the_failed_item_is_done_again(self):
        self.begun("make a", "make b", "make c")
        for number, name in enumerate(("a.txt", "b.txt", "c.txt"), 1):
            self.item(number, name, "new\n")
        said = self.task("fail", "1", "2", "b is empty when opened", who="r1")
        self.assertIn("The other 2 are on main", said)
        self.assertEqual((self.main("a.txt"), self.main("b.txt"), self.main("c.txt")), ("new\n", "one\n", "new\n"))
        said = self.task(who="lead")
        self.assertIn("try 2 of 3", said)
        self.assertIn("Claude, model sonnet, effort xhigh", said)
        said = self.task("start", "1", who="w2")
        self.assertIn("b is empty when opened", said)
        self.assertNotIn("make a", said)
        self.assertEqual((self.copy() / "b.txt").read_text(), "new\n")  # Its work goes on from what was there.
        self.item(2, "b.txt", "better\n", who="w2")
        said = self.task("fail", "1", "2", "still empty", who="r1")
        said = self.task(who="lead")
        self.assertIn("Claude, model opus, effort high", said)
        self.assertTrue(self.one()["dearest"])
        self.task("start", "1", who="w3")
        self.item(2, "b.txt", "best\n", who="w3")
        self.assertIn("third try", self.task("fail", "1", "2", "no", who="r1"))
        said = self.task(who="lead")
        self.assertIn("Ask the user", said)
        self.task("tell", "1", "empty is right", who="lead")
        self.assertIn("The user said: empty is right", self.task("start", "1", who="w4"))
        self.item(2, "b.txt", "\n", who="w4")
        self.task("pass", "1", who="r1")
        self.assertEqual((self.main("b.txt"), self.one()["state"]), ("\n", "accepted"))

    def test_items_that_hang_together_wait_together(self):
        self.begun("make a", "make a better")
        self.item(1, "a.txt", "new\n")
        self.item(2, "a.txt", "newer\n")
        self.assertIn("hang together", self.task("fail", "1", "1", "wrong", who="r1"))
        self.assertEqual(self.main("a.txt"), "one\n")
        said = self.task("start", "1", who="w2")
        self.assertIn("1. make a", said)
        self.assertIn("2. (done", said)
        self.assertEqual((self.copy() / "a.txt").read_text(), "newer\n")

    def test_too_much_at_once_is_taken_apart_and_not_tried_harder(self):
        copy = self.begun("make a", "make b", "make c", "make d")
        self.task("add", "small x: make last", "--new", "Last", "--after", "1", who="lead")
        self.assertIn('LATER, by itself: 2 "Last" after 1', self.task(who="lead"))
        self.assertIn("starts when 1", self.task("start", "2", who="w9", code=1))
        self.assertIn("--order takes open items", self.task("stuck", "1", "why", "--order", "7", cwd=copy, who="w1", code=1))
        self.write("c.txt", "half\n", copy)
        self.assertIn("its own now: 1, 3, 4, 5", self.task("stuck", "1", "a rests on c", "--order", "3", "1", cwd=copy, who="w1"))
        self.assertEqual([(each["name"], each.get("after") or [], each["fails"]) for each in self.book()["tasks"]],
                         [("make c", [], 0), ("Last", [1, 3, 4, 5], 0), ("make a", [1], 0), ("make b", [], 0), ("make d", [], 0)])
        said = self.task("start", "1", who="w2")
        self.assertIn("What it found:\na rests on c", said)
        self.assertNotIn("make a", said)
        self.assertEqual((self.copy() / "c.txt").read_text(), "half\n")
        self.item(3, "c.txt", "new\n", who="w2")
        self.task("pass", "1", who="r1")
        # One item alone that comes back with nothing: a stronger worker.
        self.assertIn("What it found:\na rests on c", self.task("start", "3", who="w3"))
        self.assertIn("a stronger worker goes on", self.task("stuck", "3", "no", cwd=self.copy(3), who="w3"))
        self.assertEqual(self.one(3)["fails"], 1)

    def test_what_is_finished_goes_on_when_its_worker_gives_up(self):
        copy = self.begun("make a", "make b", "make c")
        self.item(1, "a.txt", "new\n")
        self.write("b.txt", "half\n", copy)
        said = self.task("stuck", "1", "b is large", cwd=copy, who="w1")
        self.assertIn("its own now: 2, 3", said)
        self.assertIn("Handed in", said)
        self.assertEqual([(each["state"], each["fails"], each.get("after")) for each in self.book()["tasks"]], [("review", 0, []), ("waiting", 0, [1]), ("waiting", 0, [])])
        self.assertNotIn("make b", self.task("review", "1", who="r1"))
        self.task("pass", "1", who="r1")
        self.assertEqual((self.main("a.txt"), self.main("b.txt"), self.one()["state"]), ("new\n", "one\n", "accepted"))
        # What was begun is there for the next one, on top of main.
        self.assertIn("b is large", self.task("start", "2", who="w2"))
        self.assertEqual([(self.copy(2) / name).read_text() for name in ("a.txt", "b.txt")], ["new\n", "half\n"])
        # A first part lands, and the steps after it wait for it, each for the one before.
        self.write("b.txt", "first\n", self.copy(2))
        self.assertIn("Say which item it is", self.task("done", "2", "--rest", "b second", cwd=self.copy(2), who="w2", code=1))
        self.assertIn("Handed in", self.task("done", "2", "1", "b first", "--rest", "b second", "b third", cwd=self.copy(2), who="w2"))
        self.assertIn("The rest follows in bundle 4, 5", self.task("review", "2", who="r1"))
        self.assertEqual([self.one(key)["after"] for key in (4, 5)], [[2], [4]])
        self.task("pass", "2", who="r1")
        self.assertIn('This is the rest of "make b"', self.task("start", "4", who="w4"))
        # Finished work that fails the check stays with the worker, who knows it.
        self.begin(3, "w3")
        self.task("add", "small x: make e", "--to", "3", who="lead")
        self.item(1, "a.txt", "bug\n", who="w3", key=3)
        self.assertIn("Mend it", self.task("stuck", "3", "no", cwd=self.copy(3), who="w3", code=1))
        self.assertIn("Handed in", self.item(1, "a.txt", "good\n", who="w3", key=3))

    def test_a_worker_is_given_what_each_looked_up_first(self):
        for name, text in (("AGENTS.md", "the root's\n"), ("engine/AGENTS.md", "Layers first\n"), ("games/AGENTS.md", "No Rust\n")):
            self.write(name, text)
        self.git("add", "-A")
        self.git("commit", "-qm", "rules")
        self.task("add", "small x: make a", "--new", "Shapes", who="lead")
        said = self.task("start", "1", who="w1")
        for words in ("clean and equal to main", "engine/AGENTS.md, for work in its folder", "Layers first", "No Rust"):
            self.assertIn(words, said)
        self.assertNotIn("the root's", said)  # Its app loads that one.
        self.write("engine/AGENTS.md", "x" * 5000, self.copy())
        said = self.task(cwd=self.copy(), who="w1")
        self.assertIn("holds work already", said)
        self.assertIn("Rules for work in their folders: engine/AGENTS.md, games/AGENTS.md", said)

    def test_a_failing_check_goes_back_and_then_up(self):
        self.begun("make a")
        said = self.item(1, "a.txt", "bug\n", code=1)
        self.assertIn("error: a.txt:1:bug", said)
        self.assertEqual(self.one()["state"], "running")
        self.item(1, "a.txt", "bug 2\n", code=1)
        self.assertIn("stronger worker", self.item(1, "a.txt", "bug 3\n", code=1))
        self.assertEqual((self.one()["state"], self.one()["fails"]), ("waiting", 1))
        self.assertIn("the check failed 3 times", self.task("start", "1", who="w2"))
        self.assertIn("Handed in", self.item(1, "a.txt", "fine\n", who="w2"))

    def test_what_main_fails_with_already_is_not_the_workers(self):
        self.write("a.txt", "bug\n")
        self.git("commit", "-qam", "a fault of the user's")
        self.begun("make a")
        self.assertIn("Handed in", self.item(1, "a.txt", "bug\nmore\n"))

    def test_a_lost_worker_is_no_failure(self):
        copy = self.begun("make a", "make b")
        self.item(1, "a.txt", "new\n")
        self.write("b.txt", "half\n", copy)
        said = self.task("gone", "1", who="lead")
        self.assertIn("effort medium", said)
        self.task("start", "1", who="w2")
        self.assertEqual((self.copy() / "b.txt").read_text(), "half\n")
        self.assertEqual(self.one()["fails"], 0)

    def test_a_conflict_is_solved_by_the_worker(self):
        self.begun("make a")
        self.write("a.txt", "the user's\n")
        self.git("commit", "-qam", "meanwhile")
        said = self.item(1, "a.txt", "new\n", code=1)
        self.assertIn("changed the same places", said)
        self.assertIn("Still in conflict", self.task("done", "1", cwd=self.copy(), who="w1", code=1))
        self.write("a.txt", "both\n", self.copy())
        self.assertIn("Handed in", self.task("done", "1", cwd=self.copy(), who="w1"))
        # Main moves on beside it, before the review ends.
        self.write("b.txt", "the user's\n")
        self.git("commit", "-qam", "beside")
        self.task("pass", "1", who="r1")
        self.assertEqual((self.main("a.txt"), self.main("b.txt"), self.one()["fails"]), ("both\n", "the user's\n", 0))

    def test_a_conflict_after_the_review(self):
        self.begun("make a")
        self.item(1, "a.txt", "new\n")
        self.write("a.txt", "the user's\n")
        self.git("commit", "-qam", "the same")
        self.assertIn("not on main yet", self.task("pass", "1", who="r1"))
        self.assertIn("effort medium", self.task(who="lead"))
        self.assertIn("a.txt", self.task("start", "1", who="w2"))
        self.write("a.txt", "both\n", self.copy())
        self.assertIn("On main", self.task("done", "1", cwd=self.copy(), who="w2"))
        self.assertEqual(self.main("a.txt"), "both\n")

    def test_the_users_unsaved_edits_are_never_written_over(self):
        self.begun("make a")
        self.item(1, "a.txt", "new\n")
        self.write("a.txt", "the user types\n")
        self.assertIn("unsaved edits", self.task("pass", "1", who="r1"))
        self.assertEqual((self.repo / "a.txt").read_text(), "the user types\n")
        self.assertEqual(self.main("a.txt"), "one\n")
        self.assertIn("agent task land 1", self.task(who="lead"))
        self.git("checkout", "a.txt")
        self.task("land", "1", who="lead")
        self.assertEqual(self.main("a.txt"), "new\n")

    def test_live_files(self):
        copy = self.begun("make c")
        self.write("content/c.txt", "seen live\n")
        self.write("content/d.txt", "new\n")
        said = self.task("done", "1", "1", "shaped c", "--live", "content/c.txt", str(self.repo / "content/d.txt"), cwd=copy, who="w1")
        self.assertIn("Handed in", said)
        self.write("content/c.txt", "seen live\nand more\n")  # Somebody's later edit stays, unsaved.
        self.task("pass", "1", who="r1")
        self.assertEqual((self.main("content/c.txt"), self.main("content/d.txt")), ("seen live\n", "new\n"))
        self.assertEqual((self.repo / "content/c.txt").read_text(), "seen live\nand more\n")
        self.assertEqual(self.git("status", "--porcelain"), " M content/c.txt\n")
        self.task("quick", "x", who="lead")
        self.assertIn("no live file", self.task("done", "2", "x", "--live", "a.txt", cwd=self.copy(2), who="lead", code=1))

    def test_nobody_to_review(self):
        self.left(Claude=60, Google=0)
        self.begun("make a")
        self.assertIn("No other provider had room", self.item(1, "a.txt", "new\n"))
        self.assertEqual(self.main("a.txt"), "new\n")

    def test_secrets_stay_out(self):
        copy = self.begun("make a")
        self.write(".env", "KEY=1\n", copy)
        self.assertIn("look like secrets", self.item(1, "a.txt", "new\n", code=1))
        (copy / ".env").unlink()
        self.assertIn("Handed in", self.item(1, "a.txt", "new\n"))

    def test_places_pause_and_drop(self):
        for number in range(3):
            self.task("add", f"small x: make {number}", "--new", f"B{number}", who="lead")
        said = self.task(who="lead")
        self.assertIn('WAITS for a free place: 3 "B2"', said)
        self.task("start", "1", who="w1")
        self.task("start", "2", who="w2")
        self.assertIn("As many workers", self.task("start", "3", who="w3", code=1))
        self.write("a.txt", "half\n", self.copy(1))
        self.task("pause", "stop all of it", who="lead")
        self.assertIn("PAUSED", self.task(who="lead"))
        self.assertEqual([each["state"] for each in self.book()["tasks"]], ["waiting"] * 3)
        self.assertIn("half", self.git("show", "agent-work/1:a.txt"))
        self.assertIn("paused", self.task("start", "1", who="w1", code=1))
        # Only some go on. What is wished now too, and not into a bundle that is paused.
        said = self.task("resume", "--only", "2", who="lead")
        self.assertIn('PAUSED by the user, start none of them: 1 "B0", 3 "B2"', said)
        self.assertIn("task start 2", said)
        self.assertNotIn("task start 1", said)
        self.assertIn("paused bundle 1", self.task("start", "1", who="w1", code=1))
        self.assertIn("takes no more", self.task("add", "small x: one more", "--to", "3", who="lead", code=1))
        self.task("add", "small x: a new one", who="lead")
        self.assertIn([each["id"] for each in self.book()["tasks"] if "a new one" in str(each["items"])], ([2], [4]))
        self.assertIn("no bundle", self.task("resume", "--only", "77", who="lead", code=1).lower())
        said = self.task("resume", who="lead")
        self.assertNotIn("PAUSED", said)
        self.assertIn("task start 1", said)
        self.task("drop", "3", "not wanted", who="lead")
        self.assertEqual(self.one(3)["state"], "dropped")
        self.assertIn("nothing to start", self.task("start", "3", who="w1", code=1))

    def test_an_earlier_list_or_none(self):
        old = {"next": 41, "paused": "", "events": [], "tasks": [{"id": 40, "words": ["old wish"], "state": "open", "tries": []}]}
        self.write(".git/agent/tasks.json", json.dumps(old))
        said = self.task(who="lead")
        self.assertIn("1 unfinished wishes", said)
        self.assertIn("old wish", (self.repo / ".git/agent/tasks-before-reset.json").read_text())
        self.assertNotIn("unfinished wishes", self.task(who="lead"))
        self.task("add", "small x: x", "--new", "X", who="lead")
        self.assertEqual(self.book()["tasks"][0]["id"], 41)
        # And a project that does not use it at all.
        other = self.home / "other"
        other.mkdir()
        self.git("init", "-q", "-b", "main", cwd=other)
        self.git("commit", "-q", "--allow-empty", "-m", "x", cwd=other)
        self.assertIn("Just do the work here", self.task(cwd=other, code=1))


class Together(TaskCase):
    """Work that waits for its check is checked once, all of it at once."""
    more = 'queue = true\nagain = "sh again.sh {problems}"\n'

    def setUp(self):
        super().setUp()
        # Each run is counted, and the first one waits until the others stand in line.
        self.runs, hold = self.home / "runs", self.home / "hold"
        self.write("check.sh", f'echo "$*" >> {self.runs}\nwhile [ -e {hold} ]; do sleep 0.05; done\n! grep -Hn bug -- "$@" | sed "s/^/error: /" | grep .\n')
        self.write("again.sh", 'for each; do file=${each#error: }; file=${file%%:*}; grep -qs bug "$file" && echo "$each" || echo "ok: $each"; done\n')
        self.write(".agent.toml", (self.repo / ".agent.toml").read_text().replace("workers = 2", "workers = 9"))
        self.commit("checks")
        self.hold = hold

    def in_line(self, *texts):
        """Each bundle changes a file of its own. The first is at its check while the others come to theirs. What each was told."""
        self.new(*(f"Change {key}" for key in range(1, len(texts) + 1)))
        for key, text in enumerate(texts, 1):
            self.write(f"{key}.txt", text, self.begin(key, f"w{key}"))
        self.hold.touch()
        runs = []
        for key in range(1, len(texts) + 1):
            runs.append(self.background("done", str(key), "1", "did it", cwd=self.copy(key), who=f"w{key}"))
            self.until(self.runs.exists if key == 1 else (self.repo / f".git/agent/waiting-{key}.json").exists)
        self.hold.unlink()
        return [run.communicate(timeout=60)[0] for run in runs]

    def checks(self):
        return [line.split() for line in self.runs.read_text().splitlines()]

    def test_what_waits_is_checked_once_and_lands_without_another(self):
        for said in self.in_line("a\n", "b\n", "c\n", "d\n"):
            self.assertIn("Handed in", said)
        self.assertEqual(self.checks(), [["1.txt"], ["1.txt", "2.txt", "3.txt", "4.txt"]])
        for key, checks in ((3, 2), (1, 2), (4, 2), (2, 3)):
            if key == 2:
                self.write("z.txt", "mine\n")
                self.commit("the user's")  # Nobody has checked these together yet.
            self.assertIn("is on main", self.task("pass", str(key), who="r1"))
            self.assertEqual(len(self.checks()), checks, key)
        self.assertEqual([self.main(f"{key}.txt") for key in (1, 2, 3, 4)], ["a\n", "b\n", "c\n", "d\n"])

    def test_only_who_broke_it_gets_it_back(self):
        said = self.in_line("a\n", "b\n", "a bug\n", "d\n")
        self.assertEqual(["Handed in" in each for each in said], [True, True, False, True], said)
        self.assertIn("3.txt:1:a bug", said[2])
        self.assertIn("Mend it", said[2])
        self.assertEqual(len(self.checks()), 2)  # The first, and all together: of that the project tells whose fault it is.
        # What the user holds back is not checked along with what goes on.
        self.task("pause", "only one", who="lead")
        self.task("resume", "--only", "3", who="lead")
        self.write("3.txt", "mended\n", self.begin(3, "w3b"))
        self.assertIn("Handed in", self.task("done", "3", "1", "mended", cwd=self.copy(3), who="w3b"))
        self.assertEqual(self.checks()[-1], ["3.txt"])
        # Nor is it while it stands in line itself, nor what has to be looked at alone.
        self.task("resume", who="lead")
        file = self.repo / ".git/agent/together.json"
        file.write_text(json.dumps({**json.loads(file.read_text()), "alone": [[1, self.one(1)["checked"][0]]]}))
        self.new("Change 5", "Change 6", "Change 7")
        self.hold.touch()
        before, runs = len(self.checks()), []
        for key in (5, 6, 7):
            self.write(f"{key}.txt", "fine\n", self.begin(key, f"w{key}"))
            runs.append(self.background("done", str(key), "1", "did it", cwd=self.copy(key), who=f"w{key}"))
            self.until((lambda: len(self.checks()) > before) if key == 5 else (self.repo / f".git/agent/waiting-{key}.json").exists)
        self.task("resume", "--only", "1", "2", "3", "4", "5", "6", who="lead")
        self.hold.unlink()
        for run in runs:
            self.assertIn("Handed in", run.communicate(timeout=60)[0])
        self.assertEqual(self.checks()[before:before + 2], [[f"{key}.txt" for key in keys] for keys in ((2, 3, 4, 5), (2, 3, 4, 5, 6))])


class Again(TaskCase):
    more = 'again = "sh again.sh {problems}"\nstyle = "^error: .*ugly"\n'

    def test_main_is_asked_only_for_what_is_new(self):
        self.write("again.sh", 'for each; do file=${each#error: }; file=${file%%:*}; grep -qs bug "$file" && echo "$each" || echo "ok: $each"; done\n')
        self.write("a.txt", "bug old\n")
        self.git("add", ".")
        self.git("commit", "-qm", "old fault")
        self.begun("make a")
        self.assertIn("Handed in", self.item(1, "a.txt", "bug old\nnew\n"))
        self.task("pass", "1", who="r1")
        self.task("quick", "b", who="lead")
        said = self.item(1, "b.txt", "bug new\n", who="lead", key=2, code=1)
        self.assertIn("b.txt:1:bug new", said)
        self.assertIn("On main", self.item(1, "b.txt", "ugly bug\n", who="lead", key=2))  # Style fails nothing.


class Builder(TaskCase):
    """Workers only write and ask. One builder merges what they have, builds it once, and tells each of its own errors."""

    def setUp(self):
        super().setUp()
        self.env["AGENT_TEST_ROOM"] = "1"
        self.runs, self.hold = self.home / "runs", self.home / "hold"
        self.write("check.sh", f'echo check >> {self.runs}\nwhile [ -e {self.hold} ]; do sleep 0.05; done\n')
        self.write("try.sh", f'echo "$*" >> {self.runs}\nwhile [ -e {self.hold} ]; do sleep 0.05; done\necho made > $TMPDIR/made.txt\n! grep -Hn bug *.txt content/* | sed "s/^/error: /" | grep .\n')
        self.write(".agent.toml", (self.repo / ".agent.toml").read_text().replace("workers = 2", "workers = 9"))
        self.commit("tries")
        self.new("One", "Two", "Three", "Four")
        for key in (1, 2, 3, 4):
            self.write(f"{key}.txt", "fine\n", self.begin(key, f"w{key}"))

    def ask(self, key, *words, **more):
        return self.background("build", *words, cwd=self.copy(key), who=f"w{key}", **more)

    def asks(self):
        return [json.loads(file.read_text()) for file in sorted((self.repo / ".git/agent/builds").glob("*.ask")) if not file.with_suffix(".end").exists()]

    def begun_runs(self):
        return self.runs.read_text().split("\n")[:-1] if self.runs.exists() else []

    def test_one_build_for_all_and_to_each_its_own(self):
        scratch = lambda key: next((self.home / "tmp").glob(f"agent-tmp-*/*-{self.one(key)['slot']}/made.txt"), None)
        # One alone, with what is not saved, and with live content as it is in the main checkout.
        self.write("content/c.txt", "a bug\n")
        self.assertIn("content/c.txt:1:a bug", self.task("build", "sh try.sh", cwd=self.copy(1), who="w1", code=1))
        self.git("checkout", "-q", "content/c.txt")
        self.assertIn("[passed", self.task("build", "sh try.sh", cwd=self.copy(1), who="w1"))
        # While one runs, all others stand together.
        self.hold.touch()
        first = self.ask(1, "sh try.sh first")
        self.until(lambda: "first" in self.begun_runs())
        self.write("3.txt", "a bug\n", self.copy(3))
        self.write("2.txt", "older\n", self.copy(2))
        old = self.ask(2, "sh try.sh")
        self.until(lambda: len(self.asks()) == 2)
        self.write("2.txt", "newer\n", self.copy(2))
        rest = [self.ask(key, "sh try.sh") for key in (2, 3, 4)]
        self.assertIn("a later one", old.communicate(timeout=60)[0])
        self.until(lambda: len(self.asks()) == 4)
        before = len(self.begun_runs())
        alone = self.ask(1, "sh try.sh alone", "--alone")
        self.until(lambda: "alone" in self.begun_runs())  # It goes past the one that runs, and waits for nobody.
        self.hold.unlink()
        said = [run.communicate(timeout=60)[0] for run in (first, *rest, alone)]
        self.assertEqual(["[passed" in each for each in said], [True, True, False, True, True], said)
        self.assertIn(f"{self.copy(3)}/3.txt" if str(self.copy(3)) in said[2] else "3.txt:1:a bug", said[2])
        self.assertNotIn("bug", said[1] + said[3])
        runs = self.begun_runs()[before:]
        self.assertEqual(runs.count("alone"), 1, runs)  # It passed with the faulty change there: that one was not in its copy.
        self.assertLessEqual(len(runs), 5, runs)
        self.assertTrue(scratch(2) and scratch(4), "what it wrote is there for all who asked")
        # Of one round, what cargo runs goes side by side, also where another command stands between. Each of these waits for the other.
        self.hold.touch()
        before = len(self.begun_runs())
        block = self.ask(1, "sh try.sh block")
        self.until(lambda: len(self.begun_runs()) > before)
        meet = lambda own, other: f"touch {self.home}/{own}; for i in $(seq 100); do [ -e {self.home}/{other} ] && exit; sleep 0.1; done; exit 1 # cargo"
        sides = [self.ask(key, command) for key, command in ((2, "true"), (3, meet("a", "b")), (4, meet("b", "a")))]
        self.until(lambda: len(self.asks()) == 4)
        self.hold.unlink()
        for run in (block, *sides):
            self.assertIn("[passed", run.communicate(timeout=60)[0])
        # Two tries never keep a check from its place.
        self.hold.touch()
        before = len(self.begun_runs())
        two = [self.ask(key, "sh try.sh alone", "--alone", "--again") for key in (2, 4)]
        self.until(lambda: self.begun_runs()[before:] == ["alone"] * 2)
        check = self.background("done", "4", "1", "did it", cwd=self.copy(4), who="w4")
        self.until(lambda: self.begun_runs()[-1] == "check")
        self.hold.unlink()
        self.assertIn("[passed", two[0].communicate(timeout=60)[0])
        self.assertIn("Handed in", check.communicate(timeout=60)[0])
        # A measurement waits for no check, and holds none up.
        self.hold.touch()
        check = self.background("done", "1", "1", "did it", cwd=self.copy(1), who="w1")
        self.until(lambda: self.begun_runs()[-1] == "check")
        said = self.ask(2, "i=0; while [ $i -lt 300000 ]; do i=$((i+1)); done; sleep 1", "--alone").communicate(timeout=60)[0]
        busy, took = float(re.search(r"\[([\d.]+) s of processor time", said)[1]), float(re.search(r"\[passed, (\d+) s", said)[1])
        self.assertTrue(0 < busy < took + 1, said)
        self.assertIsNone(check.poll())
        self.hold.unlink()
        self.assertIn("Handed in", check.communicate(timeout=60)[0])

    def test_an_answer_waits_for_who_was_stopped_and_nobody_hangs(self):
        self.hold.touch()
        asked = self.ask(1, "sh try.sh")
        self.until(self.begun_runs)
        asked.kill()
        asked.wait()
        self.hold.unlink()
        self.until(lambda: not self.asks())
        self.assertIn("nobody heard yet", self.task("build", "sh try.sh", cwd=self.copy(1), who="w1"))
        self.assertEqual(len(self.begun_runs()), 1)
        self.assertNotIn("nobody heard yet", self.task("build", "sh try.sh", cwd=self.copy(1), who="w1"))
        self.assertEqual(len(self.begun_runs()), 2)
        self.assertIn("All workers share one", self.task("build", "git stash", cwd=self.copy(1), who="w1", code=1))
        # What can only fail is said at once, with what ran here. What may be there after all is tried.
        none = next(tool for tool in ("swift", "meson", "zig", "dotnet") if not shutil.which(tool))
        self.assertIn("[passed", self.task("build", f"sh try.sh {none}", cwd=self.copy(1), who="w1"))
        for wrong, why in ((f"{none} build && true", f"Not run: {none} is not in the PATH here. This one ran"), ("cd content && bin/gone x", "Not run: There is no bin/gone in ")):
            self.assertIn(why, self.task("build", wrong, cwd=self.copy(1), who="w1", code=1))
        self.write(".git/info/exclude", "made/\n")
        self.write("content/new.sh", "true\n")  # Live: it is only in the main checkout.
        for maybe in ("content/new.sh", "cd content | ./gone", f"cd content | {none}", "cd content && cd .. && ./gone", "bin/gone || true", f"PATH=$PATH:bin; {none} build", "made/gone"):
            self.assertNotIn("Not run", self.call([AGENT, "task", "build", maybe], self.copy(1), "w1", None))
        # A new version takes over in the middle of a run, which goes on. One that does not work never does.
        builder = lambda: int((self.repo / ".git/agent/builds/started").read_text().split()[0])
        self.until(lambda: not Path(f"/proc/{builder()}").exists())
        installed = self.home / ".config/agent-harness/bin/agent"
        installed.parent.mkdir(parents=True, exist_ok=True)
        installed.symlink_to(AGENT)
        self.runs.write_text("")
        self.hold.touch()
        first = self.ask(1, "sh try.sh new version", program=installed)
        self.until(self.begun_runs)
        pid, versions = builder(), [self.home / f"version{number}" for number in range(3)]
        running = lambda: Path(f"/proc/{pid}/exe").resolve()

        def install(version):
            (self.home / "link").symlink_to(version)
            (self.home / "link").rename(installed)

        shutil.copy(shutil.which("false"), versions[0])
        install(versions[0])
        beside = self.ask(3, "sh try.sh beside", "--alone")
        self.until(lambda: "beside" in self.begun_runs())
        self.assertEqual(running(), Path(AGENT).resolve())
        # One that is still being written counts once it is whole, and may be run. The next one is there before it has begun.
        part, whole = self.home / "part", self.home / "whole"
        versions[1].write_text(f"#!/bin/sh\ntouch {part}\nexit 1\n")
        versions[1].chmod(0o755)
        shutil.copy(AGENT, versions[2])
        install(versions[1])
        self.until(part.exists)
        versions[1].write_text(f'#!/bin/sh\n[ $(stat -c %a $0) = 755 ] || {{ touch {whole}; exit 1; }}\n'
                               f'case $* in *--takes-over) ;; *) ln -sfn {versions[2]} {installed} ;; esac\nexec {AGENT} "$@"\n')
        versions[1].chmod(0o555)
        self.until(whole.exists)
        versions[1].chmod(0o755)
        self.until(lambda: running() == versions[2])
        files = [each.name for each in Path(f"/proc/{pid}/fd").iterdir() if each.is_symlink() and os.readlink(each).endswith("builder.lock")]
        self.assertEqual(len(files), 1)
        # No program that it starts gets the lock.
        self.assertTrue(int(Path(f"/proc/{pid}/fdinfo/{files[0]}").read_text().split("flags:")[1].split()[0], 8) & os.O_CLOEXEC)
        self.hold.unlink()
        for run in (first, beside):
            self.assertIn("[passed", run.communicate(timeout=60)[0])
        self.assertEqual(sorted(self.begun_runs()), ["beside", "new version"])  # Neither was begun again.
        self.until(lambda: not Path(f"/proc/{pid}").exists())
        # A pause ends what runs, also what the program before began. It goes on after it. A worker who is gone takes nothing with it.
        self.runs.write_text("1\n2\n")
        self.hold.touch()
        installed.unlink()
        installed.symlink_to(AGENT)
        asked = self.ask(2, "sh try.sh")
        self.until(lambda: len(self.begun_runs()) == 3)
        pid = builder()
        install(versions[2])
        self.until(lambda: running() == versions[2])
        self.write("slow", f"#!/bin/sh\ntouch {self.home}/asked\nexec sleep 30\n", self.home)  # It is asked whether it can take over, and says nothing.
        (self.home / "slow").chmod(0o755)
        install(self.home / "slow")
        self.until((self.home / "asked").exists)
        began = time.time()
        self.task("pause", "stop", who="lead")
        self.assertIn("aused", asked.communicate(timeout=60)[0])
        self.assertLess(time.time() - began, 8)
        self.assertFalse(Path(f"/proc/{pid}").exists())
        self.assertFalse(self.asks())  # Its copy was given back.
        self.hold.unlink()
        self.task("resume", who="lead")
        slow = self.home / "slow"
        self.begin(1, "w1")
        slow.touch()
        self.write("check.sh", f"touch {self.home}/checking\nwhile [ -e {slow} ]; do sleep 0.05; done\necho error: a.txt is a bug\nexit 1\n", self.copy(1))
        run = self.background("done", "1", "1", "did it", cwd=self.copy(1), who="w1")
        self.until((self.home / "checking").exists)
        run.kill()
        run.wait()
        self.left(Claude=60, Google=50)  # Just asked, or it would be asked now and give no answer.
        self.assertIn("The builder has bundle 1", self.task("gone", "1", who="lead"))
        self.assertNotIn("did not work", self.call([AGENT, "usage"]))  # It was done, and did not fail at once.
        slow.unlink()
        self.until(lambda: self.one(1)["state"] == "waiting")
        self.assertIn("a.txt is a bug", self.task("start", "1", who="w9"))
        # The same for a reviewer who has judged: what it said goes on.
        (self.home / "checking").unlink()
        self.write("check.sh", f"touch {self.home}/checking\nwhile [ -e {slow} ]; do sleep 0.05; done\n", self.copy(1))
        self.assertIn("Handed in", self.task("done", "1", "1", "did it", cwd=self.copy(1), who="w9"))
        self.write("b.txt", "main went on\n")
        self.commit("b")
        slow.touch()
        (self.home / "checking").unlink()
        self.task("review", "1", who="r1")
        run = self.background("pass", "1", cwd=self.repo, who="r1")
        self.until((self.home / "checking").exists)
        run.kill()
        run.wait()
        self.assertIn("Bundle 1 was judged already", self.task("gone", "1", who="lead"))
        self.assertTrue(self.one(1)["reviewer"])
        slow.unlink()
        self.until(lambda: self.one(1)["state"] == "accepted")


if __name__ == "__main__":
    unittest.main()
