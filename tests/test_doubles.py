"""One job done twice: what is there already is named at the start, a second one is refused once at `done`, and a
refactor asks the user before it makes two into one."""

import os
import shutil
import subprocess
import unittest

from task_case import AGENT, TaskCase

SURFACE = "class WaterSurface:\n    def height(self):\n        return 0\n"


class Doubles(TaskCase):
    def setUp(self):
        super().setUp()
        self.write("sea/water.py", SURFACE)
        self.write("sea/wind.py", "def wind_speed(at):\n    return at\n")
        self.git("add", ".")
        self.git("commit", "-qm", "the sea")

    def worker(self, words):
        self.task("add", words, who="lead")
        key = self.book()["tasks"][-1]["id"]
        slot = self.begin(key, "w1")
        return key, slot, self.task(cwd=slot, who="w1")

    def test_the_brief_names_what_is_there(self):
        said = self.worker("let the water surface of the lake move")[2]
        self.assertIn("Already there: WaterSurface sea/water.py:1", said)
        self.assertNotIn("wind_speed", said)

    def test_the_brief_says_nothing_when_nothing_fits(self):
        self.assertNotIn("Already there", self.worker("make the menu blue")[2])

    def test_a_second_one_is_refused_once_and_the_judge_sees_why(self):
        key, slot, _ = self.worker("a lake")
        self.write("lake/lake.py", SURFACE, slot)
        self.write("tests/water.py", SURFACE, slot)
        said = self.task("done", str(key), "a lake", cwd=slot, who="w1", code=1)
        self.assertIn("WaterSurface lake/lake.py:1, beside WaterSurface sea/water.py:1", said)
        self.assertNotIn("tests/water.py", said)
        # Without words it is the same `done` again.
        self.assertIn("Likely a second one", self.task("done", str(key), cwd=slot, who="w1", code=1))
        self.task("done", str(key), "a lake. Both stay because the lake is frozen", cwd=slot, who="w1")
        asked = self.task("judge", who="j")
        self.assertIn("Two of one kept", asked)
        self.assertIn("the lake is frozen", asked)

    def test_one_that_was_taken_out_leaves_no_trace(self):
        key, slot, _ = self.worker("a lake")
        self.write("lake/lake.py", SURFACE, slot)
        self.task("done", str(key), "a lake", cwd=slot, who="w1", code=1)
        self.write("lake/lake.py", "from sea.water import WaterSurface\n", slot)
        self.task("done", str(key), "a lake on the sea's surface", cwd=slot, who="w1")
        self.assertNotIn("Two of one kept", self.task("judge", who="j"))

    def test_a_failing_merge_base_does_not_fail_done(self):
        self.write("REFACTOR.json", '{"refactor": {"limit": 1000, "closed": true}, "tasks": []}\n')
        self.git("add", ".")
        self.git("commit", "-qm", "a plan")
        key, slot, _ = self.worker("a lake")
        self.write("lake/lake.py", "lake = 1\n", slot)
        # A git that fails the first `merge-base`, as a shallow clone does: the one of the size limit.
        tools, failed = self.repo.parent / "tools", self.repo.parent / "failed"
        self.write("git", f'#!/bin/sh\ncase " $* " in *" merge-base "*) test -e {failed} || {{ : > {failed}; exit 128; }};; esac\nexec {shutil.which("git")} "$@"\n', tools)
        (tools / "git").chmod(0o755)
        self.env["PATH"] = f"{tools}:{self.env.get('PATH', os.environ['PATH'])}"
        self.task("done", str(key), "a lake", cwd=slot, who="w1")
        self.assertTrue(failed.exists())


