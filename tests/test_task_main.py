"""A failing main: a run that broke off is no measure, and its repair says what is broken."""

import json
import time

from task_case import AGENT, TaskCase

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

    # As Anima's compiler wrapper died: one long line, and cargo's own end beside it.
    DEATH = ("echo \"error: game failed: error: could not compile \\`api\\` (lib) /  / Caused by: /   process didn't exit successfully: \\`bin/cargo-lock rustc --crate-name api $PWD/%s\\` (exit status: 254)\"; "
             "echo \"error: command \\`cargo test --no-run\\` exited with code 101\"")

    def waits_for_the_repair(self):
        said = self.done(code=1)
        self.assertNotIn("breaks something", said)
        self.assertIn("A tool of the check died twice", said)
        task = self.one()
        self.assertEqual((task["state"], task["tries"][-1].get("failed", ""), task["finished"]), ("open", "", "x"))
        self.assertEqual(self.fault()["fault"], "main fails")

    def test_a_tool_that_died_on_an_untouched_file_is_not_blamed_on_the_work(self):
        self.checked(on_work=self.DEATH % "b.txt")
        self.waits_for_the_repair()

    def test_a_tool_that_died_on_the_changed_file_names_no_problem_in_it(self):
        self.checked(on_work=self.DEATH % "a.txt")
        self.waits_for_the_repair()

    def test_a_tool_that_died_once_is_checked_again(self):
        self.checked(on_work=f"test -f once || {{ : > once; {self.DEATH % 'a.txt'}; }}")
        self.done()
        self.assertEqual(self.one()["state"], "judging")

    def test_a_real_fault_beside_a_dead_tool_goes_back(self):
        self.checked(on_work=f"echo 'error: a.txt:1: too long'; {self.DEATH % 'b.txt'}")
        said = self.done(code=1)
        self.assertIn("breaks something", said)
        self.assertIn("a.txt:1: too long", said)

    def test_a_crash_of_the_code_under_test_goes_back(self):
        self.checked(on_work="echo 'error: test of a.txt failed (signal: 11, SIGSEGV)'")
        self.assertIn("breaks something", self.done(code=1))

    def measured(self):
        """main fails as it always does, and each of its runs notes the files it was given."""
        self.ran = self.repo.parent / "ran"
        self.write("check.sh", f'case $PWD in */base) echo "$*" >> {self.ran} ;; esac\necho "FAIL test_old"\n[ $# = 0 ] || grep -Hn bug -- "$@" | sed "s/^/error: /"\nexit 1\n')
        self.write("c.txt", "bug\n")
        self.write(".agent.toml", 'check = "sh check.sh {files}"\n')
        self.git("add", ".")
        self.git("commit", "-qm", "a check")
        self.task("add", "Change one", "Change another")

    def hand(self, key, code, **files):
        slot = self.begin(key, f"w{key}")
        for name, text in files.items():
            self.write(f"{name}.txt", text, slot)
        return self.task("done", str(key), "x", cwd=slot, who=f"w{key}", code=code)

    def test_main_is_not_run_again_for_what_it_told(self):
        self.measured()
        self.assertIn("a.txt:1:bug", self.hand(1, 1, a="bug\n"))
        self.assertIn("a.txt:1:bug", self.hand(2, 1, a="bug\n"))
        self.assertEqual(self.ran.read_text(), "a.txt\n")

    def test_a_repair_that_left_the_check_alone_does_not_run_main_again(self):
        self.measured()
        self.hand(1, 1, a="bug\n")
        self.book(lambda book: book["tasks"][1].update(fault="main fails"))
        self.assertIn("a.txt:1:bug", self.hand(2, 1, a="bug\n"))  # Its own fault is still its own.
        self.assertEqual(self.ran.read_text(), "a.txt\n")

    def test_a_repair_of_the_check_runs_main_by_its_new_check(self):
        self.measured()
        self.hand(1, 1, a="bug\n")
        self.book(lambda book: book["tasks"][1].update(fault="main fails"))
        slot = self.begin(2, "w2")
        self.write("a.txt", "bug\n", slot)
        self.write("check.sh", (slot / "check.sh").read_text() + "# looks again\n", slot)
        self.task("done", "2", "x", cwd=slot, who="w2", code=1)
        self.assertEqual(self.ran.read_text(), "a.txt\na.txt check.sh\n")

    def test_main_is_run_only_for_what_it_has_not_told(self):
        self.measured()
        self.hand(1, 1, a="bug\n")
        # c.txt had its problem before, b.txt has a new one: main is asked about these two, never about a.txt again.
        said = self.hand(2, 1, a="x\n", b="bug\n", c="bug\nmore\n")
        self.assertIn("b.txt:1:bug", said)
        self.assertNotIn("c.txt:1:bug", said.split("Everything:")[0])
        self.assertEqual(self.ran.read_text().splitlines(), ["a.txt", "b.txt c.txt"])

    def test_what_main_has_is_found_by_a_run_of_the_new_files_alone(self):
        self.measured()
        self.hand(1, 1, a="bug\n")
        self.hand(2, 0, a="x\n", c="bug\nmore\n")
        self.assertEqual(self.one(2)["state"], "judging")
        self.assertEqual(self.ran.read_text().splitlines(), ["a.txt", "c.txt"])

    def test_a_new_failed_test_only_asks_main_about_unseen_files(self):
        self.measured()
        self.write("check.sh", (self.repo / "check.sh").read_text().replace("exit 1", '! grep -q bug a.txt || echo "FAIL test_new"\nexit 1'))
        self.git("commit", "-qam", "check")
        self.hand(1, 1, a="bug\n")
        self.assertIn("FAIL test_new", self.hand(2, 1, a="bug\n", b="x\n"))
        self.assertEqual(self.ran.read_text().splitlines(), ["a.txt", "b.txt"])

    def test_a_recorded_main_that_stopped_short_is_not_run_again(self):
        self.measured()
        self.write("check.sh", (self.repo / "check.sh").read_text().replace(
            'echo "FAIL test_old"', 'if grep -q swap a.txt; then echo "FAIL test_new"; else echo "FAIL test_old"; fi'))
        self.git("commit", "-qam", "different test failures")
        self.hand(1, 1, a="bug\n")
        said = self.hand(2, 1, a="swap\n")
        self.assertIn("its recorded run stopped short", said)
        self.assertNotIn("breaks something", said)
        self.assertEqual(self.ran.read_text().splitlines(), ["a.txt"])

    def test_runs_of_the_same_main_add_up_even_for_failed_tests(self):
        self.measured()
        self.write("check.sh", (self.repo / "check.sh").read_text().replace(
            "exit 1", 'for file; do [ "$file" != c.txt ] || echo "FAIL test_c_old"; done\nexit 1'))
        self.git("commit", "-qam", "a test selected by c")
        base = self.git("rev-parse", "main").strip()
        self.hand(1, 1, a="bug\n", b="first\n")
        self.hand(2, 0, a="second\n", b="second\n", c="bug\nmore\n")
        self.assertEqual(self.ran.read_text().splitlines(), ["a.txt b.txt", "c.txt"])
        self.assertEqual(self.one(2)["state"], "judging")
        known = json.loads((self.repo / ".git/agent/known.json").read_text())
        self.assertEqual([run[2] for run in known["ran"] if run[0] == base], [["a.txt", "b.txt", "c.txt"]])

    def test_new_file_asks_about_its_previously_unseen_folder(self):
        self.measured()
        self.write("src/old.fixture", "old\n")
        self.write("check.sh", (self.repo / "check.sh").read_text().replace(
            "exit 1", 'for file; do case "$file" in src/*) echo "FAIL test_src_old"; break;; esac; done\nexit 1'))
        self.git("add", ".")
        self.git("commit", "-qm", "a test selected by src")
        self.hand(1, 1, a="bug\n")
        self.hand(2, 0, a="second\n", **{"src/new": "new\n"})
        self.assertEqual(self.ran.read_text().splitlines(), ["a.txt", "src/old.fixture"])
        self.assertEqual(self.one(2)["state"], "judging")

    def test_new_file_counts_as_covered_in_a_seen_folder(self):
        self.measured()
        self.write("src/old.txt", "old\n")
        self.write("check.sh", (self.repo / "check.sh").read_text().replace(
            "exit 1", '[ "$(cat a.txt)" != new-fault ] || echo "FAIL test_new"\nexit 1'))
        self.git("add", ".")
        self.git("commit", "-qm", "a check with a new test")
        self.hand(1, 1, a="first\n", **{"src/old": "bug\n"})
        self.assertIn("FAIL test_new", self.hand(2, 1, a="new-fault\n", **{"src/new": "new\n"}))
        self.assertEqual(self.ran.read_text().splitlines(), ["a.txt src/old.txt"])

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

    def test_the_repair_of_main_goes_alone_tells_main_as_it_is_and_a_part_counts(self):
        self.task("add", "Change a", "Change b")
        self.book(lambda book: book["events"].append({"at": time.time(), "kind": "main fails", "text": "a.txt is wrong"}))
        said = self.task()
        self.assertIn("task start 3", said)
        self.assertNotIn("task start 1", said)
        self.assertIn("2 more come once the repair of main has its worker.", said)
        self.assertIn("First: a.txt is wrong", self.one(3)["words"][0])
        # Main was looked at again since: the task that nobody has says all of it.
        self.write(".git/agent/known.json", json.dumps({"problems": {key: [1, {}, [f"error: {key}"], ""] for key in ("one", "two")}}))
        self.task()
        self.assertIn("2 problems. All of them: ", self.one(3)["words"][0])
        slot = self.begin(3, "w3")
        self.assertIn("task start 1", self.task())
        self.write("a.txt", "fixed\n", slot)
        self.task("done", "3", "Repaired one", cwd=slot, who="w3")
        self.until(lambda: self.one(3)["state"] == "judging")
        self.assertIn("It repairs part of a failing", self.task("judge", who="j1"))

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

