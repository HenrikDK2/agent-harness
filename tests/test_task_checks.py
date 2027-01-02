"""The project's check, held against what main does by itself: only what the work broke goes back, however a tool words it."""

import unittest

from task_case import TaskCase

# What main printed, and what the work did: nothing new in any of these.
SAME = [("Tests: 1 failed, 1 passed, 2 total", "Tests: 1 failed, 2 passed, 3 total"), ("5 examples, 1 failure", "6 examples, 1 failure"),
        ("Tests run: 5, Failures: 1", "Tests run: 6, Failures: 1"), ("Found 1 error in 1 file (checked 5 source files)", "Found 1 error in 1 file (checked 6 source files)"),
        ("==== 1 failed in 0.1s ====", "=== 1 failed, 1 passed in 1m 2s ==="), ("1 failure in 0.004 (0.005) seconds", "1 failure in 0.1 (0.2) seconds"),
        ("a.py:3:1: F401 `os` imported but unused", "a.py:9:1: F401 `os` imported but unused"), ("tests/test_a.py: 12 warnings", "tests/test_a.py: 13 warnings"),
        ("[gw0] [ 50%] FAILED t.py::test_old", "[gw3] [ 75%] FAILED t.py::test_old"), ("Failed Old [1 ms]", "Failed Old [< 1 ms]"),
        ("1/1 Test #1: old ....***Failed    1.10 sec", "1/1 Test #1: old ....***Failed    2.11 sec"), ("FAILED (failures=1)", "FAILED (failures=1, skipped=1)"),
        ("9 passed, 1 failed", "9 passed (1 slow, 2 leaky), 1 failed"), ("Tests: 3, Failures: 1.", "Tests: 4, Failures: 1, Skipped: 1."),
        ("thread 'old' (71) panicked at x.rs:1:2 2026-01-02T03:04:05.6 /tmp/tmp.aB1", "thread 'old' (93) panicked at x.rs:1:2 2026-01-02T03:09:15.7 /tmp/tmp.cD2")]
# Names and words that only sound like a fault.
FINE = ["test tests::returns_error ... ok", "t.py::test_raises_error PASSED [ 50%]", "--- PASS: TestParseError (0.00s)", "  ✓ throws an error (2 ms)",
        "Tests run: 3, Failures: 0, Errors: 0, Skipped: 0 - in a.B", "tests/test_errors.py ..F.   [100%]", "   Compiling thiserror v2.0.3", "gcc -Werror -c a.c",
        "1/2 Test #1: error_codes ......   Passed    0.01 sec", "PASS src/errors.test.js", "ok   pkg/errors 0.1s", "-- 6.6 s app edit::a_write_that_fails_is_told", "ok 2 - shows 2 errors", "test a::error_case ... ignored",
        "test result: ok. 1 passed; 0 failed; 0 ignored", "▶ error handling", "=== PAUSE TestError", "[       OK ] Parser.ReturnsError (0 ms)", "# Subtest: returns an error",
        "test_returns_error (test_a.T.test_returns_error)"]
# Each of these is a new fault, beside one of the same kind that main has.
NEW = [("Tests run: 5, Failures: 1", "Tests run: 6, Failures: 2"), ("FAILED t.py::test_add[1-2]", "FAILED t.py::test_add[2-2]"),
       ("a.py:3:1: F401 `os` imported but unused", "b.py:3:1: F401 `os` imported but unused"), ("error[E0308]: x", "error[E0309]: x"), ("error: x", "Segmentation fault (core dumped)"),
       ("✖ old", "✖ other"), ("", "make: *** missing separator"), ("", "-- 0.5 s FAILED edit::a_write"), ("FAILED (failures=1)", "FAILED (failures=2)"), ("FAILED case_1", "FAILED case_1\nFAILED case_1")]