class Questions(TaskCase):
    def setUp(self):
        super().setUp()
        self.write("sea/water.py", SURFACE)
        self.write("lake/water.py", SURFACE)
        self.write("land/hill.py", "hill = 1\n")
        self.git("add", ".")
        self.git("commit", "-qm", "two waters")

    def lead(self, *args, code=0):
        return self.task(*args, who="lead", code=code)

    def waves(self):
        return [task for task in self.book()["tasks"] if task.get("scope")]

    def through(self, task, edit=lambda slot: None, code=0):
        key = task["id"]
        slot = self.begin(key, "w1")
        for name in task.get("scope", []):
            self.call([AGENT, "read", name, "1", "200"], slot, "w1", 0)
        edit(slot)
        said = self.task("done", str(key), "done", cwd=slot, who="w1", code=code)
        if code == 0 and self.one(key)["state"] == "judging":
            self.verdict(key, "yes")
        if code == 0:
            self.until(lambda: self.one(key)["state"] == "accepted")
        return said

    def docs(self):
        self.through(next(task for task in self.book()["tasks"] if task.get("docs")))

    def test_one_round_and_what_hangs_on_an_answer_waits(self):
        self.lead("add", "tidy up", "--as", "refactor")
        said = self.lead()
        self.assertIn("in ONE message", said)
        listed = (self.repo / ".git/agent/refactor-doubles.txt").read_text()
        self.assertIn("WaterSurface lake/water.py:1", listed)
        self.assertIn("CANDIDATES", listed)
        self.assertIn("about no pair that nobody opened", said)

        register = ("add", "two water surfaces", "--as", "refactor", "--files", "sea/water.py", "--files", "lake/water.py:WaterSurface")
        self.lead(*register)
        self.assertIn("asked already", self.lead(*register, code=1))
        self.lead("speed", "none")
        self.lead()
        self.docs()
        self.lead()
        planned = [name for task in self.waves() for name in task["scope"]]
        self.assertIn("land/hill.py", planned)
        self.assertNotIn("sea/water.py", planned)
        self.assertNotIn("lake/water.py", planned)

        merge = next(task for task in self.book()["tasks"] if task.get("merge"))
        self.lead("tell", str(merge["id"]), "yes, one")
        self.assertIn("the old one is still there: WaterSurface", self.through(self.one(merge["id"]), code=1))
        self.assertIn("make one of two: keep sea/water.py", self.git("show", "main:REFACTOR.md"))

    def test_no_is_kept_and_questions_of_a_wave_come_together(self):
        self.lead("add", "tidy up", "--as", "refactor")
        self.lead("add", "two water surfaces", "--as", "refactor", "--files", "sea/water.py", "--files", "lake/water.py")
        merge = next(task for task in self.book()["tasks"] if task.get("merge"))
        self.lead("drop", str(merge["id"]), "no")
        self.lead("speed", "none")
        self.lead()
        self.docs()
        self.lead()
        wave = self.waves()[0]
        slot = self.begin(wave["id"], "w1")
        self.task("ask", str(wave["id"]), "Is the hill still wanted?", cwd=slot, who="w1")
        said = self.lead()
        self.assertIn("Questions from this wave", said)
        self.assertIn("Is the hill still wanted?", said)
        self.assertNotIn("Questions from this wave", self.lead())
        self.assertIn("(the user said no)", self.git("show", "main:REFACTOR.md"))

    def test_two_screens_plan_one_wave(self):
        self.lead("add", "tidy up", "--as", "refactor")
        self.lead("speed", "none")
        self.lead()
        self.docs()
        env = {**self.env, "T3CODE_THREAD_ID": "lead"}
        screens = [subprocess.Popen([AGENT, "task"], cwd=self.repo, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) for _ in range(4)]
        for screen in screens:
            self.assertEqual(screen.wait(timeout=60), 0)
        self.lead()
        scopes = [name for task in self.waves() for name in task["scope"]]
        self.assertEqual(sorted(scopes), sorted(set(scopes)))

    def test_the_end_is_measured_and_slower_gets_a_task(self):
        self.write("speed.sh", "test ! -e slow || sleep 1\n")
        self.git("add", ".")
        self.git("commit", "-qm", "speed")
        self.lead("add", "tidy up", "--as", "refactor", "--files", "land")
        self.lead("speed", "sh speed.sh")
        self.docs()
        self.lead()


        self.through(self.waves()[0])
        self.write("slow", "1\n")
        self.git("add", "slow")
        self.git("commit", "-qm", "slow")
        self.lead()
        self.assertTrue(any(task.get("slow") for task in self.book()["tasks"]))


if __name__ == "__main__":
    unittest.main()
