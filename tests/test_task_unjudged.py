"""`agent task judges off`: what is handed in and passes the check counts, and its known faults wait for one list."""

from task_case import TaskCase


class NoJudges(TaskCase):
    OFF = ("judges", "off", "Stop using judges")

    def off(self, **more):
        return self.task(*self.OFF, who="lead", **more)

    def add(self, count, kind="fix"):
        self.task("add", *(f"wish {number}" for number in range(1, count + 1)), "--as", kind, who="lead")
        self.task(who="lead")

    def hand(self, key, file="a.txt", text="new\n", said="Did it", code=0):
        slot = self.begin(key, f"w{key}")
        self.write(file, text, slot)
        return self.task("done", str(key), said, cwd=slot, who=f"w{key}", code=code)

    def queue(self):
        self.write(".agent.toml", (self.repo / ".agent.toml").read_text() + "queue = true\n")
        self.git("commit", "-qam", "queue")

    def landed(self):
        self.until(lambda: self.one()["state"] == "accepted")
        self.assertEqual(self.main(), "new\n")

    def main(self, name="a.txt"):
        return self.git("show", f"main:{name}")

    def test_the_first_hand_in_counts_and_what_is_left_is_noted(self):
        self.add(2)
        self.off()
        said = self.hand(1, said="Did it\nLeft: the corner is still dark")
        self.assertNotIn("judge looks at it", said)
        self.landed()
        self.assertIn("1: the corner is still dark", self.task("judges", who="lead"))
        screen = self.task(who="lead")
        self.assertIn("NO JUDGES: Stop using judges", screen)
        self.assertNotIn("agent task judge\n", screen)
        self.assertIn("NO JUDGE looks", self.task("start", "2", who="w2"))

    def test_it_counts_by_the_queue_too(self):
        self.queue()
        self.add(1)
        self.off()
        self.hand(1)
        self.landed()

    def test_the_check_still_sends_back(self):
        self.add(1)
        self.off()
        self.hand(1, text="bug\n")
        self.until(lambda: self.one()["state"] == "open")
        self.assertIn("a.txt:1:bug", self.one()["sent_back"])
        self.assertEqual(self.main(), "one\n")

    def test_what_waits_for_a_judge_goes_on_at_once(self):
        self.add(1)
        self.hand(1)
        self.assertEqual(self.one()["state"], "judging")
        self.off()
        self.landed()

    def refused(self, issue):
        self.queue()
        self.add(1)
        self.hand(1)
        self.verdict(1, "no", issue)
        self.assertEqual(self.one()["state"], "open")

    def test_what_only_a_judge_sent_back_is_taken_as_it_was(self):
        self.refused('said: "wish 1" was missed')
        self.book(lambda book: book["tasks"][0]["issues"][-1].__setitem__(0, "the button is too small"))
        self.assertIn("taken as they were handed in: 1", self.off())
        self.landed()
        self.assertIn("the button is too small", self.task("judges", who="lead"))

    def test_damage_a_judge_found_is_not_taken(self):
        self.refused("broke: the saved file is lost")
        self.assertNotIn("taken as", self.off())
        self.assertEqual((self.one()["state"], self.main()), ("open", "one\n"))

    def test_each_stage_has_one_try(self):
        self.add(1)
        self.off()
        self.book(lambda book: book["tasks"][0].update(kind="art", stage=0, state="judging", see="git diff", finished="x", message="x"))
        self.task("judges", "off", "no judges", who="lead")
        task = self.one()
        self.assertEqual((task["state"], task["stage"], task["see"]), ("open", 1, ""))
        self.assertIn("is handed in. Now ", task["tries"][-1]["ended"] if task["tries"] else "is handed in. Now ")

    def test_judges_come_back_and_file_the_notes_once(self):
        self.add(2)
        self.off()
        self.hand(1, said="Did it\nLeft: proof: no timings; the corner is dark; the corner is dark; broke: the lamp falls")
        self.landed()
        self.assertIn("1: the corner is dark", self.task("judges", who="lead"))
        for _ in range(2):
            self.task("judges", "on", who="lead")
        self.assertFalse(self.one().get("noted"))
        self.assertNotIn("corner", self.task("judges", who="lead"))
        self.assertEqual(self.one(3)["finds"], ["broke: the lamp falls (seen at task 1)", "the corner is dark (seen at task 1)", "proof: no timings (seen at task 1)"])
        self.assertEqual([task["id"] for task in self.book()["tasks"]], [1, 2, 3])
        self.hand(2, file="b.txt")
        self.assertEqual(self.one(2)["state"], "judging")

    def test_a_worker_cannot_and_the_words_are_needed(self):
        self.add(1)
        slot = self.begin()
        self.assertIn("Only the manager", self.task(*self.OFF, cwd=slot, who="w1", code=1))
        self.assertIn("Say it in words", self.task("judges", "off", "", who="lead", code=1))
