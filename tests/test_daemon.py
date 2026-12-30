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


if __name__ == "__main__":
    unittest.main()
