"""What keeps the computer usable while agents work: leftovers do not pile up, nothing leaves the limits, zombies go."""

import fcntl
import os
from pathlib import Path
import subprocess
import unittest

from task_case import AGENT, TaskCase
import test_guard_room


def running(marker):
    found = []
    for entry in os.scandir("/proc"):
        if entry.name.isdigit():
            try:
                words = Path(entry.path, "cmdline").read_bytes().split(b"\0")
                state = Path(entry.path, "stat").read_text().rsplit(") ", 1)[1][0]
            except OSError:
                continue
            if words[:2] == [b"sleep", marker.encode()] and state != "Z":
                found.append(int(entry.name))
    return found


class Hooked(TaskCase):
    """The guard as the apps call it, without the tests that come with it."""

    guard, claude, added, run_as_app = test_guard_room.Guarded.guard, test_guard_room.Guarded.claude, test_guard_room.Guarded.added, test_guard_room.Guarded.run_as_app

    def setUp(self):
        super().setUp()
        self.walled()
        self.new("Fix it")


class Leftovers(Hooked):
    def setUp(self):
        super().setUp()
        self.marker = str(1000 + os.getpid() % 90000) + "." + str(id(self) % 997)
        self.addCleanup(lambda: [os.kill(pid, 9) for pid in running(self.marker)])

    def leave(self, folder=None):
        start = f"setsid sleep {self.marker} >/dev/null 2>&1 & sleep 0.3"  # A server is up before its command ends.
        self.run_as_app(f"cd {folder}; {start}" if folder else start)

    def test_the_same_program_is_left_twice_at_most_and_the_newest_stay(self):
        self.leave()
        self.until(lambda: len(running(self.marker)) == 1)
        first = running(self.marker)[0]
        for _ in range(3):
            self.leave()
        self.until(lambda: len(running(self.marker)) == 2)
        self.assertNotIn(first, running(self.marker))
        said = self.run_as_app(f"setsid sleep {self.marker} >/dev/null 2>&1 & sleep 0.3").stderr
        self.assertIn("ended 1 older `sleep`", said)

    def test_what_a_copy_left_ends_with_its_task(self):
        slot = self.begin()
        self.leave(slot)
        self.until(lambda: len(running(self.marker)) == 1)
        self.task("stuck", "1", "Cannot be done as it is written", cwd=slot, who="w1")
        self.until(lambda: not running(self.marker))


class Scopes(Hooked):
    def refused(self, command):
        return self.claude(command).returncode == 2

    def test_a_unit_outside_the_callers_slice_is_refused_with_the_right_line(self):
        for command in ("systemd-run --user --scope make", "cd /tmp && nice -n 19 systemd-run --user -p CPUQuota=50% true"):
            said = self.claude(command)
            self.assertEqual(said.returncode, 2, command)
            self.assertIn("--slice-inherit", said.stderr)

    def test_with_a_slice_it_passes(self):
        for command in ("systemd-run --user --scope --slice-inherit make", "systemd-run --user --slice=builds.slice make",
                        "agent find 'systemd-run --user'", "systemd-run --system true", "systemctl --user show-environment"):
            self.assertFalse(self.refused(command), command)


class Turns(TaskCase):
    """Any number of agents write code. For workers one builder builds; what others build goes one after another, for the whole computer."""

    def start(self, place, command):
        words = [AGENT, "room", "run", str((self.repo if place == self.copy(1) else place) / ".git"), "", command]
        running = subprocess.Popen(words, cwd=place, env=self.env, text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        self.addCleanup(running.stdout.close)
        self.addCleanup(running.wait)
        self.addCleanup(running.kill)
        return running

    def test_builds_wait_for_their_turn_and_all_else_does_not(self):
        self.new("One")
        copy, other = self.begin(1, "w1"), self.home / "other"
        self.git("clone", "-q", str(self.repo), str(other))
        for key, place in enumerate((self.repo, other, copy), 1):
            self.write("bin/cargo", f"#!/bin/sh\necho {key} >> {self.home}/order\n", place)
            self.write("bin/run", '#!/bin/sh\nexec "$@"\n', place)
            for name in ("cargo", "run"):
                (place / "bin" / name).chmod(0o755)
        for command in ("bin/cargo test", "bin/run bin/cargo build", "bin/cargo run", "cd . && nice bin/cargo clippy"):
            refused = self.start(copy, command)
            self.assertIn(f"agent task build '{command}'", refused.communicate()[0])
            self.assertEqual(refused.returncode, 2, command)
        self.assertEqual(self.start(copy, "bin/cargo test --help").wait(), 0)
        (self.home / "order").unlink()
        line = self.home / "cache/agent-harness/builds"
        line.mkdir(parents=True, exist_ok=True)
        with open(line / "turn-1", "w") as first, open(line / "turn-2", "w") as second:
            for turn in (first, second):
                fcntl.flock(turn, fcntl.LOCK_EX)
            for command in ("bin/cargo test", "bin/run bin/cargo build", "cd . && nice ../other/bin/run bin/cargo clippy"):
                waits = self.start(other, command)
                self.assertIn("your place in the line is kept", waits.communicate()[0], command)
                self.assertEqual(waits.returncode, 75, command)
            for command in ("echo cargo test", "bin/cargo run", "bin/cargo test --help", f"bin/cargo test && {AGENT} task done --help; true"):
                self.assertEqual(self.start(self.repo, command).wait(), 0, command)
            (self.home / "order").unlink()
            later = self.start(self.repo, "bin/cargo test")
            self.until(lambda: list(line.glob("wait-*")))
            sooner = self.start(other, "bin/cargo test && bin/cargo build")  # It asked first, and came back.
            self.until(lambda: len(list(line.glob("wait-*"))) == 2)
            fcntl.flock(first, fcntl.LOCK_UN)
            self.assertEqual((sooner.wait(), later.wait()), (0, 0))
        self.assertEqual((self.home / "order").read_text().split(), ["2", "2", "1"])
        self.assertEqual(list(line.glob("wait-*")), [])


class Zombies(TaskCase):
    def test_what_a_check_run_adopts_and_dies_is_collected(self):
        # The check leaves an orphan that dies, and after the five seconds between two looks it looks for a dead child of the process that runs it.
        looked = Path(self.tmp.name) / "looked"
        look = f"ps -o stat= --ppid $PPID | awk '/^Z/{{n++}} END {{print n+0}}' >{looked}"
        self.write("check.sh", f"(sleep 0.2 &)\nsleep 6\n{look}\n")
        self.git("commit", "-qam", "check looks for zombies")
        self.new("Fix it")
        self.begin()
        self.item(1, "a.txt", "x\n")
        self.until(lambda: looked.exists() and looked.read_text())
        self.assertEqual(looked.read_text(), "0\n")


if __name__ == "__main__":
    unittest.main()
