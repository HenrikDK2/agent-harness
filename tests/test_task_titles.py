"""The names of the workers' threads, so the user can follow along."""

from task_case import TaskCase


class Titles(TaskCase):
    def test_in_an_app_with_threads(self):
        self.task("add", 'The "door" stays open and lets the cold in, so the whole house freezes')
        self.task("add", "Fix the window")
        said = self.task(who="lead")
        self.assertIn('title of this call: "#1 plain: The \'door\' stays open and lets the cold in, so …"', said)
        self.assertIn('title of this call: "#2 plain: Fix the window"', said)
        self.assertIn("Where the call takes a title", said)

        self.task("start", "1", who="w1")
        slot = self.env_cache() / str(self.one(1)["slot"])
        self.write("a.txt", "fixed\n", slot)
        self.task("done", "1", "Fix it", cwd=slot, who="w1")
        self.assertIn('title of a new one: "#1 judge"', self.task(who="lead"))

    def test_without_such_threads_nothing_is_said(self):
        self.task("add", "Fix the door")
        said = self.task()
        self.assertIn("agent task start 1", said)
        self.assertNotIn("title", said)
