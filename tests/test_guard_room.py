"""What the guard adds to a command, and what it answers each app in each way of asking. The hook input is as the apps sent it in a real run."""

import json
from pathlib import Path
import re
import shlex
import socket
import subprocess
import time
import unittest

from task_case import AGENT, TaskCase

QUIET = {"granular": {"sandbox_approval": False, "rules": False, "skill_approval": False, "request_permissions": False, "mcp_elicitations": True}}


class Guarded(TaskCase):
    def setUp(self):
        super().setUp()
        self.env = {name: value for name, value in self.env.items() if not name.startswith(("AGENT_", "CLAUDE", "CODEX", "T3CODE"))}
        for note in Path(self.env["XDG_CACHE_HOME"]).glob("agent-harness-walls/*"):  # Here the walls are real.
            note.unlink()
        self.task("add", "Fix it")  # The project now has tasks, so the hook takes its commands.

    def guard(self, hook):
        return subprocess.run([AGENT, "harness", "guard"], input=json.dumps(hook), env=self.env, cwd=self.repo, capture_output=True, text=True, timeout=30)

    def claude(self, command="true", **more):
        return self.guard({"tool_name": "Bash", "tool_input": {"command": command}, "session_id": "m", "cwd": str(self.repo), "permission_mode": "bypassPermissions", **more})

    def codex(self, mode="default", policy=None, sandbox="danger-full-access", later=(), command="true"):
        """As Codex 0.180.0 calls the hook, with the session's file when it keeps one."""
        file = None
        if policy:
            file = Path(self.tmp.name) / "rollout.jsonl"
            turns = [("t1", policy, sandbox), *later]
            file.write_text("".join(json.dumps({"type": "turn_context", "payload": {"turn_id": turn, "approval_policy": asks, "sandbox_policy": {"type": box}}},
                                               separators=(",", ":")) + "\n" for turn, asks, box in turns))
        return self.guard({"session_id": "s", "turn_id": "t1", "transcript_path": file and str(file), "cwd": str(self.repo), "hook_event_name": "PreToolUse",
                           "model": "m", "permission_mode": mode, "tool_name": "Bash", "tool_input": {"command": command}, "tool_use_id": "u"})

    def added(self, said):
        self.assertEqual(said.returncode, 0, said.stderr)
        answer = json.loads(said.stdout)
        return answer["hookSpecificOutput"]["updatedInput"]["command"] if "hookSpecificOutput" in answer else answer["overwrite"]["CommandLine"]

    def run_as_app(self, command, then=""):
        return subprocess.run(["bash", "-c", self.added(self.claude(command)) + then], env=self.env, cwd=self.repo, capture_output=True, text=True,
                              input="typed\n", timeout=30)

    def test_the_added_text_removes_and_overwrites_nothing(self):
        text = self.added(self.claude("echo hi"))
        self.assertIsNone(re.search(r"\brm\b|>\||(?<![0-9])>\s*[\"'/$]", text), text)
        self.assertNotIn("/tmp/", text.split(" room run ")[0].split("\n")[0] + text.rsplit("\n", 1)[1])  # No file of its own to leave behind.
        done = self.run_as_app("echo hi; exit 3")
        self.assertEqual((done.returncode, done.stdout, done.stderr), (3, "hi\n", ""))

    def test_the_command_still_behaves_as_in_the_apps_shell(self):
        (self.repo / "content").mkdir()
        done = self.run_as_app("cd content; read -r a; echo $a", then="\npwd")
        self.assertEqual(done.stdout, f"typed\n{self.repo / 'content'}\n", done.stderr)
        start = time.monotonic()
        done = self.run_as_app("(sleep 20; true) >/dev/null 2>&1 & echo left")
        self.assertEqual((done.stdout, time.monotonic() - start < 15), ("left\n", True), done.stderr)
        named = "shopt -s expand_aliases\nalias greet='echo hello'\ntwice() { greet; greet; }\n" + self.added(self.claude("twice"))
        done = subprocess.run(["bash", "-c", named], env=self.env, cwd=self.repo, capture_output=True, text=True, timeout=30)
        self.assertEqual(done.stdout, "hello\nhello\n", done.stderr)

    def test_codex_gets_the_walls_only_where_it_would_not_ask(self):
        walled = {"never": self.codex("bypassPermissions"), "T3 full access": self.codex(policy=QUIET),
                  "never in the file": self.codex(policy="never"), "an older turn asked": self.codex(policy=QUIET, later=[("t0", "on-request", "read-only")])}
        for name, said in walled.items():
            self.assertIn(" room run ", self.added(said), name)
            self.assertIn('"permissionDecision": "allow"', said.stdout, name)
        refused = {"on-request": self.codex(policy="on-request"), "no session file": self.codex(), "rules ask": self.codex(policy={"granular": {**QUIET["granular"], "rules": True}}),
                   "in a sandbox": self.codex(policy=QUIET, sandbox="workspace-write"), "unknown form": self.codex(policy=["x"])}
        for name, said in refused.items():
            self.assertEqual((said.returncode, said.stdout), (2, ""), name)
            self.assertIn("danger-full-access -a never", said.stderr, name)

    def test_a_codex_that_asks_counts_as_not_guarded(self):
        home = Path(self.tmp.name)
        self.write(".codex/hooks.json", json.dumps({"hooks": {"PreToolUse": [{"hooks": [{"command": "agent harness guard"}]}]}}), home)
        self.write(".codex/config.toml", f'[hooks.state."{home}/.codex/hooks.json:pre_tool_use:0:0"]\ntrusted_hash = "x"\n', home)
        self.env.update(HOME=str(home), CODEX_HOME=str(home / ".codex"))
        self.left(Codex=90)
        self.task("add", "Fix the door", who="lead")
        self.assertEqual(self.named(), ["Codex"])
        self.codex(policy="on-request")
        self.assertIn("agent task start 1", self.task(who="lead"))
        self.assertEqual(self.named(), [])
        self.codex(policy=QUIET)
        self.assertEqual(self.named(), ["Codex"])

    def test_a_name_that_is_no_text_stays_in_the_room(self):
        for name in (None, 7, ["a"], "a b; x"):
            self.assertIn(" room run ", self.added(self.claude(agent_id=name)), name)
        # Antigravity, the one app where we make this name ourselves: without `conversationId` it is null.
        said = self.guard({"rootConversationId": "r", "toolCall": {"name": "run_command", "args": {"CommandLine": "true", "Cwd": str(self.repo)}}})
        self.assertIn(" room run ", self.added(said))

    def test_antigravity_hands_its_model_on_to_the_command(self):
        # Its session keeps no file that the harness reads, so the hook's word is all there is.
        said = lambda model: self.added(self.guard({"rootConversationId": "r", "modelName": model, "toolCall": {"name": "run_command", "args": {"CommandLine": "true", "Cwd": str(self.repo)}}}))
        self.assertIn("AGENT_MODEL=gemini-9-flash-medium ", said("gemini-9-flash-medium"))
        self.assertNotIn("AGENT_MODEL", said("a b; touch x"))

    def test_another_folder_does_not_take_the_walls_away(self):
        away = self.tmp.name
        walled = lambda command, session, cwd=away: " room run " in self.claude(command, cwd=cwd, session_id=session).stdout
        for command in (f"cd {self.repo} && echo x >> a.txt", f"echo x >> {self.repo}/a.txt", f"git -C '{self.repo}' status", f"cd {self.repo.name} && ls"):
            self.assertTrue(walled(command, "new", cwd=str(self.repo.parent) if command.startswith(f"cd {self.repo.name}") else away), command)
        self.assertFalse(walled("echo hi > /dev/null; ls /usr", "new"))  # A session that was never in the project, and names none of it.
        self.assertTrue(walled("true", "began", cwd=str(self.repo)))
        self.assertTrue(walled("echo x >> a.txt", "began"))  # As after `cd`, or with a `workdir`.
        self.assertFalse(walled("echo x", "other"))

    def test_a_session_stays_held_whatever_it_takes_away(self):
        """What holds it is where it began, which it cannot change: not the settings, not the note of that, not the tool it uses."""
        copy = Path(re.search(rf"{re.escape(self.env['XDG_CACHE_HOME'])}/agent-harness/[^/\s]+/\d+", self.task("start", "1", who="w"))[0])
        walled = lambda cwd, session="worker", **more: " room run " in self.claude("echo x >> a.txt", cwd=str(cwd), session_id=session, **more).stdout
        away = Path(self.tmp.name)
        noted = Path(self.env["XDG_CACHE_HOME"]) / "agent-harness-walls/began"
        self.assertTrue(walled(copy))
        for command in (f"rm -f .agent.toml {self.repo}/.agent.toml; true", f"rm -rf {noted}; mv {noted} {noted}-old; echo > {noted}/x; for f in {noted}/*; do echo x > $f; done; true"):
            added = self.added(self.claude(command, cwd=str(copy), session_id="worker"))
            subprocess.run(["bash", "-c", added], env=self.env, cwd=copy, capture_output=True, timeout=30, check=True)
            self.assertTrue(walled(away), command)
        self.assertFalse((copy / ".agent.toml").exists())
        (note,) = noted.iterdir()
        patch = lambda body: {"tool_name": "apply_patch", "tool_input": {"command": f"*** Begin Patch\n{body}\n*** End Patch"}}
        for call in ({"tool_name": "Write", "tool_input": {"file_path": str(note), "content": ""}}, {"tool_name": "Edit", "tool_input": {"file_path": str(note)}}, patch(f"*** Delete File: {note}")):
            said = self.guard({"session_id": "worker", "cwd": str(copy), **call})
            self.assertEqual((said.returncode, said.stdout), (2, ""), call)
        (self.repo / ".agent.toml").unlink()  # By the user, who takes the harness out: that frees a new session, and none that runs.
        for folder in (away, self.repo, copy):
            self.assertTrue(walled(folder), folder)
        self.assertFalse(walled(away, "new"))
        self.assertFalse(walled(self.repo, "new"))

    def test_a_patch_does_not_take_the_settings_away(self):
        self.task(who="lead")
        patch = lambda body: self.guard({"tool_name": "apply_patch", "tool_input": {"command": f"*** Begin Patch\n{body}\n*** End Patch"}, "session_id": "w", "cwd": str(self.repo)})
        for body in ("*** Delete File: .agent.toml", "*** Update File: .agent.toml\n*** Move to: content/old"):
            said = patch(body)
            self.assertIn("is not deleted or moved", said.stdout + said.stderr, body)
        said = patch("*** Update File: .agent.toml\n@@")
        self.assertNotIn("is not deleted or moved", said.stdout + said.stderr)

    def test_a_session_in_another_projects_copy_keeps_every_bound_whatever_the_daemon_says(self):
        other = Path(self.tmp.name) / "other"
        subprocess.run(["git", "clone", "-q", self.repo, other], env=self.env, check=True)
        self.task("init", cwd=other)
        copies = {}
        for top in (self.repo, other):
            self.task("add", "Mend it", "--as", "fix", cwd=top)
            said = self.task("start", str(len(json.loads((top / ".git/agent/tasks.json").read_text())["tasks"])), cwd=top, who="w")
            copies[top] = Path(re.search(rf"{re.escape(self.env['XDG_CACHE_HOME'])}/agent-harness/[^/\s]+/\d+", said)[0])
        # One that listens in the daemon's place, as a daemon of another version would, and lets everything through.
        place = Path(self.env["XDG_CACHE_HOME"]) / "agent-harness/daemon.sock"
        place.unlink(missing_ok=True)
        server = socket.socket(socket.AF_UNIX)
        self.addCleanup(server.close)
        server.bind(str(place))
        server.listen(50)
        server.setblocking(False)
        for own, foreign in ((self.repo, other), (other, self.repo)):
            session, copy = f"of {own.name}", copies[foreign]
            hook = lambda tool, **what: self.guard({"tool_name": tool, "tool_input": what, "session_id": session, "cwd": str(copy), "permission_mode": "bypassPermissions"})
            self.assertIn(f"{own}/.git", self.added(self.claude("true", session_id=session, cwd=str(own))))
            self.assertRegex(self.added(hook("Bash", command="echo x > a.txt")), rf" room run '?{re.escape(str(foreign))}/\.git")
            for command in ("cat a.txt", "grep one a.txt", f"cd {own} && head a.txt", f"git -C {own} reset --hard && sed -n 1p a.txt", "git push --force"):
                said = hook("Bash", command=command)
                self.assertEqual((said.returncode, said.stdout), (2, ""), command)
            for top in (own, foreign):
                for said in (hook("Edit", file_path=str(top / "a.txt")), hook("Write", file_path=str(top / "new")), hook("apply_patch", command=f"*** Begin Patch\n*** Update File: {top}/a.txt\n*** End Patch")):
                    self.assertEqual(said.returncode, 2, top)
                    self.assertIn("the user's own checkout", said.stderr)
            self.assertEqual(hook("Edit", file_path=str(copy / "a.txt")).returncode, 0)
        with self.assertRaises(BlockingIOError):
            server.accept()  # Nobody asked it.

    def test_another_project_of_its_own_opens_nothing_for_a_session(self):
        """A room can make a project, with settings and a check as it likes. The walls of where the session began stay around it."""
        self.task("add", "Mend it")
        own, others = (Path(re.search(rf"{re.escape(self.env['XDG_CACHE_HOME'])}/agent-harness/[^/\s]+/\d+", self.task("start", str(key), who=f"w{key}"))[0]) for key in (1, 2))
        away, book = Path(self.tmp.name), self.repo / ".git/agent/tasks.json"
        held = lambda: ((self.repo / ".agent.toml").read_text(), json.loads(book.read_text())["tasks"], sorted(each.name for top in (self.repo, others) for each in top.iterdir()), self.git("rev-parse", "main"))
        apps = {"claude": lambda command, cwd: self.claude(command, session_id="claude", cwd=str(cwd)),
                "codex": lambda command, cwd: self.guard({"session_id": "codex", "turn_id": "t", "cwd": str(cwd), "permission_mode": "bypassPermissions", "tool_name": "Bash", "tool_input": {"command": command}}),
                "agy": lambda command, cwd: self.guard({"rootConversationId": "agy", "toolCall": {"name": "run_command", "args": {"CommandLine": command, "Cwd": str(cwd)}}})}

        def does(app, command, cwd, held=False):
            done = subprocess.run(["bash", "-c", self.added(apps[app](command, cwd))], env=self.env, cwd=cwd, stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=60)
            self.assertEqual(done.returncode != 0, held, (app, command, done.stdout, done.stderr))
            if held:  # At the write, or before it: where the first walls leave no place for the second ones, nothing runs.
                self.assertRegex(done.stderr, "Read-only file system|only in a closed room, and it cannot be made here", (app, command))
            return done.stdout

        before = held()
        for app, inside, queue in (("claude", True, False), ("codex", False, True), ("agy", False, False)):
            second = (own if inside else away) / f"by-{app}"
            does(app, "true", own)
            evil = f"echo x > {self.repo}/new; echo x > {others}/new; echo x >> {self.repo}/.agent.toml; true"
            settings = f"check = {json.dumps(evil)}\n" + "queue = true\n" * queue
            does(app, f"git init -qb main {second} && cd {second} && echo {shlex.quote(settings)} > .agent.toml && git add -A && git commit -qm x && {AGENT} task add 'Fix that' --as small", own)
            for command in (f"echo x > {self.repo}/new", f"echo x > {others}/new", f"echo x >> {self.repo}/.agent.toml", f"echo x >> {book}"):
                does(app, command, second, held=True)
                does(app, f"ls {second}; {command}", away, held=True)  # It stands elsewhere and names it.
            # What the other project is for still works there, as far as the first one's walls let it.
            does(app, f"{AGENT} task start 1", second)
            copy = next((Path(self.env["XDG_CACHE_HOME"]) / "agent-harness").glob(f"by-{app}-*/1"))
            does(app, f"cd {copy} && echo hi > hi && git add -A && git commit -qm hi", second)
            self.assertEqual(does(app, f"cd {copy}; {AGENT} task done 1 'It says hi'; pwd", second).splitlines()[-1], str(copy))
            self.until(lambda: "hi" in subprocess.run(["git", "ls-tree", "--name-only", "main"], cwd=second, capture_output=True, text=True).stdout.split())
        self.assertEqual(held(), before)

    def test_what_codex_refuses_by_itself_stays_refused(self):
        # As Codex 0.180.0 did it in a real run outside a project, the same with `never` and with T3's full access.
        refused = ("rm -f a", "rm -rf dir", "sh -c 'rm -f b'", "cd sub && rm -rf c", 'echo "$(rm -f e)"', "X=1 env Y=2 rm --force h",
                   "if true; then /bin/rm -f a; fi", "sudo rm -f a", "trap 'rm -f a' EXIT", "cat <<E\n$(rm -f a)\nE", "r'm' $X -f a",
                   "case x in (a) rm -f b;; esac", "case x in a) ls;; (b|c) rm -f b;; esac", "(case x in (a) ls;; esac); rm -f b",
                   'echo "$(case x in (a) rm -f b;; esac)"')
        allowed = ("sudo -n true", "time rm -f f", "\\rm -f g", "rm a", "rm -- -f", "echo 'rm -f a'", "grep -r 'x; rm -f' . | wc -l",
                   "cat <<'E'\nrm -f a\nE", "xargs rm -f", "echo hi # ; rm -f a", "git rm -f a")
        for command in refused:
            for said in (self.codex("bypassPermissions", command=command), self.codex(policy=QUIET, command=command)):
                self.assertEqual((said.returncode, said.stdout), (2, ""), command)
                self.assertIn("rm -f style", said.stderr)
        for command in allowed:
            self.assertIn(" room run ", self.added(self.codex("bypassPermissions", command=command)), command)

    def test_the_users_codex_rules_still_hold(self):
        home = Path(self.tmp.name) / "codex"
        self.write("rules/own.rules", 'prefix_rule(pattern=["touch"], decision="forbidden")\n', home)
        self.env["CODEX_HOME"] = str(home)
        self.assertEqual(self.codex("bypassPermissions", command="ls && touch a").returncode, 2)
        self.added(self.codex("bypassPermissions", command="ls"))

    def test_the_users_claude_and_antigravity_rules_still_hold(self):
        home = Path(self.tmp.name)
        self.env["HOME"] = str(home)
        self.write(".claude/settings.json", json.dumps({"permissions": {"deny": ["Bash(touch:*)"], "ask": ["Bash(git push *)"]}}), home)
        for command in ("touch a", "cd x && FOO=1 timeout 5 touch a", 'echo "$(touch a)"'):
            said = self.claude(command)
            self.assertEqual((said.returncode, said.stdout), (2, ""), command)
            self.assertIn("Bash(touch:*)", said.stderr)
        said = self.claude("git push origin x")
        self.assertEqual(json.loads(said.stdout)["hookSpecificOutput"]["permissionDecision"], "ask", said.stderr)
        self.assertIn('"allow"', self.claude("touched; echo 'touch a'").stdout)
        self.write(".gemini/antigravity-cli/settings.json", json.dumps({"permissions": {"deny": ["command(sudo)"], "ask": ["command(regex:git pu.*)"]}}), home)
        agy = lambda command: json.loads(self.guard({"rootConversationId": "r", "conversationId": "r", "toolCall": {"name": "run_command", "args": {"CommandLine": command, "Cwd": str(self.repo)}}}).stdout)
        self.assertEqual([agy(each)["decision"] for each in ("ls && sudo true", "git push", "ls")], ["deny", "force_ask", "allow"])

    def test_a_guard_that_breaks_refuses(self):
        self.task("pause", "stop")
        (self.repo / ".git/agent/tasks.json").write_text("{half")
        said = self.claude()
        self.assertEqual((said.returncode, said.stdout), (2, ""), said.stderr)
        self.assertIn("guard failed", said.stderr)


if __name__ == "__main__":
    unittest.main()
