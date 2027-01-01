"""`agent task pause "..." --finish`: what was begun is brought to its end, and nothing else starts."""

import fcntl
import re

from task_case import TaskCase


class FinishFirst(TaskCase):
    def setUp(self):
        super().setUp()
        self.standalone_briefs()
        self.write(".agent.toml", (self.repo / ".agent.toml").read_text().replace("workers = 2", "workers = 9") + "queue = true\n")
        for name in "cdefg":
            self.write(f"{name}.txt", "one\n")
        self.git("add", ".")
        self.git("commit", "-qm", "queue")

    def lead(self):
        return self.task(who="lead")

    def offered(self, said):
        return sorted({int(key) for key in re.findall(r"agent task start (\d+)", said)})

    def state(self, key):
        return self.one(key)["state"]

    def hand_in(self, key, file, who=None):
        slot = self.env_cache() / str(self.one(key)["slot"])
        self.write(file, f"task {key}\n", slot)
        self.task("done", str(key), "Fix it", cwd=slot, who=who or f"w{key}")

    def landed(self, key):
        self.until(lambda: self.state(key) not in ("queued", "building"))

    def accept(self, key, who="j"):
        self.landed(key)
        if self.state(key) == "judging":
            self.verdict(key, "yes", who=who)
        self.until(lambda: self.state(key) == "accepted")

    def test_what_was_begun_goes_to_its_end_and_nothing_else_starts(self):
        self.task("add", *(f"wish {number}" for number in range(1, 6)), "--as", "fix", who="lead")
        self.book(lambda book: [task.update(kind="plain") for task in book["tasks"][:2]])  # They land before a judge looks, by the queue.
        self.lead()
        self.begin(3, "w3")
        self.hand_in(3, "c.txt")
        self.until(lambda: self.state(3) == "judging")
        self.task("awake", "sched-1", who="lead")
        with open(self.repo / ".git/agent/builder.lock", "w") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            self.begin(2, "w2")
            self.task("done", "2", "Fix it", cwd=self.written(2, "b.txt"), who="w2")
            running = self.begin(1, "w1")
            self.assertEqual([self.state(key) for key in (1, 2, 3, 4)], ["running", "queued", "judging", "open"])
            said = self.task("pause", "finish what you have", "--finish", who="lead")
            self.assertIn("goes on, to its end: 1, 2, 3.", said)
        self.assertFalse((self.env_cache() / "paused").exists())
        said = self.lead()
        self.assertIn("ONLY FINISHING: finish what you have (3 left: 1, 2, 3).", said)
        self.assertNotIn("PAUSED", said)
        self.assertEqual(self.offered(said), [])
        refused = self.task("start", "4", who="w4", code=1)
        self.assertIn('agent task pause "THEIR WORDS" --finish 4', refused)
        self.assertEqual(len(refused.strip().splitlines()), 1)
        self.assertIn("Added task 6", self.task("add", "a later wish", who="lead"))

        # The running worker goes on and hands in, and what waited in the queue lands.
        self.write("a.txt", "task 1\n", running)
        self.task("done", "1", "Fix it", cwd=running, who="w1")
        for key in (1, 2):
            self.landed(key)
        self.assertEqual([self.git("show", f"main:{name}.txt") for name in "ab"], ["task 1\n", "task 2\n"])

        self.verdict(3, "no", "broke: the result does not work yet")
        self.assertEqual(self.offered(self.lead()), [3])
        self.begin(3, "w3b")

        said = self.task("pause", "that one too", "--finish", "4", who="lead")
        self.assertIn("3, 4.", said)
        self.assertIn("ONLY FINISHING: finish what you have (", self.lead())
        self.begin(4, "w4")
        self.task("start", "5", who="w5", code=1)

        # The repair of main may start, and so may a part that a held task cannot do without.
        self.task("add", "the repair", who="lead")
        self.book(lambda book: book["tasks"][-1].update(fault="main fails"))
        self.task("add", "a part", "--before", "3", who="lead")
        self.begin(7, "w7")
        self.begin(8, "w8")

        for key, file in ((8, "d.txt"), (7, "e.txt")):
            self.hand_in(key, file)
            self.accept(key, f"j{key}")
        for key, file, who in ((3, "c.txt", "w3b"), (4, "f.txt", "w4")):
            slot = self.env_cache() / str(self.one(key)["slot"])
            self.write(file, f"again {key}\n", slot)
            self.task("done", str(key), "Fix it", cwd=slot, who=who)
        for key in (1, 2, 3, 4):
            self.accept(key, f"j{key}")

        said = self.lead()
        self.assertIn("All that was begun is finished. Tell the user", said)
        self.assertIn("ONLY FINISHING: finish what you have (none left).", said)
        self.assertIn("`delete_scheduled_task` with sched-1", said)
        self.assertEqual(self.offered(said), [])
        self.task("awake", "off", who="lead")
        said = self.lead()
        self.assertNotIn("All that was begun is finished", said)
        self.assertNotIn("schedule_task", said)

        said = self.task("resume", who="lead")
        self.assertIn("The order to only finish is over too.", said)
        said = self.lead()
        self.assertNotIn("ONLY FINISHING", said)
        self.assertEqual(self.offered(said), [5, 6])

    def written(self, key, file):
        slot = self.env_cache() / str(self.one(key)["slot"])
        self.write(file, f"task {key}\n", slot)
        return slot

    def test_one_goal_first_leaves_all_else_waiting_also_what_was_begun(self):
        self.task("add", *(f"wish {number}" for number in range(1, 7)), "--as", "fix", who="lead")
        self.lead()
        for key, file in ((1, "a.txt"), (2, "b.txt")):  # Sent back, and nobody is at them.
            self.begin(key, f"w{key}")
            self.hand_in(key, file)
            self.until(lambda key=key: self.state(key) == "judging")
            self.verdict(key, "no", "broke: the result does not work yet")
        self.begin(3, "w3")
        self.assertIn("Which ones?", self.task("pause", "one goal", "--these", who="lead", code=1))
        said = self.task("pause", "one goal", "--these", "2", "5", who="lead")
        self.assertIn("Only this goes on, to its end: 2, 3, 5.", said)
        self.assertEqual(self.state(3), "running")  # Nothing is stopped.
        said = self.lead()
        self.assertIn("ONLY FINISHING: one goal (3 left: 2, 3, 5).", said)
        self.assertEqual(self.offered(said), [2, 5])
        self.assertIn("one goal first, and this waits", self.task("start", "1", who="w1b", code=1))
        # A find of today waits too, and one the goal cannot do without comes in.
        self.task("add", "a find", "--as", "fix", who="lead")
        self.task("start", "7", who="w7", code=1)
        self.task("pause", "that one too", "--finish", "7", who="lead")
        self.assertIn("one goal (4 left: 2, 3, 5, 7)", self.lead())
        # The next goal takes the place of this one; what is at work goes on.
        self.assertIn("to its end: 3, 6.", self.task("pause", "the next goal", "--these", "6", who="lead"))
        self.assertIn("ONLY FINISHING: the next goal (2 left: 3, 6).", self.lead())
        self.task("resume", who="lead")
        self.assertEqual(self.offered(self.lead()), [1, 2, 4, 5, 6, 7])

    def test_after_a_pause_by_mistake_all_that_has_work_goes_on(self):
        self.task("add", "wish one", "wish two", "wish three", "--as", "fix", who="lead")
        self.lead()
        for key in (1, 2):
            self.write("a.txt", f"half of {key}\n", self.begin(key, f"w{key}"))
        self.task("add", "wish four", "--as", "fix", who="lead")
        self.begin(4, "w4")
        self.hand_in(4, "c.txt")
        self.until(lambda: self.state(4) == "judging")
        self.verdict(4, "no", "broke: the result does not work yet")  # Sent back, and nobody is at it: begun all the same.
        said = self.task("pause", "stop", who="lead")
        self.assertIn('Meant to let them finish? agent task pause "WORDS" --finish', said)
        self.task("pause", "stop, I said", who="lead")
        said = self.task("pause", "finish what you have", "--finish", who="lead")
        self.assertIn("The full pause is lifted.", said)
        self.assertIn("goes on, to its end: 1, 2, 4.", said)
        self.assertFalse((self.env_cache() / "paused").exists())
        said = self.lead()
        self.assertNotIn("PAUSED", said)
        self.assertEqual(self.offered(said), [1, 2, 4])
        self.assertEqual((self.begin(1, "new") / "a.txt").read_text(), "half of 1\n")
        self.task("start", "3", who="w3", code=1)

        # A full pause while it holds stops all, and resume ends both.
        self.task("pause", "stop", who="lead")
        self.task("start", "2", who="w2b", code=1)
        said = self.task("resume", who="lead")
        self.assertIn("The order to only finish is over too.", said)
        self.begin(3, "w3")

    def test_ids_go_only_with_finish(self):
        self.task("add", "one", who="lead")
        self.assertIn("only with --finish", self.task("pause", "stop", "1", who="lead", code=1))
        self.assertEqual(self.book()["paused"], "")
