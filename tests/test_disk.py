"""One limit for all that the harness keeps on this computer, and each task's temporary files."""
import fcntl
import json
import os
from pathlib import Path
import shlex
import subprocess
import time
import unittest

from task_case import AGENT, TaskCase
from test_providers import PROVIDERS

MB = 1_000_000
OLD, NEW = "a" * 16, "b" * 16


class Disk(TaskCase):
    def setUp(self):
        super().setUp()
        self.write(".gitignore", "target/\nnotes.env\n")
        self.git("add", ".")
        self.git("commit", "-qm", "ignore")
        self.task("add", "Change a", "Change b")
        self.slot = self.begin()
        self.slots = self.slot.parent

    def big(self, name, megabytes=4, age=0, cwd=None):
        file = (cwd or self.slot) / name
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_bytes(os.urandom(int(megabytes * MB)))
        if age:
            then = time.time() - age
            for each in (file, file.parent, file.parent.parent):
                os.utime(each, (then, then))
        return file

    def build(self, cwd=None):
        """A build folder as cargo makes it: two versions of one crate, and `incremental`."""
        self.big("target/CACHEDIR.TAG", 0, cwd=cwd)
        self.big("target/debug/.cargo-lock", 0, cwd=cwd)
        old = self.big(f"target/debug/build/pkg/{OLD}/out/lib", age=9000, cwd=cwd)
        new = self.big(f"target/debug/build/pkg/{NEW}/out/lib", cwd=cwd)
        warm = self.big("target/debug/incremental/pkg-1abc/s", cwd=cwd)
        return old, new, warm

    def sweep(self, limit=None, **env):
        """`limit` in bytes, as a tenth of a disk. Without it the project's own `cache_gb` = 0 counts."""
        if limit is None:
            (self.repo / ".agent.toml").write_text(f'check = "{self.check}"\ncache_gb = 0\n')
        else:
            env["AGENT_TEST_DISK"] = f"{limit * 10},{limit * 10}"
        self.env.update(env)
        self.call([AGENT, "__disk"], None, None, 0)

    def finish(self):
        self.write("a.txt", "x\n", self.slot)
        if "will not land" in self.task("done", "1", "x", cwd=self.slot, who="w1", code=None):
            self.task("done", "1", cwd=self.slot, who="w1")

    def test_a_limit_holds_during_a_long_task(self):
        old, new, warm = self.build()
        self.sweep(10 * MB)
        self.assertFalse(old.exists())  # The task still runs.
        self.assertTrue(new.exists() and warm.exists())
        later = self.big(f"target/debug/build/pkg/{'c' * 16}/out/lib")
        os.utime(new.parent.parent, (time.time() - 100,) * 2)
        os.utime(new.parent, (time.time() - 100,) * 2)
        self.sweep(10 * MB)
        self.assertFalse(new.exists())
        self.assertTrue(later.exists() and warm.exists())

    def test_the_newest_version_stays_in_a_held_copy_whatever_the_limit(self):
        old, new, warm = self.build()
        self.sweep()
        self.assertFalse(old.exists() or warm.exists())  # Cheap to lose, so it goes when nothing else is left.
        self.assertTrue(new.exists())

    def test_what_is_cheapest_to_lose_goes_first(self):
        old, new, warm = self.build()
        self.finish()
        self.sweep(10 * MB)
        self.assertEqual([old.exists(), new.exists(), warm.exists()], [False, True, True])
        self.sweep(6 * MB)
        self.assertEqual([new.exists(), warm.exists()], [True, False])
        self.sweep(1 * MB)
        self.assertFalse(new.exists())
        self.assertTrue((self.slot / "target/CACHEDIR.TAG").exists())
        self.assertEqual((self.slot / "a.txt").read_text(), "x\n")

    def test_the_old_layout_of_cargo_and_a_target_folder_of_the_workers_own(self):
        self.big("target/CACHEDIR.TAG", 0)
        older = [self.big(f"target/debug/{each}", age=9000) for each in (f"deps/libmy_pkg-{OLD}.rlib", f".fingerprint/my-pkg-{OLD}/lib")]
        newer = [self.big(f"target/debug/{each}") for each in (f"deps/libmy_pkg-{NEW}.rlib", f".fingerprint/my-pkg-{NEW}/lib")]
        self.big("target/base-340/CACHEDIR.TAG", 0)
        own = self.big("target/base-340/debug/deps/x", age=9000)
        self.big("target/base-340/debug/.cargo-lock", 0, age=9000)
        os.utime(self.slot / "target/base-340", (time.time() - 9000,) * 2)
        self.sweep(20 * MB)
        self.assertEqual([each.exists() for each in older], [False, False])
        self.assertEqual([each.exists() for each in newer], [True, True])
        self.sweep(10 * MB)
        self.assertFalse(own.exists())
        self.assertEqual([each.exists() for each in newer], [True, True])

    def test_a_copy_with_a_running_build_is_left_alone(self):
        old, new, warm = self.build()
        with open(self.slot / "target/debug/.cargo-lock", "r+") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            self.sweep()
            self.assertTrue(old.exists() and warm.exists())
        command = subprocess.Popen(["sleep", "60"], cwd=self.slot / "target", env={**self.env, "AGENT_ROOM": "daemon"})
        self.addCleanup(command.wait)
        self.addCleanup(command.kill)
        self.sweep()
        self.assertTrue(old.exists() and warm.exists())
        command.kill()
        command.wait()
        app = subprocess.Popen(["sleep", "60"], cwd=self.slot, env=self.env)  # The worker's app stands there, idle.
        self.addCleanup(app.wait)
        self.addCleanup(app.kill)
        self.sweep()
        self.assertFalse(old.exists() or warm.exists())

    def test_what_is_saved_unsaved_named_or_seen_stays(self):
        self.build()
        tracked = self.big("target/tracked.bin", 2)
        self.git("add", "-f", "target/tracked.bin", cwd=self.slot)
        unsaved = self.big("unsaved.bin", 2)
        picture = self.big("target/evidence-1/proof.png", 2)
        named = self.big("target/evidence-1/numbers.txt", 2)
        short = self.big("target/evidence-1/named-alone.txt", 0.1)
        self.git("init", "-q", str(self.slot / "target/cloned"))
        cloned = self.big("target/cloned/work", 0.1)
        settings = self.big("notes.env", 0.001)
        kept = self.big("kept-7/notes", 2, cwd=self.slots)
        self.book(lambda book: book["tasks"][1].update(sent_back="See target/evidence-1/numbers.txt and named-alone.txt."))
        self.finish()
        self.sweep()
        self.assertFalse((self.slot / "target/debug/build/pkg" / NEW / "out/lib").exists())
        for file in (tracked, unsaved, picture, named, short, cloned, settings, kept):
            self.assertTrue(file.exists(), file)

    def test_the_lead_hears_once_of_what_cannot_go(self):
        self.big("unsaved.bin", 2)
        self.sweep()
        said = self.slots / "disk-note"
        self.assertIn("over its limit", said.read_text())
        self.assertIn(said.read_text().strip(), self.task(who="lead"))
        self.sweep()
        self.assertFalse(said.exists())

    def test_leftovers_of_dead_processes_go(self):
        root = Path(self.env["AGENT_TEST_TMP"])
        gone = subprocess.Popen(["true"])
        gone.wait()
        dead, live = root / f"agent-room-{gone.pid}-0f", root / f"agent-room-{os.getpid()}-0f"
        for folder in (dead, live):
            folder.mkdir()
            (folder / "door").write_text("")
        key = self.slots.name[-8:]
        ours = root / f"agent-tmp-{os.getuid()}"
        stale = self.big("x/y", 0.1, cwd=ours / f"{key}-other")
        fresh = self.big("z", 0.1, cwd=ours / f"{key}-other")
        for each in (stale, stale.parent):
            os.utime(each, (time.time() - 2 * 86400,) * 2)
        self.sweep(1000 * MB)
        self.assertEqual([dead.exists(), live.exists(), stale.exists(), fresh.exists()], [False, True, False, True])

    def test_the_daemons_look_starts_it(self):
        old, _, _ = self.build()
        (self.repo / ".agent.toml").write_text('check = ""\ncache_gb = 0\n')
        self.env["AGENT_TEST_EVERY"] = "1"
        self.call([AGENT, "__watch"], None, None, None)
        self.until(lambda: not old.exists())

    def test_the_ten_that_setup_once_wrote_is_no_limit(self):
        old, _, _ = self.build()
        (self.repo / ".agent.toml").write_text("# Builds that may stay in each copy of the code, in GB.\ncache_gb = 10\n")
        self.env["AGENT_TEST_DISK"] = f"{100 * MB},{100 * MB}"
        self.call([AGENT, "__disk"], None, None, 0)
        self.assertFalse(old.exists())  # A tenth of the disk counts.

    def test_a_nearly_full_disk_keeps_less(self):
        old, new, _ = self.build()
        self.env["AGENT_TEST_DISK"] = f"{1000 * MB},{47 * MB}"  # 3 MB short of the twentieth that stays free.
        self.call([AGENT, "__disk"], None, None, 0)
        self.assertFalse(old.exists())
        self.assertTrue(new.exists())


