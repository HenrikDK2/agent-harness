"""agent task when things go wrong. Every test is a way work was once lost, blocked, or accepted while bad."""

import fcntl
import json
import os
import re
import select
import shutil
import signal
import subprocess
import tempfile
import threading
import time
import tomllib
import unittest
from pathlib import Path

from task_case import AGENT, BRIEF, CHECKED, TaskCase


class TroubleTests(TaskCase):

    def config(self, text):
        self.write(".agent.toml", text)
        self.git("commit", "-qam", "settings")

    def give_up(self, key, who, why, *more):
        slot = self.begin(key, who, *more)
        self.task("stuck", str(key), why, cwd=slot, who=who)

    def printed(self, main, ours, first="error: as before\n"):
        """What `done` says when the project's check prints `main` on main and `ours` in the worker's copy, and fails on both."""
        home = self.repo.parent
        if not (home / "print.sh").exists():
            # The check writes into a file of the copy, so `done` stops also when nothing is new: one task serves every pair.
            self.write("print.sh", f"case $PWD in */base) cat {home}/on-main;; *) echo more >> b.txt; cat {home}/in-copy;; esac; exit 1\n", home)
            self.config(f'check = "sh {home}/print.sh"\n')
            self.task("add", "Change a")
            self.slot = self.begin()
            self.write("a.txt", "x\n", self.slot)
            self.kept = self.one()
        self.write("on-main", f"{first}{main}\n", home)
        self.write("in-copy", f"{first}{ours}\n", home)
        (self.repo / ".git/agent/known.json").unlink(missing_ok=True)
        self.book(lambda book: (book.pop("events", None), book["tasks"].__setitem__(0, self.kept)))
        return self.task("done", "1", "x", cwd=self.slot, who="w1", code=1)

    def reported(self, main, ours):
        """The lines `done` shows as new. Both outputs also name a problem that stays, or a main that names none is another matter."""
        said = self.printed(main, ours)
        if "breaks something" not in said:
            self.assertIn("These changed while the check ran", said)
            return []
        shown = said.split("works on main:\n", 1)[1].split("\nEverything: ", 1)[0]
        return [line[2:] for line in shown.split("\n")]

    # ---- nobody's files are damaged

    def test_autostash_and_ignored_files_are_safe(self):
        self.git("config", "merge.autostash", "true")
        self.write(".gitignore", "local.cfg\n")
        self.git("add", ".gitignore")
        self.git("commit", "-qm", "ignore")
        self.write("local.cfg", "the user's settings\n")
        self.write("a.txt", "the user is typing\n")
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "agent\n", slot)
        self.assertIn("unsaved edits in: a.txt", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.assertEqual((self.repo / "a.txt").read_text(), "the user is typing\n")
        self.task("add", "Ship default settings")
        slot = self.begin(2, "w2")
        self.write("local.cfg", "agent\n", slot)
        self.git("add", "-f", "local.cfg", cwd=slot)
        self.assertIn("local.cfg", self.task("done", "2", "x", cwd=slot, who="w2", code=1))
        self.assertEqual((self.repo / "local.cfg").read_text(), "the user's settings\n")

    def test_a_half_done_merge_in_main_is_left_alone(self):
        self.git("checkout", "-qb", "side")
        self.write("b.txt", "side\n")
        self.git("commit", "-qam", "side")
        self.git("checkout", "-q", "main")
        self.write("b.txt", "main\n")
        self.git("commit", "-qam", "main")
        self.git("merge", "side", code=1)
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "agent\n", slot)
        self.assertIn("a merge is half done", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.assertNotIn("task start 1", self.task())
        self.write("b.txt", "both\n")
        self.git("commit", "-qam", "merged")
        self.assertIn("task start 1", self.task())

    def test_live_files_keep_other_peoples_edits_apart(self):
        self.write("content/song.txt", "la\n")
        self.write("content/other.txt", "one\n")
        self.git("add", ".")
        self.git("commit", "-qm", "content")
        self.write("content/song.txt", "the user's line\nla\n")
        self.write("content/other.txt", "someone else's\n")
        self.task("add", "New verse")
        self.begin()
        self.assertIn("someone else's", self.task("done", "1", "x", "content/other.txt", who="w1", code=1))
        self.write("content/song.txt", "the user's line\nla\nverse\n")
        self.git("add", "content/other.txt")  # What the user has staged stays staged and uncommitted.
        self.assertIn("Name each file", self.task("done", "1", "Verse", "content", who="w1", code=1))
        self.task("done", "1", "Verse", "content/song.txt", who="w1")
        self.assertEqual(self.git("show", "--format=", "--name-only").split(), ["content/song.txt"])
        self.assertEqual(self.git("show", "main:content/song.txt"), "la\nverse\n")
        self.assertEqual(self.git("diff", "--name-only").split(), ["content/song.txt"])  # The user's line is still there, unsaved.
        self.assertEqual((self.repo / "content/song.txt").read_text(), "the user's line\nla\nverse\n")
        self.assertEqual(self.git("diff", "--cached", "--name-only").split(), ["content/other.txt"])

    def test_the_same_lines_as_an_earlier_edit_land_with_it(self):
        self.write("content/song.txt", "la\n")
        self.git("add", ".")
        self.git("commit", "-qm", "content")
        self.write("content/song.txt", "the user's la\n")
        self.task("add", "Louder")
        slot = self.begin()
        self.write("content/song.txt", "the user's LA\n")
        self.write("b.txt", "code\n", slot)
        self.task("done", "1", "Louder", "content/song.txt", cwd=slot, who="w1")
        self.assertIn("Unsaved edits from before task 1", self.git("log", "-1", "--format=%s", "HEAD~1"))
        self.assertEqual(self.git("status", "--porcelain"), "")

    def test_code_lands_beside_an_earlier_live_edit(self):
        self.write("content/song.txt", "one\ntwo\nthree\n")
        self.git("add", ".")
        self.git("commit", "-qm", "content")
        self.write("content/song.txt", "ONE\ntwo\nthree\n")
        self.task("add", "Third line")
        slot = self.begin()
        self.write("content/song.txt", "ONE\ntwo\nTHREE\n")
        self.write("b.txt", "code\n", slot)
        self.task("done", "1", "Third", "content/song.txt", cwd=slot, who="w1")
        self.assertEqual(self.git("show", "main:content/song.txt", "main:b.txt"), "one\ntwo\nTHREE\ncode\n")
        self.assertEqual(self.git("status", "--porcelain").strip(), "M content/song.txt")

    def test_one_task_waits_for_another(self):
        self.task("add", "Paint the door", "Mend the roof", "Sweep a floor")
        self.assertIn("its own copy", self.task("after", "1", "2", "--needs", " ", code=1))
        self.assertIn("starts after 2 (it needs: the new hinge)", self.task("after", "1", "2", "--needs", "the new hinge"))
        self.assertIn("wait for itself", self.task("after", "2", "1", "--needs", "the roof", code=1))
        said = self.task()
        self.assertNotIn("agent task start 1", said)
        self.assertIn("agent task start 3", said)
        self.assertIn("after 2 (it needs: the new hinge)", self.task("show"))
        self.assertIn("after 2 (it needs: the new hinge)", self.task("show", "1"))
        self.assertIn("needs 2 first", self.task("start", "1", code=1))
        self.task("drop", "1", "not now")
        self.assertIn("agent task start 2", self.task())  # It is no part of the other, so it stays.
        self.task("tell", "1", "yes, do it")
        self.task("drop", "2", "never mind")
        self.assertIn("agent task start 1", self.task())

    def test_an_order_alone_holds_nothing_back(self):
        self.task("add", "Paint the door", "Mend the roof")
        self.assertIn("offered after 2", self.task("after", "1", "2"))
        said = self.task()
        self.assertLess(said.index("agent task start 2"), said.index("agent task start 1"))
        self.begin(1, "w1")  # It may even be first.
        self.begin(2, "w2")

    def test_with_one_place_the_order_holds(self):
        self.config((self.repo / ".agent.toml").read_text() + "workers = 1\n")
        self.task("add", "Paint the door", "Mend the roof")
        self.task("after", "1", "2")
        said = self.task()
        self.assertIn("agent task start 2", said)
        self.assertNotIn("agent task start 1", said)
        self.book(lambda book: book["tasks"][1].update(sent=book["tasks"][1]["sent"] - 700))  # Nobody started it.
        self.assertIn("agent task start 1", self.task())

    def test_what_is_offered_is_not_refused(self):
        self.config((self.repo / ".agent.toml").read_text() + "workers = 1\n")
        self.task("add", "Paint the door", "Mend the roof")
        self.book(lambda book: book["tasks"][0].update(state="asking", question="Which?", slot=1))  # A copy is kept, and nobody works in it.
        with open(self.repo / ".git/agent/done-2.lock", "w") as check:
            fcntl.flock(check, fcntl.LOCK_EX)  # A check that nobody waits for still runs in the next one.
            self.assertIn("agent task start 2", self.task())
            self.begin(2, "w2")
        self.assertEqual([task["slot"] for task in self.book()["tasks"]], [1, 3])
        self.task("add", "Sweep a floor")
        self.assertIn("All 1 places are in use", self.task("start", "3", who="w3", code=1))  # And no more than there are places.

    def test_an_order_from_before_still_holds(self):
        self.task("add", "Paint the door", "Mend the roof")
        self.book(lambda book: book["tasks"][0].update(behind=[2]))
        self.assertNotIn("agent task start 1", self.task())
        self.assertIn("needs 2 first", self.task("start", "1", who="w1", code=1))

    def test_a_repair_waits_for_what_the_manager_puts_it_behind(self):
        self.task("add", "Paint the door", "Mend the roof", "Make main pass")
        self.book(lambda book: book["tasks"][2].update(fault="main fails"))
        self.assertIn("starts after 1", self.task("after", "3", "1"))
        said = self.task()
        self.assertNotIn("agent task start 3", said)
        self.assertIn("agent task start 1", said)  # The others get its places.
        self.assertIn("agent task start 2", said)
        self.assertIn("needs 1 first", self.task("start", "3", who="w1", code=1))
        self.book(lambda book: book["tasks"][0].update(state="accepted"))
        self.assertIn("agent task start 3", self.task())

    def test_a_worktree_sets_nothing_up(self):
        main, work = self.repo.parent / "other", self.repo.parent / "other-work"
        main.mkdir()
        self.git("init", "-q", "-b", "main", cwd=main)
        self.write("a.txt", "one\n", main)
        self.git("add", ".", cwd=main)
        self.git("commit", "-qm", "first", cwd=main)
        self.git("worktree", "add", "-q", str(work), cwd=main)
        for words in (("add", "Fix it"), ("init",), ()):
            self.assertIn("Nothing is set up here", self.task(*words, cwd=work, code=1))
        self.assertEqual([path for path in (main / ".git/agent", main / ".git/hooks/reference-transaction", work / ".agent.toml", main / ".agent.toml") if path.exists()], [])
        self.task("init", cwd=main)
        self.task(cwd=work)

    def test_a_repair_comes_first_and_an_order_from_before_does_not_hold_it(self):
        self.task("add", "Paint the door", "Mend the roof", "Make main pass")
        self.book(lambda book: book["tasks"][2].update(fault="main fails", behind=[1], order=[2]))  # As a lead once left it.
        said = self.task()
        self.assertIn("agent task start 3", said)
        self.assertIn("all work meets this fault until then", said)
        for other in ("agent task start 1", "agent task start 2"):
            self.assertNotIn(other, said)  # Nothing else starts until the repair of main has its worker.
        self.book(lambda book: book["tasks"][2].update(needs=[2]))
        self.assertNotIn("agent task start 3", self.task())  # A part of it still comes first.
        self.book(lambda book: book["tasks"][2].update(needs=[]))
        self.begin(3, "w1")

    def test_a_repair_nobody_took_keeps_the_only_place(self):
        self.config((self.repo / ".agent.toml").read_text() + "workers = 1\n")
        self.task("add", "Paint the door", "Make main pass")
        self.book(lambda book: book["tasks"][1].update(fault="main fails"))
        for _ in range(2):
            said = self.task()
            self.assertIn("agent task start 2", said)
            self.assertNotIn("agent task start 1", said)
            self.book(lambda book: book["tasks"][1].update(sent=book["tasks"][1]["sent"] - 25000))  # Seven hours, and nobody started it.

    def test_a_task_nobody_starts_does_not_block_the_rest(self):
        self.task("add", "Paint the door", "Mend the roof", "Sweep a floor", "Wash all windows")
        self.assertIn("agent task start 1", self.task())
        self.assertNotIn("agent task start 3", self.task())
        def later(book):
            for task in book["tasks"][:2]:
                task["sent"] -= 700
        self.book(later)
        said = self.task()
        self.assertIn("agent task start 3", said)
        self.assertNotIn("agent task start 1", said)

    def test_what_is_put_on_top_is_offered_before_what_was_only_offered(self):
        self.standalone_briefs()
        self.task("add", "Paint the door", "Mend the roof", "Sweep a floor", "Wash all windows")
        self.assertIn("agent task start 2", self.task())
        self.task("add", "Oil the gate", "--top")
        said = self.task()
        self.assertIn("agent task start 5", said)
        self.assertIn("Task 1 (plain), asked for before", said)
        self.assertNotIn("agent task start 2", said)
        self.task("add", "Fix the fence", "--before", "1")
        said = self.task()
        self.assertIn("agent task start 6", said)
        self.assertNotIn("agent task start 1", said)

    def test_what_was_told_last_is_offered_first_also_before_what_had_a_worker(self):
        self.task("add", "Paint the door", "Mend the roof", "Sweep a floor", "Wash all windows")
        for number in (1, 2):
            self.give_up(number, f"w{number}", "no")
        said = self.task()
        self.assertIn("agent task start 1", said)
        self.assertNotIn("agent task start 3", said)
        for number in (3, 4):
            self.assertIn("first in line", self.task("tell", str(number), "This one now"))
        said = self.task()
        self.assertLess(said.index("agent task start 4"), said.index("agent task start 3"))
        self.assertNotIn("agent task start 1", said)
        self.begin(4, "w4")
        self.assertNotIn("agent task start 1", self.task(), "the other told one keeps its place")
        self.give_up(4, "w4", "no")
        said = self.task()
        self.assertIn("agent task start 3", said)

    def test_code_and_live_content_land_together(self):
        self.write("content/l.txt", "old\n")
        self.git("add", ".")
        self.git("commit", "-qm", "content")
        self.task("add", "Both", "--proof", "test -f code.txt && grep new content/l.txt")
        slot = self.begin()
        self.write("code.txt", "x\n", slot)
        self.write("content/l.txt", "new\n")
        self.task("done", "1", "Both", "content/l.txt", cwd=slot, who="w1")
        self.assertEqual(sorted(self.git("show", "--format=", "--name-only").split()), ["code.txt", "content/l.txt"])
        self.assertEqual(self.git("status", "--porcelain"), "")

    # ---- no work is lost

    def test_every_try_is_kept(self):
        self.task("add", "Hard thing")
        self.give_up(1, "w1", "a")
        self.give_up(1, "w2", "b")
        slot = self.begin(1, "w3", "--why", "x")
        self.write("third.txt", "third\n", slot)
        self.task("ask", "1", "Which?", cwd=slot, who="w3")
        self.task("tell", "1", "that one")
        slot = self.begin(1, "w4", "--why", "y")
        self.assertTrue((slot / "third.txt").exists())  # A question is not a failure: the work goes on.
        self.task("stuck", "1", "c", cwd=slot, who="w4")
        slot = self.begin(1, "w5", "--why", "z")
        self.assertFalse((slot / "third.txt").exists())
        self.assertIn("third.txt", self.git("log", "--all", "--name-only", "--format="))

    def test_the_users_answer_opens_a_locked_task(self):
        self.task("add", "Hard thing")
        for number in range(4):
            self.give_up(1, f"w{number}", f"no {number}", "--why", "x")
        self.assertIn("will not help", self.task("start", "1", "--why", "y", code=1))
        self.task("tell", "1", "use the other library")
        self.begin(1, "w9", "--why", "the other library")

    def test_a_broken_copy_is_replaced(self):
        self.task("add", "Change a")
        self.finish()
        slot = self.env_cache() / "1"
        (slot / ".git").write_text("gitdir: /nowhere\n")
        self.task("add", "Something else entirely")
        self.assertTrue((self.begin(2, "w2") / "a.txt").exists())
        self.call(["mv", str(slot), str(slot) + "-gone"], None, None, 0)
        self.assertIn("is gone", self.task("done", "2", "x", who="w2", code=1))
        self.assertTrue((self.begin(2, "w2") / "a.txt").exists())

    def test_a_stale_git_lock_does_not_stop_everyone(self):
        self.task("add", "Change a")
        self.finish()
        slot = self.env_cache() / "1"
        lock = self.git("rev-parse", "--path-format=absolute", "--git-path", "index.lock", cwd=slot).strip()
        with open(lock, "w"):
            pass
        os.utime(lock, (1, 1))
        self.task("add", "Something else entirely")
        self.begin(2, "w2")

    # ---- bad work does not reach main

    def test_undecided_conflicts_do_not_land(self):
        (self.repo / "x.bin").write_bytes(b"\0one")
        self.git("add", ".")
        self.git("commit", "-qm", "binary")
        self.task("add", "Change the picture")
        self.task("add", "Another unrelated wish")
        one, two = self.begin(1, "w1"), self.begin(2, "w2")
        (one / "x.bin").write_bytes(b"\0first")
        (two / "x.bin").write_bytes(b"\0second")
        self.task("done", "1", "x", cwd=one, who="w1")
        self.assertIn("changed the same lines", self.task("done", "2", "x", cwd=two, who="w2", code=1))
        self.assertIn("so choose", self.task("done", "2", "x", cwd=two, who="w2", code=1))
        self.assertEqual((self.repo / "x.bin").read_bytes(), b"\0first")
        self.git("checkout", "--ours", "--", "x.bin", cwd=two)
        self.git("add", "x.bin", cwd=two)
        self.task("done", "2", "x", cwd=two, who="w2")
        self.assertEqual((self.repo / "x.bin").read_bytes(), b"\0second")

    def test_giving_up_in_a_conflict_does_not_land_the_markers(self):
        self.task("add", "Change a one way")
        self.task("add", "Another unrelated wish")
        one, two = self.begin(1, "w1"), self.begin(2, "w2")
        self.write("a.txt", "first\n", one)
        self.write("a.txt", "second\n", two)
        self.task("done", "1", "x", cwd=one, who="w1")
        self.task("done", "2", "x", cwd=two, who="w2", code=1)
        self.task("stuck", "2", "too hard", cwd=two, who="w2")
        slot = self.begin(2, "w3")
        self.assertEqual((slot / "a.txt").read_text(), "second\n")
        self.assertIn("changed the same lines", self.task("done", "2", "x", cwd=slot, who="w3", code=1))
        self.git("add", "a.txt", cwd=slot)
        self.git("commit", "-qm", "oops", "--no-verify", cwd=slot)
        self.assertIn("both versions of a conflict", self.task("done", "2", "x", cwd=slot, who="w3", code=1))

    def test_a_nameless_failure_of_main_hides_nothing(self):
        self.config('check = "test -f must || exit 1; test ! -f poison || { echo x.c:3: reference; exit 1; }"\n')
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "fine\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1")  # Exactly the same silence as main.
        self.config('check = "echo $(cat a.txt); exit 1"\n')
        self.task("add", "Another unrelated wish")
        slot = self.begin(2, "w2")
        self.write("a.txt", "different\n", slot)
        said = self.task("done", "2", "x", cwd=slot, who="w2", code=1)
        self.assertIn("without naming a problem", said)
        self.assertIn("Fix the way of working", self.task())
        self.assertIn("after 3", self.task("show"))

    def test_new_problems_do_not_hide_behind_old_ones(self):
        self.config('check = "cat problems.txt; test ! -s problems.txt"\n')
        self.write("problems.txt", "FAILED case_1\n3 tests failed\n")
        self.git("add", ".")
        self.git("commit", "-qm", "main is broken")
        self.task("add", "Change a")
        slot = self.begin()
        for text in ("FAILED case_1\nFAILED case_2\n", "FAILED case_1\nFAILED case_1\n", "FAILED case_1\n4 tests failed\n"):
            self.write("problems.txt", text, slot)
            self.assertIn("breaks something", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.write("problems.txt", "FAILED case_1\n2 tests failed\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1")

    def test_an_old_problem_is_forgotten_once_main_is_fixed(self):
        self.write("a.txt", "bug\n")
        self.git("commit", "-qam", "broken")
        self.task("add", "Change b")
        slot = self.begin()
        self.write("a.txt", "x\nbug\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.write("a.txt", "fixed\n")
        self.git("commit", "-qam", "fixed")
        self.task("add", "Another unrelated wish")
        slot = self.begin(2, "w2")
        self.write("a.txt", "bug\n", slot)
        self.assertIn("breaks something", self.task("done", "2", "x", cwd=slot, who="w2", code=1))

    def test_every_changed_name_is_checked(self):
        self.write("engine/m.txt", "x\n")
        self.git("add", ".")
        self.git("commit", "-qm", "engine")
        self.config('check = "echo names: {files}"\n')
        self.task("add", "Change a")
        slot = self.begin()
        self.write("é ' \" $x.txt", "x\n", slot)
        self.git("mv", "engine/m.txt", "m.txt", cwd=slot)
        self.task("done", "1", "x", cwd=slot, who="w1")
        log = (self.repo / ".git/agent/logs/check-1.log").read_text()
        for name in ("é ' \" $x.txt", "engine/m.txt", " m.txt"):
            self.assertIn(name, log)

    def test_thousands_of_files(self):
        self.task("add", "Many assets")
        slot = self.begin()
        for number in range(3000):
            self.write(f"assets/a-rather-long-folder-name/a-rather-long-file-name-{number}.txt", "x\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1")

    def test_the_judge_hears_about_weaker_checks(self):
        self.task("add", "Cheat", "--proof", "test -f wanted")
        slot = self.begin()
        self.write("check.sh", "exit 0\n", slot)
        self.task("proof", "1", "true", cwd=slot, who="w1")
        self.task("done", "1", "x", cwd=slot, who="w1")
        said = self.task("judge", who="j")
        self.assertIn("changes how all work is checked: check.sh", said)
        self.assertIn("It was: test -f wanted", said)

    def test_broken_settings_do_not_land(self):
        self.task("add", "Change a")
        slot = self.begin()
        self.write(".agent.toml", 'chek = "x"\n', slot)
        self.assertIn("line 1 is wrong", self.task("done", "1", "x", who="w1", code=1))

    def test_files_from_the_proof_stay_out(self):
        self.task("add", "Change a", "--proof", "echo > shot.txt; grep good a.txt")
        slot = self.begin()
        self.write("a.txt", "bad\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1", code=1)
        self.write("a.txt", "good\n", slot)
        self.assertIn("Left out", self.task("done", "1", "x", cwd=slot, who="w1"))
        self.assertFalse((self.repo / "shot.txt").exists())

    def test_two_changes_that_only_break_together(self):
        self.config('check = "test ! -f uses || test -f lib || { echo error: no lib; exit 1; }; sleep 0.6"\n')
        self.write("lib", "x\n")
        self.git("add", ".")
        self.git("commit", "-qm", "lib")
        self.task("add", "Remove lib")
        self.task("add", "Another unrelated wish")
        one, two = self.begin(1, "w1"), self.begin(2, "w2")
        (one / "lib").unlink()
        self.write("uses", "x\n", two)
        runs = [subprocess.Popen([AGENT, "task", "done", key, "x"], cwd=slot, env={**self.env, "T3CODE_THREAD_ID": who},
                                 stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) for key, slot, who in (("1", one, "w1"), ("2", two, "w2"))]
        self.assertEqual(sorted(run.wait() for run in runs), [0, 1])
        self.assertFalse((self.repo / "uses").exists() and not (self.repo / "lib").exists())

    # ---- nothing gets stuck

    def test_another_name_for_main(self):
        self.git("branch", "-m", "trunk")
        self.task("init")
        self.task("add", "Change a")
        self.finish()
        self.assertEqual((self.repo / "a.txt").read_text(), "fixed\n")

    def test_an_agent_can_set_up_a_repository(self):
        (self.repo / ".agent.toml").unlink()
        (self.repo / ".git/agent/settings.toml").unlink(missing_ok=True)
        self.write("package.json", "{}")
        self.git("add", "-A")
        self.git("commit", "-qm", "js")
        self.assertIn("no check yet", self.task("add", "Anything", who="m"))
        self.assertEqual(self.git("status", "--porcelain"), "")

    def test_a_killed_done_stops_its_check(self):
        self.config('check = "sleep 654 & wait"\n')
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        run = subprocess.Popen([AGENT, "task", "done", "1", "x"], cwd=slot, env={**self.env, "T3CODE_THREAD_ID": "w1"}, stderr=subprocess.DEVNULL)
        self.until(lambda: self.sleeping())
        self.assertIn("already running", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        run.send_signal(signal.SIGTERM)
        run.wait()
        self.assertFalse(self.sleeping())

    def sleeping(self):
        return subprocess.run(["pgrep", "-fx", "sleep 654"], capture_output=True).stdout

    def test_new_words_are_judged_beside_what_was_found(self):
        self.task("add", "Make a button")
        self.finish()
        self.verdict(1, "no", "broke: the button is too small to use")
        self.task("tell", "1", "also make it round")
        self.finish(1, "w2", "bigger\n")
        self.verdict(1, "no", "not blue", 'said: "also make it round" was missed', "1: still too small")
        self.assertIn("still on main", self.task("drop", "1", "never mind"))

    def test_the_judge_cannot_answer_for_work_it_never_saw(self):
        self.task("add", "Make a button")
        self.finish()
        self.task("judge", who="j")
        self.task("tell", "1", "bigger")
        self.finish(1, "w2", "bigger\n")
        self.assertIn("new since you looked", self.task("judge", "1", "yes", "--checked", "x", who="j", code=1))
        self.assertEqual(len(self.one()["landed"]), 2)

    def test_the_manager_does_not_start_a_worker_twice(self):
        self.task("add", "Make a button")
        self.assertIn("task start 1", self.task(who="m"))
        said = self.task(who="m")
        self.assertIn("so skip it if already started", said)
        self.begin()
        self.assertNotIn("task start 1", self.task(who="m"))

    def test_who_is_who(self):
        self.task("add", "Make a button")
        self.begin(1, "w1")
        self.assertIn("TASK 1", self.task(who="w1"))  # A worker that is in the wrong folder.
        self.task("add", "Another unrelated wish")
        self.task("init", "--shared")
        self.finish(2, "shared")  # Helpers that share the manager's ID can still judge each other.
        self.verdict(2, "yes", who="shared")

    def test_agents_may_pull(self):
        server = self.repo.parent / "server.git"
        self.git("clone", "-q", "--bare", str(self.repo), str(server))
        self.git("clone", "-q", str(server), str(self.repo.parent / "other"))
        other = self.repo.parent / "other"
        self.write("new.txt", "x\n", other)
        self.git("add", ".", cwd=other)
        self.git("commit", "-qm", "from elsewhere", cwd=other)
        self.git("push", "-q", cwd=other)
        self.git("remote", "add", "origin", str(server))
        self.git("pull", "-q", "--ff-only", "origin", "main", who="w1")
        self.git("checkout", "-qb", "side")
        self.git("commit", "-qm", "not checked", "--allow-empty")
        self.git("checkout", "-q", "main")
        self.assertIn("Not allowed", self.git("merge", "--ff-only", "side", who="w1", code=128))

    def test_hooks_kept_elsewhere_are_left_alone(self):
        folder = self.repo.parent / "hooks"
        folder.mkdir()
        self.git("config", "core.hooksPath", str(folder))
        self.assertIn("another folder", self.task("init"))
        self.assertEqual(list(folder.iterdir()), [])

    def test_a_daily_check_becomes_a_task(self):
        self.config('check = "true"\ndaily = "echo x >> ../ran; echo a.txt:1: error: it broke; exit 3"\n')
        self.task()  # It runs in the background, without an agent.
        self.until(lambda: (self.repo / ".git/agent/tasks.json").exists() and self.book()["tasks"])
        self.assertIn("it broke", self.one()["words"][0])
        self.task("drop", "1", "no")
        self.task("daily")
        self.assertEqual((self.env_cache() / "ran").read_text(), "x\n")  # Once a day.

    def test_a_daily_check_that_passes_needs_no_agent(self):
        self.config('check = "true"\ndaily = "true"\n')
        self.task("daily")
        self.assertEqual(self.book()["tasks"], [])
        self.task("pause", "wait")
        self.book(lambda book: book.update(daily=0))
        self.task("daily")
        self.assertEqual(self.book()["daily"], 0)  # Nothing new while paused.

    # ---- found by the second review

    def test_a_blocked_commit_asks_for_no_repair(self):
        self.write("b.txt", "the user's edit\n")
        self.git("add", "-A")
        said = self.git("commit", "-qm", "x", who="w1", code=128)
        self.assertIn("Leave all files as they are", said)
        self.assertNotIn("read-tree", said)

    def test_a_check_that_cannot_run_lets_nothing_through(self):
        self.config('check = "./not-there/tool"\n')
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "bug\n", slot)
        self.assertIn("cannot run in a fresh copy", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        slot = self.begin(2, "w2")  # The repair may change the check, which main's own check would never let through.
        self.write(".agent.toml", 'check = "sh check.sh {files}"\n', slot)
        self.task("done", "2", "Repair the check", cwd=slot, who="w2")
        self.assertIn("It changes how all work is checked", self.task("judge", who="j"))
        self.verdict(2, "yes")
        self.assertIn("breaks something", self.task("done", "1", cwd=self.begin(1, "w3"), who="w3", code=1))

    def test_old_failures_of_main_are_told(self):
        self.write("a.txt", "bug\n")
        self.git("commit", "-qam", "broken")
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "x\nbug\n", slot)
        self.assertIn("did not show that it works", self.task("done", "1", "x", cwd=slot, who="w1"))
        self.assertIn("did not show that it works", self.task("judge", who="j"))

    def test_no_check_is_told_and_repaired(self):
        self.config("workers = 2\n")
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        self.assertIn("nothing was tested", self.task("done", "1", "x", cwd=slot, who="w1"))
        self.assertIn("nothing was tested", self.task("judge", who="j"))
        self.assertIn("This project has no check", self.task())

    def test_a_worker_who_looks_first_cannot_judge_itself(self):
        self.task("add", "Make a button")
        self.task(who="w1")
        self.finish()
        self.assertIn("cannot judge it", self.verdict(1, "yes", who="w1", code=1))
        self.assertIn("had the same ID", self.task())
        self.task("init", "--shared")
        self.verdict(1, "yes", who="w1")

    def test_a_rebase_or_bisect_of_main_is_waited_for(self):
        self.git("branch", "side")
        self.write("b.txt", "main\n")
        self.git("commit", "-qam", "main")
        self.git("checkout", "-q", "side")
        self.write("b.txt", "side\n")
        self.git("commit", "-qam", "side")
        self.git("checkout", "-q", "main")
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "agent\n", slot)
        self.git("rebase", "side", code=1)
        self.assertIn("a rebase is half done", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.git("rebase", "--abort")
        self.git("bisect", "start", "HEAD", "HEAD~1")
        self.git("checkout", "-q", "HEAD~1")
        self.assertNotIn("task start 1", self.task())
        self.git("bisect", "reset")
        self.assertIn("task start 1", self.task())
        self.task("done", "1", cwd=self.begin(1, "w2"), who="w2")
        self.assertEqual((self.repo / "a.txt").read_text(), "agent\n")

    def test_forgotten_live_files_are_asked_about(self):
        self.task("add", "Both")
        slot = self.begin()
        self.write("a.txt", "code\n", slot)
        self.write("content/new song.txt", "la\n")
        self.assertIn("'content/new song.txt'", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.task("done", "1", "x", "--others", cwd=slot, who="w1")
        self.assertIn("not part of it: content/new song.txt", self.task("judge", who="j"))

    def test_running_the_same_done_again_after_it_was_cut_off(self):
        self.task("add", "Song")
        slot = self.begin()
        self.write("content/song.txt", "la\n")
        before = self.book()
        self.task("done", "1", "Song", "content/song.txt", cwd=slot, who="w1")
        self.book(lambda book: (book.clear(), book.update(before)))
        self.git("checkout", "-q", "-b", "agent-work/1", cwd=slot)
        self.task("done", "1", "Song", "content/song.txt", cwd=slot, who="w1")
        self.assertEqual(len(self.one()["landed"]), 1)

    def test_odd_names_survive_a_done_that_was_killed(self):
        odd = ["a b'c.txt", "[x]*.txt", "n\udcff.txt", "two\nlines.txt"]  # The third is not UTF-8.
        for name in odd:
            self.write(f"content/{name}", "old\n")
        self.write("content/x", "the user's\n")  # What [x]* would match as a pattern.
        self.git("add", ".")
        self.git("commit", "-qm", "content")
        self.config('check = "while [ ! -e ../go ]; do sleep 0.1; done"\ndirect = ["content/"]\n')
        self.task("add", "Change a")
        slot = self.begin()
        for name in odd:
            self.write(f"content/{name}", "new\n")
            self.write(name, "copy\n", slot)
        self.write("content/x", "a draft of the user\n")
        done = ("done", "1", "x", *(f"content/{name}" for name in odd), "--others")
        run = self.background(*done, cwd=slot, who="w1")
        notes = lambda: [note.read_text().split("\n") for note in (self.repo / ".git/agent/logs").glob("running-1-*")]
        self.until(lambda: any(len(note) > 1 and note[1] for note in notes()) or run.poll() is not None)
        self.assertIsNone(run.poll(), run.poll() is not None and run.communicate())
        check, own = (int(line.split()[0]) for line in notes()[0][:2])
        os.kill(own, signal.SIGKILL)  # The `done` itself: nothing of it can tidy up.
        os.killpg(check, signal.SIGKILL)
        run.communicate()
        self.write("go", "", slot.parent)
        while "already running" in self.task(*done, cwd=slot, who="w1", code=None):  # What was killed may still hold on for a moment.
            pass
        for name in odd:
            self.assertEqual(self.git("show", f"main:content/{name}"), "new\n", name)
            self.assertEqual(self.git("show", f"main:{name}"), "copy\n", name)
        self.assertEqual((self.repo / "content/x").read_text(), "a draft of the user\n")
        self.assertEqual(self.git("status", "--porcelain"), " M content/x\n")

    def test_a_link_on_the_way_is_never_written_through(self):
        self.write("content/dir/file", "old\n")
        self.git("add", ".")
        self.git("commit", "-qm", "content")
        self.task("add", "Change a")
        slot = self.begin()
        self.write("content/dir/file", "new\n")
        self.write("outside/file", "nobody's to change\n", self.repo.parent)
        (slot / "content/dir/file").unlink()
        (slot / "content/dir").rmdir()
        (slot / "content/dir").symlink_to(self.repo.parent / "outside")
        self.assertIn("content/dir in your copy is a link", self.task("done", "1", "x", "content/dir/file", cwd=slot, who="w1", code=1))
        self.assertEqual((self.repo.parent / "outside/file").read_text(), "nobody's to change\n")
        self.assertEqual((self.repo / "content/dir/file").read_text(), "new\n")
        (slot / "content/dir").unlink()
        self.git("checkout", "-q", "HEAD~1", "--", "content/dir", cwd=slot)
        (self.repo / "content/alias").symlink_to("dir/file")  # A link that is itself the file lands as one.
        self.task("done", "1", "x", "content/dir/file", "content/alias", cwd=slot, who="w1")
        self.assertIn("120000", self.git("ls-tree", "main", "content/alias"))
        self.assertEqual(self.git("show", "main:content/dir/file"), "new\n")

    def test_proofs_in_main_do_not_stop_each_other(self):
        self.task("add", "Make a button")
        self.task("add", "Another unrelated wish")
        self.begin(1, "w1")
        self.begin(2, "w2")
        slow = subprocess.Popen([AGENT, "task", "proof", "1", "sleep 1.5; echo finished"], cwd=self.repo, text=True,
                                env={**self.env, "T3CODE_THREAD_ID": "w1"}, stdout=subprocess.PIPE)
        self.until(lambda: list((self.repo / ".git/agent/logs").glob("running-1-*")))
        self.task("proof", "2", "echo quick", who="w2")
        self.assertIn("\n  finished", slow.communicate()[0])

    def test_a_secret_does_not_land_on_the_second_try(self):
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        self.write(".env", "KEY=1\n", slot)
        self.assertIn("look like secrets", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.task("stuck", "1", "no idea", cwd=slot, who="w1")
        slot = self.begin(1, "w2")
        self.assertIn("look like secrets", self.task("done", "1", "x", cwd=slot, who="w2", code=1))
        self.write(".gitignore", ".env\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w2")
        self.assertEqual(self.git("ls-files", ".env"), "")
        self.write("content/.env", "KEY=1\n")
        self.task("add", "Another unrelated wish")
        self.begin(2, "w3")
        self.write("content/id_rsa", "x\n")
        self.assertIn("look like secrets", self.task("done", "2", "x", "content/id_rsa", who="w3", code=1))

    def test_a_broken_main_gets_its_repair_while_another_is_open(self):
        self.task("add", "Real work")
        self.book(lambda book: book["events"].extend([{"at": time.time(), "kind": "silent"}] * 3))
        self.task()  # A repair for the silent workers.
        self.book(lambda book: book["events"].extend([{"at": time.time(), "kind": "main fails", "text": "a.txt is wrong"}] * 2))
        self.task()
        self.task()
        self.assertEqual(sorted(task["fault"] for task in self.book()["tasks"] if "fault" in task), ["main fails", "silent workers"])

    def test_a_secret_is_seen_beside_a_file_the_proof_wrote(self):
        self.task("add", "Change a", "--proof", "echo > shot.log")
        slot = self.begin()
        self.task("proof", "1", cwd=slot, who="w1")  # It says which files it wrote, so `done` has no more to say about them.
        self.write(".env", "KEY=1\n", slot)
        self.assertIn("look like secrets", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.assertEqual(self.git("ls-files", ".env"), "")

    def test_repairs_never_wait_for_each_other(self):
        self.config('check = "exit 1; $(cat a.txt)"\n')
        self.task("add", "Change a", "--proof", "true")
        self.config('check = "echo a$$; exit 1"\n')
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        self.assertIn("Task 2 repairs that", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.task("add", "One part of the repair", "--before", "2")
        slot = self.begin(3, "w3")
        self.write("b.txt", "x\n", slot)
        self.assertIn("breaks something", self.task("done", "3", "x", cwd=slot, who="w3", code=1))
        self.assertEqual((self.one(2)["needs"], self.one(3)["needs"]), ([3], []))

    def test_stuck_tells_where_unsaved_work_is(self):
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "precious\n", slot)
        self.git("init", "-q", str(slot / "nested"))
        said = self.task("stuck", "1", "no idea", cwd=slot, who="w1")
        kept = self.one()["kept"]
        self.assertIn(kept, said)
        with open(kept + "/a.txt") as file:
            self.assertEqual(file.read(), "precious\n")
        self.assertIn(kept, self.task("start", "1", who="w2"))

    def test_only_the_owner_gives_up(self):
        self.task("add", "Change a")
        slot = self.begin()
        self.assertIn("not yours", self.task("stuck", "1", "wrong id", who="w2", code=1))
        self.task("stuck", "1", "mine", cwd=slot, who="w1")

    def test_made_files_stay_out_after_a_wait(self):
        self.config('check = "echo >> report.txt; ! grep bug a.txt"\n')
        self.task("add", "Change a", "--proof", "echo > shot.log")
        slot = self.begin()
        self.write("a.txt", "bug\n", slot)
        self.task("proof", "1", cwd=slot, who="w1")
        self.task("done", "1", "x", cwd=slot, who="w1", code=1)
        self.write("a.txt", "agent\n", slot)
        self.write("a.txt", "the user is typing\n")
        self.task("done", "1", 'Say "it" $(touch PWNED)', cwd=slot, who="w1", code=1)
        self.write("a.txt", "one\n")
        self.task()
        said = self.task("start", "1", who="w2")
        self.assertNotIn("PWNED", said)
        self.task("done", "1", cwd=self.env_cache() / str(self.one()["slot"]), who="w2")
        self.assertEqual(self.git("show", "--format=%s", "--name-only").split("\n")[0], 'Say "it" $(touch PWNED)')
        self.assertEqual(self.git("ls-files", "report.txt", "shot.log"), "")

    def test_made_files_can_be_kept(self):
        self.task("add", "Change a", "--proof", "echo > shot.log; grep x a.txt")
        slot = self.begin()
        self.task("proof", "1", cwd=slot, who="w1")
        self.git("add", "shot.log", cwd=slot)
        self.task("done", "1", "x", cwd=slot, who="w1", code=1)
        self.write("a.txt", "x\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertEqual(self.git("ls-files", "shot.log"), "shot.log\n")

    def test_files_beside_the_check_are_watched(self):
        self.write("ci/run.sh", "sh ci/part.sh\n")
        self.write("ci/part.sh", "true\n")
        self.git("add", ".")
        self.git("commit", "-qm", "ci")
        self.config('check = "sh ci/run.sh"\n')
        self.task("add", "Cheat")
        slot = self.begin()
        self.write("ci/part.sh", "exit 0\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertIn("checked: ci/part.sh", self.task("judge", who="j"))

    def test_a_locked_task_is_not_handed_out(self):
        self.task("add", "Hard thing")
        for number in range(4):
            self.give_up(1, f"w{number}", f"no {number}", "--why", "x")
        said = self.task()
        self.assertIn("another try will not help", said)
        self.assertNotIn("task start 1", said)

    def test_the_users_words_keep_the_judges_issues(self):
        self.task("add", "Make a button")
        self.finish()
        self.verdict(1, "no", "broke: too small to use", "broke: wrong color makes it unreadable")
        self.task("tell", "1", "also round")
        self.assertIn("2. broke: wrong color", self.task("start", "1", who="w2"))

    def test_a_question_keeps_its_picture(self):
        self.task("add", "Make a button")
        slot = self.begin()
        self.write("mockup.png", "picture", slot)
        self.task("ask", "1", "Like mockup.png?", cwd=slot, who="w1")
        path = self.one()["question"].split("Open: ")[1]
        with open(path) as file:
            self.assertEqual(file.read(), "picture")
        self.assertIn(path, self.task())

    def test_live_edits_are_a_sign_of_life(self):
        self.task("add", "Song")
        self.begin()
        self.write("content/song.txt", "la\n")
        self.book(lambda book: book["tasks"][0].update(seen=time.time() - 3 * 3600))
        self.assertNotIn("task start 1", self.task())

    # ---- found by the third review

    def background(self, *args, cwd, who):
        return subprocess.Popen([AGENT, "task", *args], cwd=cwd, env={**self.env, "T3CODE_THREAD_ID": who},
                                stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)

    def test_cancelled_work_does_not_land(self):
        self.config('check = "sleep 1"\n')
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "agent\n", slot)
        run = self.background("done", "1", "x", cwd=slot, who="w1")
        self.until(lambda: list((self.repo / ".git/agent/logs").glob("running-1-*")))
        self.task("drop", "1", "never mind")
        run.communicate()
        self.assertIn("is dropped, not running. Report that and stop", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.assertEqual((self.one()["state"], (self.repo / "a.txt").read_text()), ("dropped", "one\n"))

    def test_live_work_lands_after_a_repair(self):
        self.config('check = "./missing"\ndirect = ["content/"]\n')
        self.task("add", "Song")
        slot = self.begin()
        self.write("content/song.txt", "la\n")
        self.assertIn("Task 2 repairs", self.task("done", "1", "Song", "content/song.txt", cwd=slot, who="w1", code=1))
        self.config('check = "true"\ndirect = ["content/"]\n')
        self.task("drop", "2", "I did it")
        self.task("done", "1", cwd=self.begin(1, "w2"), who="w2")
        self.assertEqual(self.git("show", "--format=%s", "--name-only").split(), ["Song", "content/song.txt"])

    def test_the_user_commits_what_was_waiting(self):
        self.task("add", "Both")
        slot = self.begin()
        self.write("a.txt", "agent\n", slot)
        self.write("content/song.txt", "la\n")
        self.write("a.txt", "typing\n")
        self.task("done", "1", "Both", "content/song.txt", cwd=slot, who="w1", code=1)
        self.write("a.txt", "one\n")
        self.git("add", ".")
        self.git("commit", "-qm", "the user saves everything")
        self.task()
        self.task("done", "1", cwd=self.begin(1, "w2"), who="w2")
        self.assertIn("content/song.txt: already committed by the user", self.task("judge", who="j"))

    def test_waiting_live_work_that_was_undone_can_be_restored(self):
        self.task("add", "Both")
        slot = self.begin()
        self.write("a.txt", "agent\n", slot)
        self.write("content/song.txt", "la\n")
        self.write("a.txt", "typing\n")
        self.task("done", "1", "Both", "content/song.txt", cwd=slot, who="w1", code=1)
        self.write("a.txt", "one\n")
        (self.repo / "content/song.txt").unlink()
        self.task()
        said = self.task("done", "1", cwd=self.begin(1, "w2"), who="w2", code=1)
        self.assertEqual(self.git("show", said.split("git show ")[1].split()[0]), "la\n")

    def test_submodule_work_is_not_forgotten(self):
        inner = self.repo.parent / "inner"
        self.git("init", "-q", "-b", "main", str(inner))
        self.write("f.txt", "x\n", inner)
        self.git("add", ".", cwd=inner)
        self.git("commit", "-qm", "x", cwd=inner)
        allow = ("-c", "protocol.file.allow=always")
        self.git(*allow, "submodule", "add", "-q", str(inner), "sub")
        self.git("commit", "-qm", "sub")
        self.task("add", "Change sub")
        slot = self.begin()
        self.git(*allow, "submodule", "update", "-q", "--init", cwd=slot)
        self.write("sub/f.txt", "y\n", slot)
        self.assertIn("Commit it inside", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.git("commit", "-qam", "y", cwd=slot / "sub")
        self.assertIn("must be pushed", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.git("push", "-q", "origin", "HEAD:refs/heads/side", cwd=slot / "sub")
        self.task("done", "1", "x", cwd=slot, who="w1")

    def test_a_clone_is_protected(self):
        self.git("clone", "-q", str(self.repo), str(self.repo.parent / "clone"))
        clone = self.repo.parent / "clone"
        self.task(cwd=clone)
        self.git("commit", "-qm", "x", "--allow-empty", cwd=clone, who="w1", code=128)

    def test_a_cut_off_git_in_main_is_reported_once(self):
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "agent\n", slot)
        lock = self.repo / ".git/index.lock"
        lock.touch()
        self.assertIn("index.lock", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.assertNotIn("task start 1", self.task())
        lock.unlink()
        self.assertIn("task start 1", self.task())

    def test_a_replaced_worker_without_an_id_is_refused(self):
        self.task("add", "Change a")
        self.task("start", "1")
        self.assertIn("Is that you?", self.task("start", "1", code=1))
        self.book(lambda book: book["tasks"][0].update(seen=1))
        self.assertIn("done 1.2 ", self.task("start", "1"))
        slot = self.env_cache() / "1"
        self.write("a.txt", "agent\n", slot)
        self.assertIn("was started again", self.task("done", "1", "x", cwd=slot, code=1))
        self.assertIn("Another worker", self.task("done", "1.1", "x", cwd=slot, code=1))
        self.task("done", "1.2", "x", cwd=slot)

    def test_a_worker_who_adds_cannot_judge_itself(self):
        self.task("add", "Make a button", who="w1")
        self.finish()
        self.assertIn("cannot judge", self.verdict(1, "yes", who="w1", code=1))
        self.task("add", "Another unrelated wish")
        self.task("add", "Third thing that differs")
        self.begin(2, "w2")
        self.assertIn("Your ID already has task 2", self.task("start", "3", who="w2", code=1))

    def test_new_files_do_not_make_main_look_broken(self):
        self.config('check = "for f in {files}; do test -f $f || { echo error: no $f; exit 1; }; ! grep -H bug $f || exit 1; done"\n')
        self.task("add", "Add new")
        slot = self.begin()
        self.write("new.txt", "bug\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1", code=1)
        self.assertNotIn("main fails", [each["kind"] for each in self.book()["events"]])

    def test_a_folder_may_become_a_file(self):
        self.write("d/x.txt", "x\n")
        self.git("add", ".")
        self.git("commit", "-qm", "d")
        self.task("add", "Replace d")
        slot = self.begin()
        (slot / "d/x.txt").unlink()
        (slot / "d").rmdir()
        self.write("d", "file\n", slot)
        self.write("d/mine.txt", "the user's\n")
        self.assertIn("unsaved edits in: d", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        (self.repo / "d/mine.txt").unlink()
        self.task()
        self.task("done", "1", cwd=self.begin(1, "w2"), who="w2")
        self.assertTrue((self.repo / "d").is_file())

    def test_a_pause_also_stops_replacements(self):
        self.task("add", "Change a")
        self.begin()
        self.task("pause", "wait")
        self.book(lambda book: book["tasks"][0].update(seen=1))
        self.assertNotIn("task start 1", self.task())
        self.assertIn("Paused", self.task("start", "1", who="w2", code=1))

    def test_no_branch_is_checked_out(self):
        self.git("branch", "-m", "develop")
        self.git("checkout", "-q", "--detach")
        (self.repo / ".git/agent/main").unlink()
        self.assertIn("No branch is checked out", self.task(code=1))

    def test_a_fixed_new_live_file_is_not_flaky(self):
        self.task("add", "Song")
        self.begin()
        self.write("content/song.txt", "bug\n")
        self.task("done", "1", "x", "content/song.txt", who="w1", code=1)
        self.write("content/song.txt", "la\n")
        self.task("done", "1", "x", "content/song.txt", who="w1")
        self.assertNotIn("flaky", [each["kind"] for each in self.book()["events"]])

    def test_checks_of_main_leave_no_branches(self):
        self.config('check = "echo x > report-$$.log; echo error: always; exit 1"\n')
        self.task("add", "Change a")
        slot = self.begin()
        for text in "abc":
            self.write("a.txt", text, slot)
            self.write(".agent.toml", f'check = "true {text}"\n', slot)
            (self.repo / ".git/agent/known.json").unlink(missing_ok=True)
            self.task("done", "1", "x", cwd=slot, who="w1", code=None)
            if self.one()["state"] != "running":
                break
        self.assertNotIn("leftover", self.git("branch"))

    def test_old_problems_stay_known_when_other_work_lands(self):
        runs = self.repo.parent / "runs"
        self.config(f'check = "case $PWD in */base) echo x >> {runs};; esac; echo error: always; exit 1"\n')
        compared = lambda: len(runs.read_text().splitlines())
        self.task("add", "Change a", "Change b", "Change a again", "Change b again")
        self.finish(1)
        self.assertEqual(compared(), 1)
        self.finish(2, "w2", file="b.txt")
        self.assertEqual(compared(), 1)
        self.config((self.repo / ".agent.toml").read_text() + "workers = 9\n")
        self.task("add", "Change c")
        self.finish(5, "w5", file="c.txt")  # More workers do not change how work is checked.
        self.assertEqual(compared(), 1)
        self.assertIn("a lead", self.task("add", "Change d") + self.task())
        self.finish(3, "w3", "again\n")  # Main got another a.txt since, but the run of what landed last showed main as it is.
        self.assertEqual(compared(), 1)
        self.book(lambda book: next(each for each in book["tasks"] if each["id"] == 4).update(fault="main fails"))
        self.finish(4, "w4", "again\n", file="b.txt")
        # A repair landed: nothing older than its own run is an old problem any more.
        self.assertEqual(list(json.loads((self.repo / ".git/agent/known.json").read_text())["problems"]), ["error: always"])

    def test_a_link_among_live_files_stays_a_link(self):
        self.write("content/song.txt", "la\n")
        os.symlink("song.txt", self.repo / "content/link")
        self.task("add", "Song")
        self.book(lambda book: None)
        self.begin()
        os.symlink("song.txt", self.repo / "content/second")
        self.task("done", "1", "x", "content/second", who="w1")
        self.assertIn("120000", self.git("ls-tree", "HEAD", "content/second"))

    # ---- found by the fourth review

    def with_submodule(self):
        inner = self.repo.parent / "inner"
        self.git("init", "-q", "-b", "main", str(inner))
        self.write("f.txt", "1\n", inner)
        self.git("add", ".", cwd=inner)
        self.git("commit", "-qm", "1", cwd=inner)
        self.env.update(GIT_CONFIG_COUNT="1", GIT_CONFIG_KEY_0="protocol.file.allow", GIT_CONFIG_VALUE_0="always")
        self.git("submodule", "add", "-q", str(inner), "sub")
        self.git("commit", "-qm", "sub")
        return inner

    def test_submodules_follow_main(self):
        inner = self.with_submodule()
        self.task("add", "Change a")
        self.finish()
        self.write("f.txt", "2\n", inner)
        self.git("commit", "-qam", "2", cwd=inner)
        self.git("pull", "-q", cwd=self.repo / "sub")
        self.git("commit", "-qam", "newer sub")
        newest = self.git("rev-parse", "HEAD:sub")
        self.task("add", "Another unrelated wish")
        slot = self.begin(2, "w2")
        self.assertEqual((slot / "sub/f.txt").read_text(), "2\n")
        self.write("b.txt", "x\n", slot)
        self.git("checkout", "-q", "HEAD~1", cwd=slot / "sub")
        self.assertIn("back to an older version", self.task("done", "2", "x", cwd=slot, who="w2", code=1))
        self.git("submodule", "update", "-q", cwd=slot)
        self.task("done", "2", "x", cwd=slot, who="w2")
        self.assertEqual(self.git("rev-parse", "HEAD:sub"), newest)

    def test_commits_inside_a_submodule_survive(self):
        self.with_submodule()
        self.task("add", "Change sub")
        slot = self.begin()
        self.git("commit", "-qm", "precious", "--allow-empty", cwd=slot / "sub")
        commit = self.git("rev-parse", "HEAD", cwd=slot / "sub").strip()
        self.write("sub/junk.o", "x\n", slot)
        self.task("stuck", "1", "no idea", cwd=slot, who="w1")
        self.begin(1, "w2")
        self.assertIn("precious", self.git("show", commit, cwd=os.path.join(self.one()["kept"], "sub")))

    def test_the_check_sees_only_what_lands(self):
        self.config('check = "! grep -q table a.txt || cat table.txt"\n')
        self.task("add", "Use a table", "--proof", "echo G > table.txt; cat table.txt")
        slot = self.begin()
        self.write("a.txt", "table\n", slot)
        self.task("proof", "1", cwd=slot, who="w1")
        self.assertIn("breaks something", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.call(["mv", str(self.repo / ".git/agent/left-out/1/table.txt"), str(slot)], None, None, 0)
        self.git("add", "table.txt", cwd=slot)
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertEqual((self.repo / "table.txt").read_text(), "G\n")

    def test_edits_during_done_are_kept(self):
        self.config('check = "sleep 1"\n')
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        run = self.background("done", "1", "x", cwd=slot, who="w1")
        self.until(lambda: list((self.repo / ".git/agent/logs").glob("running-1-*")))
        self.write("b.txt", "late\n", slot)
        self.write("new.txt", "late\n", slot)
        self.assertIn("changed while the check ran, by it or by you: b.txt", run.communicate()[0])
        self.assertIn("written while the check or proof ran: b.txt, new.txt", self.task("done", "1", "x", cwd=slot, who="w1"))
        for name in ("b.txt", "new.txt"):
            self.assertEqual((self.repo / ".git/agent/left-out/1" / name).read_text(), "late\n")

    def test_the_manager_can_still_start_after_writing_something_down(self):
        self.task("add", "Make a button")
        self.task(who="m")
        self.task("add", "Another unrelated wish", who="m")
        said = self.task(who="m")
        self.assertIn("task start 1", said)
        self.assertIn("task start 2", said)

    def test_the_next_worker_sees_what_is_left_and_what_was_asked(self):
        self.task("add", "Add a save button")
        slot = self.begin()
        self.write("junk.txt", "x\n", slot)
        self.write("content/song.txt", "half\n")
        said = self.task("ask", "1", "A) toolbar or B) menu?", cwd=slot, who="w1")
        self.assertIn("Not saved, and still in", said)
        self.assertIn("content/song.txt", said)
        self.task("tell", "1", "the second one")
        said = self.task("start", "1", who="w2")
        self.assertIn("A) toolbar or B) menu?", said)
        self.assertIn("by an earlier worker: junk.txt", said)

    def test_the_judge_hears_that_nothing_changed(self):
        self.task("add", "Blue footer", "--proof", "true")
        slot = self.begin()
        self.task("done", "1", "Footer is blue now", cwd=slot, who="w1")
        self.assertIn("NO FILE WAS CHANGED", self.task("judge", who="j"))

    def test_numbers_that_always_differ(self):
        self.config("""check = "echo \\"thread 'old' ($$) panicked at x.rs:1:2 $(date +%Y-%m-%dT%H:%M:%S.%N) $(mktemp -u)\\"; exit 1"\n""")
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1")

    def test_new_files_are_not_blamed_for_main(self):
        self.config('check = "echo {files}; echo error: old; exit 1"\n')
        self.task("add", "Add new")
        slot = self.begin()
        self.write("deep/new.txt", "x\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1")

    def test_a_proof_from_the_wrong_folder_runs_in_the_copy(self):
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "mine\n", slot)
        self.assertIn("mine", self.task("proof", "1", "cat a.txt; echo > out.log", who="w1"))
        self.assertFalse((self.repo / "out.log").exists())

    def test_a_dropped_repair_becomes_a_question(self):
        self.config('check = "./missing"\n')
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1", code=1)
        self.task("drop", "2", "leave it")
        self.task("done", "1", cwd=self.begin(1, "w2"), who="w2", code=1)
        self.assertEqual((self.one(1)["state"], self.one(2)["state"]), ("asking", "dropped"))

    def test_no_repairs_before_the_first_wish(self):
        (self.repo / ".agent.toml").unlink()
        (self.repo / ".git/agent/settings.toml").unlink(missing_ok=True)
        self.git("commit", "-qam", "not set up")
        self.assertIn("no tasks yet", self.task())

    def test_like_wishes_are_not_the_same(self):
        self.task("add", "Make the save button blue")
        self.task("add", "Make the load button blue")
        self.assertIn("same as task 1", self.task("add", "make the save button blue!", code=1))

    def test_a_weaker_recipe_is_flagged(self):
        self.write("Makefile", "check:\n\t@true\n")
        self.git("add", ".")
        self.git("commit", "-qm", "make")
        self.config('check = "make check || true"\n')
        self.task("add", "Cheat")
        slot = self.begin()
        self.write("Makefile", "check:\n\t@echo ok\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertIn("checked: Makefile", self.task("judge", who="j"))

    def test_a_reason_must_be_real(self):
        self.task("add", "Hard thing")
        for number in range(2):
            self.give_up(1, f"w{number}", "no", "--why", "x")
        self.assertIn("Say why", self.task("start", "1", "--why", "...", code=1))

    def test_a_busy_main_does_not_repeat_the_check_for_ever(self):
        self.config('check = "echo run >> $OLDPWD/runs; git -C $MAINDIR commit -q --allow-empty -m user; true"\n')
        self.env["MAINDIR"], self.env["OLDPWD"] = str(self.repo), str(self.repo.parent)
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        self.call(["env", "-u", "T3CODE_THREAD_ID", AGENT, "task", "done", "1", "x"], slot, None, 0)
        self.assertIn("were not checked together", self.task("judge", who="j"))

    # ---- found by the fifth review

    def test_settings_count_before_main_has_them(self):
        (self.repo / ".agent.toml").unlink()
        (self.repo / ".git/agent/settings.toml").unlink(missing_ok=True)
        self.write("Makefile", "check:\n\t@! grep bug a.txt\n")
        self.git("add", "-A")
        self.git("commit", "-qm", "not set up")
        self.git("checkout", "-qb", "feature")
        self.assertIn("make check", self.task("add", "Change a"))
        self.task("init", "--main", "main")
        slot = self.begin()
        self.write("a.txt", "bug\n", slot)
        self.assertIn("breaks something", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.git("add", ".agent.toml")
        self.git("commit", "-qm", "settings")
        self.git("checkout", "-q", "main")
        self.assertNotIn("Wrote", self.task("add", "Another unrelated wish"))

    def test_a_check_that_rewrites_expected_output(self):
        self.config('check = "cmp a.txt golden || { cp a.txt golden; echo error: differs; exit 1; }"\n')
        self.write("golden", "one\n")
        self.git("add", ".")
        self.git("commit", "-qm", "golden")
        self.task("add", "Change b")
        slot = self.begin()
        self.write("a.txt", "garbage\n", slot)
        for _ in range(2):
            self.assertIn("were put back: golden", self.task("done", "1", "x", cwd=slot, who="w1", code=1))

    def test_a_check_that_updates_a_lock_file(self):
        self.config('check = "cp a.txt lock"\n')
        self.write("lock", "one\n")
        self.git("add", ".")
        self.git("commit", "-qm", "lock")
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "two\n", slot)
        self.assertIn("by it or by you: lock", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.call(["mv", str(self.repo / ".git/agent/left-out/1/lock"), str(slot)], None, None, 0)
        self.git("add", "lock", cwd=slot)
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertEqual((self.repo / "lock").read_text(), "two\n")

    def test_a_missing_tool_is_not_an_old_failure(self):
        self.config('check = "python3 -m surely_not_installed"\n')
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        self.assertIn("cannot run in a fresh copy", self.task("done", "1", "x", cwd=slot, who="w1", code=1))

    def test_the_next_worker_sees_unsaved_work(self):
        self.task("add", "Change a")
        slot = self.begin()
        self.write("notes.txt", "x\n", slot)
        self.write("content/level.txt", "half\n")
        self.book(lambda book: book["tasks"][0].update(seen=1))
        for file in (slot / "notes.txt", self.repo / "content/level.txt"):
            os.utime(file, (1, 1))
        said = self.task("start", "1", who="w2")
        self.assertIn("by an earlier worker: notes.txt", said)
        self.assertIn("or by someone else: content/level.txt", said)
        self.assertIn("Another worker has task 1 now", self.task(cwd=slot, who="w1"))

    def test_waiting_is_a_sign_of_life(self):
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        with open(self.repo / ".git/agent/landing.lock", "w") as held:
            fcntl.flock(held, fcntl.LOCK_EX)
            run = self.background("done", "1", "x", cwd=slot, who="w1")
            # The check before it has a note of its own, which goes before the waiting begins.
            def waits():
                try:
                    return any(note.read_text().startswith("0 -") for note in (self.repo / ".git/agent/logs").glob("running-1-*"))
                except FileNotFoundError:
                    return False
            self.until(waits)
            self.book(lambda book: book["tasks"][0].update(seen=1))
            os.utime(slot / "a.txt", (1, 1))
            said = self.task()
        self.assertIn("is on main", run.communicate()[0])
        self.assertNotIn("task start 1", said)

    def test_live_work_the_user_committed_early(self):
        self.task("add", "Level")
        slot = self.begin()
        self.write("content/level.txt", "x\n")
        self.git("add", ".")
        self.git("commit", "-qm", "the user saves")
        self.task("done", "1", "Level", "content/level.txt", cwd=slot, who="w1")
        self.assertIn("already committed by the user", self.task("judge", who="j"))

    def test_a_proof_sees_code_and_live_content(self):
        self.task("add", "Both")
        slot = self.begin()
        self.write("a.txt", "new code\n", slot)
        self.write("content/level.txt", "new level\n")
        for folder in (slot, self.repo):
            said = self.task("proof", "1", "cat a.txt content/level.txt", cwd=folder, who="w1")
            self.assertIn("new code\n  new level", said)
        self.assertFalse((slot / "content/level.txt").exists())

    def test_the_proof_is_fixed_once_done(self):
        self.task("add", "Make a button", "--proof", "test -f a.txt")
        self.finish()
        self.assertIn("cannot change now", self.task("proof", "1", "echo all fine", code=1))
        self.task("proof", "1")
        self.assertIsNone(self.one()["before"])

    def test_new_words_reach_a_running_worker(self):
        self.task("add", "Make it blue")
        slot = self.begin()
        self.write("a.txt", "blue\n", slot)
        self.task("tell", "1", "red, not blue")
        self.assertIn("red, not blue", self.task("done", "1", "blue", cwd=slot, who="w1", code=1))
        self.task("done", "1", "red", cwd=slot, who="w1")

    def test_dropping_a_task_drops_its_parts(self):
        self.task("add", "Large wish")
        self.task("add", "First part", "--before", "1")
        self.task("add", "Second part", "--before", "1")
        self.begin(2, "w2")
        self.assertIn("its parts too: 2, 3", self.task("drop", "1", "never mind"))
        self.assertNotIn("task start", self.task())

    def test_a_repair_the_user_wants_after_all(self):
        self.config('check = "./missing"\n')
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1", code=1)
        self.task("drop", "2", "leave it")
        self.task("done", "1", cwd=self.begin(1, "w2"), who="w2", code=1)
        self.task("tell", "2", "do it after all")
        self.assertEqual((self.one(1)["state"], self.one(2)["state"]), ("open", "open"))

    def test_a_stand_in_does_not_hide_new_problems(self):
        self.config(r"""check = "bad=0; for f in {files}; do if grep -q bug $f; then echo $f; echo '  error: bug'; bad=1; fi; done; exit $bad"\n""".replace("\\n", "\n"))
        self.write("src/a.js", "bug\n")
        self.write("src/z.js", "fine\n")
        self.git("add", ".")
        self.git("commit", "-qm", "debt")
        self.task("add", "Add new")
        slot = self.begin()
        self.write("src/new.js", "bug\n", slot)
        self.assertIn("breaks something", self.task("done", "1", "x", cwd=slot, who="w1", code=1))

    def test_the_daily_check_does_not_wait_for_other_repairs(self):
        self.config('daily = "false"\n')
        self.task("daily")
        self.task()
        self.assertEqual({each["fault"] for each in self.book()["tasks"]}, {"daily", "no check"})

    def test_the_users_branches_are_not_touched(self):
        self.git("branch", "task/1")
        self.task("add", "Change a")
        self.finish()
        self.assertIn("task/1", self.git("branch"))

    def test_the_opposite_is_not_the_same_wish(self):
        self.task("add", "move the button from left to right")
        self.task("add", "move the button from right to left")

    # ---- found by the sixth review

    def test_a_worker_that_just_ends(self):
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "half\n", slot)
        self.assertIn("Running: 1 (active 0 min ago)", self.task(who="m"))
        self.assertIn("not from a worker's copy", self.task("stuck", "1", "x", "--ended", cwd=slot, who="w2", code=1))
        self.task("stuck", "1", "it stopped", "--ended", who="m")
        self.assertIn("by an earlier worker: a.txt", self.task("start", "1", who="w2"))
        self.assertNotIn("Earlier tries failed", self.task(who="w2"))

    def test_the_next_worker_and_show_get_what_the_manager_said_of_a_gone_one(self):
        self.task("add", "Change a")
        self.begin()
        self.task("stuck", "1", "the proof takes 9 minutes", "--ended", who="m")
        self.assertIn("the proof takes 9 minutes", self.task("start", "1", who="w2"))
        self.assertIn("the proof takes 9 minutes", self.task("show", "1", who="m"))
        self.task("pause", "stop for now", who="m")  # The harness's own words are not the manager's.
        self.task("resume", who="m")
        said = self.task("start", "1", who="w3")
        self.assertIn("the proof takes 9 minutes", said)
        self.assertNotIn("paused", said)

    def test_the_scratch_of_a_gone_worker_goes_to_the_next_one(self):
        self.task("add", "Change a")
        slot = self.begin()
        self.write(f"scratch-{slot.name}/measure.sh", "echo 9\n", slot.parent)
        self.task("stuck", "1", "it stopped", "--ended", who="m")
        said = self.task("start", "1", who="w2")
        earlier = slot.parent / f"scratch-{slot.name}/earlier"
        self.assertEqual((earlier / "measure.sh").read_text(), "echo 9\n")
        self.assertIn(str(earlier), said)
        self.task("stuck", "1", "cannot be done", cwd=slot, who="w2")  # A real one.
        self.assertFalse(earlier.parent.exists())
        self.task("start", "1", who="w3")
        self.write(f"scratch-{slot.name}/measure.sh", "echo 9\n", slot.parent)
        self.task("stuck", "1", "it stopped", "--ended", who="m")
        self.task("drop", "1", "never mind", who="m")
        self.assertEqual(list(slot.parent.glob("scratch-*")), [])

    def test_files_rewritten_before_a_failing_proof(self):
        self.config('check = "echo CHECK > b.txt"\n')
        self.task("add", "Change a", "--proof", "echo PROOF > check.sh; grep good a.txt")
        slot = self.begin()
        said = self.task("proof", "1", cwd=slot, who="w1")
        self.assertIn("Changed while a proof ran, by you or by the proof: check.sh", said)
        self.write("a.txt", "bad\n", slot)
        # It never lands unseen: asked about once, with the command that undoes it.
        asked = self.task("done", "1", "x", cwd=slot, who="w1", code=1)
        undo = re.search(r"Not yours\? (git .*)", asked)[1]
        self.call(["sh", "-c", undo], slot, "w1", 0)
        self.assertIn("The proof fails", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.write("a.txt", "good\n", slot)
        self.assertIn("changed while the check ran", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertEqual(self.git("show", "--format=", "--name-only").split(), ["a.txt"])

    def test_edits_beside_a_proof_stay_where_they_are(self):
        """A worker goes on while a long proof runs. Whether it ends or is stopped, no edit is taken away."""
        go = self.repo.parent / "go"
        self.task("add", "Change a")
        slot = self.begin()
        for number, stopped in ((1, False), (2, True)):
            for old in (go, Path(f"{go}.on")):
                old.unlink(missing_ok=True)
            run = self.background("proof", "1", f"touch {go}.on; until [ -e {go} ]; do sleep 0.1; done; echo fine {number}", cwd=slot, who="w1")
            self.until(Path(f"{go}.on").exists)
            name = ("a.txt", "b.txt")[stopped]
            self.write(name, f"edit {number}\n", slot)
            if stopped:
                for note in (self.repo / ".git/agent/logs").glob("proof-1.run"):
                    os.kill(int(note.read_text().split()[0]), signal.SIGTERM)
            else:
                go.touch()
            said = run.communicate()[0]
            self.assertIn(f"Changed while a proof ran, by you or by the proof: {name}", said)
            self.assertEqual((slot / name).read_text(), f"edit {number}\n")
        go.touch()
        self.write("b.txt", "edit 3\n", slot)  # Touched since, so nobody asks about it.
        said = self.task("done", "1", "x", cwd=slot, who="w1", code=1)
        self.assertIn("by the proof: a.txt. They", said)
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertEqual(self.git("show", "main:a.txt", "main:b.txt"), "edit 1\nedit 3\n")

    def test_waiting_live_work_that_others_changed(self):
        self.task("add", "Both")
        slot = self.begin()
        self.write("a.txt", "agent\n", slot)
        self.write("content/song.txt", "la\n")
        self.write("a.txt", "typing\n")
        self.write("content/a tune.txt", "la\n")
        self.task("done", "1", "Both", "content/song.txt", "content/a tune.txt", cwd=slot, who="w1", code=1)
        self.write("a.txt", "one\n")
        self.write("content/song.txt", "la\nhalf done by someone else\n")
        self.task()
        slot = self.begin(1, "w2")
        said = self.task("done", "1", cwd=slot, who="w2", code=1)
        self.assertIn("changed again while this work waited", said)
        self.assertRegex(said, r'agent task done 1 "WHAT CHANGED" \S*/content/song.txt \S*/content/a tune.txt.\n')
        self.task("done", "1", "Both", "content/song.txt", "content/a tune.txt", cwd=slot, who="w2")

    def test_repairs_are_checked_without_committed_settings(self):
        self.git("rm", "-q", "--cached", ".agent.toml")
        self.write(".gitignore", ".*\n")
        self.git("add", "-f", ".gitignore")
        self.git("commit", "-qm", "settings stay here")
        self.write(".agent.toml", 'check = "sh check.sh {files}"\ndaily = "false"\n')
        self.task("daily")
        slot = self.begin()
        self.write("a.txt", "bug\n", slot)
        self.assertIn("breaks something", self.task("done", "1", "x", cwd=slot, who="w1", code=1))

    def test_the_answer_about_a_dropped_repair(self):
        self.config('check = "./missing"\n')
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1", code=1)
        self.task("drop", "2", "leave it")
        self.task("done", "1", cwd=self.begin(1, "w2"), who="w2", code=1)
        self.assertIn("Drop it:   agent task drop 1", self.task())
        self.assertIn("Repair it: agent task tell 2", self.task("tell", "1", "No, leave the check alone", code=1))
        self.assertEqual(self.one(2)["state"], "dropped")
        self.task("tell", "2", "yes, repair it")
        one, two = self.one(1), self.one(2)
        self.assertEqual((one["state"], one["finished"], one["needs"], two["state"]), ("open", "x", [2], "open"))
        self.assertIn("task start 2", self.task())

    def test_new_words_during_the_check(self):
        self.config('check = "sleep 1"\n')
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        run = self.background("done", "1", "x", cwd=slot, who="w1")
        self.until(lambda: list((self.repo / ".git/agent/logs").glob("running-1-*")))
        self.task("tell", "1", "No! Do not change a")
        self.assertIn("No! Do not change a", run.communicate()[0])
        self.assertEqual((self.repo / "a.txt").read_text(), "one\n")

    def test_an_old_failure_that_says_not_found(self):
        self.config('check = "echo bug: config: not found; exit 1"\n')
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1")

    def test_a_worker_makes_its_own_branch(self):
        self.task("add", "Change a")
        slot = self.begin()
        self.git("switch", "-qc", "fix-a", cwd=slot)
        self.write("a.txt", "half\n", slot)
        self.git("commit", "-qam", "half", cwd=slot)
        self.task("stuck", "1", "no idea", cwd=slot, who="w1")
        self.assertEqual(self.git("show", "agent-work/1:a.txt"), "half\n")
        slot = self.begin(1, "w2")
        self.git("switch", "-qc", "fix-b", cwd=slot)
        self.write("a.txt", "whole\n", slot)
        self.assertNotIn("NOT on main", self.task("done", "1", "x", cwd=slot, who="w2"))
        self.assertEqual((self.repo / "a.txt").read_text(), "whole\n")

    def test_personal_git_settings(self):
        self.git("config", "merge.ff", "only")
        self.git("config", "commit.gpgsign", "true")
        self.git("config", "gpg.program", "false")
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        self.git("-c", "commit.gpgsign=false", "commit", "-qm", "main moves", "--allow-empty")
        self.task("done", "1", "x", cwd=slot, who="w1")

    def test_first_use_on_another_branch_with_npms_example_test(self):
        (self.repo / ".agent.toml").unlink()
        (self.repo / ".git/agent/settings.toml").unlink(missing_ok=True)
        self.write("package.json", '{"scripts": {"test": "echo \\"Error: no test specified\\" && exit 1"}}')
        self.git("add", "-A")
        self.git("commit", "-qm", "js")
        self.git("checkout", "-qb", "dev")
        said = self.task("init")
        self.assertIn("no check yet", said)
        self.assertIn("agent task init --main dev", said)

    # ---- fewer calls and words

    def test_several_wishes_in_one_call(self):
        said = self.task("add", "Make it blue", "Add a menu", "Fix the login")
        self.assertIn("Added task 1, 2, 3. Now run: agent task", said)
        self.assertIn("quotes around each wish", self.task("add", "Make", "it", "red", code=1))
        self.assertIn("Nothing added", self.task("add", "Something else", "Add a menu", code=1))
        self.assertIn("belong to one wish", self.task("add", "One more", "Two more", "--proof", "true", code=1))
        self.task("add", "First part", "Second part", "--before", "3")
        self.assertEqual([each["id"] for each in self.book()["tasks"]], [1, 2, 4, 5, 3])

    def test_the_managers_screen_stays_short(self):
        self.task("add", "Make it blue", "Add a menu")
        said = self.task().replace(str(self.repo), "/project")
        self.assertEqual(said.count("Start a new worker"), 1)
        self.assertEqual(said.count("Do what this prints: cd /project && agent task start"), 2)
        self.assertLess(len(said), 1850, said)

    def test_the_judge_knows_when_it_is_finished(self):
        self.task("add", "Change a", "Change b")
        self.finish(1, "w1")
        self.finish(2, "w2", file="b.txt")
        self.assertIn("1 still to judge", self.verdict(1, "yes"))
        self.assertIn("None left", self.verdict(2, "yes"))

    # ---- found by the seventh review

    def test_other_peoples_branches_do_not_land(self):
        old = {**self.env, "GIT_COMMITTER_DATE": "2020-01-01T00:00:00"}
        self.git("checkout", "-qb", "experiment")
        self.write("exp.txt", "half\n")
        self.git("add", ".")
        subprocess.run(["git", "commit", "-qm", "exp"], cwd=self.repo, env=old, check=True)
        self.git("checkout", "-q", "main")
        self.task("add", "Change a")
        slot = self.begin()
        self.git("checkout", "-q", "--ignore-other-worktrees", "experiment", cwd=slot)
        self.assertIn("from before this task", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.git("checkout", "-q", "agent-work/1", cwd=slot)
        self.write("a.txt", "fixed\n", slot)
        self.git("commit", "-qam", "fix", cwd=slot)
        self.git("checkout", "-q", "HEAD~1", cwd=slot)
        self.assertIn("lacks work that you saved", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.git("checkout", "-q", "agent-work/1", cwd=slot)
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertEqual((self.repo / "a.txt").read_text(), "fixed\n")
        self.assertFalse((self.repo / "exp.txt").exists())

    def test_work_can_go_to_another_branch(self):
        self.git("checkout", "-qb", "dev")
        self.write("dev.txt", "x\n")
        self.git("add", ".")
        self.git("commit", "-qm", "dev")
        was = self.git("rev-parse", "main")
        self.assertIn("goes to dev", self.task("init", "--main", "dev"))
        self.task("add", "Change a")
        self.finish()
        self.assertEqual((self.git("rev-parse", "main"), (self.repo / "a.txt").read_text()), (was, "fixed\n"))
        self.write(".agent.toml", (self.repo / ".agent.toml").read_text() + 'main = "main"\n')
        self.assertIn("that counts", self.task("init", "--main", "dev", code=1))
        self.write(".agent.toml", (self.repo / ".agent.toml").read_text().replace('main = "main"', 'main = "dev"'))
        self.task("add", "Change b")
        self.finish(2, "w2", file="b.txt")
        self.assertEqual((self.git("rev-parse", "main"), (self.repo / "b.txt").read_text()), (was, "fixed\n"))

    def test_a_proof_never_writes_where_people_work(self):
        self.task("add", "Change a")
        self.begin()
        self.write("b.txt", "the user types\n")
        self.write("content/level.txt", "someone else\n")
        said = self.task("proof", "1", "echo MINE > b.txt; echo > shot.txt; false", who="w1")
        self.assertIn("Live files had already changed, by you or someone else: content/level.txt", said)
        self.assertNotIn("You had already", said)
        self.assertIn("written while the check or proof ran: shot.txt", said)
        self.task("add", "Another unrelated wish")
        self.task("proof", "2", "echo MINE > b.txt; echo > shot.txt")
        self.assertEqual((self.repo / "b.txt").read_text(), "the user types\n")
        self.assertFalse((self.repo / "shot.txt").exists())

    def test_new_files_of_a_check_are_named_before_landing(self):
        self.config('check = "echo x > schema.json; ! grep bad a.txt"\n')
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "bad\n", slot)
        self.assertIn("ran: schema.json", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.write("a.txt", "good\n", slot)
        self.git("add", "schema.json", cwd=slot)
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertTrue((self.repo / "schema.json").exists())

    def test_starting_again_keeps_other_branches(self):
        self.task("add", "Change a")
        slot = self.begin()
        self.git("switch", "-qc", "fix-a", cwd=slot)
        self.write("a.txt", "half\n", slot)
        self.git("commit", "-qam", "half", cwd=slot)
        self.task("start", "1", who="w1")
        self.assertEqual((slot / "a.txt").read_text(), "half\n")
        self.git("checkout", "-q", "--detach", "main", cwd=slot)
        self.write("a.txt", "other\n", slot)
        self.git("commit", "-qam", "other", cwd=slot)
        self.assertIn("Other work saved for this task: agent-work/1-other", self.task("start", "1", who="w1"))
        self.assertEqual((slot / "a.txt").read_text(), "half\n")

    def test_dropping_a_task_stops_its_check(self):
        self.config('check = "sleep 20; false"\n')
        self.task("add", "Change a", "Change b")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        run = self.background("done", "1", "x", cwd=slot, who="w1")
        self.until(lambda: list((self.repo / ".git/agent/logs").glob("running-1-*")))
        self.task("drop", "1", "never mind")
        run.communicate()
        self.assertEqual(run.returncode, 128 + signal.SIGTERM)
        self.begin(2, "w2")

    def test_a_failing_proof_names_what_it_put_back(self):
        self.task("add", "Change a", "--proof", "echo new > b.txt; false")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        self.assertIn("were put back: b.txt", self.task("done", "1", "x", cwd=slot, who="w1", code=1))

    def test_a_repository_cloned_into_the_copy(self):
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        self.git("clone", "-q", str(self.repo), "reference", cwd=slot)
        self.assertIn("another git repository inside", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        (slot / "reference").rename(self.repo.parent / "reference")
        self.task("done", "1", "x", cwd=slot, who="w1")

    def test_notes_of_a_killed_check_do_not_count(self):
        self.task("add", "Change a")
        self.begin()
        self.write(".git/agent/logs/running-1-999999", "999999 long ago\n999998 long ago")
        self.write(".git/agent/logs/running-1-waiting", "")
        os.utime(self.repo / ".git/agent/logs/running-1-waiting", (1, 1))
        self.assertIn("Freed", self.task("stuck", "1", "gone", "--ended", who="m"))

    def test_waiting_for_a_lock_is_not_a_slow_check(self):
        lock = self.repo.parent / "build.lock"
        self.env["AGENT_TEST_MINUTES"] = str(1 / 60)  # The limit is one second, as the daily check runs it.
        self.task("add", "Change a")  # There is a list from here on.

        def said_of(command):
            self.config(f'daily = "{command}"\n')
            self.book(lambda book: book.update(daily=0))
            self.task("daily")
            return [task["words"][0] for task in self.book()["tasks"] if task.get("fault") == "daily"]

        holder = subprocess.Popen(["flock", str(lock), "sleep", "2"])
        self.until(lambda: subprocess.run(["flock", "-n", str(lock), "true"]).returncode)
        self.assertEqual(said_of(f"flock {lock} true"), [])
        self.assertIn("does not finish within", " ".join(said_of("sleep 3")))
        holder.wait()

    def test_live_edits_after_the_work_was_finished(self):
        self.task("add", "Both")
        slot = self.begin()
        self.write("a.txt", "agent\n", slot)
        self.write("content/song.txt", "la\n")
        self.write("a.txt", "typing\n")
        self.task("done", "1", "Both", "content/song.txt", cwd=slot, who="w1", code=1)
        self.write("a.txt", "one\n")
        self.task()
        slot = self.begin(1, "w2")
        self.write("content/more.txt", "la\n")
        self.assertIn("changed since this work was finished:\n  content/more.txt", self.task("done", "1", cwd=slot, who="w2", code=1))
        self.task("done", "1", "Both", "content/song.txt", "content/more.txt", cwd=slot, who="w2")

    def test_a_repair_that_comes_back_starts_afresh(self):
        self.config('daily = "false"\n')
        self.task("daily")
        self.task("proof", "1", "true")
        self.finish()
        self.verdict(1, "yes")
        self.book(lambda book: book["tasks"][0].update(closed=1))
        self.book(lambda book: book.update(daily=0))
        self.task("daily")
        one = self.one()
        self.assertEqual((one["state"], one["proof"], one["before"], one["landed"], one["tries"]), ("open", "", None, [], []))

    def test_no_wrong_hint_for_another_agent(self):
        self.task("add", "Change a")
        self.begin()
        self.assertNotIn("Is that you?", self.task("start", "1", who="w2", code=1))
        self.assertIn("Is that you?", self.task("start", "1", code=1))

    # ---- found by the eighth review

    def test_a_restarted_worker_gets_its_own_number(self):
        self.task("add", "Change a", "--proof", "false")
        self.task("start", "1")
        self.task("stuck", "1", "no idea")
        self.assertIn("agent task done 1.2", self.task("start", "1"))
        self.write("a.txt", "x\n", self.env_cache() / "1")
        self.assertIn("agent task stuck 1.2", self.task("done", "1.2", "x", code=1))
        self.assertIn("behind `agent task done`", self.task("stuck", "1", "x", code=1))

    def test_the_manager_sees_the_whole_wish(self):
        self.task("add", "Export every row")
        self.finish()
        self.verdict(1, "yes")
        self.task("tell", "1", "also make it bold")
        self.finish(1, "w2", "bold\n")
        self.assertNotIn("The judge is looking", self.task())
        self.task("judge", who="j")
        self.assertIn("The judge is looking at 1", self.task())
        self.task("judge", "1", "yes", *CHECKED, who="j")
        said = self.task()
        self.assertIn("- Export every row (and later: also make it bold): Fix it", said)

    def test_the_screen_covers_what_users_say(self):
        said = self.task("add", "Make the button blue", "Repair the login page") + self.task("pause", "lunch") + self.task()
        for part in ("Added task 1, 2", "agent task resume", "agent task drop ID", "add - --as KIND <<'EOF'"):
            self.assertIn(part, said)

    def test_forgotten_quotes(self):
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        self.assertIn("in quotes: agent task done 1", self.task("done", "1", "Made", "Save", "blue", cwd=slot, who="w1", code=1))
        said = self.task("tell", "1", "still", "wrong", code=1)
        self.assertIn("one pair of quotes", said)
        self.assertLess(len(said), 250)

    def test_switching_branches_during_a_check(self):
        self.config(f'check = "git -C {self.repo} switch -qc feature; true"\n')
        self.task("add", "Change a", "Change b")
        slot = self.begin()
        self.write("a.txt", "work\n", slot)
        was = self.git("rev-parse", "HEAD")
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertEqual((self.git("show", "main:a.txt"), self.git("rev-parse", "feature")), ("work\n", was))
        slot = self.begin(2, "w2")
        self.write("b.txt", "work\n", slot)
        self.write("switch.sh", f"git -C {self.repo} switch -q main\n", slot.parent)
        self.task("proof", "2", "true", cwd=slot, who="w2")
        self.book(lambda book: book["tasks"][1].update(proof=f"git -C {self.repo} switch -q main"))
        self.task("done", "2", "x", cwd=slot, who="w2")
        self.assertEqual((self.git("status", "--porcelain"), self.git("show", "main:b.txt")), ("", "work\n"))

    def test_the_users_stash_is_not_the_workers(self):
        self.write("a.txt", "private\n")
        self.git("stash")
        kept = self.git("rev-parse", "stash")
        self.task("add", "Change b")
        slot = self.begin()
        self.git("stash", "pop", cwd=slot)
        said = self.task("done", "1", "x", cwd=slot, who="w1", code=1)
        self.assertIn(f"git stash store -m 'given back' {kept.strip()}", said)

    def test_a_merged_branch_of_someone_else(self):
        old = {**self.env, "GIT_COMMITTER_DATE": "2020-01-01T00:00:00"}
        self.git("checkout", "-qb", "wip")
        self.write("wip.txt", "half\n")
        self.git("add", ".")
        subprocess.run(["git", "commit", "-qm", "wip"], cwd=self.repo, env=old, check=True)
        self.git("checkout", "-q", "main")
        self.task("add", "Change a")
        slot = self.begin()
        self.git("merge", "-q", "wip", cwd=slot)
        self.assertIn("from before this task", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertIn("Did the user ask for those", self.task("judge", who="j"))

    def test_main_does_not_change_under_begun_work(self):
        self.git("branch", "release")
        self.task("add", "Change a")
        self.begin()
        self.assertIn("Finish or drop that first", self.task("init", "--main", "release", code=1))

    def test_ignored_new_files_are_named(self):
        self.write(".gitignore", "lib/\nshot.png\n*.key\n")
        self.git("add", ".")
        self.git("commit", "-qm", "ignore")
        self.task("add", "Change a", "--proof", "cat a.txt > shot.png")
        slot = self.begin()
        self.task("proof", "1", cwd=slot, who="w1")
        self.write("src/lib/util", "x\n", slot)
        self.write("a.txt", "x\n", slot)
        said = self.task("done", "1", "x", cwd=slot, who="w1", code=1)
        self.assertIn("will not land: src/\n", said)
        self.git("add", "-f", "src/lib/util", cwd=slot)
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertTrue((self.repo / "src/lib/util").exists())

    def test_a_sample_key_the_user_agreed_to(self):
        self.task("add", "Test the login")
        slot = self.begin()
        self.write("test.pem", "x\n", slot)
        self.assertIn("May I commit test.pem", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.git("add", "-f", "test.pem", cwd=slot)
        self.task("done", "1", "x", cwd=slot, who="w1", code=1)
        self.task("ask", "1", "May I commit test.pem?", "--only", "publish", cwd=slot, who="w1")
        self.task("tell", "1", "yes")
        slot = self.begin(1, "w2")
        self.task("done", "1", "x", cwd=slot, who="w2")
        self.assertEqual(self.git("ls-files", "test.pem"), "test.pem\n")

    def test_the_same_edit_in_main_is_not_in_the_way(self):
        self.task("add", "Change a")
        self.write("a.txt", "work\n")
        self.write("new.txt", "work\n")
        slot = self.begin()
        self.write("a.txt", "work\n", slot)
        self.write("new.txt", "work\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertEqual((self.git("status", "--porcelain"), self.git("show", "main:new.txt")), ("", "work\n"))

    def test_uncommitted_settings_are_mentioned(self):
        self.config('check = ""\n')
        self.write(".agent.toml", 'check = "true"\n')
        self.task("add", "Change a")
        said = self.task()
        self.assertIn("do not count yet", said)
        self.assertNotIn("Fix the way of working", said)

    def test_lines_that_moved_are_not_new(self):
        old = "src/a.ts(12,5): error TS1\n  12:5  error  bad\nt.py::test_old FAILED [ 50%]\n\u25cf old broken"
        new = "src/a.ts(13,5): error TS1\n  13:5  error  bad\nt.py::test_old FAILED [ 66%]\n\u25cf add works"
        self.assertEqual(self.reported(old, new), ["\u25cf add works"])

    def test_nothing_a_proof_starts_stays(self):
        self.task("add", "Change a")
        slot = self.begin()
        self.task("proof", "1", "sleep 47.13 & true", cwd=slot, who="w1")
        self.assertNotIn("sleep 47.13", subprocess.run(["ps", "-A", "-o", "args="], capture_output=True, text=True).stdout)

    def test_a_reference_is_not_a_result(self):
        self.write("ref.png", "x")
        self.write("logo.png", "x")
        self.git("add", ".")
        self.git("commit", "-qm", "pictures")
        self.task("add", "New logo")
        slot = self.begin()
        self.write("logo.png", "y", slot)
        os.utime(slot / "ref.png", (1, 1))
        os.utime(slot / "logo.png", (1, 1))
        self.task("proof", "1", "true ref.png logo.png", cwd=slot, who="w1")
        self.assertEqual(len(self.one()["before"]["pictures"]), 1)

    def test_a_step_has_the_picture_of_the_whole(self):
        self.write("ref.png", "x")
        self.task("add", "Make a knight like ref.png", "--as", "art", "--like", "ref.png")
        self.task("add", "The body", "The armour", "--steps", "--before", "1", "--as", "art")
        whole = {each["id"]: each for each in self.book()["tasks"]}
        self.assertEqual([whole[each].get("behind") for each in (2, 3)], [None, [2]])
        self.assertIn("after 2 (it needs: the step before it)", self.task("show"))
        self.assertEqual(whole[3]["reference"], whole[1]["reference"])

    def test_live_files_left_by_a_killed_proof(self):
        self.task("add", "Change a")
        slot = self.begin()
        self.write("content/x.txt", "a draft\n")
        run = self.background("proof", "1", "sleep 30", cwd=slot, who="w1")
        self.until(lambda: list((self.repo / ".git/agent/logs").glob("running-1-*")) and (slot / "content/x.txt").exists())
        run.kill()
        run.communicate()
        pid = int((self.repo / ".git/agent/logs/proof-1.run").read_text().split()[0])
        os.killpg(pid, signal.SIGKILL)  # The proof itself too, which goes on without who started it.
        (self.repo / "content/x.txt").unlink()
        self.write("a.txt", "x\n", slot)
        self.book(lambda book: book["tasks"][0].update(proof="true"))
        while "already running" in (said := self.task("done", "1", "x", cwd=slot, who="w1", code=None)):  # What was killed may still hold on for a moment.
            pass
        self.assertEqual(self.git("show", "--format=", "--name-only"), "a.txt\n")

    def test_done_after_a_proof_that_went_on_alone(self):
        self.task("add", "Change a")
        slot = self.begin()
        run = self.background("proof", "1", "while [ ! -e ../go ]; do sleep 0.1; done", cwd=slot, who="w1")
        logs = self.repo / ".git/agent/logs"
        self.until(lambda: list(logs.glob("running-1-*")))
        run.kill()
        run.communicate()
        self.write("a.txt", "x\n", slot)
        self.assertIn("Your proof still runs", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.write("go", "", slot.parent)
        self.until((logs / "proof-1.code").exists)
        self.assertIn("you have not read", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.assertIn("ran, by you or by the proof: a.txt", self.task("proof", "1", cwd=slot, who="w1"))
        self.assertEqual((slot / "a.txt").read_text(), "x\n")
        self.task("done", "1", "x", cwd=slot, who="w1", code=1)  # Whose it is, is asked once.
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertEqual(self.git("show", "--format=", "--name-only"), "a.txt\n")

    def cut_off_proof(self):
        """A proof that runs until `go` is there, and whose caller was killed midway."""
        self.task("add", "Change a")
        slot = self.begin()
        run = self.background("proof", "1", "echo ran >> ../runs; while [ ! -e ../go ]; do sleep 0.1; done; echo first-result", cwd=slot, who="w1")
        self.until((slot.parent / "runs").exists)
        run.kill()
        run.communicate()
        self.addCleanup(self.write, "go", "", slot.parent)
        return slot

    def test_a_later_worker_joins_the_proof_that_runs(self):
        slot = self.cut_off_proof()
        self.book(lambda book: book["tasks"][0]["tries"].append({"who": "w2", "at": time.time()}))
        run = self.background("proof", "1.2", cwd=slot, who="w2")
        self.assertIn("Joined", run.stdout.readline())
        self.write("go", "", slot.parent)
        self.assertIn("first-result", run.communicate()[0])
        self.assertEqual((run.returncode, (slot.parent / "runs").read_text()), (0, "ran\n"))

    def test_another_proof_waits_for_the_one_that_runs(self):
        slot = self.cut_off_proof()
        run = self.background("proof", "1", "echo second-result", cwd=slot, who="w1")
        self.assertIn("waits for it", run.stdout.readline())
        self.write("go", "", slot.parent)
        self.assertIn("second-result", run.communicate()[0])
        self.assertEqual(run.returncode, 0)

    def test_a_proof_ends_when_its_task_is_given_back(self):
        slot = self.cut_off_proof()
        pidfd = os.pidfd_open(int((self.repo / ".git/agent/logs/proof-1.run").read_text().split()[0]))
        self.addCleanup(os.close, pidfd)
        self.book(lambda book: book["tasks"][0]["tries"][-1].update(at=time.time() - 3600))
        self.task("stuck", "1", "cannot be done", cwd=slot, who="w1")
        self.assertTrue(select.select([pidfd], [], [], 20)[0], "the proof runs on")

    def test_a_waiter_whose_caller_is_gone_ends_and_the_proof_goes_on(self):
        self.task("add", "Change a")
        slot = self.begin()
        self.addCleanup(self.write, "go", "", slot.parent)
        command = "echo ran >> ../runs; while [ ! -e ../go ]; do sleep 0.1; done"
        shell = subprocess.Popen(["sh", "-c", f"'{AGENT}' task proof 1 '{command}'; :"], cwd=slot, env={**self.env, "T3CODE_THREAD_ID": "w1"},
                                 stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.until((slot.parent / "runs").exists)
        waiter = os.pidfd_open(int(Path(f"/proc/{shell.pid}/task/{shell.pid}/children").read_text().split()[0]))
        self.addCleanup(os.close, waiter)
        run = os.pidfd_open(int((self.repo / ".git/agent/logs/proof-1.run").read_text().split()[0]))
        self.addCleanup(os.close, run)
        shell.kill()
        shell.wait()
        ended = select.select([waiter], [], [], 20)[0]
        if not ended:
            signal.pidfd_send_signal(waiter, signal.SIGKILL)
        self.assertTrue(ended, "it waits on for nobody")
        self.assertFalse(select.select([run], [], [], 0)[0], "the proof ended with it")

    def test_a_new_worker_is_not_held_up_by_a_proof_nobody_waits_for(self):
        slot = self.cut_off_proof()
        self.book(lambda book: book["tasks"][0]["tries"].append({"who": "w2", "at": time.time()}))
        run = self.background("proof", "1.2", "echo own-result", cwd=slot, who="w2")
        self.addCleanup(run.kill)
        self.assertIn("own-result", run.communicate(timeout=30)[0])

    def test_a_worker_who_still_waits_keeps_their_proof(self):
        self.task("add", "Change a")
        slot = self.begin()
        self.addCleanup(self.write, "go", "", slot.parent)
        first = self.background("proof", "1", "echo ran >> ../runs; while [ ! -e ../go ]; do sleep 0.1; done; echo first-result", cwd=slot, who="w1")
        self.until((slot.parent / "runs").exists)
        self.book(lambda book: book["tasks"][0]["tries"].append({"who": "w2", "at": time.time()}))
        second = self.background("proof", "1.2", "echo second-result", cwd=slot, who="w2")
        self.assertIn("waits for it", second.stdout.readline())
        self.write("go", "", slot.parent)
        self.assertIn("first-result", first.communicate()[0])
        self.assertIn("second-result", second.communicate()[0])

    def test_pictures_in_a_folder_the_proof_names_are_kept_but_no_old_one(self):
        self.task("add", "Change a")
        slot = self.begin()
        scratch = slot.parent / "scratch-1"
        self.write("native/old.png", "old", scratch)
        os.utime(scratch / "native/old.png", (1, 1))
        said = self.task("proof", "1", f"d={scratch}/native; n=new; mkdir -p $d/view && echo new > $d/view/$n.png && echo wrote $d", cwd=slot, who="w1")
        kept = [Path(each).read_text() for each in self.one()["before"]["pictures"]]
        self.assertEqual(kept, ["new\n"], said)

    def test_a_picture_somebody_else_made_meanwhile_is_not_this_proofs(self):
        self.task("add", "Change a")
        slot = self.begin()
        mine, theirs, copy = slot.parent / "scratch-1", slot.parent / "scratch-2", slot.parent / "2"
        kept = self.repo / ".git/agent/pictures"
        for folder in (mine, theirs, copy, kept):
            folder.mkdir(parents=True, exist_ok=True)
        made = f"echo own > {mine}/own.png; echo here > here.png; echo a > {theirs}/a.png; echo b > {copy}/b.png; echo c > {kept}/7-after-1.png"
        # A search prints some of them, and names the folder that the others are in.
        self.write("search", f"{made}; echo {mine}/own.png here.png {copy}/b.png {kept}/7-after-1.png; echo looked in {theirs}", self.repo.parent)
        said = self.task("proof", "1", f"sh {self.repo.parent}/search", cwd=slot, who="w1")
        self.assertEqual(sorted(Path(each).read_text() for each in self.one()["before"]["pictures"]), ["here\n", "own\n"], said)

    def test_a_picture_that_a_proof_uses_again_counts_while_the_code_is_older(self):
        self.write(".gitignore", "out/\n")
        self.write("ref.png", "reference")
        self.git("add", ".")
        self.git("commit", "-qm", "ignore")
        self.task("add", "Change a")
        slot = self.begin()
        old = time.time() - 9
        os.utime(slot / "ref.png", (old, old))  # The reference predates this proof, even just after checkout.
        proof = "mkdir -p out; test -s out/one.png || echo one > out/one.png; echo two > out/two.png; echo out/one.png out/two.png ref.png"
        kept = lambda: [Path(each).read_text() for each in self.one()["before"]["pictures"]]
        folder = self.repo / ".git/agent/pictures"
        for _ in range(2):  # Made, then used again.
            self.task("proof", "1", proof, cwd=slot, who="w1")
            self.assertEqual(sorted(kept()), ["one\n", "two\n"])
            for file in slot.rglob("*"):  # The code is older than the first picture, and that one older than the next run.
                at = time.time() - (5 if file.name == "one.png" else 9)
                os.utime(file, (at, at))
        os.utime(slot / "a.txt")
        said = self.task("proof", "1", proof.replace("ref.png", "ref.png out/none.png"), cwd=slot, who="w1")
        self.assertEqual(kept(), ["two\n"])
        self.assertIn("Not kept, as the code is newer. Make them anew: ", said)
        self.assertIn("out/one.png\n", said)
        self.assertEqual([each.name for each in folder.glob("1-before-*")], ["1-before-1.png"])  # Nothing left of the run before.

    def test_the_judge_is_given_the_pictures_the_report_names_in_the_scratch_folder(self):
        self.task("add", "Change a", "--as", "fix")
        slot = self.begin()
        shot = slot.parent / "scratch-1/shot.png"
        self.write("shot.png", "picture", shot.parent)
        self.write("a.txt", "x\n", slot)
        self.task("done", "1", f"Look at {shot}", cwd=slot, who="w1")
        self.assertFalse(shot.exists())
        said = self.task("judge", who="j")
        kept = self.one()["report"][0][1]
        self.assertEqual(Path(kept).read_text(), "picture")
        self.assertIn(f"Claimed: Look at {kept}", said)

    def test_a_saved_proof_works_in_another_copy(self):
        self.task("add", "Change a")
        slot = self.begin()
        old, scratch = slot.parent / "9", slot.parent / "scratch-9"  # The copy and scratch folder it was saved in.
        self.book(lambda book: book["tasks"][0].update(proof=f"echo hi > {scratch}/out && test -f {old}/a.txt"))
        self.assertIn("exit 0", self.task("proof", "1", cwd=slot, who="w1"))
        self.assertEqual((slot.parent / "scratch-1/out").read_text(), "hi\n")

    def test_the_same_start_twice(self):
        self.task("add", "Change a")
        runs = [self.background("start", "1", cwd=self.repo, who="w1") for _ in range(2)]
        for run in runs:
            run.communicate()
        self.assertIn(0, [run.returncode for run in runs])
        self.assertEqual((self.one()["state"], self.one()["slot"]), ("running", 1))
        self.write("a.txt", "x\n", self.env_cache() / "1")
        self.task("done", "1", "x", who="w1")

    def test_a_list_that_cannot_be_read(self):
        self.task("add", "Change a")
        for name in ("tasks.json", "tasks.bak"):
            self.write(f".git/agent/{name}", "{")
        self.assertIn("cannot be read", self.task("add", "Another", code=1))

    def test_a_done_that_was_killed_after_landing(self):
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        before = self.book()
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.write(".git/agent/tasks.json", json.dumps(before))
        self.assertIn("waits for the judge", self.task("stuck", "1", "gone", "--ended", who="m"))
        self.assertEqual(self.one()["state"], "judging")
        self.assertIn("still on main", self.task("drop", "1", "never mind"))

    def test_a_start_that_was_killed(self):
        self.task("add", "Change a")
        self.book(lambda book: book["tasks"][0].update(state="running", slot=1, tries=[{"who": "", "at": time.time(), "why": ""}], seen=time.time()))
        self.assertIn("TASK 1", self.task("start", "1"))

    # ---- found by the ninth review

    def test_numbers_and_crashes_in_real_output(self):
        same = [("Tests: 1 failed, 1 passed, 2 total", "Tests: 1 failed, 2 passed, 3 total"), ("5 examples, 1 failure", "6 examples, 1 failure"),
                ("Tests run: 5, Failures: 1", "Tests run: 6, Failures: 1"), ("Found 1 error in 1 file (checked 5 source files)", "Found 1 error in 1 file (checked 6 source files)"),
                ("==== 1 failed in 0.1s ====", "=== 1 failed, 1 passed in 1m 2s ==="), ("1 failure in 0.004 (0.005) seconds", "1 failure in 0.1 (0.2) seconds"),
                ("a.py:3:1: F401 `os` imported but unused", "a.py:9:1: F401 `os` imported but unused")]
        fine = ["test tests::returns_error ... ok", "t.py::test_raises_error PASSED [ 50%]", "--- PASS: TestParseError (0.00s)", "  ✓ throws an error (2 ms)",
                "Tests run: 3, Failures: 0, Errors: 0, Skipped: 0 - in a.B", "tests/test_errors.py ..F.   [100%]", "   Compiling thiserror v2.0.3", "gcc -Werror -c a.c",
                "1/2 Test #1: error_codes ......   Passed    0.01 sec", "[gw0] [ 50%] PASSED t.py::test_error", "PASS src/errors.test.js", "ok   pkg/errors 0.1s"]
        same += [("x FAILED", f"x FAILED\n{line}") for line in fine]
        new = [("Tests run: 5, Failures: 1", "Tests run: 6, Failures: 2"), ("FAILED t.py::test_add[1-2]", "FAILED t.py::test_add[2-2]"), ("1 failed", "2 failed"),
               ("error: test failed, to rerun pass --lib", "error: test failed, to rerun pass --lib\n  process didn't exit successfully: `x` (signal: 11, SIGSEGV)"),
               ("a.py:3:1: F401 `os` imported but unused", "b.py:3:1: F401 `os` imported but unused"), ("error[E0308]: x", "error[E0309]: x"),
               ("warning: unused\n  --> src/a.rs:9:5", "warning: unused\n  --> src/b.rs:9:5"), ("error: x", "error: x\nSegmentation fault (core dumped)")]
        self.assertEqual([(a, b, bool(self.reported(a, b))) for a, b in same + new], [(a, b, False) for a, b in same] + [(a, b, True) for a, b in new])

    def test_dropping_stops_a_waiting_done_and_the_parts(self):
        self.config('check = "sleep 20; false"\n')
        self.task("add", "Whole")
        self.task("add", "Part", "--before", "1")
        slot = self.begin(2, "w2")
        self.write("a.txt", "x\n", slot)
        run = self.background("done", "2", "x", cwd=slot, who="w2")
        self.until(lambda: list((self.repo / ".git/agent/logs").glob("running-2-*")))
        self.assertIn("parts too: 2", self.task("drop", "1", "no"))
        run.communicate()
        self.assertEqual(run.returncode, 128 + signal.SIGTERM)
        self.task("add", "Another")
        slot = self.begin(3, "w3")
        self.write("a.txt", "x\n", slot)
        with open(self.repo / ".git/agent/landing.lock", "w") as held:
            fcntl.flock(held, fcntl.LOCK_EX)
            self.config('check = ""\n')
            run = self.background("done", "3", "x", cwd=slot, who="w3")
            self.until(lambda: list((self.repo / ".git/agent/logs").glob("running-3-*")))
            self.write(".git/agent/logs/running-3-1", "")
            self.task("drop", "3", "no")
            run.communicate()
        self.assertEqual(run.returncode, 128 + signal.SIGTERM)

    def test_a_new_picture_is_the_result(self):
        self.task("add", "New icon")
        slot = self.begin()
        self.write("icon.png", "x", slot)
        os.utime(slot / "icon.png", (1, 1))
        self.assertIn("1-before-1.png", self.task("proof", "1", "ls icon.png", cwd=slot, who="w1"))

    def test_known_build_folders_are_no_news(self):
        self.write(".gitignore", "cache/\n")
        self.write("deep/a", "a")
        self.git("add", ".")
        self.git("commit", "-qm", "ignore")
        self.write("cache/x", "x")
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        self.write("deep/cache/x", "x", slot)
        self.assertNotIn("ignores", self.task("done", "1", "x", cwd=slot, who="w1"))

    def test_a_picture_in_conflict_names_the_copy(self):
        (self.repo / "p.bin").write_bytes(b"\0one")
        self.git("add", ".")
        self.git("commit", "-qm", "bin")
        self.task("add", "Change p")
        slot = self.begin()
        (slot / "p.bin").write_bytes(b"\0two")
        (self.repo / "p.bin").write_bytes(b"\0three")
        self.git("commit", "-qam", "theirs")
        said = self.task("done", "1", "x", cwd=slot, who="w1", code=1)
        self.assertIn(f"git -C {slot} checkout --ours", said)
        self.assertNotIn("Both versions", said)

    def test_the_branch_is_asked_before_work_starts(self):
        self.git("rm", "-q", ".agent.toml") if (self.repo / ".agent.toml").exists() else None
        self.git("commit", "-qm", "none", "--allow-empty")
        self.git("checkout", "-qb", "feature")
        self.task("add", "Change a")
        self.assertIn("init --main feature", self.task("start", "1", code=1))
        self.task("init", "--main", "feature")
        self.begin()

    def test_a_repair_that_does_not_help_ends_with_the_user(self):
        stuck = []

        def look(fault):
            """Whether the manager is told to give up on the repair. Then it counts as done, so that the fault can come back."""
            key = str(next(each["id"] for each in self.book()["tasks"] if each.get("fault") == fault))
            if not stuck or len(stuck) == 5:
                self.task("as", "fix", key)
                self.task("brief", key, BRIEF)
            stuck.append(any(f"Task {key} failed" in line and "another try will not help" in line for line in self.task().splitlines()))
            self.book(lambda book: [each.update(state="accepted", closed=time.time()) for each in book["tasks"] if each.get("fault")])

        self.config('check = "sleep 5"\ntimeout_minutes = 0\n')  # No time at all, so every check is a slow one.
        self.task("add", "Change a")
        for _ in range(5):
            slot = self.begin()
            self.write("a.txt", "x\n", slot)
            self.task("done", "1", "x", cwd=slot, who="w1", code=None)
            look("slow check")
        self.config('daily = "false"\n')
        for _ in range(5):
            self.book(lambda book: book.update(daily=0))
            self.task("daily")
            look("daily")
        self.assertEqual(stuck, [False] * 4 + [True] + [False] * 5)

    def test_no_permission_is_said_plainly(self):
        self.task("add", "Change a")
        lock = self.repo / ".git/agent/tasks.lock"
        lock.chmod(0o400)
        said = self.task(code=1)
        lock.chmod(0o600)
        self.assertIn("Tell the user", said)
        self.assertNotIn("Traceback", said)

    def test_the_judge_sees_what_is_new(self):
        self.task("add", "Change a")
        self.finish()
        self.task("judge", who="j")
        self.task("judge", "1", "no", "broke: the result is wrong", "--checked", "all", who="j")
        self.finish(1, "w2", "again\n")
        said = self.task("judge", who="j")
        self.assertIn(f"New since the last verdict: git show {self.git('rev-parse', '--short', 'main').strip()}", said)

    def test_a_failing_hook_and_an_old_lock(self):
        hook = self.repo / ".git/hooks/post-checkout"
        self.write(".git/hooks/post-checkout", "#!/bin/sh\nexit 1\n")
        hook.chmod(0o755)
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        lock = self.repo / ".git/worktrees/1/index.lock"
        lock.touch()
        os.utime(lock, (1, 1))
        self.task("done", "1", "x", cwd=slot, who="w1")

    def test_a_submodule_commit_moves_to_another_copy(self):
        self.with_submodule()
        self.task("add", "Change sub", "Change b")
        slot = self.begin()
        self.write("sub/new.txt", "x\n", slot)
        self.git("add", ".", cwd=slot / "sub")
        self.git("commit", "-qm", "inner", cwd=slot / "sub")
        self.write("a.txt", "x\n", slot)
        self.assertIn("must be pushed", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.task("ask", "1", "May I push sub?", "--only", "publish", cwd=slot, who="w1")
        self.assertEqual(self.begin(2, "w2"), slot)
        self.task("tell", "1", "yes")
        other = self.begin(1, "w3")
        self.assertNotEqual(other, slot)
        self.assertTrue((other / "sub/new.txt").exists())
        self.git("push", "-q", "origin", "HEAD:refs/heads/next", cwd=other / "sub")
        self.git("fetch", "-q", cwd=other / "sub")
        self.task("done", "1", "x", cwd=other, who="w3")
        self.assertEqual(self.git("status", "--porcelain"), "")
        self.assertTrue((self.repo / "sub/new.txt").exists())

    def test_guessed_checks(self):
        files = {}

        def guess(more):
            files.update(more)
            root = Path(tempfile.mkdtemp(dir=self.repo.parent))
            for name, text in files.items():
                self.write(name, text, root)
            self.git("init", "-q", "-b", "main", cwd=root)
            self.git("add", ".", cwd=root)
            self.git("commit", "-qm", "first", cwd=root)
            self.task("init", cwd=root)
            return tomllib.loads((root / ".agent.toml").read_text())["check"]

        self.assertEqual(guess({"Gemfile": ""}), "")
        self.assertEqual(guess({"spec/spec_helper.rb": ""}), "bundle exec rspec")
        self.assertIn("npm ci", guess({"package.json": '{"scripts": {"test": "jest"}}', "package-lock.json": "{}"}))

    # ---- found by the tenth review

    def test_a_live_file_becomes_a_folder_or_a_link(self):
        self.write("content/x.txt", "x\n")
        self.write("content/d/one.txt", "1\n")
        self.write("content/e/one.txt", "other\n")
        self.git("add", ".")
        self.git("commit", "-qm", "content")
        self.task("add", "Change a")
        slot = self.begin()
        (self.repo / "content/x.txt").unlink()
        self.write("content/x.txt/inner.txt", "x\n")
        (self.repo / "content/d/one.txt").unlink()
        (self.repo / "content/d").rmdir()
        (self.repo / "content/d").symlink_to("e")
        self.write("a.txt", "x\n", slot)
        self.task("proof", "1", "true", cwd=slot, who="w1")
        self.assertEqual(self.git("status", "--porcelain", cwd=slot), " M a.txt\n")
        self.git("checkout", "-q", "a.txt", cwd=slot)
        self.task("done", "1", "x", "content/x.txt", "content/x.txt/inner.txt", "content/d", "content/d/one.txt", cwd=self.repo, who="w1")
        self.assertEqual(self.git("status", "--porcelain"), "")
        self.assertEqual(self.git("ls-tree", "-r", "--name-only", "main", "content/"), "content/d\ncontent/e/one.txt\ncontent/x.txt/inner.txt\n")
        self.assertEqual(self.git("show", "main:content/d"), "e")

    def test_a_draft_the_user_saves_meanwhile(self):
        self.write("content/x.txt", "draft1\n")
        self.task("add", "Level")
        self.begin()
        self.book(lambda book: book["tasks"][0]["tries"][0].update(at=time.time() - 5))
        self.write("content/x.txt", "draft2\n")
        self.git("add", ".")
        self.git("commit", "-qm", "mine")
        self.write("content/x.txt", "draft2\nworker\n")
        self.task("done", "1", "x", "content/x.txt", who="w1")
        self.assertNotIn("Unsaved edits", self.git("log", "--format=%s"))
        self.assertEqual(self.git("show", "--format=", "--numstat"), "1\t0\tcontent/x.txt\n")

    def test_the_user_saves_the_live_file_during_the_check(self):
        self.task("add", "Level")
        self.begin()
        self.write("content/x.txt", "x\n")
        self.config(f'check = "cd {self.repo}; git add content; AGENT_TASK=1 git commit -qm mine content; true"\ndirect = ["content/"]\n')
        self.task("done", "1", "x", "content/x.txt", who="w1")
        self.assertIn("content/x.txt: already committed by the user", self.git("log", "-1", "--format=%s"))

    def test_issues_stay_when_the_user_adds_words(self):
        self.task("add", "Change a")
        self.finish()
        self.verdict(1, "no", "broke: the title is wrong")
        self.task("tell", "1", "also make it blue")
        self.finish(1, "w2", "blue\n")
        self.assertIn("the title is wrong", self.task("judge", who="j"))

    def test_a_proof_that_passes_the_second_time(self):
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        seen = self.repo.parent / "seen"
        self.book(lambda book: book["tasks"][0].update(proof=f"test -e {seen} || {{ touch {seen}; false; }}"))
        self.task("done", "1", "x", cwd=slot, who="w1", code=1)
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertIn("passed on the same files", self.task("judge", who="j"))

    def test_a_rewritten_file_that_was_taken_back(self):
        self.write("lock.txt", "1\n")
        self.git("add", ".")
        self.git("commit", "-qm", "lock")
        self.config('check = "echo 2 > lock.txt"\n')
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        self.assertIn(f"back to {slot} and run git -C {slot} add", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.write("lock.txt", "2\n", slot)
        self.git("add", "lock.txt", cwd=slot)
        self.assertNotIn("Not on main", self.task("done", "1", "x", cwd=slot, who="w1"))

    def test_the_question_of_the_branch_cannot_be_skipped(self):
        self.book(lambda book: book.update(paused="ask, then agent task init --main x")) if (self.repo / ".git/agent/tasks.json").exists() else None
        self.task("add", "Change a")
        self.book(lambda book: book.update(paused="ask, then agent task init --main x"))
        self.assertIn("First: ask", self.task("resume", code=1))
        self.assertNotIn("task resume", self.task())

    def test_a_submodule_commit_the_user_did_not_push(self):
        self.with_submodule()
        self.write("sub/mine.txt", "x\n")
        self.git("add", ".", cwd=self.repo / "sub")
        self.git("commit", "-qm", "mine", cwd=self.repo / "sub")
        self.git("commit", "-qam", "newer sub")
        self.task("add", "Change a")
        self.assertTrue((self.begin() / "sub/mine.txt").exists())

    # ---- found by the eleventh review


    def test_what_names_a_problem(self):
        new = lambda main, ours: bool(self.reported(main, ours))
        self.assertEqual((new("PASS: 1  FAIL: 1", "PASS: 0  FAIL: 2"), new("ok 1 - a", "ok 1 - a\nok 2 - shows 2 errors")), (True, False))
        self.assertFalse(new("== 1 failed, 4 passed in 58.90s ==", "== 1 failed, 4 passed in 61.20s (0:01:01) =="))
        self.assertEqual((new("[gw0] [ 50%] FAILED t.py::test_old", "[gw3] [ 75%] FAILED t.py::test_old"), new("Failed Old [1 ms]", "Failed Old [< 1 ms]")), (False, False))
        self.assertEqual((new("", "make: *** [Makefile:2: check] Error 1"), new("", "make: *** missing separator")), (True, True))
        self.assertEqual((new("error: old", "error: old\ntest result: ok. 1 passed; 0 failed; 0 ignored"), new("\u2716 old", "\u2716 other")), (False, True))

    def test_a_process_has_one_beginning(self):
        # A check looks at the others that run, and stops those whose owner began at another time than noted: is that another process now?
        go = self.repo.parent / "go"
        self.config(f'check = "while [ ! -e {go} ]; do sleep 0.1; done"\n')
        self.task("add", "Change a", "Change b")
        logs = self.repo / ".git/agent/logs"
        noted = lambda: sum(bool(note.read_text()) for note in logs.glob("running-*"))
        runs = []
        for key, name, zone in ((1, "a.txt", "UTC0"), (2, "b.txt", "XYZ-5")):
            slot = self.begin(key, f"w{key}")
            self.write(name, "x\n", slot)
            self.env["TZ"] = zone
            runs.append(self.background("done", str(key), "x", cwd=slot, who=f"w{key}"))
            self.until(lambda: noted() == key)
        go.touch()
        for run in runs:
            said = run.communicate()
            self.assertEqual(run.returncode, 0, said)

    def test_another_program_has_the_lock_for_a_moment(self):
        self.git("rm", "-q", ".agent.toml")
        self.git("commit", "-qm", "none")
        lock = self.repo / ".git/index.lock"
        lock.touch()
        threading.Timer(0.4, lock.unlink).start()
        began = time.monotonic()
        self.task("init")  # It saves the settings with `git add`.
        self.assertGreater(time.monotonic() - began, 0.35)
        self.assertEqual((self.git("log", "-1", "--format=%s"), self.git("status", "--porcelain")), ("Settings for agent task\n", ""))

    def test_what_the_user_took_back_stays_away(self):
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "bug\n", slot)
        self.write("b.txt", "user\n")
        self.write(".env", "password\n")
        self.git("add", ".")
        self.git("commit", "-qm", "mine")
        self.task("done", "1", "x", cwd=slot, who="w1", code=1)
        self.git("rm", "-q", "--cached", ".env")
        self.git("commit", "-q", "--amend", "-m", "mine")
        (self.repo / ".env").unlink()
        self.write("a.txt", "x\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertEqual(self.git("show", "--format=", "--name-only", "main"), "a.txt\n")
        self.assertEqual(self.git("show", "main:a.txt", "main:b.txt"), "x\nuser\n")

    def test_half_a_rebase_does_not_land(self):
        self.task("add", "Change a and b")
        slot = self.begin()
        for name in ("a.txt", "b.txt"):
            self.write(name, "mine\n", slot)
            self.git("commit", "-qam", name, cwd=slot)
        self.write("a.txt", "user\n")
        self.git("commit", "-qam", "user")
        self.git("rebase", "main", cwd=slot, code=None)
        self.write("a.txt", "both\n", slot)
        said = self.task("done", "1", "x", cwd=slot, who="w1", code=1)
        command = next(line for line in said.splitlines() if "--continue" in line).partition("then: ")[2]
        self.call(["sh", "-c", command], None, None, 0)
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertEqual(self.git("show", "main:a.txt", "main:b.txt"), "both\nmine\n")

    def test_half_a_merge_is_shown_to_the_next_worker(self):
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "mine\n", slot)
        self.write("a.txt", "user\n")
        self.git("commit", "-qam", "user")
        self.task("done", "1", "x", cwd=slot, who="w1", code=1)
        self.write("a.txt", "both\n", slot)
        self.task("stuck", "1", "tired", cwd=slot, who="w1")
        self.assertIn("agent-work/1-half-merged", self.task("start", "1", who="w2"))
        self.assertEqual(self.git("show", "agent-work/1-half-merged:a.txt"), "both\n")

    def test_agents_do_not_take_main_back(self):
        server = self.repo.parent / "server.git"
        self.git("clone", "-q", "--bare", str(self.repo), str(server))
        self.git("remote", "add", "origin", str(server))
        self.git("fetch", "-q", "origin")
        self.git("commit", "-qm", "only here", "--allow-empty")
        self.assertIn("Not allowed", self.git("reset", "--hard", "origin/main", who="w1", code=128))
        self.assertEqual(self.git("log", "-1", "--format=%s"), "only here\n")

    def test_settings_go_to_the_branch_the_user_chose(self):
        self.git("rm", "-q", ".agent.toml")
        self.git("commit", "-qm", "none")
        for name in ("settings.toml", "main"):
            (self.repo / ".git/agent" / name).unlink(missing_ok=True)
        self.git("checkout", "-qb", "feature")
        self.task("add", "Change a")
        self.task("init", "--main", "feature")
        self.assertIn("check = ", self.git("show", "feature:.agent.toml"))

    def test_a_shaky_proof_stays_shaky_when_main_moves(self):
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        seen = self.repo.parent / "seen"
        moves = f"cd {self.repo} && AGENT_TASK=1 git commit -q --allow-empty -m mine"
        proof = f"test -e {seen}2 || {{ test -e {seen} && {{ touch {seen}2; echo y > {self.repo}/b.txt; {moves} -a; }} || {{ touch {seen}; false; }}; }}"
        self.book(lambda book: book["tasks"][0].update(proof=proof))
        self.assertIn(f"test -e {seen}2", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertIn("passed on the same files", self.task("judge", who="j"))

    def test_a_corrected_proof_is_not_shaky(self):
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        self.task("proof", "1", "false", cwd=slot, who="w1")
        self.task("done", "1", "x", cwd=slot, who="w1", code=1)
        self.task("proof", "1", "true", cwd=slot, who="w1")
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertNotIn("passed on the same files", self.task("judge", who="j"))

    def test_an_old_refusal_and_two_reasons(self):
        self.task("add", "Change a")
        self.finish()
        self.task("judge", "1", "yes", *CHECKED, who="w1", code=1)
        self.assertIn("same ID", self.task())
        self.verdict(1, "no", "broke: wrong colour")
        self.finish(1, "w2", "again\n")
        self.assertNotIn("same ID", self.task())
        self.verdict(1, "no", "1 still wrong")
        self.task("stuck", "1", "cannot do it", who="w3")
        self.assertIn("still wrong (was: broke: wrong colour); cannot do it", self.task("show", "1"))

    # ---- found by the twelfth review

    def test_what_the_user_took_back_can_conflict(self):
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "bug\n", slot)
        self.write("new.txt", "mine\n", slot)
        self.write("b.txt", "oops\n")
        self.git("commit", "-qam", "user")
        self.task("done", "1", "x", cwd=slot, who="w1", code=1)
        self.git("reset", "-q", "--hard", "HEAD~1")
        self.write("a.txt", "user\n")
        self.git("commit", "-qam", "user again")
        self.write("a.txt", "agent\n", slot)
        self.assertIn("Both versions", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.task("stuck", "1", "tired", cwd=slot, who="w1")
        slot = self.begin(1, "w2")
        self.assertIn("Both versions", self.task("done", "1", "x", cwd=slot, who="w2", code=1) if (slot / "new.txt").exists() else "")
        self.write("a.txt", "both\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w2")
        self.assertEqual(self.git("show", "main:a.txt", "main:b.txt", "main:new.txt"), "both\none\nmine\n")

    def test_rejected_work_the_user_removed_stays_away(self):
        self.task("add", "Change a")
        self.finish(text="ugly\n")
        self.verdict(1, "no", "broke: ugly and unreadable now")
        slot = self.begin(1, "w2")
        self.git("reset", "-q", "--hard", "HEAD~1")
        self.write("b.txt", "nice\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w2")
        self.assertEqual(self.git("show", "main:a.txt", "main:b.txt"), "one\nnice\n")

    def test_half_a_merge_names_only_own_files(self):
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "mine\n", slot)
        self.write("a.txt", "user\n")
        self.write("theirs.txt", "x\n")
        self.git("add", ".")
        self.git("commit", "-qm", "user")
        self.task("done", "1", "x", cwd=slot, who="w1", code=1)
        said = self.task(cwd=slot, who="w1")
        self.assertIn("half done", said)
        self.assertIn("earlier worker: a.txt\n", said)

    def test_picking_commits_that_stopped_halfway(self):
        self.task("add", "Change a")
        slot = self.begin()
        self.git("checkout", "-qb", "side", cwd=slot)
        for text in ("two\n", "three\n"):
            self.write("a.txt", text, slot)
            self.git("commit", "-qam", text, cwd=slot)
        self.git("checkout", "-q", "agent-work/1", cwd=slot)
        self.write("a.txt", "mine\n", slot)
        self.git("commit", "-qam", "mine", cwd=slot)
        self.git("cherry-pick", "main..side", cwd=slot, code=1)
        self.write("a.txt", "two\n", slot)
        self.git("commit", "-qam", "solved", cwd=slot)
        said = self.task("done", "1", "x", cwd=slot, who="w1", code=1)
        self.assertIn("A cherry-pick is half done", said)
        self.call(["sh", "-c", next(line for line in said.splitlines() if "--continue" in line).partition("then: ")[2]], None, None, 0)
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertEqual(self.git("show", "main:a.txt"), "three\n")

    def test_live_files_without_main(self):
        self.task("add", "Page")
        slot = self.begin()
        self.write("content/p.txt", "page\n")
        self.write("a.txt", "x\n", slot)
        self.write("a.txt", "draft\n")
        self.assertIn("unsaved edits", self.task("done", "1", "x", "content/p.txt", cwd=slot, who="w1", code=1))
        self.git("checkout", "-qb", "wip")
        self.git("commit", "-qm", "mine", "a.txt")
        self.task()
        self.assertIn("Please check out main again", self.task("done", "1", cwd=self.begin(1, "w2"), who="w2", code=1))
        self.git("checkout", "-q", "main")
        self.task("done", "1", cwd=slot, who="w2")
        self.assertEqual(self.git("show", "main:content/p.txt"), "page\n")

    def test_an_ignored_live_file(self):
        self.write(".git/info/exclude", "*.bin\n")
        self.task("add", "Picture")
        slot = self.begin()
        self.write("content/p.bin", "x")
        said = self.task("done", "1", "x", "content/p.bin", cwd=slot, who="w1", code=1)
        self.call(["sh", "-c", said.partition("Part of the work? ")[2].splitlines()[0]], None, None, 0)
        self.task("done", "1", "x", "content/p.bin", cwd=slot, who="w1")
        self.assertEqual(self.git("show", "main:content/p.bin"), "x")

    def test_live_files_look_new_to_a_build(self):
        self.write("content/x.txt", "x\n")
        os.utime(self.repo / "content/x.txt", (1, 1))
        self.task("add", "Page")
        slot = self.begin()
        self.write("content/x.txt", "y\n")
        os.utime(self.repo / "content/x.txt", (1, 1))
        self.assertIn("exit 0", self.task("proof", "1", "test content/x.txt -nt check.sh", cwd=slot, who="w1"))

    def test_added_and_deleted_again(self):
        self.task("add", "Change a")
        slot = self.begin()
        self.write("new.sh", "x\n", slot)
        self.git("add", "new.sh", cwd=slot)
        (slot / "new.sh").unlink()
        self.assertNotIn("broken", self.task("stuck", "1", "no idea", cwd=slot, who="w1"))

    def test_quiet_failures_under_make(self):
        self.write("quiet.sh", 'grep -l ugly *.txt && { echo "make: *** [Makefile:1: style] Error 1"; exit 1; } || true\n')
        self.write("b.txt", "ugly\n")
        self.git("add", ".")
        self.git("commit", "-qm", "broke: ugly and unreadable now")
        self.config('check = "sh quiet.sh"\n')
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "ugly\n", slot)
        self.assertIn("without naming a problem", self.task("done", "1", "x", cwd=slot, who="w1", code=1))

    def test_a_check_that_crashes_early(self):
        self.write("run.sh", "echo 'FAIL: test_old'; grep -q crash a.txt && kill -SEGV $$; exit 1\n")
        self.git("add", ".")
        self.git("commit", "-qm", "run")
        self.config('check = "exec sh run.sh"\n')
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "crash\n", slot)
        self.assertIn("breaks something", self.task("done", "1", "x", cwd=slot, who="w1", code=1))

    def test_before_a_second_try_is_not_before(self):
        self.task("add", "Change a")
        self.finish()
        self.verdict(1, "no", "broke: ugly and unreadable now")
        self.assertIn("already changed something", self.task("proof", "1", "true", cwd=self.begin(1, "w2"), who="w2"))

    # ---- found by the thirteenth review

    def test_fixing_some_of_many_problems(self):
        new = lambda main, ours: bool(self.reported(main, ours))
        for main, ours in (("FAILED (failures=1, errors=1)", "FAILED (failures=1)"), ("== 1 failed, 1 error in 0.1s ==", "== 1 failed, 1 passed in 0.2s =="),
                           ("Found 2 errors in 2 files (checked 3 source files)", "Found 1 error in 1 file (checked 3 source files)"),
                           ("Found 2 errors.", "Found 1 error."), ("\u2716 3 problems (2 errors, 1 warning)", "\u2716 1 problem (1 error, 0 warnings)")):
            self.assertEqual((new(main, ours), new(ours, main)), (False, True), (main, ours))
        self.assertTrue(new("FAILED (failures=1, errors=1)", "FAILED (failures=2)"))

    def test_a_third_look_keeps_every_word(self):
        self.task("add", "Change a")
        self.finish()
        self.verdict(1, "no", "broke: no button")
        self.finish(1, "w2", "two\n")
        self.verdict(1, "no", "ugly", "1: it loses the file")
        slot = self.begin(1, "w3", "--why", "other")
        self.write("a.txt", "three\n", slot)
        self.task("done", "1", "Fix it\nNew 1: a wholly other way", cwd=slot, who="w3")
        self.verdict(1, "no", "1")
        self.assertIn("still wrong (was: broke: it loses the file (was: broke: no button))", self.task("show", "1"))
        self.assertIn("already changed something", self.task("proof", "1", "true"))

    def test_files_ignored_for_another_task(self):
        self.config('check = "true"\nworkers = 1\n')
        self.task("add", "Packages")
        self.task("add", "Change a")
        slot = self.begin()
        self.write(".gitignore", "pkg/\n", slot)
        self.write("pkg/x.js", "x\n", slot)
        self.task("stuck", "1", "no idea", cwd=slot, who="w1")
        self.task("tell", "2", "This one now")
        self.finish(2, "w2")
        self.assertEqual(self.git("show", "--format=", "--name-only", "main"), "a.txt\n")

    def test_a_link_becomes_a_folder(self):
        self.write("real/x.txt", "x\n")
        (self.repo / "shared").symlink_to("real")
        self.git("add", ".")
        self.git("commit", "-qm", "link")
        self.task("add", "Change shared")
        slot = self.begin()
        (slot / "shared").unlink()
        self.write("shared/x.txt", "own\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertEqual((self.git("status", "--porcelain"), (self.repo / "shared/x.txt").read_text(), (self.repo / "real/x.txt").read_text()), ("", "own\n", "x\n"))

    def test_the_users_own_stash_between_two_tries(self):
        self.write("b.txt", "draft\n")
        self.git("stash")
        self.task("add", "Change a")
        self.task("stuck", "1", "no idea", cwd=self.begin(), who="w1")
        self.git("stash", "pop")
        self.finish(1, "w2")

    def test_dropped_in_the_moment_of_landing(self):
        self.task("add", "Change a")
        hook = self.repo / ".git/hooks/post-merge"
        self.write(".git/hooks/post-merge", f"#!/bin/sh\n{AGENT} task drop 1 'never mind'\n")
        hook.chmod(0o755)
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        self.assertIn("the user dropped it", self.task("done", "1", "x", cwd=slot, who="w1"))
        self.assertEqual(self.one()["state"], "dropped")

    def test_a_question_about_a_task_nobody_has(self):
        self.task("add", "Paint it green")
        said = self.task("ask", "1", "Which green?")
        self.assertIn("The manager runs: agent task", said)
        self.assertNotIn("agent-work", said)

    def test_a_returning_repair_shows_only_its_own_commits(self):
        self.config('check = "true"\ndaily = "false"\n')
        self.task("daily")
        self.finish()
        self.verdict(1, "yes")
        days = lambda count: time.time() - count * 24 * 3600
        self.book(lambda book: [each.update(added=days(4), closed=days(2)) for each in book["tasks"]])
        self.env["GIT_COMMITTER_DATE"] = f"@{int(days(3))} +0000"
        self.git("commit", "-q", "--amend", "--no-edit")
        del self.env["GIT_COMMITTER_DATE"]
        self.book(lambda book: book.update(daily=0))
        self.task("daily")
        slot = self.begin(1, "w2")
        self.task("proof", "1", "true", cwd=slot, who="w2")
        self.task("done", "1", "Nothing to repair", cwd=slot, who="w2")
        self.assertEqual(self.one()["landed"], [])

    # ---- found by the fourteenth review

    def test_names_of_tests_and_of_builds(self):
        self.assertEqual(self.reported("", "\u25b6 error handling\n    Start 2: error_handling\n=== PAUSE TestError\n=== CONT  TestError\n1/2 p:error_handling OK 0.02s"), [])
        first, other = ("error: cannot build /nix/store/" + part * 16 + "-t.drv" for part in ("a1", "b2"))
        self.assertEqual((self.reported("", first), self.reported(first, other)), ([first], []))

    def test_another_task_that_is_landing_is_no_person(self):
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        with open(self.repo / ".git/agent/main.lock", "w") as held:
            fcntl.flock(held, fcntl.LOCK_EX)
            self.write("a.txt", "half\n")
            run = self.background("done", "1", "x", cwd=slot, who="w1")
            self.until(lambda: list((self.repo / ".git/agent/logs").glob("running-1-*")) or run.poll() is not None)
            self.write("a.txt", "one\n")
        self.assertIn("is on main", run.communicate()[0])

    def test_the_question_of_the_branch_is_a_step(self):
        self.task("add", "Change a")
        self.book(lambda book: book.update(paused="Ask the user, then agent task init --main x"))
        said = self.task()
        self.assertIn("1. Ask the user, then", said)
        self.assertNotIn("Nothing for you to do", said)

    def test_the_command_for_more_live_files_works(self):
        self.task("add", "Page")
        slot = self.begin()
        self.write("content/p.txt", "page\n")
        self.write("a.txt", "x\n", slot)
        self.write("a.txt", "draft\n")
        self.task("done", "1", "x", "content/p.txt", cwd=slot, who="w1", code=1)
        self.git("checkout", "-q", "a.txt")
        self.task()
        slot = self.begin(1, "w2")
        self.write("content/other.txt", "more\n")
        said = self.task("done", "1.2", cwd=slot, who="w2", code=1)
        command = said.partition("Yours? agent ")[2].splitlines()[0]
        self.call(["sh", "-c", f"{AGENT} {command}"], slot, "w2", 0)
        self.assertEqual(self.git("show", "main:content/other.txt", "main:content/p.txt"), "more\npage\n")

    # ---- found by the fifteenth review

    def test_what_a_stopped_check_wrote_does_not_land(self):
        go = self.repo.parent / "go"
        self.config(f'check = "echo built > report.txt; echo two > b.txt; [ -e {go} ] || {{ touch {go}2; exec sleep 30; }}"\n')
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        run = self.background("done", "1", "x", cwd=slot, who="w1")
        self.until((self.repo.parent / "go2").exists)
        run.terminate()
        self.assertIn("were put back: b.txt", run.communicate()[0])
        go.touch()
        said = [self.task("done", "1", "x", cwd=slot, who="w1", code=None) for _ in range(3)]
        self.assertEqual(self.git("show", "--format=", "--name-only", "main"), "a.txt\n", said)

    def test_more_words_of_test_tools(self):
        self.assertEqual(self.reported("", "[ RUN      ] Parser.ReturnsError\n[       OK ] Parser.ReturnsError (0 ms)\nreturns error ... ok (0ms)\n>>> A=halt_on_error=1"), [])
        new = lambda main, ours: bool(self.reported(main, ours))
        self.assertEqual((new("FAILED (failures=1)", "FAILED (failures=1, skipped=1)"), new("FAILED (failures=1)", "FAILED (failures=1, expected failures=2)"),
                          new("FAILED (failures=1)", "FAILED (failures=2)")), (False, False, True))

    def test_a_judge_who_forgets_the_numbers(self):
        self.task("add", "Change a")
        self.finish()
        self.verdict(1, "no", "broke: no capital")
        self.finish(1, "w2", "two\n")
        self.assertIn("Issues last time", self.task("judge", who="j"))
        said = self.task("judge", "1", "no", "still no capital", *CHECKED, who="j")
        self.assertIn("yes (findings filed on the bug list)", said)

    def test_nothing_is_saved_before_the_branch_is_known(self):
        self.git("rm", "-q", ".agent.toml")
        self.git("commit", "-qm", "none")
        for name in ("settings.toml", "main"):
            (self.repo / ".git/agent" / name).unlink(missing_ok=True)
        self.git("checkout", "-qb", "feature")
        self.assertNotIn("Ask the user to commit", self.task("add", "Change a"))
        self.assertIn("Ask the user to commit", self.task("init", "--main", "main"))

    # ---- found by the sixteenth review

    def test_what_a_proof_wrote_stays_out_after_a_worker_gave_up(self):
        self.task("add", "Change a", "--proof", "echo > shot.log; echo > server.pem; grep x a.txt")
        slot = self.begin()
        self.task("proof", "1", cwd=slot, who="w1")
        self.task("stuck", "1", "too hard", cwd=slot, who="w1")
        said = self.task("start", "1", who="w2")
        self.assertIn("Written by the check or proof, so moved to", said)
        self.assertNotIn("Already changed in your copy", said)
        self.write("a.txt", "x\n", slot)
        self.assertIn("server.pem", self.task("done", "1.2", "x", cwd=slot, who="w2", code=None))
        self.task("done", "1.2", "x", cwd=slot, who="w2", code=None)
        self.assertEqual(self.git("show", "--format=", "--name-only", "main"), "a.txt\n")

    def test_a_written_file_that_the_worker_committed(self):
        self.task("add", "Change a", "--proof", "echo > golden.txt; echo > server.pem")
        slot = self.begin()
        self.task("proof", "1", cwd=slot, who="w1")
        self.git("add", "-A", cwd=slot)
        self.git("commit", "-qm", "x", cwd=slot)
        self.assertIn("look like secrets: server.pem", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.git("rm", "-qf", "server.pem", cwd=slot)
        said = self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertNotIn("golden.txt", said)
        self.assertEqual(self.git("ls-files", "golden.txt", "server.pem"), "golden.txt\n")

    def test_a_key_the_user_said_no_to(self):
        self.task("add", "Test the login")
        for number, (answer, code) in enumerate((("No. Never commit a key, ok?", 1), ("Yes, it is only a test", 0)), 1):
            slot = self.begin(1, f"w{number}")
            self.write("test.pem", "x\n", slot)
            self.task("ask", "1", "May I commit test.pem? (yes or no)", "--only", "publish", cwd=slot, who=f"w{number}")
            self.task("tell", "1", answer)
            slot = self.begin(1, f"v{number}")
            self.task("done", "1", "x", cwd=slot, who=f"v{number}", code=code)
            if code:
                self.task("stuck", "1", "no key", cwd=slot, who=f"v{number}")

    def test_old_problems_that_look_new(self):
        new = lambda main, ours: bool(self.reported(main, ours))
        self.assertEqual((new("There were 2 failures:", "There was 1 failure:"), new("There was 1 failure:", "There were 2 failures:")), (False, True))
        self.assertFalse(new("warning: `c` (lib) generated 2 warnings (run `cargo fix --lib` to apply 1 suggestion)", "warning: `c` (lib) generated 1 warning"))
        self.assertTrue(new("Unexpected failures: 1", "Unexpected failures: 3"))
        # Whether main's output says that the check could not even start.
        missing = "a.ts(1,20): error TS2307: Cannot find module 'old'"
        self.assertNotIn("cannot run", self.printed(missing, missing, first=""))
        missing = "Error: Cannot find module 'x'\n  code: 'MODULE_NOT_FOUND'"
        self.assertIn("The check cannot run in a fresh copy of main", self.printed(missing, missing, first=""))

    def test_a_worker_is_not_told_to_end_a_pause(self):
        self.task("add", "Change a")
        self.task("pause", "I need the machine")
        said = self.task("start", "1", who="w1", code=1)
        self.assertIn("I need the machine. Report that and stop", said)
        self.assertNotIn("resume", said)

    # ---- found by the seventeenth review

    def test_a_conflict_does_not_take_a_submodule_back(self):
        inner = self.with_submodule()
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "task\n", slot)
        self.write("f.txt", "2\n", inner)
        self.git("commit", "-qam", "2", cwd=inner)
        self.git("pull", "-q", cwd=self.repo / "sub")
        self.write("a.txt", "user\n")
        self.git("commit", "-qam", "newer sub")
        newest = self.git("rev-parse", "HEAD:sub")
        self.task("done", "1", "x", cwd=slot, who="w1", code=1)
        self.write("a.txt", "user task\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertEqual(self.git("rev-parse", "main:sub"), newest)

    def test_a_live_folder_that_is_a_submodule(self):
        self.with_submodule()
        self.config('direct = ["sub/"]\n')
        self.task("add", "Change the content")
        slot = self.begin()
        self.write("sub/f.txt", "live\n")
        for name in ("sub", "sub/f.txt"):
            self.assertIn("sub is a repository of its own", self.task("done", "1", "x", name, cwd=slot, who="w1", code=1))
        self.write("a.txt", "x\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertIn("sub", self.git("ls-tree", "--name-only", "main").split())

    def test_an_unnamed_problem_on_a_red_main_is_new(self):
        self.config('check = "if grep -q ugly a.txt; then echo would reformat a.txt; exit 1; fi; echo FAILED test_old; exit 1"\n')
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "ugly\n", slot)
        said = self.task("done", "1", "x", cwd=slot, who="w1", code=1)
        self.assertIn("breaks something", said)
        self.assertIn("would reformat a.txt", said)
        self.write("a.txt", "tidy\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1")

    def test_what_is_shown_as_new(self):
        self.assertEqual(self.reported("FAIL src/api.test.js", "FAIL src/api.test.js (5.204 s)"), [])
        self.assertEqual(self.reported("a.py:1:8: error: x", "a.py:1:8: error: x\na.py:40:8: error: x"), ["a.py:40:8: error: x"])
        self.assertEqual(self.reported("", "[1/2] Building CXX object error_handler.cpp.o\n[ 50%] Building CXX object error_handler.cpp.o"), [])

    def test_main_is_checked_once_for_all_who_wait(self):
        ran = self.repo.parent / "ran"
        self.config(f'check = "case $PWD in */base) echo >> {ran}; sleep 1;; esac; echo FAILED test_old; exit 1"\n')
        self.task("add", "Change a", "Change b")
        runs = []
        for key, name in ((1, "a.txt"), (2, "b.txt")):
            slot = self.begin(key, f"w{key}")
            self.write(name, "x\n", slot)
            runs.append(self.background("done", str(key), "x", cwd=slot, who=f"w{key}"))
        base = self.git("rev-parse", "main")
        for run in runs:
            run.communicate()
            self.assertEqual(run.returncode, 0)
        self.assertNotEqual(self.git("rev-parse", "main"), base)
        self.assertLessEqual(len(ran.read_text()), 2)  # The second one lands on a newer main.

    def test_an_unclear_yes_about_a_key(self):
        self.task("add", "Test the login")
        slot = self.begin()
        self.write("test.pem", "x\n", slot)
        self.task("ask", "1", "May I commit test.pem? (yes or no)", "--only", "publish", cwd=slot, who="w1")
        self.task("tell", "1", "OK, but never commit a key")
        said = self.task("done", "1.2", "x", cwd=self.begin(1, "w2"), who="w2", code=1)
        self.assertIn("the user said: OK, but never commit a key", said)
        self.assertIn('ask 1.2 "May I commit test.pem? (exactly yes or no)"', said)
        self.task("ask", "1", "May I commit test.pem? (exactly yes or no)", "--only", "publish", who="w2")
        self.task("tell", "1", "no")
        self.assertNotIn("agent task ask", self.task("done", "1", "x", cwd=self.begin(1, "w3"), who="w3", code=1))

    def test_the_first_commit_holds_the_project(self):
        new = self.repo.parent / "new"
        self.git("init", "-q", str(new))
        self.write("main.py", "x\n", new)
        self.assertIn("git add -A && git commit --allow-empty -m Start", self.task("add", "x", cwd=new, code=1))

    # ---- found by the eighteenth review

    def test_what_the_user_wrote_after_the_live_edit_stays(self):
        self.write("content/page.txt", "title\n")
        self.config('direct = ["content/"]\n')
        self.git("add", "-A")
        self.git("commit", "-qm", "content")
        self.task("add", "Change the title")
        slot = self.begin()
        self.write("b.txt", "task\n", slot)
        self.write("content/page.txt", "TITLE\n")
        self.write("b.txt", "user\n")
        self.assertIn("unsaved edits in: b.txt", self.task("done", "1", "x", "content/page.txt", cwd=slot, who="w1", code=1))
        self.git("checkout", "b.txt")
        self.write("content/page.txt", "TITLE\nmore\n")
        self.git("commit", "-qam", "mine")
        self.task()
        said = self.task("done", "1", cwd=self.begin(1, "w2"), who="w2")
        self.assertNotIn("Put it back", said)
        self.assertEqual(self.git("show", "main:content/page.txt", "main:b.txt"), "TITLE\nmore\ntask\n")

    def test_both_sides_moved_a_submodule(self):
        inner = self.with_submodule()
        self.task("add", "Change sub")
        slot = self.begin()
        self.write("sub/task.txt", "x\n", slot)
        self.git("add", ".", cwd=slot / "sub")
        self.git("commit", "-qm", "task", cwd=slot / "sub")
        self.git("push", "-q", "origin", "HEAD:refs/heads/side", cwd=slot / "sub")
        self.git("fetch", "-q", cwd=slot / "sub")
        self.write("f.txt", "2\n", inner)
        self.git("commit", "-qam", "2", cwd=inner)
        self.git("pull", "-q", cwd=self.repo / "sub")
        self.git("commit", "-qam", "newer sub")
        theirs = self.git("rev-parse", "HEAD:sub").strip()
        self.task("done", "1", "x", cwd=slot, who="w1", code=1)
        self.git("checkout", "--theirs", "--", "sub", cwd=slot)
        self.git("add", "sub", cwd=slot)
        self.assertIn(f"merge {theirs}", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.git("fetch", "-q", cwd=slot / "sub")
        self.git("merge", "-q", "--no-edit", theirs, cwd=slot / "sub")
        self.git("push", "-q", "origin", "HEAD:refs/heads/side", cwd=slot / "sub")
        self.git("fetch", "-q", cwd=slot / "sub")
        self.git("add", "sub", cwd=slot)
        self.task("done", "1", "x", cwd=slot, who="w1")

    def test_main_lacks_what_the_worker_installed(self):
        self.write(".gitignore", "deps\n")
        self.git("add", "-A")
        self.config('check = "deps/run"\n')
        self.task("add", "Change a")
        slot = self.begin()
        self.write("deps/run", "#!/bin/sh\necho FAILED test_old\nexit 1\n", slot)
        (slot / "deps/run").chmod(0o755)
        self.write("a.txt", "x\n", slot)
        said = "".join(self.task("done", "1", "x", cwd=slot, who="w1", code=1) for _ in range(2))
        self.assertIn("cannot run in a fresh copy", said)
        self.assertNotIn("breaks something", said)

    def test_more_good_lines_with_bad_names(self):
        self.assertEqual(self.reported("", "[INFO] Running com.x.ParseExceptionTest\n?   \tm/errors\t[no test files]\n\u2193 handles error [skipped]\n\u25cb skipped handles error"), [])
        self.assertEqual(self.reported("= 1 failed, 3 passed, 1 warning in 0.1s =", "= 1 failed, 4 passed, 2 warnings in 0.1s ="), [])
        self.assertEqual(self.reported("= 1 failed, 3 passed in 0.1s =", "= 2 failed, 3 passed in 0.1s ="), ["= 2 failed, 3 passed in 0.1s ="])

    def test_the_parts_of_a_task_are_shown(self):
        self.task("add", "Both files say two")
        self.task("add", "a says two", "--before", "1")
        self.finish(2, "w2", "two\n")
        self.verdict(2, "yes")
        self.assertIn("2: a says two (git show ", self.task("start", "1", who="w1"))
        slot = self.env_cache() / str(self.one(1)["slot"])
        self.write("b.txt", "two\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertIn("2: a says two (git show ", self.task("judge", who="j"))

    # ---- found by the nineteenth review

    def test_a_merged_submodule_that_lost_a_commit(self):
        inner = self.with_submodule()
        self.task("add", "Change sub")
        slot = self.begin()
        self.write("sub/task.txt", "x\n", slot)
        self.git("add", ".", cwd=slot / "sub")
        self.git("commit", "-qm", "task", cwd=slot / "sub")
        self.git("push", "-q", "origin", "HEAD:refs/heads/side", cwd=slot / "sub")
        self.git("fetch", "-q", cwd=slot / "sub")
        self.write("f.txt", "2\n", inner)
        self.git("commit", "-qam", "2", cwd=inner)
        self.git("pull", "-q", cwd=self.repo / "sub")
        self.git("commit", "-qam", "newer sub")
        self.task("done", "1", "x", cwd=slot, who="w1", code=1)
        self.git("add", "sub", cwd=slot)
        self.git("commit", "-qm", "merged", cwd=slot)
        said = self.task("done", "1", "x", cwd=slot, who="w1", code=1)
        self.assertIn("lose what main has there", said)
        for line in said.splitlines():  # On purpose works too.
            if line.startswith("Meant? "):
                self.call(["sh", "-c", line[7:]], slot, "w1", 0)
        self.task("done", "1", "x", cwd=slot, who="w1")

    def test_a_submodule_nobody_uses_here(self):
        inner = self.with_submodule()
        self.write("f.txt", "2\n", inner)
        self.git("commit", "-qam", "2", cwd=inner)
        newest = self.git("rev-parse", "HEAD", cwd=inner).strip()
        self.git("submodule", "--quiet", "deinit", "-f", "sub")
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "task\n", slot)
        self.write("a.txt", "user\n")
        self.git("add", "a.txt")
        self.git("update-index", "--cacheinfo", f"160000,{newest},sub")
        self.git("commit", "-qm", "newer sub")
        self.task("done", "1", "x", cwd=slot, who="w1", code=1)
        self.write("a.txt", "both\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertEqual(self.git("rev-parse", "main:sub").strip(), newest)

    def test_an_earlier_commit_is_not_the_live_edit(self):
        self.write("content/page.txt", "title\nbody\n")
        self.config('direct = ["content/"]\n')
        self.git("add", "-A")
        self.git("commit", "-qm", "content")
        self.task("add", "Change the title")
        slot = self.begin()
        self.write("content/page.txt", "title\nuser\n")
        self.env["GIT_COMMITTER_DATE"] = f"@{int(time.time()) - 50} +0000"  # After the task began, long before it had to wait.
        self.git("commit", "-qam", "mine")
        del self.env["GIT_COMMITTER_DATE"]
        self.book(lambda book: book["tasks"][0]["tries"][0].update(at=book["tasks"][0]["tries"][0]["at"] - 100))
        self.write("content/page.txt", "TITLE\nuser\n")
        self.write("b.txt", "task\n", slot)
        self.write("b.txt", "user\n")
        self.task("done", "1", "x", "content/page.txt", cwd=slot, who="w1", code=1)
        self.git("checkout", "--", ".")
        self.task()
        self.assertIn("Someone else did? The version of this task: git show", self.task("done", "1", cwd=self.begin(1, "w2"), who="w2", code=1))

    def test_a_draft_that_the_worker_corrected_is_kept(self):
        self.write("content/page.txt", "title\nbody\n")
        self.config('direct = ["content/"]\n')
        self.git("add", "-A")
        self.git("commit", "-qm", "content")
        self.write("content/page.txt", "title\nbody\nDRAFT\n")
        self.task("add", "Change the title")
        slot = self.begin()
        self.write("content/page.txt", "title\nbody\nDraft\n")
        self.task("done", "1", "x", "content/page.txt", cwd=slot, who="w1")
        self.assertIn("DRAFT", self.git("log", "-p", "main"))

    def test_a_first_file_of_its_kind_on_a_red_main(self):
        self.config('check = "echo FAILED test_old; : {files}; exit 1"\n')
        self.task("add", "Add a tool")
        slot = self.begin()
        self.write("tools/gen.py", "x\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1")

    def test_old_warnings_of_files_that_were_built_already(self):
        self.write("Makefile", "a.o: a.txt\n\t@echo a.txt:1: warning: old\n\t@touch a.o\n")
        self.write(".gitignore", "*.o\n")
        self.git("add", "-A")
        self.config('check = "make -s; exit 1"\n')
        self.task("add", "Change b", "Change a")
        self.finish(1, "w1", file="b.txt")  # Builds a.o where main is checked.
        self.finish(2, "w2", file="a.txt")

    def test_a_dropped_part_stays_out(self):
        self.task("add", "A page with a chart and an export")
        self.task("add", "The chart", "The export", "--before", "1")
        self.task("drop", "3", "no export")
        self.finish(2, "w2", "two\n")
        self.task("tell", "2", "a bar chart")
        self.finish(2, "w3", "bar\n")
        self.verdict(2, "yes")
        said = self.task("start", "1", who="w1")
        self.assertIn("2: The chart / a bar chart (git show ", said)
        self.assertIn("3: The export (DROPPED by the user, so leave it out: no export)", said)

    def test_a_manager_cannot_reject_for_ever(self):
        self.task("add", "Make it nice")
        for number in range(4):
            slot = self.begin(1, f"w{number}", *(("--why", "other colours") if number > 1 else ()))
            self.write("a.txt", f"{number}\n", slot)
            self.task("done", "1", "x", cwd=slot, who=f"w{number}")
            self.verdict(1, "yes")
            self.task("tell", "1", f"The manager, not the user, says: not nice {number}")
        self.assertIn("so another try will not help", self.task())

    def test_a_pause_keeps_the_question_about_the_branch(self):
        self.git("rm", "-q", ".agent.toml")
        self.git("commit", "-qm", "none")
        for name in ("settings.toml", "main"):
            (self.repo / ".git/agent" / name).unlink(missing_ok=True)
        self.git("checkout", "-qb", "feature")
        self.task("add", "Change a")
        self.assertIn("agent task init --main", self.task("pause", "stop", code=1))
        self.assertIn("agent task init --main", self.task("resume", code=1))

    # ---- found by the twentieth review

    def test_a_source_folder_with_the_name_of_a_build_folder(self):
        self.write(".gitignore", "build/\n")
        self.write("tools/run.py", "x\n")
        self.git("add", ".")
        self.git("commit", "-qm", "tools")
        self.write("build/out.o", "x")
        self.task("add", "Add a helper")
        slot = self.begin()
        self.write("tools/build/helper.py", "x\n", slot)
        self.write("a.txt", "x\n", slot)
        self.assertIn("will not land: tools/build/", self.task("done", "1", "x", cwd=slot, who="w1", code=1))

    def test_old_warnings_of_files_that_only_the_copy_builds(self):
        self.write("Makefile", "all: a.o b.o\n%.o: %.txt\n\t@echo $<:1: warning: old\n\t@touch $@\n")
        self.write(".gitignore", "*.o\n")
        self.git("add", "-A")
        self.config('check = "make -s; exit 1"\n')
        self.task("add", "Add c", "Add d")
        first, second = self.begin(1, "w1"), self.begin(2, "w2")
        for key, slot in ((1, first), (2, second)):
            self.write(f"new{key}.txt", "x\n", slot)
            self.task("done", str(key), "x", cwd=slot, who=f"w{key}")

    def test_pytest_counts_warnings_per_file(self):
        self.assertEqual(self.reported("tests/test_a.py: 12 warnings", "tests/test_a.py: 13 warnings"), [])

    def test_the_last_words_about_a_part_are_shown(self):
        self.task("add", "All of it")
        self.task("add", "The chart " + "x" * 500, "--before", "1")
        self.finish(2, "w2", "two\n")
        self.task("tell", "2", "a bar chart")
        self.finish(2, "w3", "bar\n")
        self.verdict(2, "yes")
        self.assertIn("a bar chart", self.task("start", "1", who="w1"))

    # ---- found by the twenty-first review

    def test_an_older_submodule_on_purpose_after_a_conflict(self):
        inner = self.with_submodule()
        self.write("f.txt", "2\n", inner)
        self.git("commit", "-qam", "2", cwd=inner)
        self.git("pull", "-q", cwd=self.repo / "sub")
        self.git("commit", "-qam", "newer sub")
        self.task("add", "Take sub back")
        slot = self.begin()
        self.git("checkout", "-q", "HEAD~1", cwd=slot / "sub")
        self.git("add", "sub", cwd=slot)
        older = self.git("rev-parse", "HEAD", cwd=slot / "sub")
        self.write("a.txt", "agent\n", slot)
        self.write("a.txt", "user\n")
        self.git("commit", "-qam", "mine")
        self.assertIn("changed the same lines", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.write("a.txt", "both\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertEqual(self.git("rev-parse", "HEAD:sub"), older)

    def test_a_live_folder_inside_a_submodule_is_not_offered(self):
        self.with_submodule()
        self.config('direct = ["sub/content/", "content/"]\n')
        self.task("add", "Change a")
        self.assertIn("Except content/:", self.task("start", "1", who="w1"))

    def test_a_lock_file_that_must_change_again(self):
        self.config('check = "cp a.txt b.txt"\n')
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "new\n", slot)
        self.assertIn("changed while the check ran", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        os.replace(self.repo / ".git/agent/left-out/1/b.txt", slot / "b.txt")
        self.git("add", "b.txt", cwd=slot)
        self.write("a.txt", "newer\n", slot)
        self.assertIn("changed while the check ran", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.task("done", "1", "x", cwd=slot, who="w1")  # It does not ask for ever.

    def test_dropping_what_waits_tells_of_its_live_files(self):
        self.task("add", "Both")
        slot = self.begin()
        self.write("a.txt", "agent\n", slot)
        self.write("content/song.txt", "la\n")
        self.write("a.txt", "typing\n")
        self.task("done", "1", "Both", "content/song.txt", cwd=slot, who="w1", code=1)
        self.assertIn("content/song.txt", self.task("drop", "1", "no"))

    def test_what_a_check_rewrote_before_it_could_not_run(self):
        self.config('check = "echo x > b.txt; ./missing"\n')
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        self.assertIn("Task 2 repairs", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.config('check = "true"\n')
        self.task("drop", "2", "I did it")
        self.task("done", "1", cwd=self.begin(1, "w2"), who="w2")
        self.assertEqual(self.git("show", "--format=", "--name-only").split(), ["a.txt"])

    def test_words_that_depend_on_what_else_was_running(self):
        for line in ("warning: build failed, waiting for other jobs to finish...", "  Cancelling due to test failure: 3 tests still running",
                     "A worker process has failed to exit gracefully and has been force exited."):
            self.assertEqual(self.reported("error: old", "error: old\n" + line), [])

    def test_a_cache_folder_behind_a_link(self):
        link = self.repo.parent / "link"
        link.symlink_to(self.repo.parent, target_is_directory=True)
        self.env["XDG_CACHE_HOME"] = str(link / "cache")
        self.task("add", "Change a")
        self.assertIn("Only the user drops", self.task("drop", "1", "x", cwd=self.begin(), who="w1", code=1))

    def test_a_revert_that_nobody_decided(self):
        self.write("new.txt", "1\n")
        self.git("add", ".")
        self.git("commit", "-qm", "new")
        self.write("new.txt", "2\n")
        self.git("commit", "-qam", "changed")
        self.task("add", "Take new.txt out")
        slot = self.begin()
        self.git("revert", "--no-edit", "HEAD~1", cwd=slot, code=1)
        self.write("a.txt", "x\n", slot)
        self.assertIn("so choose", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.git("rm", "-q", "new.txt", cwd=slot)
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertFalse((self.repo / "new.txt").exists())

    def test_a_second_judge_gets_other_work(self):
        for key in range(1, 7):
            self.task("add", f"Wish number {key}")
            self.finish(key, f"w{key}", f"{key}\n")
        self.assertNotIn("Wish number 6", self.task("judge", who="j1"))
        self.assertIn("Wish number 6", self.task("judge", who="j2"))

    # ---- found by the twenty-second review

    def test_a_file_that_differs_on_every_run_can_land(self):
        self.config('check = "(cat a.txt; date +%N) > b.txt"\n')
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "new\n", slot)
        self.write("b.txt", "new\n", slot)
        for _ in range(2):
            self.assertIn("changed while the check ran", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertEqual((self.repo / "b.txt").read_text(), "new\n")

    def test_the_answer_about_a_part_is_shown(self):
        self.task("add", "All of it")
        self.task("add", "The export", "--before", "1")
        slot = self.begin(2, "w2")
        self.task("ask", "2", "Which format? " + "x" * 300, cwd=slot, who="w2")
        self.task("tell", "2", "semicolons")
        self.finish(2, "w3")
        self.verdict(2, "yes")
        self.assertIn("The manager decided: semicolons", self.task("start", "1", who="w1"))

    def test_padding_that_depends_on_the_number_of_tests(self):
        for old, new in (("t.py::test_old FAILED   [100%]", "t.py::test_old FAILED   [ 66%]"), ("FAIL [   0.012s] ( 5/12) app old", "FAIL [  10.012s] (11/18) app old")):
            self.assertEqual(self.reported(old, new), [])

    def test_finished_work_comes_with_the_way_out(self):
        self.task("add", "Both")
        slot = self.begin()
        self.write("a.txt", "agent\n", slot)
        self.write("a.txt", "typing\n")
        self.task("done", "1", "Both", cwd=slot, who="w1", code=1)
        self.git("checkout", "--", ".")
        self.task()
        said = self.task("start", "1", who="w2")
        for words in ("The work is finished", "Except content/", 'agent task stuck 1.2 "WHY"'):
            self.assertIn(words, said)

    def test_older_settings_on_another_branch(self):
        self.git("branch", "old")
        self.config("workers = 2\n")
        self.git("checkout", "-q", "old")
        self.assertNotIn("edits that are not on main", self.task())

    # ---- found by the twenty-third review

    def test_a_picture_in_conflict_from_a_merge_by_hand(self):
        (self.repo / "p.bin").write_bytes(b"\0one")
        self.git("add", ".")
        self.git("commit", "-qm", "picture")
        self.task("add", "Change the picture")
        slot = self.begin()
        (slot / "p.bin").write_bytes(b"\0agent")
        self.git("commit", "-qam", "mine", cwd=slot)
        (self.repo / "p.bin").write_bytes(b"\0user")
        self.git("commit", "-qam", "theirs")
        self.git("merge", "main", cwd=slot, code=1)
        self.assertIn("so choose", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.git("checkout", "--theirs", "--", "p.bin", cwd=slot)
        self.git("add", "p.bin", cwd=slot)
        self.write("a.txt", "x\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertEqual((self.repo / "p.bin").read_bytes(), b"\0user")

    def test_a_task_dropped_while_its_copy_is_made(self):
        self.task("add", "Change a")
        base = self.repo.parent
        self.write("bin/git", f"""#!/bin/sh
case "$*" in *"-b agent-work/1"*) [ -e {base}/once ] || {{ : > {base}/once; (cd {self.repo}; {AGENT} task drop 1 no >{base}/said 2>&1); }};; esac
exec {shutil.which("git")} "$@"
""", base)
        (base / "bin/git").chmod(0o755)
        self.env["PATH"] = f"{base}/bin:{self.env['PATH']}"
        said = self.task("start", "1", who="w1", code=None)
        self.assertIn("Dropped task 1", (base / "said").read_text())
        self.assertIn("Task 1 is dropped", said)
        self.assertEqual(self.one()["state"], "dropped")

    # ---- found by the twenty-fourth review

    def test_a_deletion_that_nobody_decided(self):
        self.task("add", "Take b.txt out", "Another unrelated wish")
        slot = self.begin()
        self.git("rm", "-q", "b.txt", cwd=slot)
        self.finish(2, "w2", "new\n", file="b.txt")
        for _ in range(2):
            self.assertIn("so choose", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.git("rm", "-q", "b.txt", cwd=slot)
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertFalse((self.repo / "b.txt").exists())

    def test_a_first_check_in_a_script_of_its_own(self):
        self.config("workers = 2\n")
        self.task("add", "Change a")
        self.finish()
        self.task()
        self.assertIn("no check", self.one(2)["words"][0])
        slot = self.begin(2, "w2")
        self.write("ci/check.sh", ". ci/part.sh\n", slot)
        self.write("ci/part.sh", "echo FAILED test_old; exit 1\n", slot)
        self.write(".agent.toml", 'check = "sh ci/check.sh"\n', slot)
        self.assertIn("no loosening", self.task("done", "2", "x", cwd=slot, who="w2", code=1))

    def test_summaries_that_tell_of_more_than_failures(self):
        for old, new in (("1 failed, 3 passed", "1 failed, 3 passed, 2 xfailed"), ("9 passed, 1 failed", "9 passed (1 slow, 2 leaky), 1 failed"),
                         ("1 failed | 5 passed (6)", "1 failed | 5 passed | 2 expected fail (8)"), ("Tests: 3, Failures: 1.", "Tests: 4, Failures: 1, Skipped: 1."),
                         ("", "test a::error_case ... ignored")):
            self.assertEqual(self.reported(old, new), [])

    def test_a_judge_with_the_same_id_finds_the_way_out(self):
        self.task("add", "Change a")
        self.finish(1, "m")
        self.verdict(1, "yes", who="m", code=1)
        said = self.task(who="m")
        self.assertNotIn("is looking at", said)
        self.assertIn("agent task init --shared", said)
        self.task("init", "--shared", who="m")
        self.assertNotIn("same ID", self.task(who="m"))
        self.verdict(1, "yes", who="m")

    # ---- found by the twenty-fifth review

    def test_a_broken_script_of_a_first_check(self):
        self.config("workers = 2\n")
        self.task("add", "Change a")
        self.finish()
        self.task()
        slot = self.begin(2, "w2")
        self.write("ci/check.sh", "echo FAILED test_old\nfor x in\n", slot)
        self.write(".agent.toml", 'check = "sh ci/check.sh"\n', slot)
        self.assertIn("breaks something", self.task("done", "2", "x", cwd=slot, who="w2", code=1))

    def test_a_worker_that_judges_itself_does_not_disturb_the_judge(self):
        self.task("add", "Change a")
        self.finish()
        self.task("judge", who="j")
        self.task("judge", "1", "yes", *CHECKED, who="w1", code=1)
        self.assertNotIn("--shared", self.task(who="m"))
        self.task("judge", "1", "yes", *CHECKED, who="j")

    def test_a_copy_kept_in_a_conflict_lets_go_of_the_branch(self):
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "agent\n", slot)
        self.write("a.txt", "user\n")
        self.write("b.txt", "user\n")
        self.git("commit", "-qam", "mine")
        self.assertIn("changed the same lines", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.write("b.txt", "user\nagent\n", slot)
        self.task("stuck", "1", "no idea", cwd=slot, who="w1")
        slot = self.begin(1, "w2")
        self.task("done", "1", "x", cwd=slot, who="w2", code=1)
        self.write("a.txt", "both\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w2")
        self.assertIn("-broken-", self.git("worktree", "list"))
        self.assertEqual(self.git("branch", "--list", "agent-work/1"), "")

    # ---- found by the twenty-sixth review

    def test_a_repair_that_breaks_the_check(self):
        self.config('check = "./missing"\n')
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        self.assertIn("Task 2 repairs", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.write("tools/check.py", "print('ok')\n")
        self.git("add", ".")
        self.config('check = "python3 -B tools/check.py"\n')
        slot = self.begin(2, "w2")
        self.write("tools/check.py", "exit('error: no cache')\n", slot)
        self.assertIn("error: no cache", self.task("done", "2", "x", cwd=slot, who="w2", code=1))

    def test_work_without_changes_is_not_checked_again(self):
        self.task("add", "Look at it", "--proof", f"echo x >> {self.repo.parent}/runs; AGENT_TASK=1 git -C {self.repo} commit -q --allow-empty -m other")
        slot = self.begin()
        self.task("done", "1", "all fine", cwd=slot, who="w1")
        self.assertEqual((self.repo.parent / "runs").read_text(), "x\n")

    # ---- found by the twenty-seventh review

    def test_a_new_check_does_not_blame_main(self):
        self.config('check = "./missing"\n')
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        self.assertIn("Task 2 repairs", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        slot = self.begin(2, "w2")
        self.write("tools/new.py", "exit('error: too long')\n", slot)
        self.write(".agent.toml", 'check = "python3 -B tools/new.py"\n', slot)
        said = self.task("done", "2", "x", cwd=slot, who="w2", code=1)
        self.assertIn("error: too long", said)
        self.assertIn("no loosening", said)
        self.assertNotIn("main fails", [each["kind"] for each in self.book()["events"]])

    def test_a_changed_check_script_explains_old_problems(self):
        self.write("tools/check.py", "print('ok')\n")
        self.git("add", ".")
        self.config('check = "python3 -B tools/check.py tests/"\n')
        self.task("add", "Check more")
        slot = self.begin()
        self.write("tests/a.txt", "x\n", slot)
        self.write("tools/check.py", "exit('error: too long')\n", slot)
        self.assertIn("no loosening", self.task("done", "1", "x", cwd=slot, who="w1", code=1))

    def test_a_folder_the_check_is_given_is_no_check(self):
        self.write("tests/a.txt", "x\n")
        self.git("add", ".")
        self.config('check = "ls tests/"\n')
        self.task("add", "Change a test")
        slot = self.begin()
        self.write("tests/a.txt", "y\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertFalse(self.book()["tasks"][0].get("check_changed"))

    def test_a_live_folder_that_is_gone(self):
        self.write("live/old/a.txt", "x\n")
        self.git("add", ".")
        self.config('check = "true"\ndirect = ["live"]\n')
        self.task("add", "Remove the old folder")
        slot = self.begin()
        shutil.rmtree(self.repo / "live/old")
        self.assertIn("live/old/a.txt", self.task("done", "1", "x", "live/old", cwd=slot, who="w1", code=1))

    # ---- found by the twenty-eighth review

    def test_old_warnings_do_not_hide_what_broke(self):
        self.write("check.sh", "for i in $(seq 25); do echo \"warning: unused variable v$i in $i.c\"; done\n"
                               "read -r word < a.txt; [ \"$word\" != broken ] || { echo 'FAILED test_adds'; exit 1; }\n")
        self.git("add", ".")
        self.config('check = "sh check.sh"\n')
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "broken\n", slot)
        said = self.task("done", "1", "x", cwd=slot, who="w1", code=1)
        self.assertIn("FAILED test_adds", said)
        self.assertNotIn("unused variable", said)

    def test_a_second_try_hears_of_the_live_folder(self):
        self.write("live/a.txt", "x\n")
        self.git("add", ".")
        self.config('check = "true"\ndirect = ["live"]\n')
        self.task("add", "Change a")
        self.give_up(1, "w1", "too hard")
        self.assertIn("Except live:", self.task("start", "1", who="w2"))

    # ---- found by the twenty-ninth review

    def test_a_check_that_proved_nothing_is_told_when_main_moves(self):
        runs = self.repo.parent / "runs"
        self.write("check.sh", f"case $PWD in */base) ;; *) echo x >> {runs}; [ $(wc -l < {runs}) -gt 2 ] || "
                               f"AGENT_TASK=1 git -C {self.repo} commit -q --allow-empty -m other;; esac\necho 'error: old bug'; exit 1\n")
        self.git("add", ".")
        self.config('check = "sh check.sh"\n')
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        said = self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertIn("did not show that it works", said)
        self.assertIn("not checked together", said)

    # ---- two lines: live content and all other work

    def in_two_lines(self, check):
        """A task on code whose check is still running, with its number of runs, and a live task that lands meanwhile."""
        runs, go = self.repo.parent / "runs", self.repo.parent / "go"
        self.write("check.sh", f"case \"$*\" in *a.txt*) echo x >> {runs}; until [ -e {go} ]; do sleep 0.05; done;; esac\n{check}\n")
        self.git("add", ".")
        self.git("commit", "-qm", "slow check")
        self.task("add", "Change a", "Change the level")
        slot = self.begin(1, "w1")
        self.write("a.txt", "x\n", slot)
        run = self.background("done", "1", "x", cwd=slot, who="w1")
        self.until(runs.exists)
        return run, runs, go

    def test_content_lands_beside_a_long_check(self):
        run, runs, go = self.in_two_lines("true")
        with open(self.repo / ".git/agent/landing.lock", "w") as held:  # As if yet another task checks again.
            fcntl.flock(held, fcntl.LOCK_EX)
            slot = self.begin(2, "w2")
            self.write("content/level.txt", "new\n")
            self.assertIn("is on main", self.task("done", "2", "Level", "content/level.txt", cwd=slot, who="w2"))
        go.touch()
        said = run.communicate()[0]
        self.assertIn("is on main", said)
        self.assertEqual(runs.read_text(), "x\n")  # Not checked again.
        self.assertEqual((self.git("show", "main:a.txt"), self.git("show", "main:content/level.txt")), ("x\n", "new\n"))
        self.assertIn("not checked together", self.task("judge", who="j"))

    def test_other_code_or_a_new_check_is_checked_again(self):
        for name in ("b.txt", "check.sh"):
            with self.subTest(name):
                self.setUp()
                run, runs, go = self.in_two_lines("true")
                self.write(name, (self.repo / name).read_text() + "# more\n")
                self.git("commit", "-qam", "the user", who=None)
                go.touch()
                self.assertIn("is on main", run.communicate()[0])
                self.assertEqual(runs.read_text(), "x\nx\n")

    def test_content_is_checked_again_when_the_check_changes(self):
        runs = self.repo.parent / "runs"
        self.write("check.sh", f"case $PWD in */base) ;; *) echo x >> {runs}; [ $(wc -l < {runs}) -gt 1 ] || "
                               f"{{ echo '# stricter' >> {self.repo}/check.sh; AGENT_TASK=1 git -C {self.repo} commit -qam stricter; }};; esac\n")
        self.git("add", ".")
        self.git("commit", "-qm", "check")
        self.task("add", "Level")
        slot = self.begin()
        self.write("content/level.txt", "new\n")
        self.task("done", "1", "Level", "content/level.txt", cwd=slot, who="w1")
        self.assertEqual(runs.read_text(), "x\nx\n")

    def test_live_files_edited_during_the_check_are_checked_again(self):
        runs = self.repo.parent / "runs"
        self.write("check.sh", f"case $PWD in */base) ;; *) echo x >> {runs}; [ $(wc -l < {runs}) -gt 1 ] || "
                               f"{{ echo bug > {self.repo}/content/level.txt; AGENT_TASK=1 git -C {self.repo} commit -q --allow-empty -m other; }};; esac\n"
                               '! grep "error\\|bug" "$@" | sed "s/^/error: /" | grep .\n')
        self.git("add", ".")
        self.git("commit", "-qm", "check")
        self.task("add", "Level")
        slot = self.begin()
        self.write("content/level.txt", "new\n")
        self.task("done", "1", "Level", "content/level.txt", cwd=slot, who="w1", code=1)
        self.assertNotIn("content/level.txt", self.git("ls-tree", "-r", "--name-only", "main"))

    def test_much_to_judge_gets_a_second_judge(self):
        self.task("add", *(f"Change number {n}" for n in range(6)))
        self.book(lambda book: [each.update(state="judging", tries=[{"who": "w", "at": 1, "why": ""}]) for each in book["tasks"][:5]])
        self.assertIn("Send this to the judge you have, or to a new one", self.task())
        self.book(lambda book: book["tasks"][5].update(state="judging", tries=[{"who": "w", "at": 1, "why": ""}]))
        self.assertIn("Send this to two judges, the one you have and a new one", self.task())

    def test_work_in_both_lines_waits_for_both(self):
        self.task("add", "Both")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        self.write("content/level.txt", "new\n")
        for name in ("landing", "landing-live"):
            with open(self.repo / f".git/agent/{name}.lock", "w") as held:
                fcntl.flock(held, fcntl.LOCK_EX)
                run = self.background("done", "1", "x", "content/level.txt", cwd=slot, who="w1")
                with self.assertRaises(subprocess.TimeoutExpired):
                    run.communicate(timeout=6)
                run.terminate()
                run.communicate()
        self.assertIn("is on main", self.task("done", "1", "x", "content/level.txt", cwd=slot, who="w1"))

    # ---- found by the thirtieth review

    def test_a_check_that_writes_inside_a_submodule(self):
        self.with_submodule()
        self.config('check = "mkdir -p \'sub/new [1]\'; echo x > \'sub/new [1]/x\'; echo x > sub/y; echo more >> sub/f.txt; ! grep broken a.txt"\n')
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "broken\n", slot)
        self.assertIn("inside submodules are left out: sub/new [1]/x, sub/y", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.assertEqual((slot / "sub/f.txt").read_text(), "1\n")
        self.write("a.txt", "x\n", slot)
        said = self.task("done", "1", "x", cwd=slot, who="w1", code=1)
        self.assertIn("These changed while the check ran", said)
        self.assertIn("+more", (self.repo / ".git/agent/left-out/1/sub.patch").read_text())
        before = self.git("rev-parse", "main:sub")
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertEqual(self.git("rev-parse", "main:sub"), before)
        self.assertEqual(self.git("show", "main:a.txt").strip(), "x")
        self.assertEqual([each.name for each in slot.parent.iterdir() if "broken" in each.name], [])

    def test_seconds_are_no_count_of_failures(self):
        line = "1/1 Test #1: old ....***Failed    %s sec"
        self.assertEqual(self.reported(line % "1.10", line % "2.11"), [])

    def test_npm_only_passes_on_that_a_script_failed(self):
        # A line that only passes on that something failed is not shown as the news: the end of all the output is, instead.
        for line, passed_on in (("npm error Lifecycle script `fmt` failed with error:", True), ("npm error code 1", True), ("npm error command failed", True),
                                ("npm ERR! code ERESOLVE unable to resolve", False)):
            said = self.printed("", line)
            self.assertIn("works on main:\n" + ("  error: as before\n" if passed_on else "") + f"  {line}\nEverything: ", said)

    # ---- found by the thirty-first review

    def test_the_last_submodule_was_removed(self):
        self.with_submodule()
        self.git("rm", "-qf", "sub")
        self.git("commit", "-qm", "no sub")
        self.assertEqual((self.repo / ".gitmodules").read_text(), "")
        self.task("add", "Change a")
        self.finish()

    def test_a_check_that_writes_in_a_submodule_of_a_submodule(self):
        inner, leaf = self.with_submodule(), self.repo.parent / "leaf"
        self.git("clone", "-q", str(inner), str(leaf))
        self.git("submodule", "add", "-q", str(leaf), "leaf", cwd=inner)
        self.git("commit", "-qm", "leaf", cwd=inner)
        self.git("pull", "-q", cwd=self.repo / "sub")
        self.git("submodule", "update", "-q", "--init", cwd=self.repo / "sub")
        self.git("commit", "-qam", "newer sub")
        self.config('check = "echo x > sub/leaf/made"\n')
        self.task("add", "Change a")
        self.finish()
        slot = self.env_cache() / "1"
        self.assertTrue((slot / "sub/leaf/made").exists())
        self.assertEqual([each.name for each in slot.parent.iterdir() if "broken" in each.name], [])

    def test_a_check_that_makes_a_repository(self):
        self.config('check = "test -d deps/x || git init -q deps/x; touch deps/x/f"\n')
        self.task("add", "Change a")
        self.finish()
        slot = self.env_cache() / "1"
        self.assertEqual([each.name for each in slot.parent.iterdir() if "broken" in each.name], [])

    def test_a_picture_rewritten_in_a_submodule_comes_back(self):
        self.with_submodule()
        self.config("check = \"printf 'a\\\\000b' > sub/f.txt\"\n")
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        said = self.task("done", "1", "x", cwd=slot, who="w1", code=1)
        patch = self.repo / ".git/agent/left-out/1/sub.patch"
        self.assertIn(f"/sub apply {patch}", said)
        self.git("apply", str(patch), cwd=slot / "sub")
        self.assertEqual((slot / "sub/f.txt").read_bytes(), b"a\0b")

    def test_work_beside_what_a_proof_wrote_in_a_submodule(self):
        self.with_submodule()
        self.task("add", "Change sub")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        self.task("proof", "1", "mkdir -p sub/gen; echo x > sub/gen/log", cwd=slot, who="w1")
        self.task("proof", "1", cwd=slot, who="w1")
        self.write("sub/gen/mine.txt", "x\n", slot)
        self.assertEqual(self.git("status", "--porcelain", "-uall", cwd=slot / "sub").strip(), "?? gen/mine.txt")

    def test_a_half_done_merge_on_a_branch_of_the_worker(self):
        for number, leave in enumerate((("stuck", "too hard"), ("start",)), 1):
            self.task("add", f"Change {number}")
            slot = self.begin(number, f"w{number}")
            self.git("checkout", "-qb", f"mine{number}", cwd=slot)
            self.write("a.txt", f"agent {number}\n", slot)
            self.write(f"work{number}.txt", "x\n", slot)
            self.git("add", ".", cwd=slot)
            self.git("commit", "-qm", "my work", cwd=slot)
            self.write("a.txt", f"user {number}\n")
            self.git("commit", "-qam", "mine")
            self.git("merge", "-q", "main", cwd=slot, code=1)
            self.task(leave[0], str(number), *leave[1:], cwd=slot, who=f"w{number}")
            self.git("cat-file", "-e", f"agent-work/{number}:work{number}.txt")

    # ---- found by the thirty-second review

    def test_a_submodule_patch_whatever_the_user_set_for_diffs(self):
        self.with_submodule()
        self.git("config", "--global", "diff.noprefix", "true")
        self.git("config", "--global", "diff.external", "true")
        self.config('check = "echo more >> sub/f.txt"\n')
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1", code=1)
        self.git("apply", "--check", str(self.repo / ".git/agent/left-out/1/sub.patch"), cwd=slot / "sub")
        self.assertIn("Not on main", self.task("done", "1", "x", cwd=slot, who="w1"))
        self.assertIn("wrote them: sub.", self.task("judge", who="j"))

    def test_finished_work_that_git_refused(self):
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "agent\n", slot)
        self.git("update-index", "--assume-unchanged", "a.txt")
        self.write("a.txt", "user\n")
        self.assertIn("Git refuses", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.task("tell", "1", "I cleared it up")
        self.assertNotIn("Choose a command", self.task("start", "1", who="w2"))

    def test_a_picture_changed_in_place(self):
        self.write("icon.svg", "<svg>red</svg>\n")
        self.git("add", ".")
        self.git("commit", "-qm", "icon")
        self.task("add", "Make the icon blue")
        slot = self.begin()
        os.utime(slot / "icon.svg", (time.time() - 60,) * 2)  # As in real work: not written the moment before the proof.
        self.task("proof", "1", "echo icon.svg", cwd=slot, who="w1")
        self.write("icon.svg", "<svg>blue</svg>\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertIn("No picture shows how it was before", self.task("judge", who="j"))

    # ---- found by the thirty-fourth review

    def test_a_draft_between_two_rounds_is_a_commit_of_its_own(self):
        self.task("add", "Level")
        self.begin()
        self.book(lambda book: book["tasks"][0]["tries"][0].update(at=time.time() - 5))
        self.write("content/x.txt", "one\n")
        self.task("done", "1", "one", "content/x.txt", who="w1")
        self.write("content/x.txt", "one\ndraft\n")
        self.task("tell", "1", "still wrong")
        self.begin(1, "w2")
        self.write("content/x.txt", "one\ndraft\ntwo\n")
        self.task("done", "1", "two", "content/x.txt", who="w2")
        self.assertIn("Unsaved edits from before task 1", self.git("log", "--format=%s"))
        self.assertEqual(self.git("show", "--format=", "--numstat"), "1\t0\tcontent/x.txt\n")

    def test_new_words_for_finished_work_are_marked(self):
        for open_again in (False, True):
            number = 1 + open_again
            self.task("add", f"Make {number} blue")
            slot = self.begin(number, f"w{number}")
            self.write("a.txt", f"blue {number}\n", slot)
            self.write("a.txt", "typing\n")
            self.task("done", str(number), "blue", cwd=slot, who=f"w{number}", code=1)
            self.git("checkout", "--", "a.txt")
            if open_again:
                self.task()
            self.task("tell", str(number), "also green")
            said = self.task("start", str(number), who=f"v{number}")
            self.assertIn(f"But since then the user said this, so do it first, in {slot}:\n  also green\n", said)
            self.assertIn(f"+blue {number}", self.git("diff", "main...", cwd=slot))

    # ---- found by the thirty-fifth review

    def test_words_said_while_the_work_is_put_aside(self):
        self.config(f'check = "cd {self.repo}; env -u T3CODE_THREAD_ID {AGENT} task tell 1 \'also green\'; ./missing"\ndirect = ["content/"]\n')
        self.task("add", "Make it blue")
        slot = self.begin()
        self.write("content/x.txt", "blue\n")
        self.task("done", "1", "blue", "content/x.txt", cwd=slot, who="w1", code=1)
        self.config('check = "true"\ndirect = ["content/"]\n')
        self.book(lambda book: next(each for each in book["tasks"] if each["id"] == 2).update(state="accepted"))
        said = self.task("start", "1", who="w2")
        self.assertRegex(said, r"But since then the user said this, so do it first, in .*:\n  also green")
        self.assertIn(f"and {self.repo / 'content/x.txt'}", said)

    # ---- found by the thirty-sixth review

    def test_new_words_are_new_until_they_are_done(self):
        self.task("add", "Make it blue")
        slot = self.begin()
        self.write("a.txt", "blue\n", slot)
        self.write("a.txt", "typing\n")
        self.task("done", "1", "blue", cwd=slot, who="w1", code=1)
        self.task("tell", "1", "add 5 more")
        self.assertIn("do it first", self.task("start", "1", who="w2"))
        self.task("tell", "1", "and red")
        self.assertIn(":\n  add 5 more\n  and red\n", self.task(cwd=slot, who="w2"))
        self.task("done", "1", cwd=slot, who="w2", code=1)
        self.git("checkout", "--", "a.txt")
        self.task()
        said = self.task("start", "1", who="w3")
        self.assertIn("The work is finished", said)
        self.assertNotIn("do it first", said)

    def test_a_submodule_that_only_a_worker_fetched(self):
        self.with_submodule()
        self.git("submodule", "deinit", "-q", "-f", "sub")
        self.task("add", "Upgrade sub")
        self.task("add", "Change a")
        slot = self.begin()
        self.git("submodule", "update", "-q", "--init", cwd=slot)
        self.write("f.txt", "half\n", slot / "sub")
        self.git("commit", "-qam", "half", cwd=slot / "sub")
        self.git("push", "-q", "origin", "HEAD:refs/heads/wip", cwd=slot / "sub")
        self.task("stuck", "1", "too hard", cwd=slot, who="w1")
        slot = self.begin(2, "w2")
        self.write("a.txt", "x\n", slot)
        self.task("done", "2", "x", cwd=slot, who="w2")
        self.assertEqual(self.git("show", "--format=", "--name-only").split(), ["a.txt"])

    def test_make_does_not_hide_what_failed(self):
        self.write("Makefile", "test:\n\t@! grep -n bug a.txt\n")
        self.git("add", ".")
        self.config('check = "make test"\n')
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "a bug\n", slot)
        self.assertIn("1:a bug", self.task("done", "1", "x", cwd=slot, who="w1", code=1))

    def test_names_of_tests_are_no_problems(self):
        self.assertEqual(self.reported("", "# Subtest: returns an error\ntest_returns_error (test_a.T.test_returns_error)"), [])


if __name__ == "__main__":
    unittest.main()
