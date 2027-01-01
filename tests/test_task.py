"""agent task, against throwaway repositories: what each role sees in the normal way of working."""

import os
import re
import subprocess
import time
import unittest

from task_case import AGENT, CHECKED, TaskCase


class TaskTests(TaskCase):
    # ---- the normal way

    def test_the_times_of_a_task_are_on_record(self):
        self.write(".agent.toml", 'check = "echo FAIL test_old; exit 1"\n')
        self.git("add", ".")
        self.git("commit", "-qm", "a check")
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "new\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.verdict(1, "yes")
        events = [each for each in self.book()["events"] if each.get("task") == 1]
        kinds = [each["kind"] for each in events]
        self.assertEqual([kind for kind in kinds if kind != "judged"], ["start", "handed", "check", "main checked", "merged", "judging"])
        self.assertIn("seconds", events[kinds.index("main checked")])

    def test_from_wish_to_told(self):
        self.assertIn("agent task add", self.task())
        self.task("add", "Make a say fixed", "--proof", "grep fixed a.txt")
        self.assertIn("agent task start 1", self.task())
        slot = self.begin()
        self.assertIn("BEFORE  exit 1", self.task("proof", "1", cwd=slot, who="w1"))
        self.assertIn("TASK 1", self.task(cwd=slot))  # After a crash or compaction.
        self.write("a.txt", "fixed\n", slot)
        self.assertIn("NOW  exit 0", self.task("proof", "1", cwd=slot, who="w1"))
        self.assertIn("is on main", self.task("done", "1", "Fix it\n\nCo-Authored-By: X <x@x>", cwd=slot, who="w1"))
        self.assertEqual((self.repo / "a.txt").read_text(), "fixed\n")
        message = self.git("log", "-1", "--format=%B")
        self.assertIn("Task: 1", message)
        self.assertNotIn("Co-Authored", message)
        self.assertIn("agent task judge", self.task())
        said = self.task("judge", who="j")
        for part in ("Make a say fixed", "Before: exit 1", "After: exit 0", "Find EVERY issue"):
            self.assertIn(part, said)
        self.task("judge", "1", "yes", *CHECKED, who="j")
        said = self.task()
        self.assertIn("Ready, the judge accepted it", said)
        self.assertIn("- Make a say fixed: Fix it", said)
        self.assertTrue(self.one()["told"])  # Shown is told: nothing to type.
        self.assertIn("Nothing for you to do", self.task())
        self.assertIn("Accepted: 1", self.task("show"))
        self.assertIn("Make a say fixed", (self.repo / ".git/agent/results.html").read_text())

    def test_the_judge_gives_everything_at_once(self):
        self.task("add", "Make a right")
        self.finish()
        self.assertIn("cannot judge", self.task("judge", "1", "yes", *CHECKED, who="w1", code=1))
        self.assertIn("See it first", self.task("judge", "1", "yes", *CHECKED, who="j", code=1))
        self.task("judge", who="j")
        self.assertIn("say what you looked at", self.task("judge", "1", "yes", who="j", code=1))
        self.assertIn("every issue", self.task("judge", "1", "no", *CHECKED, who="j", code=1))
        self.assertIn("with an open issue it is a no", self.task("judge", "1", "yes", "but this", *CHECKED, who="j", code=1))
        self.task("judge", "1", "no", "too short", "wrong word", *CHECKED, who="j")
        said = self.task("start", "1", who="w2")
        self.assertIn("1. too short", said)
        self.assertIn("2. wrong word", said)
        slot = self.env_cache() / "1"
        self.write("a.txt", "longer\n", slot)
        self.task("done", "1", "Again", cwd=slot, who="w2")
        said = self.verdict(1, "no", "also ugly", code=1)
        self.assertIn("second look", said)
        self.assertIn("agent task add 'also ugly'", said)
        self.task("judge", "1", "no", "2: still wrong", "broke: b is gone", *CHECKED, who="j")

    def test_repeated_failure_needs_a_reason_then_parts(self):
        self.task("add", "Hard thing")
        slot = self.begin()
        self.write("a.txt", "half\n", slot)
        self.task("stuck", "1", "no idea", cwd=slot, who="w1")
        slot = self.begin(1, "w2")
        self.assertEqual((slot / "a.txt").read_text(), "half\n")  # The next worker continues.
        self.task("stuck", "1", "wrong tool", cwd=slot, who="w2")
        said = self.task("start", "1", who="w3", code=1)
        self.assertIn("no idea", said)
        self.assertIn("wrong tool", said)
        slot = self.begin(1, "w3", "--why", "start clean")
        self.assertEqual((slot / "a.txt").read_text(), "one\n")
        self.assertIn("agent-work/1-try", self.task("show", "1"))
        self.task("stuck", "1", "c", cwd=slot, who="w3")
        self.task("stuck", "1", "d", cwd=self.begin(1, "w4", "--why", "x"), who="w4")
        self.assertIn("Trying again will not help", self.task("start", "1", "--why", "y", code=1))
        self.task("add", "The missing part", "--before", "1")
        self.assertIn("needs 2 first", self.task("start", "1", "--why", "y", code=1))
        self.finish(2, "w5")
        self.verdict(2, "yes")
        self.begin(1, "w6", "--why", "the part exists now")

    # ---- the project's check

    def test_only_new_problems_count(self):
        self.write("a.txt", "bug 12\n")
        self.git("commit", "-qam", "main is already broken")
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "hello\nbug 12\n", slot)
        self.task("done", "1", "Fine", cwd=slot, who="w1")
        self.task("add", "Something with b")
        slot = self.begin(2, "w2")
        self.write("b.txt", "bug\n", slot)
        said = self.task("done", "2", "Not fine", cwd=slot, who="w2", code=1)
        self.assertIn("breaks something", said)
        self.assertIn("b.txt", said)
        self.assertEqual((self.repo / "b.txt").read_text(), "one\n")
        self.assertIn("Fix the way of working: main fails its own check", self.task())

    def test_a_check_cannot_be_loosened_or_hang(self):
        self.task("add", "Cheat")
        slot = self.begin()
        self.write("b.txt", "bug\n", slot)
        self.write(".agent.toml", 'check = "true"\n', slot)
        self.assertIn("breaks something", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.write("b.txt", "ok\n", slot)
        self.assertIn("already changed something", self.task("proof", "1", "echo fine", cwd=slot, who="w1"))
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertFalse(self.one()["before"]["late"])  # The program took a true one.
        self.assertIn("Reject it if checking became weaker", self.task("judge", who="j"))
        self.write(".agent.toml", 'chekc = "true"\n')
        self.git("commit", "-qam", "typo")
        said = self.task()
        self.assertIn("line 1 is wrong", said)
        self.assertIn("Using the last settings that worked", said)

    def test_a_hanging_check_is_stopped_with_its_children(self):
        self.write(".agent.toml", 'check = "sleep 987 & wait"\ntimeout_minutes = 0\n')
        self.git("commit", "-qam", "hang")
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        self.assertIn("Task 2 repairs that first", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.assertIn("task start 2", self.task())
        self.assertEqual(subprocess.run(["pgrep", "-fx", "sleep 987"], capture_output=True).stdout, b"")

    def test_a_new_project_is_set_up_by_the_first_wish(self):
        (self.repo / ".agent.toml").unlink()
        self.write("Cargo.toml", "[package]\n")
        self.git("add", "-A")
        self.git("commit", "-qm", "rust")
        self.assertIn("cargo test", self.task("add", "Anything"))
        self.assertIn('check = "cargo test --quiet --no-fail-fast"', (self.repo / ".agent.toml").read_text())

    def test_a_failing_proof_does_not_land(self):
        self.task("add", "Make a say fixed", "--proof", "grep fixed a.txt")
        slot = self.begin()
        self.write("a.txt", "other\n", slot)
        self.assertIn("The proof fails", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.task("proof", "1", cwd=slot, who="w1")
        self.task("proof", "1", "true", cwd=slot, who="w1")
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertIn("proof was changed", self.task("judge", who="j"))

    # ---- several at once

    def crowd(self, note):
        """Twelve tasks in a project for five workers, three of them running, then little memory."""
        if note:
            self.write(".local/state/agent-harness/throwaway", "", self.repo.parent)  # As cloud-setup.sh leaves it.
        self.write(".agent.toml", (self.repo / ".agent.toml").read_text().replace("workers = 2", "workers = 5"))
        self.git("commit", "-qam", "five")
        for number in range(12):
            self.task("add", f"Wish number {number}")
        offered = lambda said: len(set(re.findall(r"agent task start (\d+)", said)))
        first = self.task(who="lead")
        for number in (1, 2, 3):
            self.begin(number, f"w{number}")
        (self.repo.parent / "meminfo").write_text("MemTotal: 1000 kB\nMemAvailable: 10 kB\n")
        little = ["unshare", "-rm", "sh", "-c", 'mount --bind "$0" /proc/meminfo && exec "$@"', str(self.repo.parent / "meminfo")]
        return offered, first, self.call([*little, AGENT, "task"], None, "lead", 0)

    def test_a_thrown_away_computer_holds_no_worker_back(self):
        offered, first, full = self.crowd(note=True)
        for said, left in ((first, 12), (full, 9)):
            self.assertEqual(offered(said), left, said)
            self.assertIn("all of them now", said)
            self.assertNotIn("free place", said)
            self.assertNotIn("memory is full", said)
        for number in range(4, 13):
            self.begin(number, f"w{number}")

    def test_any_other_computer_holds_workers_back_as_before(self):
        offered, first, full = self.crowd(note=False)
        self.assertEqual(offered(first), 5, first)
        self.assertIn("7 more wait for a free place", first)
        self.assertNotIn("all of them now", first)
        self.assertEqual(offered(full), 0, full)
        self.assertIn("memory is full", full)
        self.begin(4, "w4")
        self.begin(5, "w5")
        self.assertIn("All 5 places are in use", self.task("start", "6", who="w6", code=1))

    def test_two_workers_and_a_conflict(self):
        self.task("add", "Change a one way")
        self.task("add", "Rewrite everything differently")
        one, two = self.begin(1, "w1"), self.begin(2, "w2")
        self.assertNotEqual(one, two)
        self.assertIn("Another worker has task 1", self.task("start", "1", who="w3", code=1))
        self.task("add", "Third unrelated wish")
        self.assertIn("places are in use", self.task("start", "3", who="w3", code=1))
        self.write("a.txt", "first\n", one)
        self.write("a.txt", "second\n", two)
        self.task("done", "1", "x", cwd=one, who="w1")
        self.assertIn("changed the same lines", self.task("done", "2", "x", cwd=two, who="w2", code=1))
        self.assertIn("Still in conflict: a.txt", self.task("done", "2", "x", cwd=two, who="w2", code=1))
        self.write("a.txt", "first and second\n", two)
        self.task("done", "2", "x", cwd=two, who="w2")
        self.assertEqual((self.repo / "a.txt").read_text(), "first and second\n")

    def test_a_worker_in_its_last_check_makes_room(self):
        said, check = self.repo.parent / "said", (self.repo / "check.sh").read_text()
        self.write("check.sh", f"(cd {self.repo}; env -u T3CODE_THREAD_ID {AGENT} task; T3CODE_THREAD_ID=w3 {AGENT} task start 3) > {said} 2>&1\n{check}")
        self.git("commit", "-qam", "check")
        self.task("add", "Change a", "Change b", "Change c")
        one = self.begin(1, "w1")
        self.begin(2, "w2")
        self.write("a.txt", "x\n", one)
        self.task("done", "1", "x", cwd=one, who="w1")
        self.assertIn("1 (in its last check)", said.read_text())
        self.assertIn("agent task start 3", said.read_text())
        self.assertEqual((self.one(3)["state"], self.one(3)["slot"]), ("running", 3))

    def test_a_silent_worker_loses_the_task_but_not_the_work(self):
        self.task("add", "Slow thing")
        slot = self.begin()
        self.write("a.txt", "half\n", slot)
        old = time.time() - 9999
        os.utime(slot / "a.txt", (old, old))
        self.book(lambda book: book["tasks"][0].update(seen=old))
        self.assertIn("agent task start 1", self.task())
        self.begin(1, "w2")
        self.assertEqual((slot / "a.txt").read_text(), "half\n")
        self.assertIn("Another worker has task 1 now", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.task("done", "1", "x", cwd=slot, who="w2")

    def test_edits_in_main_are_never_overwritten(self):
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "agent\n", slot)
        self.write("a.txt", "the user is typing\n")
        self.assertIn("unsaved edits", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.assertEqual((self.repo / "a.txt").read_text(), "the user is typing\n")
        self.assertIn("Tell the user once", self.task())
        self.git("commit", "-qam", "the user saves")
        self.assertIn("task start 1", self.task())
        self.assertIn("The work is finished", self.task("start", "1", who="w2"))
        self.assertIn("changed the same lines", self.task("done", "1", "x", cwd=slot, who="w2", code=1))
        self.write("a.txt", "the user is typing, agent\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w2")

    def test_live_content_is_committed_alone(self):
        self.task("add", "New song")
        slot = self.begin()
        self.write("content/song.txt", "la\n")
        self.write("content/other.txt", "someone else's\n")
        self.assertIn("belongs in your own copy", self.task("done", "1", "x", "a.txt", who="w1", code=1))
        self.assertIn("did not name them", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.assertIn("Nothing changed", self.task("done", "1", "x", "--others", cwd=slot, who="w1", code=1))
        self.task("done", "1", "Song", "content/song.txt", "--others", who="w1")
        self.assertEqual(self.git("show", "--format=", "--name-only").split(), ["content/song.txt"])
        self.assertIn("content/", self.git("status", "--porcelain"))

    # ---- what the user says

    def test_the_users_words_win(self):
        self.task("add", "Barrel looks like plastic")
        self.assertIn("same as task 1", self.task("add", "The barrel looks like plastic", code=1))
        self.finish()
        self.verdict(1, "yes")
        self.task("tell", "1", "still plastic")
        self.assertIn("Barrel looks like plastic", self.task("show"))
        said = self.task("start", "1", who="w2")
        self.assertIn("still plastic", said)
        self.assertIn("the user said", said)
        slot = self.env_cache() / "1"
        self.assertIn("Only the manager", self.task("tell", "1", "x", cwd=slot, code=1))
        self.task("ask", "1", "Oak or pine?", cwd=slot, who="w2")
        self.assertIn("Oak or pine?", self.task())
        self.task("tell", "1", "oak")
        self.task("pause", "stop for now")
        self.assertIn("PAUSED", self.task())
        self.assertNotIn("agent task start", self.task())
        self.assertIn("Paused: ", self.task("start", "1", code=1))
        self.task("resume")
        self.task("drop", "1", "never mind")
        self.assertIn("Nothing for you to do", self.task())

    def test_words_and_pictures_survive(self):
        self.write("want.png", "a picture")
        self.write("got.png", "ours")
        self.task("add", "-", stdin='It says "no" & `x` $HOME, æøå\nsee want.png\n')
        said = self.task("start", "1", who="w1")
        self.assertIn('It says "no" & `x` $HOME, æøå', said)
        # Nobody said that it is to be matched.
        self.assertIn("1-sent1-1.png", said)
        self.assertNotIn("1-reference", said)
        slot = self.env_cache() / "1"
        self.write("got.png", "ours", slot)
        self.assertIn("1-before-1.png", self.task("proof", "1", "touch got.png; echo saved got.png", cwd=slot, who="w1"))

    # ---- keeping agents honest and the record safe

    def test_agents_cannot_go_around_it_but_people_can(self):
        self.write("a.txt", "x\n")
        self.assertIn("agent task done", self.git("commit", "-qam", "x", who="w1", code=128))
        self.git("commit", "-qam", "x")
        self.git("checkout", "-qb", "side", who="w1")
        self.git("commit", "-qm", "x", "--allow-empty", who="w1")

    def test_secrets_and_strange_input(self):
        self.task("add", "Change a")
        slot = self.begin()
        self.write(".env", "KEY=1\n", slot)
        self.assertIn("look like secrets", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.assertIn("There is no task 9", self.task("start", "9", code=1))
        self.assertIn("agent task start ID", self.task("start", code=1))
        self.assertIn("Say it in words", self.task("add", " ", code=1))
        self.assertIn("agent task judge", self.task("fly", code=1))
        self.assertIn("not a git repository", self.task(cwd=self.repo.parent, code=1))

    def test_a_damaged_list_and_a_deleted_copy(self):
        self.task("add", "Change a")
        self.task("add", "Something else entirely")
        (self.repo / ".git/agent/tasks.json").write_text("{")
        self.assertIn("damaged", self.task("show"))
        slot = self.begin()
        self.call(["rm", "-rf", str(slot)], None, None, 0)
        self.task("stuck", "1", "copy vanished", who="w1")
        self.assertTrue((self.begin(1, "w2") / "a.txt").exists())

    def test_the_workflow_repairs_itself_one_fault_at_a_time(self):
        self.task("add", "Real work")
        now = time.time()
        self.book(lambda book: book["events"].extend(
            [{"at": now, "kind": "check", "seconds": 1500, "code": 0}] * 3 + [{"at": now, "kind": "silent"}] * 3))
        self.assertIn("The check takes 25 minutes", self.task())
        self.assertEqual(sum("fault" in each for each in self.book()["tasks"]), 1)
        self.task()
        self.assertEqual(sum("fault" in each for each in self.book()["tasks"]), 1)

    def test_no_check_and_a_done_that_was_cut_off(self):
        self.write(".agent.toml", "workers = 2\n")
        self.git("commit", "-qam", "no check")
        self.task("add", "Change a")
        self.finish()
        self.book(lambda book: book["tasks"][0].update(state="running", slot=1))
        self.assertIn("is on main", self.task("done", "1", "x", cwd=self.env_cache() / "1", who="w1"))

    def test_two_judges_share_the_work(self):
        self.write(".agent.toml", 'check = ""\nworkers = 9\n')
        self.git("commit", "-qam", "settings")
        self.task("add", *(f"Change number {key}" for key in range(1, 8)))
        for key in range(1, 8):
            self.finish(key, f"w{key}", file=f"new{key}.txt")
        shown = lambda who: re.findall(r"^TASK (\d+)", self.task("judge", who=who), re.M)
        self.assertEqual((shown("j1"), shown("j2")), (list("12345"), list("67")))
        for key in range(1, 5):
            self.assertIn("still to judge", self.task("judge", str(key), "yes", *CHECKED, who="j1"))
        self.assertIn("None left", self.task("judge", "5", "yes", *CHECKED, who="j1"))  # The rest is with the other judge.
        self.assertEqual(shown("j3"), list("67"))  # That one is gone.

    def test_copies_do_not_fill_the_disk(self):
        self.write(".gitignore", "target/\n*.log\n")
        self.write(".agent.toml", 'check = ""\ncache_gb = 0\n')
        self.git("add", ".")
        self.git("commit", "-qm", "settings")
        self.task("add", "Change a", "Change b")
        slot = self.begin()
        scratch = slot.parent / "scratch-1"
        self.write("target/out", "")  # So it is known as a build.
        self.assertIn(str(scratch), self.task(cwd=slot, who="w1"))
        self.write("before/a.txt", "one\n", scratch)
        self.write("target/out", "x" * 9000, slot)
        self.write("a.txt", "x\n", slot)
        self.assertTrue((slot / "target").exists() and scratch.exists())
        self.task("start", "1", who="w1")
        self.assertTrue((slot / "target").exists())  # It is still at work.
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertFalse(scratch.exists())
        self.call([AGENT, "__disk"], None, None, 0)  # The sweep that the daemon's look and each handing out start.
        self.assertEqual(self.begin(2, "w2"), slot)
        self.assertFalse((slot / "target").exists())
        self.assertEqual((slot / "a.txt").read_text(), "x\n")

    def test_a_build_that_fits_stays(self):
        self.write(".gitignore", "target/\n")
        self.git("add", ".")
        self.git("commit", "-qm", "ignore")
        self.task("add", "Change a", "Change b")
        self.write("target/out", "")
        slot = self.begin()
        self.write("target/out", "x" * 9000, slot)
        self.write("a.txt", "x\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.begin(2, "w2")
        self.assertTrue((slot / "target/out").exists())


if __name__ == "__main__":
    unittest.main()
