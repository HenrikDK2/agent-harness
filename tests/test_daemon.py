"""When the daemon ends: with the last of the agents' apps that asked it something, and never in the middle of a request.
An app here is a process that a terminal's shell started: under a terminal of its own, so that the daemon takes it for one."""

import fcntl
import os
from pathlib import Path
import pty
import random
import select
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time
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

    def call(self, line=f"{AGENT} find one", seconds=60):
        self.send(line)
        return self.answer(seconds)

    def send(self, line):
        print(line, file=self.tell)

    def answered(self, seconds):
        return ended(self.hear.fileno(), seconds)

    def answer(self, seconds):
        assert self.answered(seconds), f"no answer in {seconds} seconds"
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

    def test_a_long_request_of_one_agent_does_not_hold_up_another(self):
        self.env = {name: value for name, value in self.env.items() if not name.startswith(("CLAUDE", "CODEX", "T3CODE"))}
        self.env.update({f"GIT_{who}_{what}": "t@t" for who in ("AUTHOR", "COMMITTER") for what in ("NAME", "EMAIL")})
        for command in (["git", "add", "-A"], ["git", "commit", "-qm", "first"], [AGENT, "task", "init"]):
            subprocess.run(command, cwd=self.folder, env=self.env, check=True, capture_output=True)
        first, second = App(self), App(self)
        self.assertEqual(second.call(), 0)
        with open(self.folder / ".git/agent/tasks.lock", "a") as held:
            fcntl.flock(held, fcntl.LOCK_EX)  # Whatever writes the list waits for this.
            first.send(f"{AGENT} task add Fix --as small")
            self.assertFalse(first.answered(1), "it did not wait")
            for line in (f"{AGENT} find one", f"{AGENT} read a.txt", f"{AGENT} task show"):
                self.assertEqual(second.call(line, 5), 0, line)
            self.assertFalse(first.answered(0), "it did not wait")
        self.assertEqual(first.answer(30), 0)


