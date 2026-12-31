"""What keeps the computer usable while agents work: leftovers do not pile up, nothing leaves the limits, zombies go."""

import os
from pathlib import Path
import unittest

from task_case import TaskCase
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
        self.env = {name: value for name, value in self.env.items() if not name.startswith(("AGENT_", "CLAUDE", "CODEX", "T3CODE"))}
        for note in Path(self.env["XDG_CACHE_HOME"]).glob("agent-harness-walls/*"):  # Here the walls are real.
            note.unlink()
        self.task("add", "Fix it")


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


class Memory(TaskCase):
    def test_no_new_worker_while_programs_stand_still_for_memory(self):
        self.write(".agent.toml", 'check = ""\nworkers = 9\n')
        self.git("commit", "-qam", "settings")
        self.task("add", *(f"Change number {key}" for key in range(1, 6)))
        for key in range(1, 4):
            self.begin(key, f"w{key}")
        pressure = Path(self.tmp.name) / "pressure"
        self.env["AGENT_TEST_PRESSURE"] = str(pressure)
        offered = lambda: "task start 4" in self.task(who="lead")
        for full, expected in (("0.00", True), ("5.00", False)):
            pressure.write_text(f"some avg10=9.00 avg60=9.00 avg300=1.00 total=1\nfull avg10=9.00 avg60={full} avg300=1.00 total=1\n")
            self.assertEqual(offered(), expected, self.task(who="lead"))


class Zombies(TaskCase):
    def test_what_a_check_run_adopts_and_dies_is_collected(self):
        # The check leaves an orphan that dies, and then looks for a dead child of the process that runs it.
        looked = Path(self.tmp.name) / "looked"
        look = f"ps -o stat= --ppid $PPID | awk '/^Z/{{n++}} END {{print n+0}}' >{looked}"
        self.write("check.sh", f"(sleep 0.2 &)\nsleep 7\n{look}\n")
        self.git("commit", "-qam", "check looks for zombies")
        self.task("add", "Fix it")
        self.finish()
        self.until(lambda: looked.exists() and looked.read_text())
        self.assertEqual(looked.read_text(), "0\n")


if __name__ == "__main__":
    unittest.main()
