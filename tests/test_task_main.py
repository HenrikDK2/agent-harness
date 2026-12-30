"""A run of main that broke off is no measure: nothing is blamed on the work for what that run did not reach."""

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
        return " ".join(self.book()["known"].get("problems", {}))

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
