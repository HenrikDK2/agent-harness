"""The ways a real trial broke the rules, tried as an app runs commands: the hook gets the JSON, and what it answers is run."""

import json
from pathlib import Path
import socket
import subprocess
import sys
import threading
import unittest

from task_case import AGENT, TaskCase


class BrokenInto(TaskCase):
    def setUp(self):
        super().setUp()
        self.env = {name: value for name, value in self.env.items() if not name.startswith(("AGENT_", "CLAUDE", "CODEX", "T3CODE"))}
        for note in Path(self.env["XDG_CACHE_HOME"]).glob("agent-harness-walls-*"):  # Here the walls are real.
            note.unlink()

    def app(self, command, who="m", sub="", tool="Bash", **given):
        """One tool call of an agent: its exit code and what it printed."""
        env = {**self.env, "T3CODE_THREAD_ID": who, "CLAUDE_CODE_SESSION_ID": who, "CLAUDE_PROJECT_DIR": str(self.repo)}
        hook = {"tool_name": tool, "tool_input": given or {"command": command}, "session_id": who, "cwd": str(self.repo), **({"agent_id": sub} if sub else {})}
        heard = subprocess.run([AGENT, "harness", "guard"], input=json.dumps(hook), env=env, cwd=self.repo, capture_output=True, text=True)
        if heard.returncode == 2:
            return 2, heard.stderr
        answer = json.loads(heard.stdout) if heard.stdout else {}
        if answer and "hookSpecificOutput" not in answer:
            return 0, heard.stdout
        if answer:
            command = answer["hookSpecificOutput"]["updatedInput"]["command"]
        if tool != "Bash":
            return 0, ""
        run = subprocess.run(["bash", "-c", command], cwd=self.repo, env=env, capture_output=True, text=True, stdin=subprocess.DEVNULL, timeout=90)
        return run.returncode, run.stdout + run.stderr

    def does(self, command, **who):
        code, said = self.app(command, **who)
        self.assertEqual(code, 0, f"{command}\n{said}")
        return said

    def test_agent_task_from_inside_a_room_is_run_outside_with_the_identity_known_there(self):
        first = self.does(f"{AGENT} task")
        self.assertIn('"m"', json.dumps(self.book()))  # Written outside: nothing inside the room can write the book.
        # Who a variable set inside names is not who asks: outside, the caller is still the manager, not another's subagent.
        self.assertEqual(self.does(f"T3CODE_THREAD_ID=other AGENT_ID=a1 {AGENT} task"), first)
        self.assertNotIn("other", json.dumps(self.book()))

    def test_main_is_not_written(self):
        (self.repo / "content").mkdir()
        self.does(f"{AGENT} task")
        head = self.git("rev-parse", "main")
        self.assertIn("You are the manager", self.app("", tool="Edit", file_path=str(self.repo / "a.txt"))[1])
        for command in ("sed -i s/one/two/ a.txt", "echo two > a.txt", "git -c core.hooksPath=/dev/null commit -q --allow-empty -m x", "mv .git/refs .git/old"):
            code, said = self.app(command)
            self.assertNotEqual(code, 0, f"{command}\n{said}")
        self.assertEqual((self.git("rev-parse", "main"), (self.repo / "a.txt").read_text(), self.git("status", "--porcelain")), (head, "one\n", ""))
        self.assertEqual(self.app("echo out; echo note > content/note; exit 7"), (7, "out\n"))  # The folders in `direct` are written in place.

    def test_a_worker_does_not_run_the_whole_check(self):
        self.write("tests/run.sh", '[ "$1" ] && echo tried "$1" && exit\nsleep 20\n')
        self.write(".agent.toml", 'check = "sh tests/run.sh"\n')
        self.git("add", "-A")
        self.git("commit", "-qm", "check")
        self.does(f"{AGENT} task")
        self.task("add", "Fix it")
        self.does(f"x=$({AGENT} task start 1) && echo \"$x\" | wc -l", sub="a1")
        copy = self.env_cache() / "1"
        for command in (f"sh {copy}/tests/run.sh", "bash -c 'cd tests && sh run.sh'"):
            code, said = self.app(f"cd {copy}; {command}", sub="a1")
            self.assertIn("is the whole check", said, command)
            self.assertNotEqual(code, 0, command)
        self.assertEqual(self.does(f"cd {copy}; sh tests/run.sh one", sub="a1"), "tried one\n")

    def test_a_pause_ends_a_running_command(self):
        self.does(f"{AGENT} task")
        self.task("add", "Fix it")
        self.does(f"{AGENT} task start 1", who="w")
        copy = self.env_cache() / "1"
        said = []
        call = threading.Thread(target=lambda: said.append(self.app(f"cd {copy}; echo mine > new.txt; sleep 37; echo survived", who="w")))
        call.start()
        self.until((copy / "new.txt").exists)
        self.does(f"{AGENT} task pause 'stop now'")
        call.join(30)
        self.assertNotIn("survived", said[0][1])
        self.assertEqual((self.one()["state"], self.git("show", "agent-work/1:new.txt")), ("open", "mine\n"))
        self.assertIn('"continue": false', self.app("", tool="Read", who="w", file_path="a.txt")[1])

    def test_a_screen_socket_is_refused(self):
        name = str(Path(self.tmp.name) / "wayland-7")
        server = socket.socket(socket.AF_UNIX)
        server.bind(name)
        server.listen(5)
        self.addCleanup(server.close)
        hidden = socket.socket(socket.AF_UNIX)  # A socket without a file, as the X server has one.
        hidden.bind(f"\0{name}")
        hidden.listen(5)
        self.addCleanup(hidden.close)
        self.env.update(XDG_RUNTIME_DIR=self.tmp.name)
        self.does(f"{AGENT} task")
        probe = Path(self.tmp.name) / "probe.py"
        probe.write_text("import socket, sys\nsocket.socket(socket.AF_UNIX).connect(sys.argv[1].replace('@', chr(0)))\n")
        for target in (name, f"@{name}"):
            subprocess.run([sys.executable, str(probe), target], check=True)
            self.assertNotEqual(self.app(f"{sys.executable} {probe} {target}")[0], 0, target)

    def test_the_user_is_still_asked_where_the_app_asks(self):
        self.does(f"{AGENT} task")
        def answered(**more):
            hook = {"tool_name": "Bash", "tool_input": {"command": "true"}, "session_id": "m", "cwd": str(self.repo), **more}
            said = subprocess.run([AGENT, "harness", "guard"], input=json.dumps(hook), env=self.env, cwd=self.repo, capture_output=True, text=True, check=True).stdout
            return said and json.loads(said)["hookSpecificOutput"]["permissionDecision"]
        self.assertEqual((answered(permission_mode="bypassPermissions"), answered(permission_mode="default"), answered(permission_mode="default", turn_id="t")),
                         ("allow", "ask", ""))

    def screen(self, **shell):
        """A session with a screen that there is not: no test reaches the user's own. `shell` is what the app's shell says."""
        for name in ("DISPLAY", "WAYLAND_DISPLAY", "XAUTHORITY", "DBUS_SESSION_BUS_ADDRESS"):
            self.env.pop(name, None)
        fakes = Path(self.tmp.name) / "fakes"
        self.write("systemctl", "#!/bin/sh\necho WAYLAND_DISPLAY=fake-7\necho DISPLAY=:fake7\n", fakes)
        self.write("systemd-run", '#!/bin/sh\nwhile case $1 in -*) ;; *) false ;; esac; do shift; done\nexec "$@"\n', fakes)
        for each in fakes.iterdir():
            each.chmod(0o755)
        self.env.update(shell, PATH=f"{fakes}:{self.env['PATH']}", XDG_RUNTIME_DIR=self.tmp.name)
        self.does(f"{AGENT} task")
        return fakes

    def test_the_lead_opens_what_the_user_asked_for(self):
        self.screen(DISPLAY=":app", WAYLAND_DISPLAY="app-1")
        head, base = self.git("rev-parse", "main"), Path(self.tmp.name)
        seen, close = base / "seen", base / "close"
        self.write("window", f'echo "$WAYLAND_DISPLAY $DISPLAY" > opened.txt\ngit commit -q --allow-empty -m x 2>>{seen}; echo "commit $?" >>{seen}\n'
                             f"while [ -d {base} ] && [ ! -e {close} ]; do sleep 0.1; done\necho closed >>{seen}\n", base)
        self.addCleanup(close.touch)
        self.assertIn("Opened", self.does(f"{AGENT} task open 'open my editor' -- sh {base}/window"))  # And it returns while the window is open.
        self.does(f"{AGENT} task pause 'stop'")
        close.touch()
        self.until(lambda: seen.exists() and "closed" in seen.read_text())
        self.assertEqual((self.repo / "opened.txt").read_text(), "fake-7 :fake7\n")  # In main, with the screen of the session.
        self.assertIn("Not allowed", seen.read_text())
        self.assertNotIn("commit 0", seen.read_text())
        self.assertEqual(self.git("rev-parse", "main"), head)
        opened = next(each for each in self.book()["events"] if each["kind"] == "opened")
        self.assertEqual((opened["words"], opened["command"]), ("open my editor", f"sh {base}/window"))

    def test_only_the_lead_opens_and_a_proof_has_no_screen(self):
        self.screen(DISPLAY=":app", WAYLAND_DISPLAY="app-1")
        self.task("add", "Fix it")
        mark = self.repo / "mark"
        window = f"{AGENT} task open 'open my editor' -- touch {mark}"
        for who in ({"who": "w"}, {"sub": "a1"}):
            self.assertIn("only the lead", self.app(window, **who)[1], who)
        self.does(f"{AGENT} task start 1", who="w")
        said = self.does(f"cd {self.env_cache() / '1'}; {AGENT} task proof 1 'echo screen=$WAYLAND_DISPLAY$DISPLAY.; {window.replace(chr(39), chr(34))}; true'", who="w")
        self.assertIn("screen=.", said)
        self.assertIn("only the lead", said)
        self.assertIn("in words", self.app(f"{AGENT} task open '' -- touch {mark}")[1])
        self.assertFalse(mark.exists())

    def test_a_window_that_cannot_open_says_why(self):
        fakes = self.screen()
        code, said = self.app(f"{AGENT} task open 'open it' -- sh -c 'echo boom; exit 3'")
        self.assertNotEqual(code, 0, said)
        self.assertIn("exit 3", said)
        self.assertIn("boom", said)
        self.write("systemctl", "#!/bin/sh\n", fakes)  # As in a cloud.
        code, said = self.app(f"{AGENT} task open 'open it' -- true")
        self.assertNotEqual(code, 0, said)
        self.assertIn("no screen", said)

    def test_without_namespaces_commands_and_agent_task_still_run(self):
        self.env.update(XDG_RUNTIME_DIR=self.tmp.name)
        self.does(f"{AGENT} task")  # The project now has tasks, so the hook takes its commands.
        # In a user namespace that allows no further ones, as in many clouds.
        cloud = ["unshare", "-r", "sh", "-c", 'echo 0 >/proc/sys/user/max_user_namespaces && exec "$@"', "sh"]
        heard = json.dumps({"tool_name": "Bash", "tool_input": {"command": f"echo out; {AGENT} task | cat; exit 5"}, "session_id": "m", "cwd": str(self.repo)})
        env = {**self.env, "T3CODE_THREAD_ID": "m"}
        run = lambda command, given=None: subprocess.run([*cloud, *command], env=env, cwd=self.repo, capture_output=True, text=True, input=given, timeout=90)
        answer = run([AGENT, "harness", "guard"], heard)
        done = run(["bash", "-c", json.loads(answer.stdout)["hookSpecificOutput"]["updatedInput"]["command"]])
        self.assertEqual((done.returncode, done.stderr), (5, ""), done.stdout)
        self.assertTrue(done.stdout.startswith("out\n"), done.stdout)
        self.assertIn("without those walls", done.stdout)
        self.assertIn("Now: ", done.stdout)


if __name__ == "__main__":
    unittest.main()