class Checks(TaskCase):
    def project(self, script, **files):
        """Its check is this script, which `a.txt` and where it runs can steer."""
        self.write("check.sh", script)
        for name, text in files.items():
            self.write(f"{name}.txt", text)
        self.commit("the check")

    def printed(self, pairs):
        """What `done` says where main prints the first of each pair and the work the second, and both fail."""
        for name, side in (("on-main", 0), ("in-copy", 1)):
            self.write(name, "error: as before\n" + "\n".join(pair[side] for pair in pairs) + "\n", self.home)
        self.project(f"case $PWD in */base) cat {self.home}/on-main;; *) cat {self.home}/in-copy;; esac; exit 1\n")
        self.begun("x")
        return self.item(1, "a.txt", "x\n", code=None)

    def test_what_main_prints_too_is_not_new(self):
        said = self.printed(SAME + [("", line) for line in FINE])
        self.assertIn("Handed in", said)

    def test_each_new_fault_is_named(self):
        said = self.printed(NEW)
        for _, line in NEW:
            self.assertIn("  " + line.splitlines()[-1], said)
        self.assertNotIn("as before", said)

    def test_a_failure_that_names_nothing(self):
        # Silent on both sides is the same fault. A word more than main says is not.
        self.project("cat a.txt; exit 1\n", a="")
        self.begun("x")
        self.assertIn("Handed in", self.item(1, "b.txt", "x\n"))
        self.task("quick", "y", who="w2")
        self.assertIn("something else", self.item(1, "a.txt", "something else\n", who="w2", key=2, code=1))

    def test_old_warnings_do_not_hide_what_broke(self):
        self.project("for i in $(seq 60); do echo \"warning: unused variable v$i in $i.c\"; done\n! grep -q broken a.txt || { echo 'FAILED test_adds'; exit 1; }\n")
        self.begun("x")
        said = self.item(1, "a.txt", "broken\n", code=1)
        self.assertIn("FAILED test_adds", said)
        self.assertNotIn("unused variable", said)

    def test_make_does_not_hide_what_failed(self):
        self.write("Makefile", "test:\n\t@! grep -n bug a.txt\n")
        self.project("make test\n")
        self.begun("x")
        self.assertIn("1:a bug", self.item(1, "a.txt", "a bug\n", code=1))

    def test_a_check_that_dies_is_no_fault_of_the_work(self):
        # Killed once, as by a full memory: it runs again. A crash that the work causes is its own.
        self.project(f"[ -e {self.home}/once ] || {{ touch {self.home}/once; kill -9 $$; }}\ngrep -q crash a.txt && kill -SEGV $$; exit 0\n")
        self.begun("x")
        said = self.item(1, "b.txt", "x\n", code=None)
        if "Handed in" not in said:
            self.assertEqual(self.one()["fails"], 0, said)
            self.assertIn("Handed in", self.item(1, "b.txt", "x\n"), said)
        self.task("quick", "y", who="w2")
        self.item(1, "a.txt", "crash\n", who="w2", key=2, code=1)

    def test_a_check_that_cannot_run_or_hangs_blames_nobody(self):
        self.write(".agent.toml", 'check = "./missing"\n')
        self.commit()
        self.begun("x")
        said = self.item(1, "a.txt", "x\n", code=1)
        self.assertIn("missing", said)
        self.assertEqual((self.one()["fails"], self.main("a.txt")), (0, "one\n"))
        self.task("drop", "1", "no", who="lead")
        self.write(".agent.toml", 'check = "sleep 30"\ntimeout_minutes = 0.02\n')
        self.commit()
        self.task("quick", "y", who="w2")
        self.item(1, "a.txt", "x\n", who="w2", key=2, code=1)
        self.assertEqual(self.main("a.txt"), "one\n")

    def test_main_is_run_once_for_all_that_ask(self):
        runs = self.home / "runs"
        self.project(f"case $PWD in */base) echo x >> {runs};; esac; echo error: old; exit 1\n")
        for key, name in ((1, "a.txt"), (2, "b.txt")):
            self.task("quick", name, who=f"w{key}")
            self.item(1, name, "x\n", who=f"w{key}", key=key)
        self.assertLessEqual(len(runs.read_text().split()), 2)  # The second landing may ask the new main.


if __name__ == "__main__":
    unittest.main()