class Replaced(unittest.TestCase):
    """The user's own daemon, in the folder that all apps share: it is the installed program, whoever started it."""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory(ignore_cleanup_errors=True)
        self.addCleanup(tmp.cleanup)
        self.base = Path(tmp.name).resolve()
        (self.base / "a.txt").write_text("one\n")
        self.env = {name: value for name, value in os.environ.items() if not name.startswith(("AGENT_", "XDG_", "GIT_"))}
        self.env["HOME"] = str(self.base)
        self.installed = self.base / ".config/agent-harness/bin/agent"
        self.copy = self.base / "copy/agent"
        for program in (self.installed, self.copy):
            self.install(program)
        self.folder = self.base / ".cache/agent-harness"
        self.addCleanup(lambda: [os.kill(pid, signal.SIGKILL) for pid in self.daemons()])

    def install(self, program):
        program.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy(AGENT, f"{program}.new")
        os.replace(f"{program}.new", program)  # As a new version comes: another file under the same name.

    def find(self, program):
        done = subprocess.run([program, "find", "one", "a.txt"], cwd=self.base, env=self.env, capture_output=True, text=True, timeout=60)
        self.assertEqual((done.returncode, done.stdout.count("one")), (0, 1), done.stdout + done.stderr)

    def daemons(self):
        mark = [b"__daemon", os.fsencode(self.folder)]
        found = []
        for entry in os.scandir("/proc"):
            if entry.name.isdigit():
                try:
                    if Path(entry.path, "cmdline").read_bytes().split(b"\0")[1:3] == mark and os.readlink(f"{entry.path}/exe"):
                        found.append(int(entry.name))
                except OSError:
                    pass
        return found

    def serving(self):
        """The file that the one daemon runs, and whether it is what that name leads to now."""
        (pid,) = self.daemons()
        name = os.readlink(f"/proc/{pid}/exe").removesuffix(" (deleted)")
        return name, os.path.exists(name) and os.stat(f"/proc/{pid}/exe").st_ino == os.stat(name).st_ino

    def test_the_installed_one_takes_over_from_one_started_elsewhere(self):
        self.find(self.copy)
        self.assertEqual(self.serving(), (str(self.installed), True))

    def test_the_installed_one_takes_over_from_a_copy_that_is_gone(self):
        shutil.rmtree(self.installed.parent)
        self.find(self.copy)
        self.assertEqual(self.serving(), (str(self.copy), True))
        shutil.rmtree(self.copy.parent)  # As after a release's check.
        self.install(self.installed)
        self.find(self.installed)
        self.assertEqual(self.serving(), (str(self.installed), True))

    def test_a_new_version_takes_over_while_a_room_is_watched(self):
        subprocess.run(["git", "init", "-q", "-b", "main"], cwd=self.base, env=self.env, check=True)
        who = {f"GIT_{each}_{what}": "t@t" for each in ("AUTHOR", "COMMITTER") for what in ("NAME", "EMAIL")}
        subprocess.run(["git", "commit", "-qm", "first", "--allow-empty"], cwd=self.base, env={**self.env, **who}, check=True)
        go = self.base / "go"
        words = [self.installed, "room", "run", self.base / ".git", "", f"echo in; while [ ! -e {go} ]; do sleep 0.05; done"]
        with subprocess.Popen(words, cwd=self.base, env=self.env, stdout=subprocess.PIPE, text=True) as room:
            self.addCleanup(room.kill)
            self.assertEqual(room.stdout.readline(), "in\n")
            self.install(self.installed)
            self.assertEqual(self.serving(), (str(self.installed), False))
            self.find(self.installed)
            self.assertEqual(self.serving(), (str(self.installed), True))
            go.touch()
            self.assertEqual(room.wait(30), 0)

    def test_one_whose_program_is_gone_does_not_go_on(self):
        self.env["XDG_CACHE_HOME"] = str(self.base / "cache")  # Not the user's own folder: nothing takes over there.
        self.folder = self.base / "cache/agent-harness"
        self.find(self.copy)
        (old,) = self.daemons()
        pidfd = os.pidfd_open(old)
        self.addCleanup(os.close, pidfd)
        shutil.rmtree(self.copy.parent)
        self.find(self.installed)
        self.assertTrue(ended(pidfd, 5), "it stayed, and could start nothing")
        self.find(self.installed)
        self.assertEqual(self.serving(), (str(self.installed), True))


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
            group, name = Path(f"/proc/{pid}/cgroup").read_text().strip().rsplit("/", 1)
            names.append(name)
            limits = subprocess.run(["systemctl", "--user", "show", "-p", "MemoryMax,MemorySwapMax,OOMPolicy", name], env=self.env, capture_output=True, text=True).stdout
            self.assertEqual(sorted(limits.split()), ["MemoryMax=2147483648", "MemorySwapMax=0", "OOMPolicy=continue"])
            # Under the limit that an app gave all its agents together, where the caller is under one.
            slices = [part for part in Path("/proc/self/cgroup").read_text().strip().split("/") if part.endswith("-agents.slice")]
            self.assertTrue(group.endswith(slices[0] if slices else "/app.slice"), group)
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

    def test_a_file_put_over_another_and_a_branch_are_seen_by_the_next_call(self):
        put = lambda name, text: (self.folder / name).parent.mkdir(exist_ok=True) or (self.folder / name).write_text(text)
        git = lambda *words: subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@t", *words], cwd=self.folder, env=self.env, check=True, capture_output=True)
        for n in range(100):
            put(f"many/{n}.txt", f"file {n} nothing\n")
        git("add", "-A")
        git("commit", "-qm", "first")
        self.check()

        def replace(name, text):  # As `sed -i` and editors save: a new file beside it, renamed over it. Same size, same time.
            file, new = self.folder / name, self.folder / "many/new.tmp"
            was = file.stat()
            new.write_text(text)
            os.utime(new, ns=(was.st_atime_ns, was.st_mtime_ns))
            new.replace(file)
        replace("many/1.txt", "file 1 needles\n")
        self.check("many/1.txt")
        put("many/passing.txt", "needle\n")  # Came and went.
        (self.folder / "many/passing.txt").unlink()
        self.check("many/1.txt")
        replace("many/1.txt", "file 1 nothing\n")
        self.check()
        file = self.folder / "many/2.txt"  # Written in place, with the same size and time.
        was = file.stat()
        file.write_text("file 2 needles\n")
        os.utime(file, ns=(was.st_atime_ns, was.st_mtime_ns))
        self.check("many/2.txt")
        file.unlink()
        put("many/2.txt", "file 2 needle\n")  # Gone and there again.
        self.check("many/2.txt")
        file.unlink()
        file.mkdir()  # A folder under the name of a file.
        put("many/2.txt/in.txt", "needle\n")
        self.check("many/2.txt/in.txt")
        shutil.rmtree(file)
        file.symlink_to("1.txt")
        self.assertNotIn("2.txt", self.found()[1].split())
        file.unlink()
        git("checkout", "-q", "--", ".")
        self.check()
        git("switch", "-qc", "side")
        replace("many/3.txt", "file 3 needles\n")
        put("more/four.txt", "needle\n")
        (self.folder / "many/5.txt").rename(self.folder / "many/six.txt")
        git("add", "-A")
        git("commit", "-qm", "second")
        for _ in range(2):
            self.check("many/3.txt", "more/four.txt")
            self.assertIn("six.txt", self.found()[1])
            git("switch", "-q", "-")
            self.check()
            self.assertNotIn("six.txt", self.found()[1])
            git("switch", "-q", "-")

    def test_any_changes_in_any_order_are_seen_by_the_next_call(self):
        """Folders are read again one by one, so what git lists is asked too: it knows nothing of the daemon."""
        chance = random.Random(7)
        folders = ["", "a/", "a/b/", "a/b/c/", "a/d/", "e/", "e/f/"]
        names = ["one.txt", "two.txt", "three.log", ".four", "five"]
        for folder in folders:
            (self.folder / folder).mkdir(parents=True, exist_ok=True)
            for n in range(12):
                (self.folder / folder / f"plain{n}.txt").write_text("nothing\n")

        def step():
            some = lambda: self.folder / chance.choice(folders) / chance.choice(names)
            what, one, other = chance.randrange(9), some(), some()
            if what < 4:
                one.parent.mkdir(parents=True, exist_ok=True)
                one.write_text(chance.choice(["needle\n", "nothing\n"]))
            elif what < 6:
                one.unlink(missing_ok=True)
            elif what == 6 and one.is_file() and other.parent.is_dir():
                one.replace(other)
            elif what == 7 and one.parent.is_dir():
                (one.parent / ".gitignore").write_text(chance.choice(["*.log\n", "!three.log\n", "/five\n", "b/c\n", ""]))
            elif what == 8 and (self.folder / "e").exists() and not (self.folder / "a/e").exists() and (self.folder / "a").exists():
                (self.folder / "e").rename(self.folder / "a/e")
            elif what == 8 and (self.folder / "a/e").exists():
                (self.folder / "a/e").rename(self.folder / "e") if not (self.folder / "e").exists() else None

        self.check()
        self.daemon()
        for turn in range(60):
            for _ in range(chance.randrange(1, 4)):
                step()
            listed = subprocess.run(["git", "ls-files", "-o", "--exclude-standard"], cwd=self.folder, env=self.env, capture_output=True, text=True, check=True).stdout.split()
            wanted = sorted(name for name in listed if (self.folder / name).read_text() == "needle\n")
            said = self.run_in(self.folder, "find", "needle")
            self.assertEqual(sorted(line[2:] for line in said.splitlines() if line.startswith("@ ")), wanted, f"turn {turn}: {said}")

    def test_the_rules_around_a_repository_end_where_it_begins(self):
        inner = self.folder / "inner/deep"
        inner.mkdir(parents=True)
        (self.folder / ".gitignore").write_text("*.log\n")
        (inner / "one.log").write_text("needle\n")
        self.check()
        self.daemon()
        (self.folder / "inner/.git").write_text("gitdir: elsewhere\n")
        self.check("inner/deep/one.log")
        (self.folder / "inner/.git").unlink()
        self.check()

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

    def rewritten(self, file, text):
        """Written in place, with the same size, and the time of the last write put back."""
        was = file.stat()
        self.assertEqual(was.st_size, len(text))
        file.write_text(text)
        os.utime(file, ns=(was.st_atime_ns, was.st_mtime_ns))

    def test_a_file_whose_time_was_put_back_is_not_taken_for_what_git_recorded(self):
        first, second = self.folder.parent / "first", self.folder.parent / "second"
        for folder in (first, second):
            folder.mkdir()
            for n in range(100):  # Enough that filters are made and used.
                (folder / f"{n}.txt").write_text(f"file {n} nothing\n")
                os.utime(folder / f"{n}.txt", (1_600_000_000, 1_600_000_000))
            for words in (["init", "-q"], ["add", "-A"]):
                subprocess.run(["git", *words], cwd=folder, env=self.env, check=True, capture_output=True)
        self.rewritten(second / "7.txt", "file 7 needles\n")
        for _ in range(2):
            self.assertNotIn("@ ", self.run_in(first, "find", "needle"))
        for _ in range(2):
            self.assertIn("@ 7.txt\n", self.run_in(second, "find", "needle"))
        self.assertNotIn("@ ", self.run_in(first, "find", "needle"))

    def test_a_rule_whose_time_was_put_back_is_read_again(self):
        for name in ("one.txt", "two.txt"):
            (self.folder / name).write_text("needle\n")
        home = Path(self.env["HOME"])
        named = {name: home / name for name in ("one.rules", "two.rules")}
        for name, file in named.items():
            file.write_text(name.replace("rules", "txt") + "\n")
        rules = [self.folder / ".git/info/exclude", self.folder / ".gitignore", self.folder / ".ignore", self.folder.parent / ".ignore", home / ".config/git/ignore"]
        for file in [*rules, home / ".gitconfig"]:
            line = "[core]\n\texcludesfile = ~/{}.rules\n" if file.name == ".gitconfig" else "{}.txt\n"
            with self.subTest(file):
                file.parent.mkdir(parents=True, exist_ok=True)
                file.write_text(line.format("one"))
                self.check("two.txt")
                self.check("two.txt")
                self.rewritten(file, line.format("two"))
                self.check("one.txt")
            file.unlink(missing_ok=True)
        self.check("one.txt", "two.txt")

    def test_rules_that_only_the_tree_leads_to_are_read_again(self):
        home = Path(self.env["HOME"])
        rules = {"inner": self.folder / "inner/.git/info/exclude", "linked": home / "linked.rules"}
        for name, file in rules.items():
            (self.folder / name).mkdir()
            for each in ("one.txt", "two.txt"):
                (self.folder / name / each).write_text("needle\n")
        subprocess.run(["git", "init", "-q", "inner"], cwd=self.folder, env=self.env, check=True)
        (self.folder / "linked/.gitignore").symlink_to(rules["linked"])
        every = {f"{name}/{each}.txt" for name in rules for each in ("one", "two")}
        for _ in range(2):
            self.check(*every)
        for name, file in rules.items():
            with self.subTest(name):
                file.write_text("one.txt\n")
                for _ in range(2):
                    self.check(*every - {f"{name}/one.txt"})
                self.rewritten(file, "two.txt\n")
                for _ in range(2):
                    self.check(*every - {f"{name}/two.txt"})
                file.write_text("")
                self.check(*every)

    def test_folders_that_left_the_project_are_not_watched_any_more(self):
        self.check()
        daemon = self.pid()

        def watched():
            files = [Path(f"/proc/{daemon}/fdinfo/{each.name}") for each in Path(f"/proc/{daemon}/fd").iterdir() if os.readlink(each) == "anon_inode:inotify"]
            return sum(file.read_text().count("inotify wd:") for file in files)

        away = self.folder.parent / "away"
        away.mkdir()
        self.check()
        before = watched()
        self.assertGreater(before, 0)
        for turn in range(5):
            for n in range(20):
                (self.folder / f"tree/{n}").mkdir(parents=True)
            (self.folder / "tree/7/in.txt").write_text("needle\n")
            self.check("tree/7/in.txt")
            self.assertGreaterEqual(watched(), before + 21)
            (self.folder / "tree").rename(away / str(turn))
            self.check()
            self.assertEqual(watched(), before, f"turn {turn}")
        (away / "3").rename(self.folder / "back")  # It is watched again where it comes back.
        self.check("back/7/in.txt")
        (self.folder / "back/8/new.txt").write_text("needle\n")
        self.check("back/7/in.txt", "back/8/new.txt")

    def test_many_changed_folders_take_no_longer_than_reading_all_anew(self):
        many = [self.folder / f"{n // 100}/{n % 100}" for n in range(14_000)]
        for folder in many:
            folder.mkdir(parents=True)
        self.check()
        clock = ~self.pid() << 3 | 2  # The processor time of that process, whatever else runs.

        def taken(change):
            change()
            before = time.clock_gettime_ns(clock)
            self.run_in(self.folder, "find", "needle")
            return time.clock_gettime_ns(clock) - before

        # Every second folder has one more file; then a rule changes, and nothing of the tree is taken over.
        some = min(taken(lambda: [(folder / f"new{turn}.txt").touch() for folder in many[::2]]) for turn in range(2))
        whole = min(taken(lambda: (self.folder / ".gitignore").write_text(f"none{turn}\n")) for turn in range(2))
        self.assertLess(some, 1.2 * whole, f"{some / 1e6:.0f} ms, all anew {whole / 1e6:.0f} ms")

    def pid(self):
        line = next(line for line in Path(f"/proc/self/fdinfo/{self.daemon()}").read_text().splitlines() if line.startswith("Pid:"))
        return int(line.split()[1])

    def test_callers_with_mounts_of_their_own_see_their_own_files(self):
        put = lambda name, text: (self.folder / name).parent.mkdir(exist_ok=True) or (self.folder / name).write_text(text)
        put("sub dir/one.txt", "needle\n")
        put("other/two.txt", "needle\n")
        put("hidden/three.txt", "nothing\n")
        inside = lambda mounts, *words, at=self.folder: subprocess.run(
            ["unshare", "--user", "--map-root-user", "--mount", "sh", "-c", f'{mounts} && cd "$PWD" && exec "$@"', "sh",
             # No more rights than the daemon has, or it does not answer.
             "unshare", "--user", f"--map-user={os.getuid()}", f"--map-group={os.getgid()}", AGENT, *(words or ("find", "needle"))],
            cwd=at, env=self.env, capture_output=True, text=True, stdin=subprocess.DEVNULL, timeout=30, check=True).stdout
        bind = lambda name, onto: f"mount --bind '{self.folder / name}' '{self.folder / onto}'"
        # Laid over itself, as a room does: the same files for all.
        same = f"{bind('', '')} && {bind('sub dir', 'sub dir')}"
        both, one, more = ("@ other/two.txt\n", "@ sub dir/one.txt\n"), "@ hidden/one.txt\n", "@ hidden/three.txt\n"
        names = lambda said: sorted(line for line in said.splitlines(True) if line.startswith("@ "))
        for _ in range(2):
            self.assertEqual(names(self.run_in(self.folder, "find", "needle")), [*both])
            self.assertEqual(names(inside(same)), [*both])
            self.assertEqual(names(inside(bind("sub dir", "hidden"))), [one, *both])  # Another folder shows in this one.
            self.assertEqual(names(inside(f"{bind('sub dir', 'hidden')} && {bind('hidden', 'hidden')}")), [one, *both])
            self.assertEqual(names(inside(f"mount -t tmpfs none '{self.folder / 'sub dir'}'")), [both[0]])
            link = self.folder.parent / "link"
            link.is_symlink() or link.symlink_to(self.folder)
            self.assertEqual(names(inside(bind("sub dir", "hidden"), at=link)), [one, *both])
            self.assertEqual(names(self.run_in(link, "find", "needle")), [*both])
        # In one room, whose mounts change between its calls: one comes, another takes its place, and it goes.
        ask, onto = '"$@"; echo ==; cd "$PWD"', f"'{self.folder / 'hidden'}'"
        said = inside(f"{ask} && {bind('sub dir', 'hidden')} && {ask} && umount {onto} && {bind('other', 'hidden')} && {ask} && umount {onto} && {ask}").split("==\n")
        self.assertEqual([names(each) for each in said], [[*both], [one, *both], ["@ hidden/two.txt\n", *both], [*both], [*both]])
        odd = self.folder.parent / "odd #1\\ name"  # The kernel's list of mounts writes some of these characters as numbers.
        shutil.copytree(self.folder, odd, symlinks=True)
        for _ in range(2):
            self.assertEqual(names(self.run_in(odd, "find", "needle")), [*both])
            self.assertEqual(names(inside(f"mount --bind '{odd / 'sub dir'}' '{odd / 'hidden'}'", at=odd)), [one, *both])
        put("hidden/three.txt", "needle\n")  # Written outside, and seen inside at once.
        self.assertEqual(names(inside(same)), [more, *both])
        self.assertEqual(names(inside(f"{same} && {bind('', '')} && echo needle > '{self.folder / 'hidden/four.txt'}'")), ["@ hidden/four.txt\n", more, *both])
        (self.folder / "other/two.txt").unlink()
        self.assertEqual(names(inside(same)), ["@ hidden/four.txt\n", more, both[1]])


