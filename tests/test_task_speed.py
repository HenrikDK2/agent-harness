"""Speed work: the program measures main against the work, a proven part lands at once, and the same task goes on."""
import shutil
import subprocess
import unittest

from task_case import AGENT, TaskCase

# The measuring file of the work; main has none. `ms` is the thing measured.
MEASURE = 'echo "measure: load $(cat ms) ms"\n'
LEFT = "Cut the load\nLeft: parse, 20 ms of 100\n  draw, 10 ms\nTried: a cache of the parse\nWish: not reached: 50 ms, 5 ms"


class Speed(TaskCase):
    def setUp(self):
        super().setUp()
        self.write("ms", "100\n")
        self.git("add", "ms")
        self.git("commit", "-qm", "as slow as it is")
        self.task("add", "Make loading take 5 ms", "--as", "speed")

    def work(self, value="50\n", script=MEASURE, who="w1"):
        slot = self.begin(1, who)
        self.write("tests/m.sh", script, slot)
        self.task("proof", "1", "sh tests/m.sh", cwd=slot, who=who)
        self.write("ms", value, slot)
        return slot

    def hand_in(self, slot, words=LEFT, who="w1", code=0):
        said = self.task("done", "1", words, cwd=slot, who=who, code=code)
        if not code:
            self.until(lambda: not self.one().get("measure_due"))
        return said

    def land(self, judge="j"):
        self.verdict(1, "yes", who=judge)
        self.until(lambda: self.one()["state"] in ("open", "accepted", "asking"))

    def row(self):
        return self.one()["measure"]["rows"][0]

    def test_a_proven_part_lands_and_two_small_ones_end_it(self):
        self.hand_in(self.work())
        self.assertEqual(("judging", "better", 100, 50), (self.one()["state"], self.row()["verdict"], self.row()["before"], self.row()["after"]))
        self.assertEqual(["tests/m.sh"], self.one()["measure"]["given"])  # Main has no such file.
        said = self.task("judge", who="j")
        for wanted in ("load | 100 ms | 50 ms | ±0 ms | better", "too few to tell a slow tail", "Missed target (50 ms, wished 5 ms)"):
            self.assertIn(wanted, said)
        self.land()
        self.assertEqual("50\n", (self.repo / "ms").read_text())
        self.assertEqual(("open", 1), (self.one()["state"], len(self.one()["landed"])))
        # The next part starts with what is left and what was tried, and is measured against main as it is now.
        said = self.task("start", "1", who="w2")
        for wanted in ("on main (gained 50 %)", "parse, 20 ms of 100; draw, 10 ms", "not again: a cache of the parse"):
            self.assertIn(wanted, said)
        slot = self.env_cache() / str(self.one()["slot"])
        for number, value in ((2, "49\n"), (3, "48\n")):
            self.task("proof", "1", "sh tests/m.sh", cwd=slot, who=f"w{number}", code=None)
            self.write("ms", value, slot)
            self.hand_in(slot, who=f"w{number}")
            self.assertEqual("same", self.row()["verdict"])  # 2 % is under what anyone could tell.
            self.land(f"j{number}")
            if number == 2:
                self.assertEqual("open", self.one()["state"])
                self.task("start", "1", who="w3")
                slot = self.env_cache() / str(self.one()["slot"])
        # With the wish open it does not end silently: the user says whether that is enough.
        self.assertEqual("asking", self.one()["state"])
        self.assertIn("50 ms is online. Go on, or is that enough?", self.one()["question"])
        self.task("tell", "1", "enough", "--enough", who="lead")
        self.assertIn("WISH NOT REACHED, say so plainly (not reached: 50 ms, 5 ms)", self.task(who="lead"))

    def test_with_no_wish_two_small_parts_end_it_silently(self):
        words = LEFT.replace("not reached: 50 ms, 5 ms", "none")
        self.hand_in(self.work(), words)
        self.land()
        for number, value in ((2, "49\n"), (3, "48\n")):
            slot = self.begin(1, f"w{number}")
            self.task("proof", "1", "sh tests/m.sh", cwd=slot, who=f"w{number}", code=None)
            self.write("ms", value, slot)
            self.hand_in(slot, words, who=f"w{number}")
            self.land(f"j{number}")
        self.assertEqual("accepted", self.one()["state"])

    def test_nothing_left_ends_it_and_the_judge_can_name_more(self):
        self.hand_in(self.work(), "Cut it\nLeft: nothing\nWish: reached")
        self.task("judge", who="j")
        self.task("judge", "1", "yes", "--checked", "the change and the numbers", "--left", "draw, 10 ms", who="j")
        self.until(lambda: self.one()["state"] == "open")
        self.assertEqual("draw, 10 ms", self.one()["rest"])

    def test_a_measurement_complaint_does_not_start_another_part(self):
        self.hand_in(self.work(), "Cut it\nLeft: nothing\nWish: reached")
        self.verdict(1, "no", "proof: no profile of the cold start")
        self.until(lambda: self.one()["state"] == "accepted")
        self.assertEqual(self.one(2)["finds"], ["proof: no profile of the cold start (seen at task 1)"])

    def test_the_words_must_say_what_is_left(self):
        slot = self.work()
        self.assertIn("Left: nothing", self.hand_in(slot, "Cut it", code=1))

    def test_noise_is_the_same_and_the_log_outlives_the_copies(self):
        # The same code takes 10.8 in one run and 6.8 in the next.
        runs = self.repo.parent / "runs"
        script = f'echo x >> {runs}; [ $(($(wc -l < {runs}) % 2)) = 0 ] && v=10.8 || v=6.8; echo "measure: load $v ms"\n'
        self.hand_in(self.work("96\n", script))
        self.assertEqual("same", self.row()["verdict"])
        measured = self.one()["measure"]
        shutil.rmtree(self.env_cache())
        log = (self.repo / ".git/agent/logs/1-measure.log").read_text()
        for wanted in ("sh tests/m.sh", measured["base"], measured["work"], "Load "):
            self.assertIn(wanted, log)

    def test_clearly_worse_is_shown_and_can_be_refused(self):
        self.hand_in(self.work("130\n"))
        self.assertEqual("worse", self.row()["verdict"])
        self.assertIn("| worse", self.task("judge", who="j"))
        self.verdict(1, "no", "broke: load is 30 % slower")
        self.assertEqual("open", self.one()["state"])

    def test_a_failing_run_on_main_is_no_number(self):
        slot = self.work(script='echo "measure: load $(cat only-here) ms" && test -f only-here\n')
        self.write("only-here", "1\n", slot)
        self.task("proof", "1", cwd=slot, who="w1")
        self.hand_in(slot)
        self.assertEqual(("open", None), (self.one()["state"], self.one().get("measure")))
        self.assertIn("The measuring run fails on main: exit 1", self.one()["sent_back"])
        self.assertIn("The measuring run fails on main", self.task("start", "1", who="w2"))

    def tried(self, number, now, answer="no", key="speed"):
        """One hand-in that reached `now` of a wished 1 s, and its verdict."""
        who = f"w{number}"
        slot = self.begin(1, who, *(("--why", "another way") if number > 2 else ()))
        self.write("ms", f"{number}\n", slot)
        self.task("proof", "1", "cat ms", cwd=slot, who=who, code=None)
        self.task("done", "1", f"Cut it\nLeft: parse, 20 ms\nWish: not reached: {now}, under 1 s", cwd=slot, who=who)
        said = self.task("judge", who=f"j{number}")
        self.verdict(1, answer, *(['said: "Make loading take 5 ms" was missed'] if answer == "no" else []), who=f"j{number}")
        return said

    def test_without_measure_lines_the_wish_is_still_said(self):
        slot = self.begin()
        self.write("ms", "90\n", slot)
        self.task("proof", "1", "cat ms", cwd=slot, who="w1", code=None)
        self.assertIn("Wish: not reached: NOW, WISHED", self.task("done", "1", "Cut it", cwd=slot, who="w1", code=1))

    def test_two_slow_noes_ask_the_user_and_enough_puts_it_online(self):
        said = self.tried(1, "1.33 s")
        self.assertIn("Missed target (1.33 s, wished under 1 s)", said)
        self.tried(2, "1300 ms")
        self.assertEqual("open", self.one()["state"])  # One slow hand-in asks nothing.
        self.tried(3, "1.28 s")
        self.assertEqual("asking", self.one()["state"])
        self.assertIn("you wished under 1 s. The last tries reached 1.33 s, 1300 ms, 1.28 s. Go on, or put online what is there?", self.one()["question"])
        said = self.task(who="lead")
        self.assertIn('agent task tell 1 "THEIR WORDS" --enough', said)
        self.assertIn("first in line", self.task("tell", "1", "just get it online", "--enough", who="lead"))
        self.assertEqual(("open", True), (self.one()["state"], self.one()["enough"]))
        self.assertIn("make nothing faster", self.task("start", "1", "--why", "only what breaks", who="w4"))
        slot = self.env_cache() / str(self.one()["slot"])
        self.task("proof", "1", "cat ms", cwd=slot, who="w4", code=None)
        self.task("done", "1", "Repaired\nLeft: parse, 20 ms\nWish: not reached: 1.28 s, 1 s", cwd=slot, who="w4")
        self.assertIn("The user takes the number reached", self.task("judge", who="j4"))
        self.verdict(1, "yes", who="j4")
        self.until(lambda: self.one()["state"] == "accepted")  # It does not go on with what is left.
        self.assertIn("WISH NOT REACHED", self.task(who="lead"))

    def test_gaining_well_asks_nothing_and_to_go_on_counts_anew(self):
        for number, now in enumerate(("3 s", "2.5 s", "2 s"), 1):
            self.tried(number, now)
        self.assertNotEqual("asking", self.one()["state"])  # Three noes, and each gained well.
        self.assertIsNone(self.one().get("question") or None)

    def test_a_slow_part_lands_first_and_then_asks(self):
        self.tried(1, "1.33 s", "yes")
        self.until(lambda: self.one()["state"] == "open")
        self.tried(2, "1.30 s", "yes")
        self.until(lambda: self.one()["state"] == "open")
        self.tried(3, "1.28 s", "yes")
        self.until(lambda: self.one()["state"] == "asking")
        self.assertEqual("3\n", (self.repo / "ms").read_text())
        self.assertIn("1.28 s is online. Go on, or is that enough?", self.one()["question"])
        self.task("tell", "1", "go on", who="lead")
        self.tried(4, "1.27 s")
        self.assertEqual("open", self.one()["state"])  # Counted anew.
        self.tried(5, "1.27 s")
        self.assertEqual("asking", self.one()["state"])

    def test_enough_before_any_hand_in_named_the_wish(self):
        self.task("tell", "1", "just get it online", "--enough", who="lead")
        self.assertEqual(("open", True), (self.one()["state"], self.one()["enough"]))
        self.assertIn("make nothing faster", self.task("start", "1", who="w1"))

    def test_enough_with_all_online_ends_it(self):
        self.task("add", "Change a")
        self.assertIn("--enough` is for speed work", self.task("tell", "2", "stop", "--enough", who="lead", code=1))
        for number, now in enumerate(("1.33 s", "1.30 s", "1.28 s"), 1):
            self.tried(number, now, "yes")
            self.until(lambda: self.one()["state"] in ("open", "asking"))
        self.assertIn("it is done", self.task("tell", "1", "that is enough", "--enough", who="lead"))
        self.assertEqual("accepted", self.one()["state"])
        self.assertIn("WISH NOT REACHED", self.task(who="lead"))
        self.assertIn("is accepted", self.task("tell", "1", "enough", "--enough", who="lead", code=1))

    def waits_for_numbers_again(self):
        self.book(lambda book: book["tasks"][0].update(state="queued", measure_due=True))
        self.task("measure")
        self.assertEqual(("open", False), (self.one()["state"], self.one()["measure_due"]))
        return self.one()["sent_back"]

    def test_a_gone_branch_goes_back_to_a_worker(self):
        self.hand_in(self.work())
        self.git("update-ref", "-d", "refs/heads/agent-work/1")
        self.assertIn("git rev-parse failed", self.waits_for_numbers_again())

    def test_what_the_computer_refuses_goes_back_too(self):
        self.hand_in(self.work())
        # The folder the runs write to cannot be made: that must end somewhere, not be tried for ever.
        logs = self.repo / ".git" / "agent" / "logs"
        shutil.rmtree(logs)
        logs.write_text("")
        self.assertIn("could not measure it", self.waits_for_numbers_again())

    def test_no_agent_waits_for_the_numbers(self):
        gate, go = self.repo.parent / "gate", self.repo.parent / "go"
        slot = self.work(script=f'while [ -e {gate} ] && [ ! -e {go} ]; do sleep 0.05; done\n{MEASURE}')
        gate.touch()
        self.addCleanup(go.touch)
        self.assertIn("The program measures it now, then the judge looks. Stop", self.task("done", "1", LEFT, cwd=slot, who="w1"))
        self.assertEqual("queued", self.one()["state"])
        self.assertIn("Nothing to judge", self.task("judge", who="j"))
        # Nor does the lead look again and again: the wait lasts as long as the measurement.
        waits = subprocess.Popen([AGENT, "task", "wait"], cwd=self.repo, env={**self.env, "T3CODE_THREAD_ID": "lead"}, stdout=subprocess.PIPE, text=True)
        self.addCleanup(waits.kill)
        self.assertRaises(subprocess.TimeoutExpired, waits.wait, 2)
        go.touch()
        self.assertIn("Now run: agent task", waits.communicate(timeout=60)[0])
        self.assertEqual("judging", self.one()["state"])


if __name__ == "__main__":
    unittest.main()
