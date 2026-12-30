"""A failing main: a run that broke off is no measure, and its repair says what is broken."""

import json
import time

from task_case import TaskCase

# `test_old` fails on main and on every change. The first %s is what only the clean copy of main does, the second only work.
CHECK = 'case $PWD in */base) %s ;; esac\necho "FAIL test_old"\ncase $PWD in */base) ;; *) %s ;; esac\nexit 1\n'
# As a compiler's death reads: it names a file, here one the work did not change.
DIES = "echo 'error: the compiler died in b.txt'; exit 1"


class BrokenOffTests(TaskCase):
    def checked(self, on_main=":", on_work=":"):
        """Work on a.txt is handed in, under a check that main fails."""
        self.write("check.sh", CHECK % (on_main, on_work))
        self.write(".agent.toml", 'check = "sh check.sh"\n')
        self.git("add", ".")
        self.git("commit", "-qm", "a check")
        self.task("add", "Change a")
        self.slot = self.begin()
        self.write("a.txt", "new\n", self.slot)

    def done(self, code=0):
        return self.task("done", "1", "x", cwd=self.slot, who="w1", code=code)

    def known(self):
        held = self.repo / ".git/agent/known.json"
        return " ".join(json.loads(held.read_text()).get("problems", {})) if held.exists() else ""

    def test_main_breaks_off_once(self):
        self.checked(f"test -f once || {{ : > once; {DIES}; }}")
        self.done()
        self.assertEqual(self.one()["state"], "judging")
        self.assertIn("test_old", self.known())
        self.assertNotIn("died", self.known())  # The short list was not kept.

    def test_main_breaks_off_twice(self):
        self.checked(DIES)
        said = self.done(code=1)
        self.assertNotIn("breaks something", said)
        self.assertIn("twice its run stopped short", said)
        self.assertIn("the compiler died", said)
        self.assertIn("Your work is kept", said)
        self.assertEqual(self.known(), "")
        self.assertEqual([task["fault"] for task in self.book()["tasks"] if "fault" in task], ["main fails"])

    def test_main_dies_without_a_word(self):
        self.checked("exit 137")
        said = self.done(code=1)
        self.assertNotIn("breaks something", said)
        self.assertIn("twice its run stopped short", said)

    def test_main_breaks_off_half_way(self):
        half = "echo 'FAIL test_old'; " + DIES
        self.checked(half, "echo 'error: b.txt no longer fits'")
        said = self.done(code=1)
        self.assertNotIn("breaks something", said)
        self.assertIn("twice its run stopped short", said)

    def flaky(self):
        return [each for each in self.book()["events"] if each["kind"] == "flaky"]

    def test_the_work_own_run_breaks_off(self):
        self.checked(on_work=f"test -f once || {{ : > once; {DIES}; }}")
        self.done()
        self.assertEqual(self.one()["state"], "judging")
        self.assertTrue(self.flaky())

    def test_only_what_both_runs_name_is_the_work_own(self):
        self.checked(on_work=f"echo 'error: b.txt no longer fits'; test -f once || {{ : > once; {DIES}; }}")
        said = self.done(code=1)
        self.assertIn("b.txt no longer fits", said)
        self.assertNotIn("the compiler died", said)

    def test_runs_that_never_agree_prove_nothing(self):
        self.checked(on_work='echo x >> turns; echo "error: $(tr -d "\\n" < turns) died in b.txt"; exit 1')
        said = self.done(code=1)
        self.assertNotIn("breaks something", said)
        self.assertIn("another result each time", said)

    def test_a_real_fault_goes_back_without_the_compiler_death_beside_it(self):
        self.checked(on_work=f"echo 'error: a.txt:1: too long'; test -f once || {{ : > once; {DIES}; }}")
        said = self.done(code=1)
        self.assertIn("a.txt:1: too long", said)
        self.assertNotIn("the compiler died", said)

    def test_a_real_fault_goes_back_though_main_breaks_off(self):
        self.checked(DIES, "echo 'error: a.txt:1: too long'; echo 'error: b.txt no longer fits'")
        said = self.done(code=1)
        self.assertIn("breaks something", said)
        self.assertIn("a.txt:1: too long", said)
        # Main's run never got there: neither is blamed.
        self.assertNotIn("test_old", said.split("Everything:")[0])
        self.assertNotIn("b.txt no longer fits", said.split("Everything:")[0])
        self.assertEqual(self.known(), "")

    def test_a_file_of_the_same_name_elsewhere_is_not_the_changed_one(self):
        self.checked(DIES, "echo 'error: /build/two/a.txt: the compiler died'")
        said = self.done(code=1)
        self.assertNotIn("breaks something", said)
        self.assertIn("twice its run stopped short", said)

    def test_work_that_breaks_an_untouched_file_is_still_found(self):
        self.checked(on_work="grep -q new a.txt && echo 'error: b.txt no longer fits'")
        said = self.done(code=1)
        self.assertIn("breaks something", said)
        self.assertIn("b.txt no longer fits", said)
        self.assertIn("test_old", self.known())

    def asked(self):
        said = self.done(code=1)
        self.assertNotIn("breaks something", said)
        self.assertIn("May not be yours", said)
        self.assertEqual((self.one()["state"], self.one()["tries"][-1].get("failed", "")), ("asking", ""))
        self.assertIn("1: May not be yours", self.task())  # The lead decides.

    def test_a_tool_that_died_on_an_untouched_file_is_not_blamed_on_the_work(self):
        self.checked(on_work="echo \"error: could not build one (bin/cc $PWD/b.txt) (exit status: 254)\"")
        self.asked()

    def test_a_repair_is_not_blamed_when_main_dies_the_same_way(self):
        died = "echo \"error: could not build one (cc -C mark=$(echo $PWD | md5sum | head -c 16) $PWD/b.txt) (exit status: 254)\""  # Each copy gives another mark.
        self.checked(died, died)
        self.book(lambda book: book["tasks"][0].update(fault="main fails"))
        self.asked()

    def test_what_a_repair_was_put_behind_does_not_wait_for_it(self):
        self.checked(DIES)
        self.task("add", "Make main pass")
        self.book(lambda book: book["tasks"][1].update(fault="main fails"))
        self.task("after", "2", "1")
        self.asked()
        self.assertEqual(self.one()["needs"] if "needs" in self.one() else [], [])

    def fault(self):
        return next(task for task in self.book()["tasks"] if "fault" in task)

    def test_the_repair_says_what_is_broken_and_where(self):
        both = "echo 'warning: b.txt is long'; echo 'error: b.txt is wrong'"
        self.checked(both, both)
        self.done()
        said = self.task()
        self.assertIn("main fails its own check: 1 check today ran twice, until task 2 is done.", said)
        words = self.fault()["words"][0]
        self.assertIn("3 problems. All of them: ", words)  # The check's own `FAIL test_old` is the third.
        self.assertIn("A part counts", words)
        listed = words.split("All of them: ")[1].split()[0]
        with open(listed) as file:
            self.assertIn("warning: b.txt is long", file.read())

    def test_a_repair_in_part_is_no_failure(self):
        failing = lambda: self.book(lambda book: book["events"].append({"at": time.time(), "kind": "main fails", "text": "a.txt is wrong"}))
        self.task("add", "Change a")
        failing()
        self.task()
        ran = {"who": "w1", "at": time.time(), "why": "", "model": "claude-sonnet-9", "effort": "medium"}
        self.book(lambda book: book["tasks"][0].update(state="accepted", closed=time.time() - 1, told=True, tries=[ran]))
        failing()
        said = self.task()
        task = self.fault()
        self.assertEqual((task["state"], task["tries"][-1]["closer"]), ("open", "a part of it was repaired"))
        self.assertNotIn("effort high", said)