# One lookup sent as the client sends it, by a process whose parent made the connection and has ended: its number is given
# to another one by then, which stands in the same folder. It runs as the first process of a namespace of its own.
REUSED = """
import array, os, signal, socket, struct, subprocess, sys
agent, daemon = sys.argv[1:]
subprocess.run([agent, "find", "one", "a.txt"], check=True, stdout=subprocess.DEVNULL)
def pack(words): return struct.pack("<I", len(words)) + b"".join(struct.pack("<I", len(word)) + word for word in words)
go, gone = os.pipe(), os.pipe()
first = os.fork()
if first == 0:
    stream = socket.socket(socket.AF_UNIX)
    stream.connect(daemon)
    pid = struct.unpack("3i", stream.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12))[0]
    if os.fork():
        os._exit(0)
    os.read(go[0], 1)
    with open(f"/proc/{pid}/auxv", "rb") as proof:
        body = pack([os.fsencode(os.getcwd())]) + pack([b"find", b"one", b"a.txt"]) + pack([]) + pack([proof.read()])
    files = [0, 1, 2, os.open(".", os.O_PATH), os.open("/", os.O_PATH)]
    stream.sendmsg([struct.pack("<I", len(body)) + body], [(socket.SOL_SOCKET, socket.SCM_RIGHTS, array.array("i", files))])
    said = stream.recv(4096)
    os.write(gone[1], said[:1])
    os._exit(0)
os.waitpid(first, 0)
with open("/proc/sys/kernel/ns_last_pid", "w") as last:
    last.write(str(first - 1))
again = os.fork()
if again == 0:
    signal.pause()
os.write(go[1], b"x")
print("same" if again == first else "other", os.read(gone[0], 1).decode())
"""

