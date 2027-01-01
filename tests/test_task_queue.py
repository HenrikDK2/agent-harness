"""The build queue of agent task: workers hand in and stop, one builder checks all that waits together."""

import fcntl
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import time

from task_case import AGENT, TaskCase


class QueueTests(TaskCase):
    def setUp(self):
        super().setUp()
        self.runs = self.repo.parent / "runs"
        self.go = self.repo.parent / "go"
        self.go.touch()
        # Notes every run in the builder's copy, and waits there while `go` is gone.
        self.write("check.sh", f'case $PWD in */build) echo "$*" >> {self.runs}; until [ -e {self.go} ]; do sleep 0.05; done;; esac\n' + (self.repo / "check.sh").read_text())
        self.write(".agent.toml", (self.repo / ".agent.toml").read_text() + "queue = true\n")
        for name in "cdef":
            self.write(f"{name}.txt", "one\n")
        self.git("add", ".")
        self.git("commit", "-qm", "queue")
        self.addCleanup(self.stop)

    def stop(self):
        self.go.touch()
        self.until(lambda: self.free())

    def free(self):
        with open(self.repo / ".git/agent/builder.lock", "w") as lock:
            try:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                return True
            except BlockingIOError:
                return False

    def states(self):
        return {task["id"]: task["state"] for task in self.book()["tasks"]}

    def built(self):
        """All that waited is built, and the builder has ended: it writes a state first, and cleans up after it."""
        self.until(lambda: not {"queued", "building"}.intersection(self.states().values()) and self.free())

    def hand_in(self, held=lambda: None, again="", **files):
        """One task per file, handed in while the builder is held back, so that they wait together."""
        self.task("add", *(f"Change file {name}{again}" for name in files))
        first = len(self.book()["tasks"]) - len(files) + 1
        with open(self.repo / ".git/agent/builder.lock", "w") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            for key, (name, text) in enumerate(files.items(), first):
                slot = self.begin(key, f"w{key}")
                self.write(f"{name}.txt", text, slot)
                self.assertIn("is handed in", self.task("done", str(key), f"Change {name}", cwd=slot, who=f"w{key}"))
            held()

    def kill_builder(self):
        notes = lambda: [text for note in (self.repo / ".git/agent/logs").glob("running-*") if len((text := note.read_text()).splitlines()) == 2]
        self.until(notes)
        os.kill(int(notes()[0].splitlines()[1].split()[0]), signal.SIGKILL)

    def test_all_that_waits_is_checked_once(self):
        self.hand_in(a="x\n", b="x\n", c="x\n", d="x\n")  # More than the two workers: each place is free at once.
        self.assertIn("4 queued", self.task())
        self.built()
        self.assertEqual(self.states(), dict.fromkeys(range(1, 5), "judging"))
        self.assertEqual(self.runs.read_text(), "a.txt b.txt c.txt d.txt\n")
        for key, name in enumerate("abcd", 1):
            commit = self.one(key)["landed"][0]
            self.assertEqual(self.git("show", "--format=%s", "--name-only", commit).split(), ["Change", name, f"{name}.txt"])
        self.assertEqual((self.repo / "d.txt").read_text(), "x\n")
        self.assertEqual(self.git("status", "--porcelain"), "")
        self.assertEqual(self.git("branch", "--list", "agent-work/*"), "")

    def test_the_repair_of_main_is_checked_before_all_that_waits(self):
        self.hand_in(a="x\n", b="x\n", c="x\n", held=lambda: self.book(lambda book: book["tasks"][2].update(fault="main fails")))
        self.task()
        self.built()
        self.assertEqual(self.runs.read_text().splitlines(), ["c.txt", "a.txt b.txt"])

    def test_any_repair_is_checked_before_other_work_and_that_of_main_first(self):
        faults = lambda book: (book["tasks"][1].update(fault="daily"), book["tasks"][2].update(fault="main fails"))
        self.hand_in(a="x\n", b="x\n", c="x\n", held=lambda: self.book(faults))
        self.task()
        self.built()
        self.assertEqual(self.runs.read_text().splitlines(), ["c.txt", "b.txt", "a.txt"])

    def test_what_the_builder_landed_on_a_red_main_is_not_asked_of_main_again(self):
        main = self.repo.parent / "main-runs"
        self.write("check.sh", f'case $PWD in */base) echo "$*" >> {main};; esac\necho "FAIL test_old"\nexit 1\n')
        self.git("commit", "-qam", "red")
        for text in ("x\n", "y\n", "z\n"):  # The same files each time, two of them as one batch.
            self.hand_in(a=text, b=text, again=f" to {text.strip()}")
            self.task()
            self.built()
        self.assertEqual(list(self.states().values()).count("judging"), 6)  # The seventh is the repair of main.
        self.assertEqual(main.read_text().splitlines(), ["a.txt b.txt"])

    def test_a_builder_started_by_an_older_file_makes_place_for_the_installed_one(self):
        installed = Path(self.tmp.name) / ".config/agent-harness/bin/agent"
        installed.parent.mkdir(parents=True)
        shutil.copy(AGENT, installed)
        by = Path(self.tmp.name) / "by"
        # The check notes which program the builder above it is.
        look = f"""p=$$
while [ $p -gt 1 ]; do
    case $(tr '\\0' ' ' </proc/$p/cmdline) in *"__alone build"*) readlink /proc/$p/exe >>{by}; break;; esac
    p=$(awk '/^PPid/ {{print $2}}' /proc/$p/status)
done
"""
        self.write("check.sh", look + (self.repo / "check.sh").read_text())
        self.git("commit", "-qam", "check says who builds")
        self.hand_in(a="x\n")
        self.task()
        self.built()
        self.assertEqual(by.read_text().splitlines(), [str(installed)])

    def test_a_broken_one_goes_back_and_the_others_land(self):
        self.hand_in(a="x\n", b="bug\n", c="x\n")
        self.task()
        self.built()
        self.assertEqual(self.states(), {1: "judging", 2: "open", 3: "judging"})
        # What the batch told is not asked again: b.txt goes back without a check of its own.
        self.assertEqual(self.runs.read_text().splitlines(), ["a.txt b.txt c.txt", "a.txt c.txt"])
        self.assertIn("b.txt:1:bug", self.one(2)["sent_back"])
        self.assertTrue((self.repo / ".git/agent/logs/check-2.log").is_file())
        slot = self.begin(2, "again")
        said = self.task(cwd=slot, who="again")
        self.assertIn("it could not land", said)
        self.assertIn("b.txt", said)
        self.assertNotIn("Earlier tries failed", said)
        self.assertEqual((slot / "b.txt").read_text(), "bug\n")
        self.task("done", "2.2", "Still wrong", cwd=slot, who="again")
        self.built()
        self.assertEqual(len([each for each in self.one(2)["tries"] if each.get("failed")]), 1)
        slot = self.begin(2, "third")
        self.write("b.txt", "x\n", slot)
        self.task("done", "2.3", "Right", cwd=slot, who="third")
        self.built()
        self.assertEqual(self.states()[2], "judging")

    def test_a_file_that_is_named_without_a_place_is_checked_by_itself(self):
        self.write("check.sh", f'echo "$*" >> {self.runs}\n[ "$(cat b.txt)" != two ] || {{ echo "error: something is off with b.txt"; exit 1; }}\n')
        self.git("commit", "-qam", "check")
        self.hand_in(a="x\n", b="two\n", c="x\n")
        self.task()
        self.built()
        self.assertEqual(self.states(), {1: "judging", 2: "open", 3: "judging"})
        self.assertIn("b.txt", self.runs.read_text().splitlines())

    def quick(self, command="sh quick.sh {files}", script='grep -Hn bug -- "$@" | sed "s/^/error: /" | { ! grep . ; }\n'):
        self.write("quick.sh", script)
        self.write("c.txt", "bug\n")
        self.write(".agent.toml", (self.repo / ".agent.toml").read_text() + f'quick = "{command}"\n')
        self.git("add", ".")
        self.git("commit", "-qm", "quick")
        self.task("add", "Change a file")
        return self.begin()

    def test_a_new_problem_that_quick_finds_is_told_at_done(self):
        slot = self.quick()
        self.write("a.txt", "bug\n", slot)
        said = self.task("done", "1", "x", cwd=slot, who="w1", code=1)
        self.assertIn("a.txt:1:bug", said)
        self.assertNotIn(self.one()["state"], ("queued", "building", "judging"))
        self.assertFalse(self.runs.exists())
        self.write("a.txt", "x\n", slot)
        self.assertIn("is handed in", self.task("done", "1", "x", cwd=slot, who="w1"))
        self.built()

    def test_quick_finds_names_with_spaces_and_blames_no_other_file(self):
        said_by = self.repo.parent / "found.log"
        self.write("spaces.txt", "fine\n")
        self.write("other notes with spaces.txt", "fine\n")
        slot = self.quick(script=f"[ ! -e 'notes with spaces.txt' ] || ! grep . '{said_by}'\n")  # Main has nothing of it.
        for name in ("notes with spaces.txt", "spaces.txt", "my folder/deep.txt"):
            self.write(name, "changed\n", slot)
        for line in ("error: ./notes with spaces.txt:1:1: error: `teh` should be `the`", "error: my folder/deep.txt:3: wrong", f"error: {slot}/notes with spaces.txt: wrong", "error: ./spaces.txt:1: wrong"):
            said_by.write_text(line + "\n")
            said = self.task("done", "1", "Change a", cwd=slot, who="w1", code=1)
            self.assertIn("`quick` fails", said, line)
        # Of files this work did not touch: nothing holds it back.
        said_by.write_text("error: ./other notes with spaces.txt:1:1: error: `teh` should be `the`\nerror: ./folder/deep.txt:3: wrong\n")
        self.assertNotIn("`quick` fails", self.task("done", "1", "Change a", cwd=slot, who="w1"))

    def test_what_main_has_in_that_file_passes_quick(self):
        slot = self.quick()
        self.write("c.txt", "bug\nmore\n", slot)
        self.assertIn("is handed in", self.task("done", "1", "x", cwd=slot, who="w1"))
        self.built()

    def test_quick_fixes_only_the_files_of_the_hand_in(self):
        slot = self.quick(script='printf "fixed\\n" > "$1"\nprintf "left out\\n" > b.txt\nprintf "new\\n" > new.txt\n')
        self.book(lambda book: book["tasks"][0].update(passed=True, saw={}))
        self.write("a.txt", "needs formatting\n", slot)
        said = self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertIn("`quick` fixed a.txt", said)
        self.assertIn("is handed in", said)
        self.built()
        self.assertEqual(self.one()["state"], "accepted")
        self.assertEqual(self.git("show", "main:a.txt"), "fixed\n")
        self.assertEqual(self.git("show", "main:b.txt"), "one\n")
        self.assertEqual((self.repo / ".git/agent/left-out/1/b.txt").read_text(), "left out\n")
        self.assertEqual((self.repo / ".git/agent/left-out/1/new.txt").read_text(), "new\n")

    def test_a_slow_quick_lets_the_work_through(self):
        slot = self.quick("sleep 30; false")
        self.write("a.txt", "x\n", slot)
        self.env["AGENT_TEST_MINUTES"] = str(1 / 60)
        self.assertIn("is handed in", self.task("done", "1", "x", cwd=slot, who="w1"))
        self.assertIn("quick too slow", [each["kind"] for each in self.book()["events"]])
        self.built()

    def test_a_break_that_names_no_file_is_found_by_halves(self):
        self.write("check.sh", f'echo "$*" >> {self.runs}\n[ "$(cat c.txt)" != two ] || {{ echo "error: something is off"; exit 1; }}\n')
        self.git("commit", "-qam", "check")
        self.hand_in(a="x\n", b="x\n", c="two\n", d="x\n")
        self.task()
        self.built()
        self.assertEqual(self.states(), {1: "judging", 2: "judging", 3: "open", 4: "judging"})

    def test_a_failing_proof_holds_back_only_its_own_task(self):
        self.task("add", "Change a", "Change b", "Change c")
        with open(self.repo / ".git/agent/builder.lock", "w") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            for key, name in enumerate("abc", 1):
                slot = self.begin(key, f"w{key}")
                self.write(f"{name}.txt", "good\n", slot)
                self.task("proof", str(key), f"grep good {name}.txt" + ("; case $PWD in */build) false;; esac" if name == "b" else ""), cwd=slot, who=f"w{key}")
                self.task("done", str(key), "x", cwd=slot, who=f"w{key}")
        self.task()
        self.built()
        self.assertEqual(self.states(), {1: "judging", 2: "open", 3: "judging"})
        self.assertIn("The proof fails", self.one(2)["sent_back"])
        self.assertIn("good", self.one(1)["after"]["text"])

    def test_two_in_the_same_lines(self):
        self.task("add", "The first", "The second")
        with open(self.repo / ".git/agent/builder.lock", "w") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            for key in (1, 2):
                slot = self.begin(key, f"w{key}")
                self.write("a.txt", f"by {key}\n", slot)
                self.task("done", str(key), "x", cwd=slot, who=f"w{key}")
        self.task()
        self.built()
        self.assertEqual(self.states(), {1: "judging", 2: "open"})
        said = self.task("start", "2", who="w3")
        slot = self.env_cache() / str(self.one(2)["slot"])
        self.assertIn(f"in these files in {slot}.", said)
        self.assertIn(f"git -C {slot} add FILE", said)
        self.assertIn("<<<<<<<", (slot / "a.txt").read_text())
        self.assertNotIn("half-merged", self.git("branch"))
        self.assertEqual(sum(each["kind"] == "conflict" for each in self.book()["events"]), 1)
        self.write("a.txt", "by 1 and 2\n", slot)
        self.task("done", "2.2", "x", cwd=slot, who="w3")
        self.built()
        self.assertEqual(self.git("show", "main:a.txt"), "by 1 and 2\n")

    def test_dropped_or_corrected_while_it_waits_or_is_built(self):
        self.go.unlink()
        self.hand_in(a="x\n", b="x\n", c="x\n", d="x\n")
        self.task("drop", "4", "no")
        self.task()
        self.until(self.runs.exists)
        self.task("tell", "2", "make it y")
        self.go.touch()
        self.built()
        self.assertEqual(self.states(), {1: "judging", 2: "open", 3: "judging", 4: "dropped"})
        self.assertEqual([self.git("show", f"main:{name}.txt") for name in "abcd"], ["x\n", "one\n", "x\n", "one\n"])
        self.assertEqual((self.begin(2, "w9") / "b.txt").read_text(), "x\n")

    def test_a_builder_stopped_from_outside_is_no_fault(self):
        log, state = self.repo / ".git/agent/logs/builder.log", self.repo.parent / ".local/state/agent-harness/problems.json"
        # What an older version noted of such stops must not keep the warning up.
        state.write_text(json.dumps({"told": {"walls": ""}, "cuts": {str(self.repo): {"1": time.time(), "2": time.time()}}}))

        def signalled():
            note = next(note for note in (self.repo / ".git/agent/logs").glob("running-*"))
            os.kill(int(note.read_text().splitlines()[1].split()[0]), signal.SIGTERM)

        def paused():
            self.task("pause", "stop everything")

        def session_ended():  # Killed with no word of it, and the user's systemd started after it last wrote.
            self.kill_builder()
            self.until(self.free)
            os.utime(log, (1, 1))

        manager = f"/sys/fs/cgroup/user.slice/user-{os.getuid()}.slice/user@{os.getuid()}.service/init.scope/cgroup.procs"
        stops = [signalled, signalled, paused, paused] + [session_ended, session_ended] * os.path.exists(manager)
        for name, stop in zip("abcdef", stops):
            self.go.unlink()
            self.runs.unlink(missing_ok=True)
            self.hand_in(**{name: "x\n"})
            self.task()
            self.until(self.runs.exists)
            stop()
            self.until(self.free)
            self.go.touch()
            said = self.task("resume") if stop == paused else ""
            self.assertNotIn("Finished work gets stuck", said + self.task(), stop.__name__)
            self.built()
            self.until(self.free)
        self.assertEqual(json.loads(state.read_text()).get("died", {}), {})

    def test_a_builder_that_is_killed(self):
        for twice, files in enumerate(({"a": "x\n", "b": "x\n"}, {"c": "x\n"})):
            self.go.unlink()
            self.runs.unlink(missing_ok=True)
            self.hand_in(**files)
            self.task()
            self.until(self.runs.exists)
            self.kill_builder()
            self.until(self.free)
            self.go.touch()
            said = self.task()
            self.assertIn("The builder stopped in the middle", said)
            self.assertEqual("Finished work gets stuck" in said, bool(twice), said)  # Once can happen.
            self.built()
            self.until(self.free)
        self.assertEqual(set(self.states().values()), {"judging"})
        self.assertNotIn("The builder stopped", self.task())

    def test_content_lands_during_a_build(self):
        self.go.unlink()
        self.hand_in(a="x\n", b="x\n")
        self.task("add", "Level")
        slot = self.begin(3, "w3")
        self.task()
        self.until(self.runs.exists)
        self.write("content/level.txt", "new\n")
        self.assertIn("is handed in", self.task("done", "3", "Level", "content/level.txt", cwd=slot, who="w3"))
        self.write("content/level.txt", "new\nand more by someone else\n")
        self.go.touch()
        self.built()
        self.assertEqual(self.states(), dict.fromkeys((1, 2, 3), "judging"))
        self.assertEqual(self.runs.read_text(), "a.txt b.txt\ncontent/level.txt\n")
        self.assertEqual((self.repo / "content/level.txt").read_text(), "new\nand more by someone else\n")
        self.assertEqual(self.git("diff", "--cached", "--name-only"), "")
        self.write("content/level.txt", "new\n")
        self.assertEqual(self.git("show", "main:content/level.txt") + self.git("show", "main:b.txt"), "new\nx\n")
        self.assertEqual(self.git("status", "--porcelain"), "")

    def test_the_same_lines_as_an_earlier_edit_go_to_the_builder_too(self):
        """Never checked in the worker's own call, and the earlier edits are a commit of their own, as without a builder."""
        for name in ("song", "gone"):
            self.write(f"content/{name}.txt", "la\n")
        self.git("add", ".")
        self.git("commit", "-qm", "content")
        for name in ("song", "gone"):
            self.write(f"content/{name}.txt", "the user's la\n")
        self.task("add", "Louder")
        slot = self.begin(1, "w1")
        self.write("content/song.txt", "the user's LA\n")
        (self.repo / "content/gone.txt").unlink()
        self.go.unlink()
        self.assertIn("is handed in", self.task("done", "1", "Louder", "content/song.txt", "content/gone.txt", cwd=slot, who="w1"))
        self.go.touch()
        self.built()
        self.assertEqual(self.one()["state"], "judging", self.one().get("sent_back"))
        self.assertIn("Unsaved edits from before task 1", self.git("log", "-1", "--format=%s", "HEAD~1"))
        self.assertNotIn("kept_both", self.one())  # Nothing of it is left for a later round.
        self.assertEqual(self.git("show", "HEAD~1:content/gone.txt"), "the user's la\n")
        self.assertEqual(self.git("show", "main:content/song.txt"), "the user's LA\n")
        self.assertEqual(self.git("status", "--porcelain"), "")

    def test_content_of_several_lands_in_one_build(self):
        self.write("content/old.txt", "old\n")
        self.git("add", ".")
        self.git("commit", "-qm", "old")
        self.task("add", "Make the level", "Make the quest", "Make a third", "Remove the old one")
        with open(self.repo / ".git/agent/builder.lock", "w") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            for key, name, text in ((1, "level", "one\n"), (2, "quest", "two\n"), (3, "wrong", "bug\n")):
                who = f"w{key}"
                slot = self.begin(key, who)
                self.write(f"content/{name}.txt", text)
                self.task("done", str(key), "Made it", f"content/{name}.txt", cwd=slot, who=who)
            slot = self.begin(4, "w4")
            (self.repo / "content/old.txt").unlink()
            self.task("done", "4", "Gone", "content/old.txt", cwd=slot, who="w4")
        self.task()
        self.until(lambda: self.states() == {1: "judging", 2: "judging", 3: "open", 4: "judging"})
        self.assertEqual(self.git("ls-tree", "--name-only", "main:content").split(), ["level.txt", "quest.txt"])
        self.assertEqual(self.git("status", "--porcelain", "-uall").split(), ["??", "content/wrong.txt"])
        slot = self.begin(3, "w5")
        self.write("content/wrong.txt", "right\n")
        self.task("done", "3", "Right", "content/wrong.txt", cwd=slot, who="w5")
        self.until(lambda: self.states()[3] == "judging")
        self.assertEqual(self.git("show", "main:content/wrong.txt"), "right\n")
        self.assertEqual(self.git("status", "--porcelain"), "")

    def test_a_builder_makes_place_for_a_newer_agent(self):
        base = self.repo.parent
        installed, marker = base / "installed", base / "newer-builds"
        for name in ("old", "new"):
            (base / name / "bin").mkdir(parents=True)
        shutil.copy(AGENT, base / "old/bin/agent")
        (base / "new/bin/agent").write_text(f'#!/bin/sh\ntouch {marker}\nexec {AGENT} "$@"\n')
        (base / "new/bin/agent").chmod(0o755)
        installed.symlink_to("old")
        (base / "cache/agent-harness/daemon.sock").unlink(missing_ok=True)  # The installed one starts the next daemon.
        self.go.unlink()
        self.hand_in(a="x\n", b="x\n")
        self.call([str(installed / "bin/agent"), "task"], None, None, 0)
        self.until(self.runs.exists)
        self.task("add", "Change c")
        self.finish(3, "w3", "x\n", file="c.txt")
        installed.unlink()
        installed.symlink_to("new")
        self.assertFalse(marker.exists())
        self.go.touch()
        self.built()
        self.assertEqual(self.states(), dict.fromkeys((1, 2, 3), "judging"))
        self.assertTrue(marker.exists())

    def test_a_commit_to_the_same_file_during_a_build(self):
        self.go.unlink()
        self.hand_in(a="x\n", b="x\n")
        self.task()
        self.until(self.runs.exists)
        self.write("a.txt", "by the user\n")
        self.git("commit", "-qam", "user")
        self.go.touch()
        self.built()
        self.assertEqual(self.states(), {1: "open", 2: "judging"})
        self.assertEqual(self.git("show", "main:a.txt"), "by the user\n")

    def test_a_commit_elsewhere_in_the_same_file_is_built_again(self):
        self.write("a.txt", "one\n" * 20)
        self.git("commit", "-qam", "longer")
        self.go.unlink()
        self.hand_in(a="x\n" + "one\n" * 19, b="x\n")
        self.task()
        self.until(self.runs.exists)
        self.write("a.txt", "one\n" * 19 + "user\n")
        self.git("commit", "-qam", "user")
        self.go.touch()
        self.built()
        self.assertEqual(self.states(), {1: "judging", 2: "judging"})
        self.assertEqual(self.runs.read_text(), "a.txt b.txt\n" * 2)
        self.assertEqual(self.git("show", "main:a.txt"), "x\n" + "one\n" * 18 + "user\n")

    def test_unsaved_edits_in_the_way_need_no_worker_afterwards(self):
        self.write("a.txt", "the user types\n")
        self.hand_in(a="x\n", b="x\n")
        self.task()
        self.built()
        self.assertEqual(self.states(), {1: "held", 2: "judging"})
        self.assertEqual(self.runs.read_text(), "b.txt\n")  # Nothing was built in vain.
        self.assertEqual((self.repo / "a.txt").read_text(), "the user types\n")
        self.git("checkout", "a.txt")
        self.task()
        self.built()
        self.assertEqual(self.states(), {1: "judging", 2: "judging"})

    def test_a_change_of_the_check_is_built_first_and_by_itself(self):
        self.task("add", "Change a", "Change b", "A quicker check")
        with open(self.repo / ".git/agent/builder.lock", "w") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            for key, name in enumerate(("a.txt", "b.txt", "check.sh"), 1):
                slot = self.begin(key, f"w{key}")
                self.write(name, (slot / name).read_text() + "# x\n", slot)
                self.task("done", str(key), "x", cwd=slot, who=f"w{key}")
        self.task()
        self.built()
        self.assertEqual(self.states(), dict.fromkeys((1, 2, 3), "judging"))
        self.assertEqual(self.runs.read_text().splitlines()[:2], ["check.sh", "a.txt b.txt"])

    # ---- found by the thirty-seventh review

    def during(self, script, last="true"):
        """A check that does this once, the first time the builder runs it."""
        once = self.repo.parent / "once"
        self.write("check.sh", f'case $PWD in */build) echo "$*" >> {self.runs}; [ -e {once} ] || {{ touch {once}; {script}\n}};; esac\n{last}\n')
        self.git("commit", "-qam", "check")

    def test_a_commit_right_after_a_landing_stays(self):
        hook = self.repo / ".git/hooks/post-merge"
        hook.write_text(f'#!/bin/sh\n[ -e {self.runs}.once ] || {{ touch {self.runs}.once; echo user > c.txt; AGENT_TASK=1 git commit -qm user c.txt; }}\n')
        hook.chmod(0o755)
        self.hand_in(a="x\n", b="x\n")
        self.task()
        self.built()
        self.assertEqual([self.git("show", f"main:{name}.txt") for name in "abc"], ["x\n", "x\n", "user\n"])

    def test_what_a_killed_check_wrote_never_lands(self):
        self.during(f"echo generated > a.txt; echo x > .env; until [ -e {self.go} ]; do sleep 0.05; done")
        self.go.unlink()
        self.hand_in(a="x\n")
        self.task()
        self.until(self.runs.exists)
        self.kill_builder()
        self.until(self.free)
        self.task()
        self.built()
        self.assertEqual(self.git("show", "main:a.txt"), "x\n")
        self.assertNotIn(".env", self.git("ls-tree", "--name-only", "main"))

    def handed_in_anew(self, meanwhile):
        copies = self.repo.parent / "cache/agent-harness/*/1"
        self.during(f"(cd {self.repo}; {AGENT} task tell 2 'make it bad'; {AGENT} task start 2; {meanwhile}; cd {copies}; echo bad > b.txt; "
                    f"{AGENT} task done 2.2 bad) >/dev/null 2>&1", '! [ "$(cat b.txt)" = bad ]')
        self.hand_in(a="x\n", b="x\n")
        self.task()
        self.until(lambda: self.states() == {1: "judging", 2: "open"})
        self.assertEqual((self.git("show", "main:a.txt"), self.git("show", "main:b.txt")), ("x\n", "one\n"))

    def test_handed_in_anew_during_the_build(self):
        self.handed_in_anew("true")

    def test_handed_in_anew_while_main_moves(self):
        self.handed_in_anew("echo user > c.txt; AGENT_TASK=1 git commit -qm user c.txt")

    def test_dropped_from_a_group_that_only_holds_together(self):
        self.during(f"(cd {self.repo} && {AGENT} task drop 2 no) >/dev/null 2>&1", "cmp a.txt b.txt")
        self.hand_in(a="x\n", b="x\n")
        self.task()
        self.until(lambda: self.states() == {1: "open", 2: "dropped"})
        self.assertEqual(self.git("show", "main:a.txt"), "one\n")

    def test_the_first_of_a_group_is_dropped(self):
        self.go.unlink()
        self.hand_in(a="x\n", b="x\n")
        self.task()
        self.until(self.runs.exists)
        self.task("drop", "1", "no")
        self.go.touch()
        self.built()
        self.assertEqual(self.states(), {1: "dropped", 2: "judging"})
        self.assertEqual(self.git("show", "main:a.txt"), "one\n")

    def test_a_setting_that_changes_no_check_does_not_wait_in_line(self):
        self.go.unlink()
        self.hand_in(a="x\n")
        self.task()
        self.until(self.runs.exists)
        self.task("add", "More workers")
        self.finish(2, "w2", (self.repo / ".agent.toml").read_text().replace("workers = 2", "workers = 5"), file=".agent.toml")
        self.assertEqual(self.states()[2], "judging")
        self.assertIn("workers = 5", self.git("show", "main:.agent.toml"))
        self.go.touch()
        self.built()
        self.assertEqual(self.states(), {1: "judging", 2: "judging"})
        self.assertEqual(self.runs.read_text(), "a.txt\n")

    def test_a_new_check_counts_for_the_next_in_line(self):
        self.task("add", "A stricter check", "Change file b")
        with open(self.repo / ".git/agent/builder.lock", "w") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            for key, (name, text) in enumerate(((".agent.toml", 'check = "cmp b.txt c.txt"\nqueue = true\n'), ("b.txt", "x\n")), 1):
                slot = self.begin(key, f"w{key}")
                self.write(name, text, slot)
                self.task("done", str(key), "x", cwd=slot, who=f"w{key}")
        self.task()
        self.built()
        self.assertEqual(self.states(), {1: "judging", 2: "open"})

    def test_a_proof_does_not_lean_on_another(self):
        self.task("add", "Change file a", "Change file b", "Change file c")
        with open(self.repo / ".git/agent/builder.lock", "w") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            for key, (name, proof) in enumerate((("a", "touch evidence"), ("b", "test -f evidence"), ("c", "true")), 1):
                slot = self.begin(key, f"w{key}")
                self.write("evidence", "", slot)
                self.task("proof", str(key), proof, cwd=slot, who=f"w{key}")
                (slot / "evidence").unlink()
                self.write(f"{name}.txt", "x\n", slot)
                self.task("done", str(key), "x", cwd=slot, who=f"w{key}")
        self.task()
        self.built()
        self.assertEqual(self.states(), {1: "judging", 2: "open", 3: "judging"})

    def test_main_is_written_anew(self):
        self.hand_in(a="x\n", b="x\n")
        self.git("reset", "-q", "--hard", self.git("commit-tree", "HEAD^{tree}", "-m", "anew").strip())
        self.task()
        self.built()
        self.assertEqual(self.states(), {1: "judging", 2: "judging"})
        self.assertEqual(self.git("show", "main:b.txt"), "x\n")

    def test_the_manager_can_wait_for_the_builder(self):
        self.go.unlink()
        self.hand_in(a="x\n", b="x\n")
        self.assertIn("agent task wait", self.task())
        run = subprocess.Popen([AGENT, "task", "wait"], cwd=self.repo, env=self.env, stdout=subprocess.PIPE, text=True)
        time.sleep(1)
        self.assertIsNone(run.poll())
        self.go.touch()
        self.assertIn("Now run: agent task", run.communicate(timeout=60)[0])

    def test_the_wait_of_a_manager_ends_when_another_takes_over(self):
        self.go.unlink()
        self.hand_in(a="x\n", b="x\n")
        self.task(who="one")
        run = subprocess.Popen([AGENT, "task", "wait"], cwd=self.repo, env={**self.env, "T3CODE_THREAD_ID": "one"}, stdout=subprocess.PIPE, text=True)
        with self.assertRaises(subprocess.TimeoutExpired):  # It goes on waiting while its manager stays the same.
            run.wait(1)
        self.task(who="two")
        said = run.communicate(timeout=60)[0]
        self.assertIn("Another manager has taken over", said)
        self.assertNotIn("Now run: agent task", said)
        self.assertEqual((self.book()["manager"], self.free()), ("two", False))  # The builder goes on.
        self.go.touch()
        self.built()

    def test_a_pause_stops_the_builder(self):
        self.go.unlink()
        self.hand_in(a="x\n", b="x\n")
        self.task()
        self.until(lambda: self.runs.exists())
        self.task("pause", "stop everything")
        self.until(self.free)
        self.go.touch()
        self.task("build")  # Run here, a builder ends at once and takes nothing.
        self.assertEqual(self.git("show", "main:a.txt"), "one\n")
        self.task("resume")
        self.built()
        self.assertEqual(self.states(), {1: "judging", 2: "judging"})
        self.assertEqual([self.git("show", f"main:{name}.txt") for name in "ab"], ["x\n", "x\n"])

    def test_no_main_checked_out(self):
        self.hand_in(a="x\n", b="x\n")
        self.git("checkout", "-q", "-b", "mine")
        self.task()
        self.built()
        self.assertEqual(self.states(), {1: "judging", 2: "judging"})
        self.assertEqual(self.git("show", "main:b.txt"), "x\n")
        self.assertEqual((self.repo / "b.txt").read_text(), "one\n")

    # ---- found by the thirty-eighth review

    def test_a_proof_that_never_succeeded_is_not_handed_in(self):
        self.task("add", "Change file a")
        slot = self.begin()
        self.task("proof", "1", "grep good a.txt", cwd=slot, who="w1")
        self.write("a.txt", "bad\n", slot)
        self.assertIn("has not succeeded", self.task("done", "1", "x", cwd=slot, who="w1", code=1))
        self.write("a.txt", "good\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1")  # It runs the proof itself.
        self.built()
        self.assertEqual(self.states(), {1: "judging"})

    def test_what_was_wrong_stays_readable_and_names_this_worker(self):
        self.hand_in(a="bug\n")
        self.task()
        self.built()
        self.hand_in(b="x\n")
        self.task()
        self.built()
        self.assertIn("bug", (self.repo / ".git/agent/logs/check-1.log").read_text())
        self.task("add", "Change file c")
        slot = self.begin(3)
        self.write("c.txt", "good\n", slot)
        self.task("proof", "3", "case $PWD in */build) false;; esac", cwd=slot, who="w1")
        self.task("done", "3", "x", cwd=slot, who="w1")
        self.built()
        said = self.task("start", "3", who="w2")
        self.assertIn('agent task stuck 3.2 "WHY"', said)
        self.assertNotIn("agent task stuck 3 ", said)

    def test_corrected_while_it_is_built_alone(self):
        self.go.unlink()
        self.hand_in(a="x\n")
        self.task()
        self.until(self.runs.exists)
        self.task("tell", "1", "make it y")
        self.go.touch()
        self.until(self.free)
        self.assertEqual(self.states(), {1: "open"})
        self.assertIn("make it y", self.task("start", "1", who="w9"))

    # ---- found by the thirty-ninth review

    def wrap_git(self, script):
        """A `git` in front of the real one, that runs this for some command."""
        real = shutil.which("git")
        self.write("bin/git", f'#!/bin/sh\ncase "$*" in {script}\nesac\nexec {real} "$@"\n'.replace("REAL", real), self.repo.parent)
        (self.repo.parent / "bin/git").chmod(0o755)
        self.env["PATH"] = f"{self.repo.parent}/bin:{self.env['PATH']}"

    def test_edits_after_the_commit_do_not_slip_in(self):
        self.wrap_git('*"--allow-empty -m Change a") REAL "$@" || exit; echo x > .env; echo late > a.txt; exit;;')
        self.hand_in(a="x\n", b="x\n")
        self.task()
        self.built()
        self.assertEqual(self.git("show", "main:a.txt"), "x\n")
        self.assertNotIn(".env", self.git("ls-tree", "--name-only", "main"))
        self.assertEqual(self.git("show", "agent-work/1-late:a.txt"), "late\n")

    def cut_off_after_landing(self, **files):
        hook = self.repo / ".git/hooks/post-merge"
        hook.write_text("#!/bin/sh\nkill -9 $(ps -o ppid= -p $PPID)\n")
        hook.chmod(0o755)
        self.hand_in(**files)
        self.task()
        self.until(lambda: self.git("log", "--format=%s", "-1").startswith("Change") and self.free())
        hook.unlink()
        self.assertTrue({"queued", "building"}.intersection(self.states().values()))

    def test_undone_by_people_after_a_builder_was_killed(self):
        for files in ({"a": "x\n", "b": "x\n"}, {"c": "x\n"}):
            self.cut_off_after_landing(**files)
            self.git("revert", "--no-edit", "HEAD")
            self.task()
            self.built()
            self.assertEqual(set(self.states().values()), {"judging"})
            self.assertTrue(self.git("log", "-1", "--format=%s").startswith("Revert"))
        self.assertEqual(self.git("branch", "--list", "agent-work/*"), "")

    def test_killed_after_its_branch_was_deleted(self):
        flag = self.repo.parent / "flag"
        self.wrap_git(f'*"branch -D agent-work/1") REAL "$@"; [ -e {flag} ] || {{ touch {flag}; kill -9 $PPID; }}; exit;;')
        self.hand_in(a="x\n", b="x\n")
        self.task()
        self.until(lambda: flag.exists() and self.free())
        self.task()
        self.built()
        self.assertEqual(self.states(), {1: "judging", 2: "judging"})
        self.assertEqual(self.git("log", "--format=%s", "--grep=^Task: ").splitlines(), ["Change b", "Change a"])

    def test_corrected_and_handed_in_right_after_landing(self):
        hook = self.repo / ".git/hooks/post-merge"
        hook.write_text(f"""#!/bin/sh
[ ! -e {self.runs}.once ] || exit 0
touch {self.runs}.once
exec > {self.runs}.log 2>&1
unset GIT_DIR GIT_INDEX_FILE GIT_WORK_TREE GIT_COMMON_DIR GIT_PREFIX
{AGENT} task tell 1 "set b too"
{AGENT} task start 1
cd {self.env["XDG_CACHE_HOME"]}/agent-harness/*/1 && echo y > b.txt && {AGENT} task done 1.2 corrected
""")
        hook.chmod(0o755)
        self.hand_in(a="x\n")
        self.task()
        self.until(lambda: self.states() == {1: "judging"} and len(self.one()["landed"]) == 2)
        self.assertEqual([self.git("show", f"main:{name}.txt") for name in "ab"], ["x\n", "y\n"])
        self.assertEqual(len(self.one()["landed"]), 2)

    def test_a_check_that_cannot_run_leaves_others_alone(self):
        self.during(f"cd {self.repo}; {AGENT} task drop 2 no; {AGENT} task tell 1 more; {AGENT} task start 1; "
                    f"echo mine > {self.env['XDG_CACHE_HOME']}/agent-harness/*/1/a.txt", "exit 127")
        self.write("check.sh", (self.repo / "check.sh").read_text().replace("echo mine > ", "cd ").replace("/1/a.txt", "/1 \\&\\& echo mine > a.txt").replace("\\&", "&"))
        self.git("commit", "-qam", "check again")
        self.hand_in(a="x\n", b="x\n")
        self.task()
        self.until(lambda: self.states().get(3) and self.free())
        self.assertEqual(self.states(), {1: "running", 2: "dropped", 3: "open"})
        self.assertEqual((self.env_cache() / "1/a.txt").read_text(), "mine\n")

    def test_a_new_check_during_a_build_counts(self):
        self.during(f"cd {self.repo}; printf 'check = \"cmp a.txt c.txt\"\\nqueue = true\\n' > .agent.toml; AGENT_TASK=1 git commit -qm stricter .agent.toml")
        self.hand_in(a="x\n", b="x\n")
        self.task()
        self.built()
        self.assertEqual(self.states(), {1: "open", 2: "judging"})
        self.assertEqual(self.git("show", "main:a.txt"), "one\n")

    def test_a_proof_does_not_lean_on_ignored_files_of_another(self):
        self.write(".gitignore", "evidence\ncache/\n")
        self.git("add", ".")
        self.git("commit", "-qm", "ignore")
        self.task("add", "Change file a", "Change file b")
        with open(self.repo / ".git/agent/builder.lock", "w") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            for key, (name, proof) in enumerate((("a", "touch evidence; mkdir -p cache; touch cache/CACHEDIR.TAG"), ("b", "test -f evidence")), 1):
                slot = self.begin(key, f"w{key}")
                self.write("evidence", "", slot)
                self.task("proof", str(key), proof, cwd=slot, who=f"w{key}")
                self.write(f"{name}.txt", "x\n", slot)
                self.task("done", str(key), "x", cwd=slot, who=f"w{key}", code=None)
                if self.one(key)["state"] == "running":
                    self.task("done", str(key), "x", cwd=slot, who=f"w{key}")
        self.task()
        self.built()
        self.assertEqual(self.states(), {1: "judging", 2: "open"})
        self.assertTrue((self.env_cache() / "build/cache").exists())  # Building it again would take long.