class StyleTests(TaskCase):
    def checked(self, *, style=True, real="", quick="", daily="", again=""):
        self.ran = self.repo.parent / "ran"
        self.write("check.sh", f'case $PWD in */base) echo full >> {self.ran} ;; esac\n' + """
for file in a.txt b.txt; do
    awk '/style/ { print FILENAME ":" FNR ": style: too long" }' "$file"
done
""" + real + "\nexit 1\n")
        self.write("again.sh", f"echo again >> {self.ran}\n" + 'for line; do printf "ok: %s\\n" "$line"; done\n')
        self.write(".agent.toml", 'check = "sh check.sh"\n' + ('style = "style:"\n' if style else "")
                   + f'quick = "{quick}"\ndaily = "{daily}"\nagain = "{again}"\n')
        self.git("add", ".")
        self.git("commit", "-qm", "a check with style findings")
        self.task("add", "Change a")

    def hand(self, content, code=0):
        slot = self.begin()
        self.write("a.txt", content, slot)
        return self.task("done", "1", "x", cwd=slot, who="w1", code=code)

    def known(self):
        return json.loads((self.repo / ".git/agent/known.json").read_text())

    def test_style_alone_lands_without_asking_main(self):
        self.checked(again="sh again.sh {problems}")
        self.hand("style\nstyle two\n")
        self.assertEqual(self.one()["state"], "judging")
        self.assertFalse(self.ran.exists())
        self.assertEqual(len(self.book()["tasks"]), 1)
        self.assertEqual(self.known()["style"], {"a.txt:1: style: too long": 1, "a.txt:2: style: too long": 1})
        self.assertIn("Style faults on main: 2.", self.task())

    def test_quick_sends_new_style_back_before_the_judge(self):
        self.write("quick.sh", """sed -i 's/fix me/fixed/' "$1"
awk '/style/ { print FILENAME ":" FNR ": style: too long"; bad = 1 } END { exit bad }' "$1"
""")
        self.checked(quick="sh quick.sh {files}")
        slot = self.begin()
        self.write("a.txt", "fix me\nstyle here\n", slot)
        said = self.task("done", "1", "x", cwd=slot, who="w1", code=1)
        self.assertIn("`quick` fails", said)
        self.assertIn("a.txt:2: style: too long", said)
        self.assertEqual(self.one()["state"], "running")
        self.assertEqual((slot / "a.txt").read_text(), "fixed\nstyle here\n")
        self.write("a.txt", "fixed\nshort\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertEqual(self.one()["state"], "judging")
        self.assertIn("only for what slipped through", self.task("judge", who="judge"))

    def test_style_that_main_has_already_is_not_the_workers(self):
        self.write("quick.sh", """awk '/style/ { print FILENAME ": style: too long"; bad = 1 } END { exit bad }' "$1"\n""")
        self.write("a.txt", "style on main\n")
        self.checked(quick="sh quick.sh {files}")
        self.hand("style on main\nmore\n")
        self.assertEqual(self.one()["state"], "judging")

    def test_only_the_new_real_failure_is_named(self):
        self.checked(real="if awk '/bug/ { found = 1 } END { exit !found }' a.txt; then echo 'error: a.txt:2: broken'; fi",
                     again="sh again.sh {problems}")
        self.write("b.txt", "style on main\n")
        self.git("commit", "-qam", "style on main")
        said = self.hand("style here\nbug\n", code=1)
        self.assertIn("error: a.txt:2: broken", said)
        self.assertNotIn("style: too long", said)
        self.assertEqual(self.ran.read_text().splitlines(), ["again"])

    def test_real_failure_on_main_is_still_a_repair(self):
        self.checked(real="echo 'FAIL test_old'")
        self.write("b.txt", "style on main\n")
        self.git("commit", "-qam", "style on main")
        self.hand("style here\n")
        said = self.task()
        self.assertIn("main fails its own check", said)
        self.assertEqual([task["fault"] for task in self.book()["tasks"] if "fault" in task], ["main fails"])
        listed = (self.repo / ".git/agent/logs/main-problems.txt").read_text()
        self.assertTrue(listed.startswith("FAIL test_old\nStyle faults: 2\n"), listed)

    def test_without_style_rule_the_same_output_refuses_landing(self):
        self.checked(style=False)
        self.write("b.txt", "style on main\n")
        self.git("commit", "-qam", "style on main")
        said = self.hand("style here\n", code=1)
        self.assertIn("a.txt:1: style: too long", said)
        self.assertIn("full", self.ran.read_text())

    def test_style_rule_does_not_hide_a_dead_tool(self):
        self.checked(real="if awk '/style/ { found = 1 } END { exit !found }' a.txt; then echo 'error: a.txt:1: style: exit code 137'; fi")
        said = self.hand("style here\n", code=1)
        self.assertIn("exit code 137", said)
        self.assertNotEqual(self.one()["state"], "judging")

    def test_invalid_style_regex_names_the_setting(self):
        self.write(".agent.toml", 'check = "true"\nstyle = "["\n')
        self.git("commit", "-qam", "an invalid style rule")
        said = self.task("add", "Work with an invalid setting", code=None)
        self.assertIn(".agent.toml line 2: invalid style regex", said)

    def test_legacy_repair_that_only_names_style_holds_nothing_back(self):
        self.checked()
        self.task("add", "Repair main")
        line = "a.txt:1: style: too long"
        self.book(lambda book: (book["tasks"][0].update(needs=[2]),
                                book["tasks"][1].update(fault="main fails", words=[f"Repair main. First: {line}"]),
                                book["events"].append({"at": time.time(), "kind": "main fails", "text": line})))
        # A book saved before the option existed has all findings under problems.
        self.write(".git/agent/known.json", json.dumps({"code": 1, "problems": {"old": [1, {}, [line], self.git("rev-parse", "HEAD").strip()]}}))
        self.hand("style here\n")
        self.assertEqual(self.one()["state"], "judging")
        self.assertEqual(self.one(2)["state"], "dropped")
        self.assertFalse(self.ran.exists())
        self.assertFalse(any(event["kind"] == "main fails" for event in self.book()["events"]))

    def test_daily_makes_one_cleanup_after_other_work_when_there_is_a_handful(self):
        self.checked(daily="sh check.sh")
        self.write("a.txt", "style\n")
        self.write("b.txt", "style\n" * 3)
        self.git("commit", "-qam", "a few style findings")
        self.call([AGENT, "__alone", "daily"], None, None, 0)
        self.assertEqual(len(self.book()["tasks"]), 1)
        self.write("b.txt", "style\n" * 4)
        self.git("commit", "-qam", "more style findings")
        for _ in range(2):
            self.book(lambda book: book.update(daily=0))
            self.call([AGENT, "__alone", "daily"], None, None, 0)
        self.task("add", "Work added later")
        tasks = self.book()["tasks"]
        self.assertEqual([task["id"] for task in tasks], [1, 3, 2])
        self.assertEqual(tasks[-1]["kind"], "fix")
        self.assertEqual(tasks[-1]["behind"], [1, 3])
        words = tasks[-1]["brief"]
        self.assertLess(words.index("b.txt (4)"), words.index("a.txt (1)"))
        self.assertIn("Split by meaning, change no behaviour, and raise no limit.", words)


class LandedTests(TaskCase):
    """What the run of landed work found is what main has now."""

    def measured(self, first=":"):
        """main fails as it always does, and each of its runs notes the files it was given. `first` runs in a worker's copy."""
        self.ran = self.repo.parent / "ran"
        self.write("check.sh", f'case $PWD in */base) echo "$*" >> {self.ran} ;; *) {first} ;; esac\necho "FAIL test_old"\n[ $# = 0 ] || grep -Hn bug -- "$@" | sed "s/^/error: /"\nexit 1\n')
        self.write("c.txt", "bug\n")
        self.write(".agent.toml", 'check = "sh check.sh {files}"\n')
        self.git("add", ".")
        self.git("commit", "-qm", "a check")
        self.task("add", *(f"Change number {number}" for number in range(1, 5)))

    def hand(self, key, code=0, **files):
        slot = self.begin(key, f"w{key}")
        for name, text in files.items():
            self.write(f"{name}.txt", text, slot)
        return self.task("done", str(key), "x", cwd=slot, who=f"w{key}", code=code)

    def runs(self):
        return self.ran.read_text().splitlines()

    def known(self):
        return json.loads((self.repo / ".git/agent/known.json").read_text())

    def test_daily_run_covers_old_faults_for_three_landings(self):
        self.measured()
        self.write("check.sh", f'case $PWD in */base) echo "$*" >> {self.ran} ;; esac\n' + """
for file; do
    case "$file" in
        *.txt) awk 'length > 8 { print "error: " FILENAME ":" FNR ": too long" }' "$file";;
    esac
done
echo "FAIL test_old"
exit 1
""")
        self.write("c.txt", "old long line\n")
        command = "sh check.sh " + " ".join(self.git("ls-files").splitlines())
        self.write(".agent.toml", f'check = "sh check.sh {{files}}"\ndaily = "{command}"\n')
        self.git("commit", "-qam", "same check each day")
        self.call([AGENT, "__alone", "daily"], None, None, 0)
        self.assertIn("daily", self.book())
        self.hand(1, a="new\n")
        self.hand(2, c="old long line\nmore\n")
        self.hand(3, b="new\n")
        self.assertEqual([self.one(key)["state"] for key in (1, 2, 3)], ["judging"] * 3)
        self.assertEqual(self.runs(), ["c.txt"])

    def test_a_landing_records_which_files_main_checked(self):
        self.measured()
        self.write("check.sh", (self.repo / "check.sh").read_text().replace(
            "exit 1", '[ "$(cat a.txt)" != new-fault ] || echo "FAIL test_new"\nexit 1'))
        self.git("commit", "-qam", "check for a new failure")
        self.hand(1, a="first\n")
        self.assertIn("FAIL test_new", self.hand(2, 1, a="new-fault\n"))
        self.assertEqual(self.runs(), ["a.txt"])

    def test_three_landings_only_ask_about_unseen_files(self):
        self.measured()
        self.write("d.txt", "bug\n")
        self.git("add", "d.txt")
        self.git("commit", "-qm", "old fault in d")
        self.hand(1, a="first\n", b="first\n")
        self.hand(2, b="second\n", c="bug\nsecond\n")
        self.hand(3, c="bug\nthird\n", d="bug\nthird\n")
        self.assertEqual(self.runs(), ["a.txt b.txt", "c.txt", "d.txt"])
        self.assertEqual([self.one(key)["state"] for key in (1, 2, 3)], ["judging"] * 3)

    def test_landings_on_a_red_main_run_it_once(self):
        self.measured()
        for key in (1, 2, 3):
            self.hand(key, a=f"{key}\n")  # The same file each time: what main told before it landed says nothing of it.
        self.assertEqual(self.runs(), ["a.txt"])
        self.assertIn("a.txt:1:bug", self.hand(4, 1, a="bug\n"))  # A new problem is still the work's own.

    def test_one_more_of_a_problem_main_has_is_refused(self):
        self.measured()
        self.hand(1, c="bug\nx\n")
        said = self.hand(2, 1, c="bug\nbug\n")
        self.assertIn("breaks something", said)
        self.assertIn("c.txt:2:bug", said)
        self.hand(3, c="bug\ny\n")
        self.assertEqual(self.runs(), ["c.txt"])

    def test_what_a_repair_repaired_is_not_old_when_it_comes_back(self):
        self.write("b.txt", "bug\n")
        self.measured()
        self.book(lambda book: book["tasks"][0].update(fault="main fails"))
        self.hand(1, b="bug\nz\n", c="fixed\n")
        self.assertNotIn("c.txt", " ".join(self.known()["problems"]))
        self.hand(2, b="bug\nq\n")  # What the repair left, its own run showed.
        self.assertEqual(self.runs(), ["b.txt c.txt"])
        self.assertIn("c.txt:1:bug", self.hand(3, 1, c="bug\n"))

    def warning_seen(self, line="warning: c.txt:1: old"):
        self.ran = self.repo.parent / "ran"
        self.write("c.txt", "old\n")
        self.write("tools/rules", "first\n")
        self.write("tools/check.sh", f"""case $PWD in */base) echo main >> {self.ran} ;; esac
if [ "$(cat b.txt)" = quiet ] && [ "$(cat a.txt)" != show ]; then exit 0; fi
printf '%s\n' '{line}'
if [ "$(cat a.txt)" = bug ]; then echo "error: a.txt:1: bug"; fi
exit 1
""")
        self.write(".agent.toml", 'check = "sh tools/check.sh"\n')
        self.git("add", ".")
        self.git("commit", "-qm", "a check with an old problem")
        self.task("add", "Find the old problem", "Repair the check", "Change again")
        self.hand(1, 1, a="bug\n")
        self.assertIn(line, [printed for entry in self.known()["problems"].values() for printed in entry[2]])

    def test_a_warning_survives_a_change_beside_the_check(self):
        self.warning_seen()
        self.write("tools/rules", "second\n")
        self.git("commit", "-qam", "changed the rules")
        self.hand(2, a="show\n")
        self.assertEqual(self.runs(), ["main"])

    def test_a_warning_survives_a_repair_in_another_file(self):
        self.warning_seen()
        self.book(lambda book: book["tasks"][1].update(fault="main fails"))
        self.hand(2, b="quiet\n")
        self.assertIn("warning: c.txt", " ".join(self.known().get("problems", {})))
        self.hand(3, a="show\n")
        self.assertEqual(self.runs(), ["main"])

    def test_a_warning_in_a_repaired_file_is_new_when_it_comes_back(self):
        self.warning_seen()
        self.book(lambda book: book["tasks"][1].update(fault="main fails"))
        self.hand(2, b="quiet\n", c="repaired\n")
        self.assertNotIn("warning: c.txt", " ".join(self.known().get("problems", {})))
        self.assertIn("warning: c.txt", self.hand(3, 1, a="show\n"))

    def test_a_repaired_test_is_new_when_it_fails_again(self):
        self.warning_seen("FAIL test_c")
        self.book(lambda book: book["tasks"][1].update(fault="main fails"))
        self.hand(2, b="quiet\n")
        self.assertNotIn("FAIL test_c", self.known().get("problems", {}))
        self.assertIn("FAIL test_c", self.hand(3, 1, a="show\n"))

    def replays(self, full, again, *, count=1):
        self.ran = self.repo.parent / "ran"
        self.write("check.sh", f"""case $PWD in
    */base) echo main >> {self.ran} ;;
    *) echo work >> {self.ran} ;;
esac
{full}
""")
        self.write("again.sh", f"""case $PWD in
    */base) echo ask-main >> {self.ran} ;;
    *) echo ask-work >> {self.ran} ;;
esac
{again}
""")
        self.write(".agent.toml", 'check = "sh check.sh"\nagain = "sh again.sh {problems}"\ntimeout_minutes = 1\n')
        self.git("add", ".")
        self.git("commit", "-qm", "a check with a replay")
        self.task("add", *(f"Change number {number}" for number in range(1, count + 1)))

    def test_main_answers_that_it_still_fails_without_a_whole_run(self):
        self.replays("echo 'FAIL test_old'; exit 1", "printf '%s\n' \"$@\"")
        self.hand(1, a="new\n")
        self.assertEqual(self.runs(), ["work", "ask-main"])
        events = self.book()["events"]
        event, = [event for event in events if event["kind"] == "main asked"]
        self.assertEqual(event["lines"], 1)
        self.assertIn("seconds", event)
        self.assertFalse(any(event["kind"] == "main checked" for event in events))

    def test_main_passes_and_work_still_fails_without_whole_runs(self):
        self.replays("""[ "$(cat a.txt)" != bug ] || { echo 'error: b.txt:1: bad'; exit 1; }""",
                     """case $PWD in */base) printf 'ok: %s\n' "$@" ;; *) printf '%s\n' "$@" ;; esac""")
        self.assertIn("breaks something", self.hand(1, 1, a="bug\n"))
        self.assertEqual(self.runs(), ["work", "ask-main", "ask-work"])

    def test_an_incomplete_answer_falls_back_to_the_whole_run(self):
        self.replays("echo 'FAIL test_one'; echo 'FAIL test_two'; exit 1", "printf 'ok: %s\n' \"$1\"")
        self.hand(1, a="new\n")
        self.assertEqual(self.runs(), ["work", "ask-main", "main"])

    def test_a_silent_success_falls_back_to_the_whole_run(self):
        self.replays("echo 'FAIL test_old'; exit 1", "exit 0")
        self.hand(1, a="new\n")
        self.assertEqual(self.runs(), ["work", "ask-main", "main"])

    def test_a_timed_out_answer_falls_back_to_the_whole_run(self):
        self.replays("echo 'FAIL test_old'; exit 1", "printf 'ok: %s\n' \"$@\"; sleep 90")
        self.hand(1, a="new\n")
        self.assertEqual(self.runs(), ["work", "ask-main", "main"])

    def slow(self):
        """As if the check usually took ten minutes."""
        self.book(lambda book: book.setdefault("events", []).extend({"at": 1, "kind": "check", "seconds": 600, "code": 0, "state": "x", "task": 9} for _ in range(9)))

    def test_a_slow_check_never_runs_main_as_a_whole(self):
        for answer, runs, said in (
            ("exit 0", ["work", "ask-work", "ask-main"], "FAIL test_one"),  # Nobody knows: the work's own.
            ("printf '%s\n' \"$1\"", ["work", "ask-work", "ask-main"], "FAIL test_two"),  # Main has the first one.
        ):
            with self.subTest(answer=answer):
                self.setUp()
                self.replays("echo 'FAIL test_one'; echo 'FAIL test_two'; exit 1", answer)
                self.slow()
                out = self.hand(1, 1, a="new\n")
                self.assertEqual(self.runs(), runs)
                self.assertIn(said, out)

    def test_after_a_slow_check_main_is_asked_about_every_failure(self):
        self.replays("for n in $(seq 1 85); do echo \"FAIL test_old_$n\"; done; exit 1", "printf '%s\\n' \"$@\"")
        self.slow()
        self.hand(1, a="new\n")
        self.assertEqual(self.runs(), ["work", "ask-work", "ask-main"])
        asked = next(each for each in self.book()["events"] if each["kind"] == "main asked")
        self.assertEqual(asked["lines"], 85)

    def test_a_slow_check_that_failed_from_the_load_passes_when_asked_again(self):
        self.replays("echo 'FAIL test_one'; echo 'FAIL test_two'; exit 1", "printf 'ok: %s\n' \"$@\"")
        self.slow()
        self.hand(1, a="new\n")
        self.assertEqual(self.runs(), ["work", "ask-work"])

    def test_of_a_slow_check_only_what_fails_again_goes_back(self):
        self.replays("echo 'FAIL test_one'; echo 'FAIL test_two'; exit 1",
                     "case $PWD in */base) printf 'ok: %s\n' \"$@\" ;; *) printf 'ok: %s\n%s\n' 'FAIL test_one' 'FAIL test_two' ;; esac")
        self.slow()
        out = self.hand(1, 1, a="new\n")
        self.assertIn("FAIL test_two", out)
        self.assertNotIn("FAIL test_one", out)
        self.assertEqual(self.runs(), ["work", "ask-work", "ask-main"])

    def test_a_replay_that_passes_in_work_still_needs_a_whole_run(self):
        seen = self.repo.parent / "seen"
        self.replays(f"""case $PWD in */base) exit 0 ;; esac
test ! -f {seen} || exit 0
: > {seen}
echo 'error: b.txt:1: bad'
exit 1""", "printf 'ok: %s\n' \"$@\"")
        self.hand(1, a="new\n")
        self.assertEqual(self.runs(), ["work", "ask-main", "ask-work", "work"])

    def test_a_replay_cannot_explain_one_more_of_a_counted_problem(self):
        self.replays("""echo 'error: b.txt:1: bad'
[ "$(cat a.txt)" != extra ] || echo 'error: a.txt:1: extra'
[ "$(cat a.txt)" != bug ] || echo 'error: b.txt:2: bad'
exit 1""", """for line; do
    case "$line" in *extra) printf 'ok: %s\n' "$line" ;; *) printf '%s\n' "$line" ;; esac
done""", count=2)
        self.assertIn("a.txt:1: extra", self.hand(1, 1, a="extra\n"))
        self.assertIn("b.txt:2: bad", self.hand(2, 1, a="bug\n"))
        self.assertIn("main", self.runs())
        self.assertEqual(self.runs().count("ask-main"), 1)

    def test_a_replay_gets_each_line_as_one_argument_without_its_copy(self):
        asked = self.repo.parent / "asked"
        self.replays(r"""printf 'error: %s/a.txt:10: a "$value" and it\047s bad\n' "$PWD"
exit 1""", f"""printf '%s\n' "$#" "$@" > {asked}
printf '%s\n' "$@" | sed "s@/a.txt:10:@$PWD/a.txt:20:@" """)
        self.hand(1, a="new\n")
        self.assertTrue(asked.is_file())
        self.assertEqual(asked.read_text(), '1\nerror: /a.txt:10: a "$value" and it\'s bad\n')
        self.assertEqual(self.runs(), ["work", "ask-main"])

    def forgotten(self, first):
        """The first work passes, and what its run found is not kept: the next one asks main."""
        self.measured(first)
        self.hand(1, a="1\n")
        self.hand(2, a="2\n")
        self.assertEqual(len(self.runs()), 2)

    def test_a_flaky_run_is_not_remembered(self):
        once = self.repo.parent / "once"
        self.forgotten(f"test -f {once} || {{ : > {once}; echo 'FAIL test_old'; echo 'error: b.txt no longer fits'; exit 1; }}")

    def test_a_run_with_a_dead_tool_is_not_remembered(self):
        # main dies the same way, so the work passes, but neither run got everywhere.
        self.measured()
        self.write("check.sh", (self.repo / "check.sh").read_text().replace('exit 1', 'echo "error: cc (signal: 9, SIGKILL)"\nexit 1'))
        self.git("commit", "-qam", "dies")
        self.hand(1, a="1\n", code=None)
        held = self.repo / ".git/agent/known.json"
        self.assertNotIn("checked", json.loads(held.read_text()) if held.exists() else {})

    def test_a_crashed_run_is_not_remembered(self):
        self.measured()
        self.write("check.sh", (self.repo / "check.sh").read_text().replace("exit 1", "exit 139"))
        self.git("commit", "-qam", "crashes")
        self.hand(1, a="1\n")
        self.hand(2, a="2\n")
        self.assertEqual(self.runs(), ["a.txt", "a.txt"])

    def test_changed_check_rules_throw_it_away(self):
        self.measured()
        self.hand(1, a="1\n")
        self.write("check.sh", (self.repo / "check.sh").read_text() + "# looks again\n")
        self.git("commit", "-qam", "another check")
        self.hand(2, a="2\n")
        self.assertEqual(self.runs(), ["a.txt", "a.txt"])

    def test_it_says_nothing_of_a_main_that_is_not_the_tree_that_was_checked(self):
        self.measured()
        self.hand(1, a="1\n")
        self.assertNotIn("checked", self.known())  # Used up by its landing.
