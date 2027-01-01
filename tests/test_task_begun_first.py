"""What was begun goes before what nobody began: in the list, and when a worker asks for a new task."""

import json
import re
import time

from task_case import TaskCase


class BegunFirst(TaskCase):
    def setUp(self):
        super().setUp()
        self.standalone_briefs()
        self.task("add", *(f"wish number {number} of the yard" for number in range(1, 6)), "--as", "fix", who="lead")
        self.begin(1, "w1")
        self.begin(2, "w2")
        self.task("stuck", "1", "it stopped", "--ended", who="lead")
        self.assertEqual(self.one(1)["state"], "open")

    def offered(self):
        return [int(key) for key in re.findall(r"agent task start (\d+)", self.task(who="lead"))]

    def typed(self, *messages):
        stamp = time.strftime("%Y-%m-%dT%H:%M:%S.000Z", time.gmtime(time.time() + 2))
        lines = [{"type": "user", "timestamp": stamp, "message": {"role": "user", "content": words}} for words in messages]
        self.write(".claude/projects/app/lead-session.jsonl", "".join(json.dumps(line, separators=(",", ":")) + "\n" for line in lines), self.repo.parent)
        self.env["CLAUDE_CODE_SESSION_ID"] = "lead-session"

    def test_a_new_task_does_not_take_the_place_of_a_begun_one(self):
        self.assertEqual(self.offered()[:1], [1])
        said = self.task("start", "3", who="w3", code=1)
        self.assertIn("Task 3 is new, and begun work waits for its place: 1.", said)
        self.begin(1, "w3")
        self.task("stuck", "2", "it stopped", "--ended", who="lead")
        self.task("drop", "2", "not wanted", who="lead")
        self.begin(3, "w4")  # Nothing begun waits any more.

    def test_with_places_for_both_nobody_waits(self):
        self.write(".agent.toml", (self.repo / ".agent.toml").read_text().replace("workers = 2", "workers = 3"))
        self.git("commit", "-qam", "more places")
        self.begin(3, "w3")
        self.assertIn("begun work waits", self.task("start", "4", who="w4", code=1))

    def test_no_task_waits_for_the_computer(self):
        for why in ("it needs the GPU", "Keep the builder free for 2", "the shared builder is reserved", "Resume on release of the measurement slot.",
                    "avoid competing builds", "Serialize the GPU baseline", "Starts on the builder after 2 lands"):
            self.assertIn("shares the computer itself", self.task("after", "4", "2", "--needs", why, who="lead", code=1), why)
        self.assertNotIn("behind", self.one(4))
        for why in ("the mesh builder that 2 writes", "the culling that runs on the GPU.", "it draws with the GPU buffers of 2", "the time slots of the calendar"):
            self.assertIn("starts after 2", self.task("after", "4", "2", "--needs", why, who="lead"), why)

    def test_what_begun_work_needs_counts_as_begun(self):
        self.task("add", "the nails for it", "--as", "fix", "--before", "1", who="lead")
        self.assertEqual(self.offered()[:1], [6])
        self.assertIn("waits for its place: 6.", self.task("start", "3", who="w3", code=1))
        self.begin(6, "w3")

    def test_only_the_users_own_word_puts_a_new_one_first(self):
        self.typed("the gate must be painted in blue today")
        self.task("tell", "3", "this one should come before all the rest", who="lead")
        self.assertIn("begun work waits", self.task("start", "3", who="w3", code=1))
        self.assertIn("--top is for a wish in the words that the user typed", self.task("add", "a shed for the many tools we have", "--as", "fix", "--top", who="lead"))
        self.assertIn("begun work waits", self.task("start", "6", who="w3", code=1))
        self.assertNotIn("--top is for", self.task("add", "the gate must be painted in blue today", "--as", "fix", "--top", who="lead"))
        self.assertEqual(self.offered()[:1], [7])
        self.begin(7, "w3")
