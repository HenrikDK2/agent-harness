"""A list of faults in one fix task: each is judged and landed by itself, and a judge cannot widen or invent issues."""
import unittest

from task_case import CHECKED, TaskCase

# Each fault is a file that says bad on main; its proof succeeds once it says good.
def shows(name):
    return f'test "$(cat {name})" = good'


class Faults(TaskCase):
    def setUp(self):
        super().setUp()
        for name in ("f1", "f2", "f3", "lines"):
            self.write(name, "bad\n" if name != "lines" else "bad\nbad\n")
        self.git("add", ".")
        self.git("commit", "-qm", "three faults")

    def add(self, words="Repair the three things in the list"):
        self.task("add", words, "--as", "fix")

    def commit(self, slot, message, proof, **files):
        for name, text in files.items():
            self.write(name, text + "\n", slot)
        self.git("add", "-A", cwd=slot)
        self.git("commit", "-qm", message, *(("-m", f"proof: {proof}") if proof else ()), cwd=slot)

    def hand_in(self, slot, who="w1", code=0):
        return self.task("done", "1", "Repaired them", cwd=slot, who=who, code=code)

    def three(self):
        slot = self.begin(1, "w1")
        for number in (1, 2, 3):
            self.commit(slot, f"fault {number}: it is bad", shows(f"f{number}"), **{f"f{number}": "good"})
        # The task's own proof covers all three, and is not asked of the two that land.
        self.task("proof", "1", " && ".join(shows(f"f{number}") for number in (1, 2, 3)), cwd=slot, who="w1")
        self.hand_in(slot)

    def settled(self):
        self.until(lambda: self.one()["state"] not in ("queued", "building"))
        return self.one()

    def main(self, *names):
        return [(self.repo / name).read_text().strip() for name in names or ("f1", "f2", "f3")]

    def test_the_proven_faults_land_and_the_rest_stays_in_the_task(self):
        self.add()
        self.three()
        self.assertIn("committed as: 1, 2, 3", self.task("judge", who="j"))
        self.assertIn("its fault's number", self.task("judge", "1", "no", "still bad at the edge", *CHECKED, who="j", code=1))
        self.verdict(1, "no", "3: still bad at the edge")
        task = self.settled()
        self.assertEqual(["good", "good", "bad"], self.main())
        self.assertEqual(("open", [1, 2], [["3: still bad at the edge"]]), (task["state"], task["fixed"], task["issues"]))
        said = self.task("start", "1", who="w2")
        for wanted in ("Faults 1, 2 of this task are on main", "  3: still bad at the edge", "agent-work/1-try"):
            self.assertIn(wanted, said)
        slot = self.env_cache() / str(self.one()["slot"])
        # On a second look only its fault's number counts, and an unnamed commit is refused.
        self.commit(slot, "tidy", "", f3="good")
        self.assertIn("does not say its fault and proof", self.hand_in(slot, "w2", code=1))
        self.git("commit", "--amend", "-qm", "fault 3: at the edge", "-m", f"proof: {shows('f3')}", cwd=slot)
        self.hand_in(slot, "w2")
        self.assertIn("This is a second look", self.verdict(1, "no", "2: again", code=1, who="k"))
        self.verdict(1, "yes", who="k")
        self.assertEqual("accepted", self.settled()["state"])
        self.assertEqual(["good", "good", "good"], self.main())

    def test_a_landed_part_starts_the_count_of_noes_anew(self):
        self.add()
        slot = self.begin(1, "w1")
        for number in (1, 2, 3):
            self.commit(slot, f"fault {number}: it is bad", shows(f"f{number}"), **{f"f{number}": "good"})
        self.hand_in(slot)
        # Two noes before this one: one more, with nothing landed since, would stop the task.
        noes = [{"at": 1, "who": "w0", "failed": "the judge said: not yet"} for _ in range(2)]
        self.book(lambda book: book["tasks"][0]["tries"].__setitem__(slice(0, 0), noes))
        self.verdict(1, "no", "3: still bad at the edge")
        self.assertEqual([1, 2], self.settled()["fixed"])
        slot = self.begin(1, "w2", "--why", "only the third is left")
        self.commit(slot, "fault 3: at the edge", shows("f3"), f3="good")
        self.hand_in(slot, "w2")
        self.verdict(1, "no", "3: normal use: the other edge $ grep -qx better f3", who="k")
        self.task("start", "1", "--why", "the other edge", who="w3")

    def test_the_next_worker_can_take_over_what_stayed(self):
        self.add()
        slot = self.begin(1, "w1")
        self.commit(slot, "fault 1+2: one cause", shows("f1"), f1="good", f2="good")
        self.commit(slot, "fault 3: the first line", "grep -qx good lines", lines="good\nbad")
        # Stands on the commit before: it passes, but cannot land without it.
        self.commit(slot, "fault 4: the line, further", "grep -qx better lines", lines="better\nbad")
        made = self.git("log", "--reverse", "--format=%H", "-2", cwd=slot).split()
        self.hand_in(slot)
        self.verdict(1, "no", "3: not right")
        self.assertEqual([1, 2], self.settled()["fixed"])
        said = self.task("start", "1", who="w2")
        line = next(line for line in said.splitlines() if "git cherry-pick" in line)
        self.assertIn("What was made for faults 3, 4 so far", line)
        picks = line.split("git cherry-pick ")[1].split()
        self.assertEqual([commit[:12] for commit in made], picks)
        slot = self.env_cache() / str(self.one()["slot"])
        self.git("cherry-pick", *picks, cwd=slot)
        self.assertEqual("better\nbad\n", (slot / "lines").read_text())
        self.hand_in(slot, "w2")
        self.assertIn("A judge passed 4 already", self.task("judge", who="k"))

    def test_faults_that_cannot_be_separated_land_together(self):
        self.add()
        slot = self.begin(1, "w1")
        self.commit(slot, "fault 1+2: one cause", shows("f1"), f1="good", f2="good")
        self.commit(slot, "fault 3: the first line", "grep -qx good lines", lines="good\nbad")
        # Stands on the commit before: the same line again.
        self.commit(slot, "fault 4: the line, further", "grep -qx better lines", lines="better\nbad")
        self.hand_in(slot)
        self.verdict(1, "no", "2: half done", "3: not right")
        task = self.settled()
        # 2 takes 1 with it; 4 cannot go on without 3: nothing holds, and nothing lands.
        self.assertEqual(["bad", "bad", "bad"], self.main())
        self.assertEqual("open", task["state"])
        self.assertIn("No fault that passed holds alone", task["tries"][-1]["failed"])

    def test_an_uncommitted_change_is_refused_and_a_proof_that_shows_nothing_stays(self):
        self.add()
        slot = self.begin(1, "w1")
        self.commit(slot, "fault 1: it is bad", shows("f1"), f1="good")
        self.commit(slot, "fault 2: shows nothing", "true", f2="good")
        self.write("f3", "good\n", slot)
        self.assertIn("in no commit yet: f3", self.hand_in(slot, code=1))
        self.commit(slot, "fault 3: it is bad", shows("f3"))
        self.hand_in(slot)
        self.verdict(1, "no", "3: wrong")
        self.settled()
        self.assertEqual(["good", "bad", "bad"], self.main())

    def test_what_breaks_the_check_alone_does_not_reach_main(self):
        self.add()
        slot = self.begin(1, "w1")
        # The first leaves a problem that only the second takes away.
        self.commit(slot, "fault 1: it is bad", shows("f1"), f1="good", extra="bug")
        self.commit(slot, "fault 2: it is bad", shows("f2"), f2="good", extra="fine")
        self.hand_in(slot)
        self.verdict(1, "no", "2: wrong")
        task = self.settled()
        self.assertEqual(["bad", "bad", "bad"], self.main())
        self.assertEqual(("open", False), (task["state"], task["passed"]))
        self.assertIn("breaks something", task["sent_back"])
        # The next worker has all of the work again.
        self.assertEqual("good\n", self.git("show", "agent-work/1:f2"))

    def one_fault(self):
        self.add("The button does nothing when it is pressed")
        slot = self.begin(1, "w1")
        self.write("button", "x\n", slot)
        self.hand_in(slot)
        self.verdict(1, "no", "no button $ test -f absent")
        slot = self.begin(1, "w2")
        self.write("absent", "x\n", slot)
        self.hand_in(slot, "w2")

    def test_a_case_that_works_is_closed_and_a_rarer_one_is_its_own_task(self):
        self.one_fault()
        said = self.verdict(1, "no", "1: not under a floating layer $ test -f layer", code=1, who="k")
        for wanted in ("works now (`test -f absent` succeeds)", "agent task add 'not under a floating layer $ test -f layer' --as fix"):
            self.assertIn(wanted, said)
        # Normal use meets it, and a command shows it failing.
        self.assertIn("works now", self.verdict(1, "no", "1: normal use: the second button $ true", code=1, who="k"))
        self.verdict(1, "no", "1: normal use: the second button $ test -f second", who="k")
        self.assertEqual("open", self.one()["state"])
        self.assertIn("test -f second", self.one()["issues"][-1][0])

    def test_broke_counts_only_for_what_worked_before(self):
        self.add("The button does nothing when it is pressed")
        slot = self.begin(1, "w1")
        self.write("a.txt", "two\n", slot)
        self.hand_in(slot)
        self.task("judge", who="j")
        no = ("judge", "1", "no")
        self.assertIn("only for what worked before", self.task(*no, "broke: no research was supplied", *CHECKED, who="j", code=1))
        self.assertIn("fails on main too", self.task(*no, "broke: the list is gone $ test -f nowhere", *CHECKED, who="j", code=1))
        self.assertIn("shows no damage", self.task(*no, "broke: the old file is gone $ test -f b.txt", *CHECKED, who="j", code=1))
        self.task(*no, "broke: a.txt said one, now it does not $ grep -qx one a.txt", *CHECKED, who="j")
        self.assertEqual("open", self.one()["state"])

    def test_slow_or_look_work_filed_as_fix_is_refused_once(self):
        for words, wanted in (("Loading the list is slow", "--as speed"), ("Make the hill look like a photo", "--as art")):
            self.assertIn(wanted, self.task("add", words, "--as", "fix", code=1))
            self.assertIn("Added task", self.task("add", words, "--as", "fix"))

    def test_a_trade_ends_in_one_question(self):
        self.add("Light leaks through the wall")
        slot = self.begin(1, "w1")
        self.write("a.txt", "two\n", slot)
        self.hand_in(slot)
        self.task("judge", who="j")
        self.assertIn("each with its price", self.task("judge", "1", "no", "trade: less light | faster", *CHECKED, who="j", code=1))
        self.task("judge", "1", "no", "trade: less light leaks, 4 ms a frame | 1 ms a frame, leaks in 2 corners | recommend: the first, as walls matter", *CHECKED, who="j")
        task = self.one()
        self.assertEqual(("asking", "wish"), (task["state"], task["only"]))
        self.assertIn("(1) less light leaks, 4 ms a frame  (2) 1 ms a frame", task["question"])
        self.assertNotIn("failed", task["tries"][-1])


if __name__ == "__main__":
    unittest.main()