# Landlock leaves the files below these folders to be read, and no others. What it runs has no more than it.
SHUT_IN = """
import ctypes, os, struct, sys
call = ctypes.CDLL(None, use_errno=True).syscall
READ = 1 << 2
rules = ctypes.create_string_buffer(struct.pack("<Q", READ))
held = call(444, rules, ctypes.c_size_t(8), 0)
if held < 0:
    sys.exit(77)
for folder in sys.argv[1].split(":"):
    rule = ctypes.create_string_buffer(struct.pack("<Qi", READ, os.open(folder, os.O_PATH)))
    assert call(445, held, 1, rule, 0) == 0
assert ctypes.CDLL(None).prctl(38, 1, 0, 0, 0) == 0 and call(446, held, 0) == 0
os.execv(sys.argv[2], sys.argv[2:])
"""


class Served(unittest.TestCase):
    """The daemon reads for a caller what that caller could read itself, and nothing of its own."""

    setUp = Daemon.setUp
    daemon = Daemon.daemon

    def pid(self):
        return Remembered.pid(self)

    def said(self, *words, cwd=None, before=(), **env):
        run = subprocess.run([*before, AGENT, *words], cwd=cwd or self.folder, env={**self.env, **env}, capture_output=True, text=True, stdin=subprocess.DEVNULL, timeout=30)
        return run.stdout + run.stderr

    def test_what_is_another_in_every_process_is_read_by_the_caller(self):
        self.said("find", "one", DAEMONS="needle")
        self.daemon()
        links = {"direct": "/proc/self/environ", "folder": "/proc/self", "over": "direct", "open": "/dev/fd", "root": "/proc/self/root"}
        for name, to in links.items():
            (self.folder / name).symlink_to(to)
        up = "../" * len(self.folder.parts)
        apart = ["unshare", "--user", "--map-current-user", "--mount", "--"]
        for before in ((), apart):
            if before and subprocess.run([*before, "true"], capture_output=True).returncode:
                continue
            for words, cwd in (("//proc/self/environ", None), ("/../proc/self/environ", None), (f"{up}proc/self/environ", None), ("self/environ", "/proc"), ("environ", "/proc/self"),
                               ("direct", None), ("over", None), ("folder/environ", None), ("root/proc/self/environ", None)):
                for word, there in (("DAEMONS=needle", 1), ("CALLERS=mine", 0)):
                    run = subprocess.run([*before, AGENT, "find", "-F", word, words], cwd=cwd or self.folder, env={**self.env, "CALLERS": "mine"}, capture_output=True, text=True, timeout=30)
                    self.assertEqual(run.returncode, there, (before, word, words, cwd, run.stdout, run.stderr))
        for word, cwd in (("//proc/self/status", None), ("self/status:1-9", "/proc"), ("root/proc/self/status:1-9", None)):
            self.assertNotIn(f"Pid:\t{self.pid()}\n", self.said("read", word, cwd=cwd), word)
        # What only the caller has open, by a link that leads nowhere for the daemon.
        with open(self.folder / "a.txt") as mine:
            high = fcntl.fcntl(mine, fcntl.F_DUPFD, 200)
            self.addCleanup(os.close, high)
            (self.folder / "mine").symlink_to(f"/proc/self/fd/{high}")
            for words in ("mine", f"open/{high}", f"//dev/fd/{high}"):
                run = subprocess.run([AGENT, "read", words], cwd=self.folder, env=self.env, capture_output=True, text=True, pass_fds=[high], timeout=30)
                self.assertIn("one", run.stdout, words + run.stderr)

    def test_rules_that_are_another_in_every_process_are_not_kept(self):
        for name in ("mine.txt", "other.txt"):
            (self.folder / name).write_text("one\n")
        (self.folder / ".ignore").symlink_to("/proc/self/environ")
        listed = lambda **env: self.run_with("files", **env)
        for _ in range(3):
            self.assertNotIn("other.txt", listed(A="\nother.txt\n"))
            self.assertIn("other.txt", listed(A="\nmine.txt\n"))

    def run_with(self, *words, **env):
        """With so little in its environment that each line of it is one rule."""
        return subprocess.run([AGENT, *words], cwd=self.folder, env={**self.env, **env}, capture_output=True, text=True, stdin=subprocess.DEVNULL, timeout=30).stdout

    def test_a_number_that_another_process_has_by_now_is_not_the_callers(self):
        alone = ["unshare", "--user", "--map-root-user", "--pid", "--fork", "--mount-proc"]
        if subprocess.run([*alone, "true"], capture_output=True).returncode:
            self.skipTest("no namespaces here")
        run = subprocess.run([*alone, sys.executable, "-I", "-c", REUSED, AGENT, str(self.socket)], cwd=self.folder, env=self.env, capture_output=True, text=True, timeout=60)
        self.assertEqual(run.stdout, "same L\n", run.stderr)

    def test_who_may_open_less_than_the_daemon_reads_for_itself(self):
        shut = self.folder.parent / "shut"
        shut.mkdir()
        (shut / "secret.txt").write_text("needle\n")
        ask = ("find", "needle", "../shut")  # Not by its full path, as what lies in `/dev/shm` is never asked of the daemon.
        self.assertIn("secret.txt", self.said(*ask))
        may = ":".join(["/usr", "/proc", str(Path(AGENT).parent), str(self.folder), *(each for each in ("/lib", "/lib64", "/nix", "/bin") if Path(each).exists())])
        held = [sys.executable, "-I", "-c", SHUT_IN, may]
        if subprocess.run([*held, "/usr/bin/env", "true"], capture_output=True).returncode == 77:
            self.skipTest("no Landlock here")
        self.assertIn("a.txt", self.said("find", "one", before=held))
        for words in (ask, ("read", "../shut/secret.txt")):
            self.assertNotIn("needle", self.said(*words, before=held), words)


if __name__ == "__main__":
    unittest.main()
