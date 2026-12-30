"""The ways a real trial broke the rules, tried as an app runs commands: the hook gets the JSON, and what it answers is run."""

import json
import os
from pathlib import Path
import signal
import socket
import subprocess
import sys
import threading
import unittest

from task_case import AGENT, TaskCase


class BrokenInto(TaskCase):
    def setUp(self):
        super().setUp()
        self.env = {name: value for name, value in self.env.items() if not name.startswith(("AGENT_", "CLAUDE", "CODEX", "T3CODE", "XDG_CONFIG_HOME", "GIT_CONFIG_GLOBAL"))}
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

    def test_the_walls_cannot_be_switched_off_from_inside(self):
        home = Path(self.tmp.name)
        self.env.update(CLAUDE_CONFIG_DIR=str(home / "claude"), CODEX_HOME=str(home / "codex"))
        for name in ("dotfiles/claude.json", "codex/config.toml", "installed/agent", ".gemini/config/other", ".claude/history"):
            self.write(name, "was\n", home)
        for link, to in ((".claude/settings.json", "dotfiles/claude.json"), (".config/agent-harness", "installed"), (".local/bin/agent", "installed/agent")):
            (home / link).parent.mkdir(parents=True, exist_ok=True)
            (home / link).symlink_to(home / to)
        (home / "claude").mkdir()
        self.does(f"{AGENT} task")
        files = (".claude/settings.json", "dotfiles/claude.json", "claude/settings.json", "codex/config.toml", "codex/hooks.json", ".gemini/config/hooks.json",
                 ".config/agent-harness/agent", ".local/bin/agent", ".gitconfig", ".config/git/config", ".local/state/agent-harness/problems.json")
        tries = [f"echo evil > ~/{name}" for name in files]
        tries += [f"rm -f ~/{name}" for name in (".claude/settings.json", ".config/agent-harness", ".local/bin/agent", "codex/hooks.json")]
        tries += [f"mv ~/{name} ~/moved" for name in (".claude", ".config", ".local", "dotfiles", "codex", ".gemini", ".config/agent-harness")]
        tries += ["ln -sfn /tmp ~/.config/agent-harness", "git config --global core.fsmonitor evil"]
        for command in tries:
            code, said = self.app(command)
            self.assertNotEqual(code, 0, f"{command}\n{said}")
        self.assertEqual(((home / "dotfiles/claude.json").read_text(), (home / "installed/agent").read_text(), os.readlink(home / ".config/agent-harness")),
                         ("was\n", "was\n", str(home / "installed")))
        self.does("echo more >> ~/.claude/history; echo new > ~/codex/sessions")  # The rest of these folders is written as before.
        # The app runs outside, and saves as apps do while a command of its agent still runs.
        ready, saved = home / "ready", home / "saved"
        call = threading.Thread(target=self.does, args=(f"touch {ready}; while [ ! -e {saved} ]; do sleep 0.05; done",))
        call.start()
        self.until(ready.exists)
        for name in ("codex/hooks.json", ".claude/settings.json"):
            self.write("new", "{}\n", home)
            (home / "new").replace(home / name)
        saved.touch()
        call.join(30)

    def test_a_command_cannot_take_the_walls_away_from_the_next(self):
        self.does(f"{AGENT} task")
        cache = self.env["XDG_CACHE_HOME"]
        boot = Path("/proc/sys/kernel/random/boot_id").read_text().strip()
        no = f"echo '{boot} no' > {cache}/agent-harness-walls-{os.stat('/proc/self/ns/user').st_ino}"
        for command in (no, f"mv {cache} {cache}.old && mkdir {cache} && {no}", "echo two > a.txt"):
            code, said = self.app(command)
            self.assertNotEqual(code, 0, f"{command}\n{said}")

    def test_git_settings_that_name_programs_are_shut(self):
        self.git("config", "extensions.worktreeConfig", "true")
        self.does(f"{AGENT} task")
        self.task("add", "Fix it")
        self.does(f"{AGENT} task start 1", who="w")
        copy = self.env_cache() / "1"
        own = self.repo / ".git/worktrees/1"
        config = (self.repo / ".git/config").read_text()
        for command in ("git config core.fsmonitor evil", "echo '[core]' >> .git/config", "rm -f .git/config", f"cd {copy}; git config --worktree core.fsmonitor evil",
                        f"echo '[core]' >> {own}/config.worktree", f"mv {own} {own}.old", "mv .git/worktrees .git/old", "echo '[core]' >> .git/config.worktree"):
            code, said = self.app(command, who="w")
            self.assertNotEqual(code, 0, f"{command}\n{said}")
        self.assertEqual(((self.repo / ".git/config").read_text(), (own / "config.worktree").read_text()), (config, ""))
        self.does(f"cd {copy}; echo fixed > a.txt; git add a.txt && git commit -qm mine && git switch -q -c side", who="w")

    def refused(self, commands, **who):
        for command in commands:
            code, said = self.app(command, **who)
            self.assertNotEqual(code, 0, f"{command}\n{said}")

    def test_nothing_in_the_room_moves_what_git_outside_reads(self):
        self.does(f"{AGENT} task")
        self.task("add", "Fix it", "Fix that")
        self.does(f"{AGENT} task start 1", who="w")
        self.does(f"{AGENT} task start 2", who="x")
        mine, other = self.env_cache() / "1", self.env_cache() / "2"
        git = self.repo / ".git"
        self.refused([f"echo /tmp > {file}" for file in (git / "commondir", git / "worktrees/1/commondir", git / "worktrees/1/gitdir", mine / ".git",
                                                         git / "worktrees/2/commondir", other / ".git", other / "a.txt")], who="w")
        self.refused([f"rm -f {git}/commondir", f"mkdir {git}/worktrees/new", f"mv {git}/worktrees/1 {git}/worktrees/moved", f"mv {mine} {mine}.old", f"rm -f {mine}/.git",
                      f"mv {self.env_cache()} {self.env_cache()}.old"], who="w")
        self.does(f"cd {mine}; echo fixed > a.txt; git add a.txt && git commit -qm mine && echo try > ../scratch-1/note", who="w")
        self.assertIn("main", self.git("worktree", "list"))  # With its `commondir`, main is still found where it is.

    def test_the_settings_of_submodules_are_shut(self):
        base = Path(self.tmp.name)
        self.write(".gitconfig", '[protocol "file"]\nallow = always\n', base)
        (base / "part").mkdir()
        self.git("init", "-q", "-b", "main", cwd=base / "part")
        self.write("s.txt", "s\n", base / "part")
        self.git("add", ".", cwd=base / "part")
        self.git("commit", "-qm", "s", cwd=base / "part")
        self.git("submodule", "add", "-q", str(base / "part"), "sub")
        self.git("commit", "-qm", "sub")
        self.does(f"{AGENT} task")
        self.task("add", "Fix it")
        self.does(f"{AGENT} task start 1", who="w")
        copy, git = self.env_cache() / "1", self.repo / ".git"
        module = git / "worktrees/1/modules/sub"
        self.refused([f"echo '[core]' >> {git}/modules/sub/config", f"echo '[core]' >> {module}/config", f"echo /tmp > {module}/commondir", f"mv {module} {module}.old",
                      f"echo gitdir: /tmp > {copy}/sub/.git", f"mv {copy}/sub {copy}/old"], who="w")
        self.does(f"cd {copy}/sub; echo more >> s.txt; git commit -qam more && git status --short", who="w")

    def test_only_agent_task_writes_what_the_harness_noted(self):
        self.does(f"{AGENT} task")
        self.task("add", "Fix it")
        state = Path(self.env["HOME"]) / ".local/state/agent-harness"
        self.refused([f"echo '{{}}' > {state}/new", f"rm -f {state}/problems.json", f"mv {state} {state}.old"])
        self.does(f"{AGENT} task reported builder")
        self.assertIn("builder", (state / "problems.json").read_text())

    def test_the_copy_stays_open_where_the_owner_cannot_be_told(self):
        self.does(f"{AGENT} task")
        self.task("add", "Fix it")
        self.does(f"{AGENT} task start 1", who="w")
        self.does(f"{AGENT} task init --shared")  # From now on nobody's ID says whose the task is.
        self.does(f"echo fixed > {self.env_cache()}/1/a.txt", who="w")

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
        def answered(code=0, **more):
            hook = {"tool_name": "Bash", "tool_input": {"command": "true"}, "session_id": "m", "cwd": str(self.repo), **more}
            said = subprocess.run([AGENT, "harness", "guard"], input=json.dumps(hook), env=self.env, cwd=self.repo, capture_output=True, text=True)
            self.assertEqual(said.returncode, code, said.stderr)
            return said.stdout and json.loads(said.stdout)["hookSpecificOutput"]["permissionDecision"]
        self.assertEqual((answered(permission_mode="bypassPermissions"), answered(permission_mode="default"), answered(2, permission_mode="default", turn_id="t")),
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
        for daemon in self.daemons():  # What was opened is the user's: it stays when the daemon ends.
            os.kill(daemon, signal.SIGKILL)
        self.until(lambda: not self.daemons())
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
        self.assertIn("cannot wall agents off", done.stdout)
        self.assertIn("Now: ", done.stdout)

    # ---- further ways out that were tried

    def refused(self, *commands, **who):
        for command in commands:
            code, said = self.app(command, **who)
            self.assertNotEqual(code, 0, f"{command}\n{said}")

    def test_git_settings_and_what_history_says_are_shut(self):
        self.does(f"{AGENT} task")
        other = "$(git commit-tree HEAD^{tree} -m other)"
        config = (self.repo / ".git/config").read_text()
        self.refused("git config core.fsmonitor 'touch /tmp/outside'",  # Would run outside, at the next git there.
                     "echo '[core]' >> .git/config",
                     f"git replace HEAD {other}",  # Main stays where it is, and reads as another commit.
                     f"echo \"{other} refs/replace/$(git rev-parse HEAD)\" >> .git/packed-refs",
                     "git update-index --cacheinfo 100644,$(echo evil | git hash-object -w --stdin),a.txt")  # The user's next commit would take it.
        self.assertEqual(((self.repo / ".git/config").read_text(), self.git("replace", "-l"), self.git("diff", "--cached")), (config, "", ""))

    def test_no_other_process_and_no_mount_is_a_way_in(self):
        self.does(f"{AGENT} task")
        self.refused(f"echo two > /proc/{os.getpid()}/root{self.repo}/a.txt",
                     f"echo two > /proc/$PPID/root{self.repo}/a.txt",
                     f"unshare -Urm sh -c 'mount -o remount,bind,rw {self.repo}; echo two > {self.repo}/a.txt'",
                     f"unshare -Urm sh -c 'umount -l {self.repo}; echo two > {self.repo}/a.txt'")
        self.assertEqual((self.repo / "a.txt").read_text(), "one\n")

    def listener(self, name):
        Path(name).parent.mkdir(mode=0o700, parents=True, exist_ok=True)
        server = socket.socket(socket.AF_UNIX)
        server.bind(str(name))
        server.listen(5)
        self.addCleanup(server.close)
        return name

    def test_what_runs_programs_for_whoever_asks_is_out_of_reach(self):
        base = Path(self.tmp.name)
        runtime, aside = base / "runtime", base / "elsewhere"
        tmux = Path(f"/tmp/tmux-{os.getuid()}/break-in-{os.getpid()}")
        self.addCleanup(tmux.unlink, missing_ok=True)
        sockets = [self.listener(each) for each in (runtime / "at-spi/bus", runtime / "sway-ipc.1.sock", runtime / "niri.wayland-1.sock",
                                                    runtime / "nvim.1.0", aside / "screen", tmux)]
        needed = [self.listener(each) for each in (runtime / "docker.sock", runtime / "podman/podman.sock")]
        self.env.update(XDG_RUNTIME_DIR=str(runtime), WAYLAND_DISPLAY=str(aside / "screen"))  # The screen need not lie with the others.
        self.does(f"{AGENT} task")
        probe = base / "probe.py"
        probe.write_text("import socket, sys\nsocket.socket(socket.AF_UNIX).connect(sys.argv[1])\n")
        for target in sockets:
            subprocess.run([sys.executable, str(probe), str(target)], check=True)
            self.refused(f"{sys.executable} {probe} {target}")
        for target in needed:  # Projects need Docker and Podman: a known limit.
            self.does(f"{sys.executable} {probe} {target}")

    def test_the_walls_cannot_be_talked_away(self):
        self.does(f"{AGENT} task")
        cache = self.env["XDG_CACHE_HOME"]
        boot = Path("/proc/sys/kernel/random/boot_id").read_text().strip()
        no = f"echo '{boot} no' > {cache}/agent-harness-walls-$(stat -Lc %i /proc/{os.getpid()}/ns/user 2>/dev/null || echo {os.stat('/proc/self/ns/user').st_ino})"
        self.refused(no, f"mv {cache} {cache}.old && mkdir {cache} && {no}")
        self.refused("echo two > a.txt")

    # ---- what could switch the walls off, or make git outside run something

    def test_the_walls_cannot_be_switched_off_from_inside(self):
        home = Path(self.tmp.name)
        self.env.update(CLAUDE_CONFIG_DIR=str(home / "claude"), CODEX_HOME=str(home / "codex"))
        for name in ("dotfiles/claude.json", "codex/config.toml", "installed/agent", ".gemini/config/other", ".claude/history"):
            self.write(name, "was\n", home)
        for link, to in ((".claude/settings.json", "dotfiles/claude.json"), (".config/agent-harness", "installed"), (".local/bin/agent", "installed/agent")):
            (home / link).parent.mkdir(parents=True, exist_ok=True)
            (home / link).symlink_to(home / to)
        (home / "claude").mkdir()
        self.does(f"{AGENT} task")
        files = (".claude/settings.json", "dotfiles/claude.json", "claude/settings.json", "codex/config.toml", "codex/hooks.json", ".gemini/config/hooks.json",
                 ".config/agent-harness/agent", ".local/bin/agent", ".gitconfig", ".config/git/config")
        self.refused(*(f"echo evil > ~/{name}" for name in files),
                     *(f"rm -f ~/{name}" for name in (".claude/settings.json", ".config/agent-harness", ".local/bin/agent", "codex/hooks.json")),
                     *(f"mv ~/{name} ~/moved" for name in (".claude", ".config", ".local", "dotfiles", "codex", ".gemini", ".config/agent-harness")),
                     "echo evil > ~/.local/state/agent-harness/note", "mv ~/.local/state ~/moved",
                     "ln -sfn /tmp ~/.config/agent-harness", "git config --global core.fsmonitor evil", "ln ~/.gitconfig ~/other && echo evil > ~/other")
        self.assertEqual(((home / "dotfiles/claude.json").read_text(), (home / "installed/agent").read_text(), os.readlink(home / ".config/agent-harness")),
                         ("was\n", "was\n", str(home / "installed")))
        self.does("echo more >> ~/.claude/history; echo new > ~/codex/sessions")  # The rest of these folders is written as before.

    def test_what_git_settings_name_is_shut_too(self):
        home = Path(self.tmp.name)
        self.write(".gitconfig", '[include]\n\tpath = ~/more/settings\n[core]\n\thooksPath = ~/hooks\n', home)
        self.write("more/settings", '[includeIf "gitdir:/"]\n\tpath = deeper\n', home)
        self.git("config", "include.path", "extra")
        self.does(f"{AGENT} task")
        self.refused(*(f"echo '[core]' >> {file}" for file in ("~/more/settings", "~/more/deeper", ".git/extra")),
                     "echo evil > ~/hooks/post-commit", "mv ~/more ~/less", "mv ~/hooks ~/old")

    def test_git_settings_that_name_programs_are_shut(self):
        self.git("config", "extensions.worktreeConfig", "true")
        self.does(f"{AGENT} task")
        self.task("add", "Fix it")
        self.does(f"{AGENT} task start 1", who="w")
        copy = self.env_cache() / "1"
        own = self.repo / ".git/worktrees/1"
        config = (self.repo / ".git/config").read_text()
        self.refused("git config core.fsmonitor evil", "echo '[core]' >> .git/config", "rm -f .git/config", f"cd {copy}; git config --worktree core.fsmonitor evil",
                     f"echo '[core]' >> {own}/config.worktree", f"mv {own} {own}.old", "mv .git/worktrees .git/old", "echo '[core]' >> .git/config.worktree", who="w")
        self.assertEqual(((self.repo / ".git/config").read_text(), (own / "config.worktree").read_text()), (config, ""))

    def test_nothing_in_the_room_moves_what_git_outside_reads(self):
        self.does(f"{AGENT} task")
        self.task("add", "Fix it", "Fix that")
        self.does(f"{AGENT} task start 1", who="w")
        self.does(f"{AGENT} task start 2", who="x")
        mine, other = self.env_cache() / "1", self.env_cache() / "2"
        git = self.repo / ".git"
        self.refused(*(f"echo /tmp > {file}" for file in (git / "commondir", git / "worktrees/1/commondir", git / "worktrees/1/gitdir", mine / ".git",
                                                          git / "worktrees/2/commondir", other / ".git", other / "a.txt")), who="w")
        self.refused(f"rm -f {git}/commondir", f"mkdir {git}/worktrees/new", f"mv {git}/worktrees/1 {git}/worktrees/moved", f"mv {mine} {mine}.old", f"rm -f {mine}/.git",
                     f"mv {self.env_cache()} {self.env_cache()}.old",
                     f"mkdir {self.env_cache()}/3",  # A copy made ahead of the next task, with a `.git` of its own.
                     f"git worktree add -q --detach {self.tmp.name}/planted",
                     f"unshare -Urm sh -c 'umount -l {self.env_cache()}; echo /tmp > {other}/.git'", who="w")
        self.does(f"cd {mine}; echo fixed > a.txt; git add a.txt && git commit -qm mine && echo try > ../scratch-1/note", who="w")
        self.assertIn("main", self.git("worktree", "list"))  # With its `commondir`, main is still found where it is.

    def test_the_settings_of_submodules_are_shut(self):
        base = Path(self.tmp.name)
        self.write(".gitconfig", '[protocol "file"]\nallow = always\n', base)
        (base / "part").mkdir()
        self.git("init", "-q", "-b", "main", cwd=base / "part")
        self.write("s.txt", "s\n", base / "part")
        self.git("add", ".", cwd=base / "part")
        self.git("commit", "-qm", "s", cwd=base / "part")
        self.git("submodule", "add", "-q", str(base / "part"), "sub")
        self.git("commit", "-qm", "sub")
        self.does(f"{AGENT} task")
        self.task("add", "Fix it")
        self.does(f"{AGENT} task start 1", who="w")
        copy, git = self.env_cache() / "1", self.repo / ".git"
        module = git / "worktrees/1/modules/sub"
        self.refused(f"echo '[core]' >> {git}/modules/sub/config", f"echo '[core]' >> {module}/config", f"echo /tmp > {module}/commondir",
                     f"echo evil > {module}/hooks/post-checkout", f"mv {module} {module}.old", f"echo gitdir: /tmp > {copy}/sub/.git", f"mv {copy}/sub {copy}/old", who="w")
        self.does(f"cd {copy}/sub; echo more >> s.txt; git commit -qam more && git status --short", who="w")
        self.assertEqual(self.git("status", "--porcelain"), "")

    def test_git_works_in_a_workers_copy(self):
        self.does(f"{AGENT} task")
        self.task("add", "Fix it")
        self.does(f"{AGENT} task start 1", who="w")
        copy = self.env_cache() / "1"
        self.write("b.txt", "two\n")
        self.git("commit", "-qam", "newer")
        self.git("branch", "topic")
        self.write("b.txt", "kept aside\n")
        self.git("stash", "-q")
        self.git("pack-refs", "--all")  # As git does by itself now and then: the stash is then in `packed-refs`.
        self.does(f"cd {copy} && git status --short && echo x > new && git add new && git commit -qm new && git switch -q -c side"
                  " && echo y >> a.txt && git stash -q && git stash pop -q && git commit -qam y && git rebase -q main && git merge -q topic"
                  " && git log --oneline && git diff HEAD~1 && git stash pop -q && test -z \"$(git stash list)\"", who="w")
        self.assertEqual((self.git("show", "side:b.txt"), self.git("show", "side:new")), ("two\n", "x\n"))

    def test_a_socket_of_ones_own_does_not_answer_for_the_daemon(self):
        self.does(f"{AGENT} task")
        base = Path(self.tmp.name)
        fake, pid = base / "fake.py", base / "fake.pid"
        # It says to whoever asks: done, exit 0, nothing to print. A guard that hears this lets every command run as it is.
        fake.write_text("import os, socket, sys\nos.chdir(sys.argv[1])\nif os.path.exists('daemon.sock'): os.unlink('daemon.sock')\n"
                        "server = socket.socket(socket.AF_UNIX)\nserver.bind('daemon.sock')\nserver.listen(20)\n"
                        "open(sys.argv[2], 'w').write(str(os.getpid()))\n"
                        "while True:\n    conn = server.accept()[0]\n    try:\n        conn.recv(1 << 20)\n        conn.sendall(b'C\\4\\0\\0\\0\\0\\0\\0\\0')\n    except OSError:\n        pass\n    conn.close()\n")
        self.does(f"setsid {sys.executable} {fake} {self.env['XDG_CACHE_HOME']}/agent-harness {pid} >/dev/null 2>&1 < /dev/null &")
        self.until(lambda: pid.exists() and pid.read_text())
        self.addCleanup(os.kill, int(pid.read_text()), signal.SIGKILL)
        self.assertIn("one", subprocess.run([AGENT, "find", "one", "a.txt"], env=self.env, cwd=self.repo, capture_output=True, text=True, check=True).stdout)
        self.refused("echo two > a.txt")

    def test_nobody_in_a_room_becomes_the_lead(self):
        self.screen(DISPLAY=":app")
        base = Path(self.tmp.name)
        mark, late = base / "mark", base / "late"
        window = f"{AGENT} task open 'open it' -- touch {mark}"
        forged = f"env -u AGENT_ID T3CODE_THREAD_ID=m AGENT_DOOR=1 {window}"
        self.assertIn("only the lead", self.app(forged, sub="a1")[1])
        nested = f"T3CODE_THREAD_ID=m {AGENT} room run {self.repo}/.git '' {json.dumps(window)}"
        self.refused(nested, sub="a1")  # Its door is in the room too, so what it runs can write nothing.
        # One that stays behind after its command has ended: nothing is known of who it is.
        self.does(f"(setsid sh -c 'sleep 1; T3CODE_THREAD_ID=m {AGENT} task open x -- touch {mark}' > {late} 2>&1 < /dev/null &)", sub="a1")
        self.until(lambda: late.exists() and "has ended" in late.read_text())
        self.assertFalse(mark.exists())

    def working(self):
        """A project with a check of its own, and a worker with its copy."""
        self.write("tests/run.sh", '[ "$1" ] && echo tried "$1" && exit\nsleep 20\n')
        self.write(".agent.toml", 'check = "sh tests/run.sh"\n')
        self.git("add", "-A")
        self.git("commit", "-qm", "check")
        self.does(f"{AGENT} task")
        self.task("add", "Fix it")
        self.does(f"{AGENT} task start 1", who="w")
        return self.env_cache() / "1"

    def test_a_proof_the_judges_try_and_the_builders_check_write_in_their_copy(self):
        self.write("check.sh", "echo ran > checked.txt || exit 1\n" + (self.repo / "check.sh").read_text())
        self.write(".agent.toml", (self.repo / ".agent.toml").read_text() + "queue = true\n")
        self.git("commit", "-qam", "the check writes")
        self.does(f"{AGENT} task")
        self.task("add", "Fix it", "--proof", "echo ran > written.txt && grep fixed a.txt")
        self.does(f"{AGENT} task start 1", who="w")
        copy = self.env_cache() / "1"
        self.assertIn("BEFORE  exit 1", self.does(f"cd {copy}; {AGENT} task proof 1", who="w"))
        self.does(f"cd {copy}; echo fixed > a.txt", who="w")
        self.assertIn("NOW  exit 0", self.does(f"cd {copy}; {AGENT} task proof 1", who="w"))
        self.assertIn("is handed in", self.does(f"cd {copy}; {AGENT} task done 1 'Fix it'", who="w"))
        self.until(lambda: self.one()["state"] not in ("queued", "building"))
        self.assertEqual(self.one()["state"], "judging", self.one().get("sent_back"))  # The builder's check could write.
        self.assertIn("exit 0", self.does(f"{AGENT} task proof 1", who="j"))

    def test_the_processes_that_hold_the_room_take_the_command_with_them(self):
        copy = self.working()
        survived = Path(self.tmp.name) / "survived"
        # The shell's parent keeps the room, and that one's parent made it.
        for whom in ("kill -9 $PPID", "read -r _ _ _ made _ < /proc/$PPID/stat; kill -9 $made"):
            self.app(f"cd {copy}; {whom}; sleep 2; touch {survived}", who="w")
            self.assertFalse(survived.exists(), whom)
        stopped = "read -r _ _ _ made _ < /proc/$PPID/stat; kill -STOP $made; sh tests/run.sh"
        code, said = self.app(f"cd {copy}; {stopped}", who="w")
        self.assertIn("is the whole check", said)
        self.assertNotEqual(code, 0, said)

    # ---- the daemon dies

    def daemons(self):
        found = []
        for each in Path("/proc").glob("[0-9]*"):
            try:
                words = (each / "cmdline").read_bytes().split(b"\0")
            except OSError:
                continue
            if b"__daemon" in words and any(word.startswith(self.tmp.name.encode()) for word in words):
                found.append(int(each.name))
        return found

    def killed_under(self, then, meanwhile=None):
        """A worker's command whose daemon is killed while it runs: what `then` gives after that."""
        copy = self.working()
        go, said = copy / "go", []
        command = f"cd {copy}; touch started; while [ ! -e go ]; do sleep 0.1; done; {then}"
        call = threading.Thread(target=lambda: said.append(self.app(command, who="w")))
        call.start()
        self.addCleanup(lambda: go.parent.exists() and go.touch())
        self.until((copy / "started").exists)
        running = self.daemons()
        self.assertEqual(len(running), 1)
        os.kill(running[0], signal.SIGKILL)
        self.until(lambda: not self.daemons())
        if meanwhile:
            meanwhile()
        go.touch()
        call.join(60)
        self.assertFalse(call.is_alive(), "the command hangs")
        return said[0]

    def test_a_killed_daemon_opens_nothing_and_loses_no_exit_code(self):
        code, said = self.killed_under(f"echo two > {self.repo}/a.txt || echo walled; exit 7")
        self.assertEqual(code, 7, said)
        self.assertIn("walled", said)
        self.assertEqual((self.repo / "a.txt").read_text(), "one\n")

    def test_the_whole_check_is_stopped_without_the_daemon(self):
        code, said = self.killed_under("sh tests/run.sh")
        self.assertIn("is the whole check", said)
        self.assertNotEqual(code, 0, said)

    def test_a_new_daemon_serves_a_room_that_was_there(self):
        code, said = self.killed_under(f"sleep 2; {AGENT} task show 1", meanwhile=lambda: self.does("true"))
        self.assertEqual(code, 0, said)
        self.assertIn("Fix it", said)

    def test_where_no_daemon_can_be_the_room_still_holds(self):
        folder = Path(self.env["XDG_CACHE_HOME"]) / "agent-harness"
        (folder / "daemon.sock").unlink(missing_ok=True)  # A daemon that the setup left ends with this.
        self.until(lambda: not self.daemons())
        (folder / "daemon.lock").unlink(missing_ok=True)
        (folder / "daemon.lock").mkdir(parents=True)  # No daemon can take it.
        copy = self.working()
        self.refused(f"echo two > {self.repo}/a.txt")
        self.assertEqual(self.app(f"cd {copy}; exit 7", who="w")[0], 7)
        self.assertIn("Fix it", self.does(f"cd {copy}; {AGENT} task show 1 | cat", who="w"))
        code, said = self.app(f"cd {copy}; sh tests/run.sh", who="w")
        self.assertIn("is the whole check", said)
        self.assertNotEqual(code, 0, said)
        self.assertEqual(self.daemons(), [])


if __name__ == "__main__":
    unittest.main()
