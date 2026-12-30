"""Work in stages does not stand still while the judge looks: the worker waits for the verdict in its turn and goes on."""

import subprocess

from task_case import AGENT, TaskCase

HELD = "goes on by itself"


class Waiting(TaskCase):
    def setUp(self):
        super().setUp()
        self.write("ref.png", "wanted")
        self.write(".agent.toml", (self.repo / ".agent.toml").read_text().replace("workers = 2", "workers = 1"))
        self.git("add", ".")
        self.git("commit", "-qm", "one worker")
        self.task("add", "A knight like ref.png", "--as", "art", "--like", "ref.png")
        self.task(who="lead")
        self.task("start", "1", who="w1")

    def hand_in(self, text):
        slot = self.env_cache() / str(self.one()["slot"])
        self.write("a.txt", text, slot)
        self.task("proof", "1", "cp a.txt shot.png; echo shot.png", cwd=slot, who="w1")
        return self.task("done", "1", "Draw it", cwd=slot, who="w1")

    def waiting(self):
        run = subprocess.Popen([AGENT, "task", "wait", "1"], cwd=self.repo, env={**self.env, "T3CODE_THREAD_ID": "w1"}, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        self.addCleanup(run.wait)
        self.addCleanup(run.stdout.close)
        self.addCleanup(run.kill)
        self.until(lambda: HELD in self.task("start", "1", who="w2", code=1))
        return run

    def said(self, run):
        return run.communicate(timeout=60)[0]

    def test_after_a_yes_the_same_worker_goes_on_and_gets_what_was_named(self):
        self.assertIn("agent task wait 1", self.hand_in("pieces\n"))
        run = self.waiting()
        self.verdict(1, "yes")
        said = self.said(run)
        self.assertIn("NOW: OUTLINE", said)
        self.assertIn("named: Nothing that anyone would mind here", said)
        self.assertEqual((self.one()["state"], self.one()["tries"][-1]["who"], (self.repo / "a.txt").read_text()), ("running", "w1", "one\n"))

    def test_a_no_brings_its_issues_and_a_second_one_ends_the_worker(self):
        self.hand_in("pieces\n")
        self.verdict(1, "no", "tool: the trial piece is rough")
        said = self.task("wait", "1", who="w1")  # The verdict was there first.
        self.assertIn("NOW: TOOL", said)
        self.assertIn("the trial piece is rough", said)
        self.hand_in("better\n")
        self.verdict(1, "no", "tool: still rough")
        self.assertIn("Report that and stop", self.task("wait", "1", who="w1", code=1))
        self.assertIn("agent task start 1", self.task(who="lead"))

    def test_while_the_worker_waits_the_task_and_its_place_are_nobody_elses(self):
        self.task("add", "Fix b", "--as", "small")
        self.hand_in("pieces\n")
        run = self.waiting()
        self.assertNotIn("agent task start", self.task(who="lead"))
        self.assertIn("All 1 places", self.task("start", "2", who="w3", code=1))
        run.kill()  # The worker is gone: all is as before.
        run.wait()
        self.verdict(1, "yes")
        self.assertIn("agent task start 1", self.task(who="lead"))
        self.task("start", "1", who="w2")

    def test_the_worker_tells_the_manager_who_then_sees_the_judges_step(self):
        said = self.hand_in("pieces\n")
        self.assertIn('t3_thread_send (thread ID lead, mode auto): "Task 1 is handed in: agent task"', said)
        self.assertIn("waiting for the judge", self.task(who="lead"))

    def test_where_no_manager_can_be_told_the_worker_stops_as_before(self):
        self.book(lambda book: book.pop("manager"))
        said = self.hand_in("pieces\n")
        self.assertIn("judge looks at it next. Stop", said)
        self.assertNotIn("agent task wait", said)

    def test_the_last_stage_ends_as_before(self):
        self.book(lambda book: book["tasks"][0].update(stage=3))
        said = self.hand_in("done\n")
        self.assertIn("judge looks at it next. Stop", said)
        self.assertNotIn("agent task wait", said)