class Temporary(TaskCase):
    def wrapped(self, app, command, cwd):
        """The command as the guard of this app makes it: run in a room."""
        if app == "Google":
            hook = {"conversationId": "c", "cwd": str(cwd), "modelName": "gemini-4-neon", "toolCall": {"name": "run_command", "args": {"CommandLine": command, "Cwd": str(cwd)}}}
        else:
            hook = {"session_id": f"session-of-{app}", "cwd": str(cwd), "tool_name": "Bash", "tool_input": {"command": command}, **({"turn_id": "t"} if app == "Codex" else {})}
        said = json.loads(self.call([AGENT, "harness", "guard"], cwd, None, 0, json.dumps(hook)))
        return said["overwrite"]["CommandLine"] if app == "Google" else said["hookSpecificOutput"]["updatedInput"]["command"]

    def temporary(self, app, cwd):
        command = self.wrapped(app, f"echo x > \"$TMPDIR/{app}\" && printf %s \"$TMPDIR/{app}\" > {shlex.quote(str(self.repo.parent / app))}", cwd)
        self.call(["bash", "-c", command], cwd, None, 0)
        return Path((self.repo.parent / app).read_text())

    def test_they_go_with_the_task_for_each(self):
        self.task("add", "Change a")
        slot = self.begin()
        made = {app: self.temporary(app, slot) for app in PROVIDERS}
        lead = self.temporary(PROVIDERS[0], self.repo)
        for file in made.values():
            self.assertTrue(file.exists())
            self.assertTrue(file.parent.name.endswith("-1"), file)
        self.assertTrue(lead.parent.name.endswith("-other"), lead)
        self.assertLess(len(str(lead.parent)) - len(self.env["AGENT_TEST_TMP"]), 40)  # A socket's path holds about 100.
        self.write("a.txt", "x\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertFalse(any(file.exists() for file in made.values()))
        self.assertTrue(lead.exists())

    def test_a_check_has_a_folder_of_its_own(self):
        seen = self.repo.parent / "seen"
        self.write("check.sh", f"printf %s \"$TMPDIR\" > {shlex.quote(str(seen))}\n")
        self.git("commit", "-qam", "check")
        self.task("add", "Change a")
        slot = self.begin()
        self.write("a.txt", "x\n", slot)
        self.task("done", "1", "x", cwd=slot, who="w1")
        self.assertRegex(Path(seen.read_text()).name, r"-c\d+$")


if __name__ == "__main__":
    unittest.main()
