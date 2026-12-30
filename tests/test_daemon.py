"""When the daemon ends: with the last of the agents' apps that asked it something, and never in the middle of a request.
An app here is a process that a terminal's shell started: under a terminal of its own, so that the daemon takes it for one."""

import os
from pathlib import Path
import pty
import select
import signal
import socket
import subprocess
import sys
import tempfile
import unittest

AGENT = str(Path(__file__).resolve().parent.parent / "bin/agent")

# Runs one call for each line it is told, until its input ends.
APP = """
import os, subprocess, sys
told, said = os.fdopen(int(sys.argv[1])), os.fdopen(int(sys.argv[2]), "w", buffering=1)
print(os.getpid(), file=said)
for line in told:
    run = subprocess.run(line.split(), capture_output=True, stdin=subprocess.DEVNULL)
    print(run.returncode, file=said)
"""


class App:
    def __init__(self, case):
        told, tell = os.pipe()
        hear, say = os.pipe()
        self.shell, self.terminal = pty.fork()
        if self.shell == 0:
            os.close(tell)
            os.close(hear)
            subprocess.run([sys.executable, "-I", "-c", APP, str(told), str(say)], cwd=case.folder, env=case.env, pass_fds=(told, say))
            os._exit(0)
        os.close(told)
        os.close(say)
        self.tell, self.hear = os.fdopen(tell, "w", buffering=1), os.fdopen(hear)
        self.pid = int(self.hear.readline())
        case.addCleanup(self.close)

    def call(self, line=f"{AGENT} find one"):
        print(line, file=self.tell)
        return int(self.hear.readline())

    def end(self):
        self.tell.close()

    def close(self):
        if self.shell:
            self.end()
            os.waitpid(self.shell, 0)
            os.close(self.terminal)
            self.hear.close()
            self.shell = 0


def ended(pidfd, seconds):
    return bool(select.select([pidfd], [], [], seconds)[0])


class Daemon(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(ignore_cleanup_errors=True)
        self.addCleanup(tmp.cleanup)
        base = Path(tmp.name).resolve()
        self.folder = base / "app"
        self.folder.mkdir()
        (self.folder / "a.txt").write_text("one\n")
        self.env = {name: value for name, value in os.environ.items() if not name.startswith(("AGENT_", "XDG_", "GIT_"))}
        self.env.update(HOME=str(base), XDG_CACHE_HOME=str(base / "cache"))
        subprocess.run(["git", "init", "-q"], cwd=self.folder, env=self.env, check=True)
        self.socket = base / "cache/agent-harness/daemon.sock"

    def daemon(self):
        """A handle on the daemon of this test, which says when it has ended."""
        mark = os.fsencode(self.socket.parent)
        for entry in os.scandir("/proc"):
            if entry.name.isdigit():
                try:
                    words = Path(entry.path, "cmdline").read_bytes().split(b"\0")
                except OSError:
                    continue
                if words[1:3] == [b"__daemon", mark]:
                    pidfd = os.pidfd_open(int(entry.name))
                    self.addCleanup(os.close, pidfd)
                    self.addCleanup(lambda: ended(pidfd, 0) or signal.pidfd_send_signal(pidfd, signal.SIGKILL))
                    return pidfd
        self.fail("no daemon")

    def assertGone(self, daemon):
        self.assertTrue(ended(daemon, 5), "the daemon stayed")
        self.assertEqual([each.name for each in self.socket.parent.iterdir()], [])

    def test_it_ends_with_the_last_app_and_leaves_nothing(self):
        app = App(self)
        self.assertEqual(app.call(), 0)
        daemon = self.daemon()
        self.assertFalse(ended(daemon, 4), "ended while the app lives")
        app.end()
        self.assertGone(daemon)

    def test_it_stays_while_one_of_two_apps_lives(self):
        first, second = App(self), App(self)
        self.assertEqual((first.call(), second.call()), (0, 0))
        daemon = self.daemon()
        first.end()
        self.assertFalse(ended(daemon, 4), "ended while an app lives")
        second.end()
        self.assertGone(daemon)

    def test_a_killed_app_has_ended(self):
        app = App(self)
        self.assertEqual(app.call(), 0)
        daemon = self.daemon()
        os.kill(app.pid, signal.SIGKILL)
        self.assertGone(daemon)

    def test_a_request_in_the_last_seconds_is_answered_and_keeps_it(self):
        first = App(self)
        self.assertEqual(first.call(), 0)
        daemon = self.daemon()
        first.end()
        self.assertFalse(ended(daemon, 1))
        second = App(self)
        self.assertEqual(second.call(), 0)
        self.assertFalse(ended(daemon, 4), "ended although a new app asked")
        second.end()
        self.assertGone(daemon)

    def test_it_does_not_end_in_the_middle_of_a_request(self):
        app = App(self)
        self.assertEqual(app.call(), 0)
        daemon = self.daemon()
        with socket.socket(socket.AF_UNIX) as half:
            half.connect(str(self.socket))
            half.send(b"\x10\0\0\0")  # The start of a request that is not all there yet.
            app.end()
            self.assertFalse(ended(daemon, 5), "ended with a request open")
        self.assertGone(daemon)


class Unit(unittest.TestCase):
    """Where systemd runs for the user, the daemon is a unit of its own."""

    setUp = Daemon.setUp
    daemon = Daemon.daemon
    RUNTIME = f"/run/user/{os.getuid()}"

    @unittest.skipUnless(Path(RUNTIME, "systemd/private").exists(), "no systemd for this user")
    def test_each_daemon_gets_a_unit_of_its_own_name(self):
        self.env["XDG_RUNTIME_DIR"] = self.RUNTIME
        names = []
        for _ in range(2):
            subprocess.run([AGENT, "find", "one"], cwd=self.folder, env=self.env, check=True, capture_output=True, stdin=subprocess.DEVNULL)
            daemon = self.daemon()
            pid = next(line.split()[1] for line in Path(f"/proc/self/fdinfo/{daemon}").read_text().splitlines() if line.startswith("Pid:"))
            names.append(Path(f"/proc/{pid}/cgroup").read_text().strip().rsplit("/", 1)[1])
            self.socket.unlink()  # A daemon whose socket is gone ends.
            self.assertTrue(ended(daemon, 5))
        self.assertTrue(all(name.startswith("agent-harness-") and name.endswith(".service") for name in names), names)
        # What one left running keeps its unit, so the next must not ask for the same name.
        self.assertNotEqual(*names)


class Remembered(unittest.TestCase):
    """What the daemon remembers of a project is never older than the disk."""

    setUp = Daemon.setUp
    daemon = Daemon.daemon

    def run_in(self, folder, *words, **env):
        run = subprocess.run([AGENT, *words], cwd=folder, env={**self.env, **env}, capture_output=True, text=True, stdin=subprocess.DEVNULL, timeout=30)
        return run.stdout

    def found(self):
        """Each file and line that has the word, and the files listed."""
        return self.run_in(self.folder, "find", "needle"), self.run_in(self.folder, "files")

    def check(self, *names, word=True):
        said, listed = self.found()
        self.assertEqual(sorted(line[2:] for line in said.splitlines() if line.startswith("@ ")), sorted(names), said)
        paths, folder = [], ""
        for line in listed.splitlines():
            if line.startswith("  "):
                paths.append(folder + line[2:])
            elif line.endswith("/"):
                folder = line
            else:
                paths.append(line)
        for name in names:
            self.assertIn(name, paths, listed)

    def test_each_change_is_seen_by_the_next_call(self):
        put = lambda name, text: (self.folder / name).parent.mkdir(parents=True, exist_ok=True) or (self.folder / name).write_text(text)
        put("sub/deep/one.txt", "needle\n")
        put("two.txt", "nothing\n")
        for n in range(100):  # Enough that filters are made and used.
            put(f"many/{n}.txt", f"file {n}\n")
        subprocess.run(["git", "add", "-A"], cwd=self.folder, env=self.env, check=True)
        self.check("sub/deep/one.txt")
        self.check("sub/deep/one.txt")
        self.daemon()
        put("two.txt", "a needle\n")  # Written over.
        self.check("sub/deep/one.txt", "two.txt")
        with (self.folder / "many/7.txt").open("a") as file:  # Still open while it is searched.
            file.write("needle\n")
            file.flush()
            self.check("sub/deep/one.txt", "two.txt", "many/7.txt")
        put("new/er/three.txt", "needle\n")  # New folders.
        self.check("sub/deep/one.txt", "two.txt", "many/7.txt", "new/er/three.txt")
        (self.folder / "two.txt").unlink()
        self.check("sub/deep/one.txt", "many/7.txt", "new/er/three.txt")
        (self.folder / "sub").rename(self.folder / "moved")
        self.check("moved/deep/one.txt", "many/7.txt", "new/er/three.txt")
        put("moved/deep/four.txt", "needle\n")  # In a folder that moved.
        self.check("moved/deep/one.txt", "moved/deep/four.txt", "many/7.txt", "new/er/three.txt")
        put("new/.gitignore", "er/\n")
        self.check("moved/deep/one.txt", "moved/deep/four.txt", "many/7.txt")
        (self.folder / "new/.gitignore").unlink()
        self.check("moved/deep/one.txt", "moved/deep/four.txt", "many/7.txt", "new/er/three.txt")
        put(".git/info/exclude", "many/\n")  # A rule outside the tree.
        self.check("moved/deep/one.txt", "moved/deep/four.txt", "new/er/three.txt")
        put(".git/info/exclude", "")
        (self.folder / "many/7.txt").replace(self.folder / "many/8.txt")  # One renamed over another.
        self.check("moved/deep/one.txt", "moved/deep/four.txt", "many/8.txt", "new/er/three.txt")
        os.utime(self.folder / "many/9.txt")
        put("many/9.txt", "needle\n")
        self.check("moved/deep/one.txt", "moved/deep/four.txt", "many/8.txt", "many/9.txt", "new/er/three.txt")

    def test_a_copy_of_the_project_has_its_own_files(self):
        put = lambda name, text: (self.folder / name).write_text(text)
        git = lambda *words: subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@t", *words], cwd=self.folder, env=self.env, check=True, capture_output=True)
        for n in range(100):
            put(f"{n}.txt", f"file {n} needle\n" if n == 5 else f"file {n}\n")
        git("add", "-A")
        git("commit", "-qm", "first")
        copy = self.folder.parent / "copy"
        git("worktree", "add", "-q", str(copy))
        for _ in range(2):
            self.assertIn("@ 5.txt\n", self.run_in(self.folder, "find", "needle"))
            self.assertIn("@ 5.txt\n", self.run_in(copy, "find", "needle"))
        (copy / "6.txt").write_text("needle\n")
        self.assertIn("@ 6.txt\n", self.run_in(copy, "find", "needle"))
        self.assertNotIn("@ 6.txt\n", self.run_in(self.folder, "find", "needle"))


if __name__ == "__main__":
    unittest.main()
