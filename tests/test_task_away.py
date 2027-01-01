"""A worker on a cloud machine of its own: two HOMEs are two machines, and a bare repository is their origin."""

import json
import os
import re
import subprocess
import unittest
from pathlib import Path

from task_case import AGENT, BRIEF, TaskCase

STARTED = "Started a cloud session for this task: https://claude.ai/code/session_AbC123"
MINUTE = {"AGENT_TEST_MINUTES": "0.01"}  # `wait` looks at origin once in this many minutes.


class Away(TaskCase):
    def setUp(self):
        super().setUp()
        for name in ("CLAUDE_CODE_REMOTE", "CLAUDE_CODE_REMOTE_SESSION_ID", "CLAUDE_PROJECT_DIR"):
            self.env.pop(name, None)
        self.base = self.repo.parent
        self.origin = self.base / "origin.git"
        self.git("init", "-q", "--bare", "-b", "main", str(self.origin))
        self.git("remote", "add", "origin", str(self.origin))
        self.git("push", "-q", "origin", "main")
        self.write(".local/state/agent-harness/throwaway", "", self.base)

    # ---- the two machines

    def add(self, words="Fix the word in a.txt"):
        self.task("add", words)

    def hook(self, tool="Agent", given=None, call="c1", cloud=True, lines=(), more={}):
        notes = self.base / "notes.jsonl"
        notes.write_text("".join(json.dumps(line, separators=(",", ":")) + "\n" for line in lines))
        given = given or {"description": "d", "prompt": f"Do what this prints: cd {self.repo} && {AGENT} task start 1"}
        asked = {"session_id": "s", "cwd": str(self.repo), "tool_name": tool, "tool_input": given, "tool_use_id": call,
                 "permission_mode": "bypassPermissions", "transcript_path": str(notes), **more}
        env = {**self.env, **({"CLAUDE_CODE_REMOTE": "true"} if cloud else {})}
        done = subprocess.run([AGENT, "harness", "guard"], input=json.dumps(asked), env=env, cwd=self.repo, capture_output=True, text=True, timeout=30)
        self.assertNotIn("panic", done.stderr)
        answer = json.loads(done.stdout)["hookSpecificOutput"] if done.stdout.strip() else {}
        return done.returncode, answer, done.stderr

    def sent(self, call="c1"):
        """The BRANCH:KEY that the hook's rewritten call names, with `agent` written as the lead's line had it."""
        code, answer, err = self.hook(call=call)
        self.assertEqual(code, 0, err)
        given = answer["updatedInput"]
        self.assertEqual(given.get("isolation"), "remote", answer)
        line = re.escape(f"Do what this prints: {AGENT} task start 1 --from ") + r"(claude/agent-task-1-[0-9a-f]{8}(-t\d+)?:[0-9a-f]{32})"
        return re.fullmatch(line, given["prompt"])[1]

    def machine(self, name="two"):
        """Another computer with a fresh clone, as a cloud session has it: (its HOME, its checkout)."""
        home = self.base / name
        boot = Path("/proc/sys/kernel/random/boot_id").read_text().strip()
        self.write(f"cache/agent-harness-walls/{os.stat('/proc/self/ns/user').st_ino}", f"{boot} no\n", home)
        self.write(".local/state/agent-harness/problems.json", '{"told": {"walls": ""}}', home)
        self.write(".local/state/agent-harness/throwaway", "", home)
        self.git("clone", "-q", str(self.origin), str(home / "app"))
        return home, home / "app"

    def there(self, home, *command, cwd=None, code=0):
        env = {**self.env, "HOME": str(home), "XDG_CACHE_HOME": str(home / "cache"), "CLAUDE_CODE_REMOTE": "true"}
        run = subprocess.run(command, cwd=cwd or home / "app", env=env, capture_output=True, text=True)
        said = run.stdout + run.stderr
        self.assertEqual(run.returncode, code, f"{command}\n{said}")
        self.assertNotIn("Traceback", said)
        return said

    def work(self, home, branch, text="fixed\n", cwd=None, message="Fix it", before=lambda home: None, code=0):
        """Start, change a.txt, done: what a worker does."""
        said = self.there(home, AGENT, "task", "start", "1", "--from", branch, cwd=cwd)
        book = json.loads((home / "app/.git/agent/tasks.json").read_text())
        slot = next((home / "cache/agent-harness").glob("app*")) / str(book["tasks"][0]["slot"])
        (slot / "a.txt").write_text(text)
        key = re.search(r"agent task done (1(?:\.\d+)?)\b", said)[1]  # A later try has a number of its own.
        before(home)
        return said, self.there(home, AGENT, "task", "done", key, message, cwd=slot, code=code)

    def branches(self):
        return self.git("ls-remote", "origin", "refs/heads/claude/*")

    # ---- tests

    def test_the_whole_way(self):
        self.add()
        branch = self.sent()
        self.assertEqual(self.one()["state"], "running")
        home, clone = self.machine()
        said, done = self.work(home, branch, cwd=home)  # Run above the one clone.
        self.assertIn("Fix the word in a.txt", said)
        self.assertIn('send_message, session_id "@parent"', done)
        self.assertIn(f"{branch.split(':')[0]}-back", self.branches())
        self.assertEqual(self.git("log", "-1", "--format=%s", "main", cwd=clone).strip(), "first", "nothing lands there")
        self.task("show", "1")
        self.assertEqual(self.one()["state"], "running", "`show` does not look at origin")
        self.task()
        self.until(lambda: self.task() and self.one()["state"] == "judging")
        self.assertEqual((self.repo / "a.txt").read_text(), "fixed\n", "it landed here")
        self.verdict(1, "yes")
        self.task()
        self.assertEqual((self.one()["state"], self.branches().strip()), ("accepted", ""))

    def test_a_refused_push_leaves_it_here(self):
        self.add()
        self.write("hooks/pre-receive", "#!/bin/sh\necho no more branches\nexit 1\n", self.origin)
        (self.origin / "hooks/pre-receive").chmod(0o755)
        code, answer, err = self.hook()
        self.assertEqual(code, 0, err)
        self.assertNotIn("updatedInput", answer)
        self.assertIn("its worker runs on this machine", answer["additionalContext"])
        self.assertIn("push", answer["additionalContext"])
        self.assertEqual((self.one()["state"], self.one().get("tries", [])), ("open", []))

    def test_an_app_without_remote_gets_an_ordinary_helper(self):
        self.add()
        self.sent("c1")
        failed = {"type": "user", "message": {"role": "user", "content": [{"tool_use_id": "c1", "type": "tool_result", "content": "InputValidationError: isolation", "is_error": True}]}}
        code, answer, err = self.hook(call="c2", lines=[failed])
        self.assertEqual(code, 0, err)
        self.assertNotIn("updatedInput", answer)
        self.assertIn("this app started no cloud session", answer["additionalContext"])
        self.assertEqual((self.one()["state"], self.one().get("tries", [])), ("open", []))
        self.assertEqual(self.hook(call="c3"), (0, {}, ""), "remembered for this session")

    def test_a_task_that_has_its_worker_gets_no_second(self):
        self.add()
        self.sent("c1")
        started = {"type": "user", "message": {"role": "user", "content": [{"tool_use_id": "c1", "type": "tool_result", "content": STARTED}]}}
        code, _, err = self.hook(call="c2", lines=[started])
        self.assertEqual(code, 2)
        self.assertIn("session_AbC123", err)
        self.assertIn("session_AbC123", self.one()["away"]["url"])
        self.assertIn("another machine", self.task("start", "1", who="w9", code=1))
        screen = self.task()
        self.assertEqual(self.one()["state"], "running", "it is not taken for dead")
        self.assertNotIn("SILENT", screen)
        self.assertIn("on another machine", screen)
        self.assertIn("agent task wait", screen)
        self.assertLess(len(screen), 1850)
        self.assertIn("interrupt https://claude.ai/code/session_AbC123", self.task("drop", "1", "Not wanted"))
        self.assertEqual(self.one()["state"], "dropped")

    def test_a_private_file_keeps_it_here(self):
        (self.base / "shot.png").write_bytes(b"\x89PNG")
        self.add(f"Fix what {self.base}/shot.png shows in a.txt")
        code, answer, err = self.hook()
        self.assertEqual(code, 0, err)
        self.assertNotIn("updatedInput", answer)
        self.assertIn("file", answer["additionalContext"])
        self.assertEqual(self.branches().strip(), "")

    def test_nothing_changes_outside_a_cloud_session(self):
        self.add()
        before = self.book()
        self.assertEqual(self.hook(cloud=False), (0, {}, ""))
        (self.base / ".local/state/agent-harness/throwaway").unlink()
        self.assertEqual(self.hook(), (0, {}, ""))
        self.assertEqual((self.book(), self.branches()), (before, ""))

    def test_one_answer_with_the_model_and_the_machine(self):
        self.write(".t3/caches/claudeAgent.json", json.dumps({"models": [{"slug": "claude-opus-9-1"}, {"slug": "claude-sonnet-9-2"}]}, indent=2), self.base)
        self.add()
        code, answer, err = self.hook(given={"description": "d", "model": "opus", "prompt": f"Do what this prints: cd {self.repo} && {AGENT} task start 1"})
        self.assertEqual(code, 0, err)
        given = answer["updatedInput"]
        self.assertEqual((given["model"], given["isolation"]), ("sonnet", "remote"))

    def test_sent_back_and_handed_in_again(self):
        self.task("add", "Fix the word in a.txt", "--as", "feature")
        branch = self.sent("c1")
        home, _ = self.machine()
        self.work(home, branch, "half\n")
        self.task()
        self.assertEqual(self.one()["state"], "judging")
        self.verdict(1, "no", 'said: "Fix the word in a.txt" was missed: a.txt says half')
        self.assertEqual(self.one()["state"], "open")
        again = self.sent("c2")
        self.assertEqual(again.split(":")[0], f"{branch.split(':')[0]}-t2")
        self.assertNotEqual(again.split(":")[1], branch.split(":")[1], "a key for each sending")
        said, done = self.work(home, again)
        self.assertIn("says half", said)
        self.assertIn("handed in", done)
        self.task()
        self.assertEqual(self.one()["state"], "judging")
        self.verdict(1, "yes", who="k")
        self.until(lambda: self.task() and self.one()["state"] == "accepted")
        self.assertEqual((self.repo / "a.txt").read_text(), "fixed\n")

    def test_stuck_comes_back(self):
        self.add()
        branch = self.sent()
        home, _ = self.machine()
        self.there(home, AGENT, "task", "start", "1", "--from", branch)
        self.assertIn("handed in", self.there(home, AGENT, "task", "stuck", "1", "TOOL MISSING: a word list"))
        self.task()
        self.assertEqual(self.one()["state"], "open")
        self.assertIn("TOOL MISSING: a word list", json.dumps(self.one()["tries"]))

    def test_two_lists_with_the_same_number_on_one_origin(self):
        self.add()
        first = self.sent()
        _, other = self.machine("other")
        env = {**self.env, "HOME": str(other.parent), "XDG_CACHE_HOME": str(other.parent / "cache")}
        (other.parent / ".local/state/agent-harness/throwaway").write_text("")
        for words in (["init"], ["add", "Fix b.txt", "--as", "fix"], ["brief", "1", BRIEF]):
            subprocess.run([AGENT, "task", *words], cwd=other, env=env, check=True, capture_output=True)
        said = subprocess.run([AGENT, "__away", "send", "1", "c9"], cwd=other, env=env, capture_output=True, text=True).stdout
        self.assertTrue(said.startswith("sent claude/agent-task-1-"), said)
        self.assertNotIn(first.split(":")[0], said)

    def objects(self):
        """Every object of origin, unpacked."""
        return subprocess.run(["git", "cat-file", "--batch-all-objects", "--batch"], cwd=self.origin, capture_output=True, check=True).stdout

    def test_origin_can_read_nothing_but_the_work(self):
        self.add("Fix the ZEBRAWORDS in a.txt")
        self.task("always", "ZEBRAWISH in every answer")
        with (self.repo / ".agent.toml").open("a") as settings:
            settings.write("# ZEBRASETTING\n")
        branch = self.sent()
        key = branch.split(":")[1]
        home, clone = self.machine()
        picture = clone / ".git/agent/ZEBRANAME.png"  # A picture that a record names lies in the folder of the list.
        self.write("ZEBRAKEEP", "", clone / ".git/agent")
        picture.write_bytes(b"\x89PNG\r\n\x1a\n0000IHDR ZEBRAPIXELS IEND")
        said, _ = self.work(home, branch, message=f"ZEBRAREPORT, see {picture}")
        self.assertIn("ZEBRAWISH", said)
        everything = self.objects()
        names = "".join(self.git("ls-tree", "-r", "--name-only", line.split()[1], cwd=self.origin) for line in self.branches().splitlines())
        # The worker's `done` message is the message of the work's own commit, which is as public as the work.
        for secret in ("ZEBRAWORDS", "ZEBRAWISH", "ZEBRASETTING", "ZEBRAPIXELS", key):
            self.assertNotIn(secret.encode(), everything, secret)
        for secret in ("ZEBRA", ".png"):
            self.assertNotIn(secret, names)
        self.assertIn(".agent-task/record", names)
        screens = self.task() + self.task("show", "1")
        self.assertNotIn(key, screens)
        self.assertIn(b"ZEBRAPIXELS", b"".join(file.read_bytes() for file in (self.repo / ".git/agent/pictures").glob("1-away-*")))
        for file in [*(self.repo / ".git/agent").rglob("*"), *home.rglob("*")]:  # Only the two lists hold it.
            if file.is_file() and not file.is_symlink() and not file.name.startswith("tasks."):
                self.assertNotIn(key.encode(), file.read_bytes(), file)

    def test_a_wrong_key_opens_nothing(self):
        self.add()
        branch = self.sent()
        home, clone = self.machine()
        wrong = branch[:-1] + ("0" if branch[-1] != "0" else "1")
        for given in (wrong, branch[:-2], branch.split(":")[0]):
            said = self.there(home, AGENT, "task", "start", "1", "--from", given, code=1)
            self.assertIn("copy the line again exactly", said)
            self.assertEqual(len(said.strip().splitlines()), 1, said)
        self.assertFalse((clone / ".git/agent/tasks.json").exists())
        self.work(home, branch)

    def test_a_changed_record_is_not_taken(self):
        self.add()
        branch = self.sent()
        name = branch.split(":")[0]
        home, clone = self.machine()
        self.work(home, branch)
        self.there(home, "git", "fetch", "-q", "origin", f"{name}-back")
        record = bytearray(subprocess.run(["git", "show", "FETCH_HEAD:.agent-task/record"], cwd=clone, capture_output=True, check=True).stdout)
        record[-1] ^= 1
        (clone / "record").write_bytes(record)
        blob = self.there(home, "git", "hash-object", "-w", "record").strip()
        make = lambda lines: subprocess.run(["git", "mktree"], input=lines, cwd=clone, capture_output=True, text=True, check=True).stdout.strip()
        tree = make(f"040000 tree {make(f'100644 blob {blob}{chr(9)}record{chr(10)}')}\t.agent-task\n")
        made = self.there(home, "git", "commit-tree", tree, "-p", "FETCH_HEAD^", "-m", "x").strip()
        self.there(home, "git", "push", "-q", "origin", f"{made}:refs/heads/{name}-back-2")
        self.assertIn("does not open", self.task())
        self.assertEqual(self.one()["state"], "running")
        self.assertNotIn("was not taken", self.task(), "said once")

    def test_a_sealed_record_still_says_only_what_it_may(self):
        def spoil(home):
            file = home / "app/.git/agent/tasks.json"
            book = json.loads(file.read_text())
            book["tasks"][0]["only"] = "everything"
            file.write_text(json.dumps(book))

        self.add()
        branch = self.sent()
        home, _ = self.machine()
        self.work(home, branch, before=spoil)
        self.assertIn("more than a record may", self.task())
        self.assertEqual(self.one()["state"], "running")

    def test_a_push_that_fails_when_handing_back(self):
        self.add()
        branch = self.sent()
        home, _ = self.machine()
        hook = self.origin / "hooks/pre-receive"

        def refuse(home):
            self.write("hooks/pre-receive", "#!/bin/sh\nexit 1\n", self.origin)
            hook.chmod(0o755)

        _, done = self.work(home, branch, before=refuse, code=1)
        self.assertIn("Not handed back: the push failed", done)
        self.assertNotIn("-back", self.branches())
        hook.unlink()
        slot = next((home / "cache/agent-harness").glob("app*")) / "1"
        self.assertIn("handed in", self.there(home, AGENT, "task", "done", "1", "Fix it", cwd=slot))
        self.task()
        self.assertIn(self.one()["state"], ("queued", "building", "judging"))

    def test_a_lead_that_writes_its_own_start_is_refused(self):
        self.add()
        own = f"You are a worker. Run `{AGENT} task start 1` and do what it says."
        for given in ({"prompt": own}, {"prompt": own, "isolation": "remote"}, {"prompt": "Fix the word in a.txt", "isolation": "remote"}):
            code, answer, err = self.hook(given={"description": "d", **given})
            self.assertEqual((code, answer, len(err.strip().splitlines())), (2, {}, 1), f"{given}: {err}")
            self.assertIn("only the line", err)
        for given in ({"prompt": "Where is the word?", "subagent_type": "scout", "isolation": "remote"},
                      {"prompt": f"Do what this prints: cd {self.repo} && {AGENT} task judge", "isolation": "remote"}):
            self.assertEqual(self.hook(given={"description": "d", **given})[0], 0, given)
        self.assertEqual(self.one()["state"], "open")
        self.write(".local/state/agent-harness/no-remote-s", "", self.base)
        self.assertNotIn("only the line", self.hook(given={"description": "d", "prompt": own})[2], "where remote does not work, only the older rule speaks")

    def test_a_start_without_a_result_is_put_off_once(self):
        self.add()
        self.sent("c1")
        code, _, err = self.hook(call="c2")
        self.assertEqual(code, 2)
        self.assertIn("is being started", err)
        self.assertEqual(self.one()["state"], "running")
        code, answer, err = self.hook(call="c3")
        self.assertEqual(code, 0, err)
        self.assertNotIn("updatedInput", answer)
        self.assertIn("runs on this machine", answer["additionalContext"])
        self.assertEqual(self.one()["state"], "open")

    # ---- `agent task wait`

    def waiting(self):
        run = subprocess.Popen([AGENT, "task", "wait"], cwd=self.repo, env={**self.env, **MINUTE, "GIT_TRACE": str(self.base / "trace")}, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        self.addCleanup(run.stdout.close)
        self.addCleanup(run.wait)
        self.addCleanup(run.kill)
        return run

    def looked_again(self, run):
        """Two more looks at origin, so one whole round began after this call, and `wait` goes on."""
        trace = self.base / "trace"
        count = lambda: trace.read_text().count("built-in: git ls-remote") if trace.exists() else 0
        before = count()
        self.until(lambda: run.poll() is not None or count() >= before + 2)
        self.assertIsNone(run.poll())

    def test_wait_ends_when_it_comes_back(self):
        self.add()
        branch = self.sent()
        first = self.waiting()
        self.looked_again(first)  # Nothing came.
        self.assertIn("already waits", self.task("wait"))
        self.task("add", "Fix b.txt")  # A change that asks nothing of the lead does not end it either.
        self.looked_again(first)
        home, _ = self.machine()
        self.work(home, branch)
        said, _ = first.communicate(timeout=60)
        self.assertIn("Now run: agent task", said)

    def test_wait_ends_on_a_question_that_came_back(self):
        self.add()
        branch = self.sent()
        first = self.waiting()
        self.looked_again(first)
        home, _ = self.machine()
        self.there(home, AGENT, "task", "start", "1", "--from", branch)
        self.there(home, AGENT, "task", "ask", "1", "Oak or pine?")
        said, _ = first.communicate(timeout=60)
        self.assertIn("Now run: agent task", said)
        self.assertEqual(self.one()["state"], "asking")
        self.assertIn("Oak or pine?", self.task())

    def test_the_leads_wait_runs_in_the_background_as_long_as_it_may(self):
        self.add()
        for command in ("agent task wait", f"cd {self.repo} && agent task wait", 'export PATH="$HOME/.local/bin:$PATH"; agent task wait'):
            for cloud in (True, False):
                code, answer, err = self.hook("Bash", {"command": command, "timeout": 1000}, cloud=cloud)
                given = answer.get("updatedInput", {})
                self.assertEqual((code, given.get("run_in_background"), given.get("timeout")), (0, True, 7200000), f"{command}: {answer} {err}")
        for command in ("agent task wait 1", "agent task wait && echo done"):
            _, answer, _ = self.hook("Bash", {"command": command})
            self.assertNotIn("run_in_background", answer.get("updatedInput", {}), command)

    def test_a_hand_in_in_the_background_runs_as_long_as_it_may(self):
        self.add()
        shape = f"cd {self.repo} && R=some/folder && agent task done 1.5 \"$(<FILE)\" $R/a.rs $R/b.rs --others > LOG 2>&1; echo done $?"
        calls = (shape, "agent task proof 1", f"'{AGENT}' task done 1 words; echo $?", '"$HOME/.local/bin/agent" task proof 1 "make shot" 2>&1',
                 "PATH=/x:$PATH nice -n 19 agent task done 1", 'export A=1\nif true; then agent task done 1; fi')
        for command in calls:
            for more in ({}, {"timeout": 60000}):
                given = {"command": command, "run_in_background": True, **more}
                for who in ({}, {"agent_id": "a1"}):
                    code, answer, err = self.hook("Bash", given, cloud=False, more=who)
                    new = answer.get("updatedInput", {})
                    self.assertEqual((code, new.get("run_in_background"), new.get("timeout")), (0, True, 7200000), f"{command}: {answer} {err}")
        unchanged = [(command, {}) for command in calls[:2]]  # In the foreground.
        unchanged += [("agent task done 1", {"run_in_background": False, "timeout": 1000})]
        unchanged += [("agent task done 1", {"run_in_background": True, "timeout": 9000000})]
        unchanged += [(command, {"run_in_background": True}) for command in (
            "echo 'agent task done 1'", 'git commit -m "x; agent task proof 1"', "echo agent task done 1", "agent task show 1",
            "agent task wait 1", "make build", "cat <<'EOF' > n\nagent task done 1\nEOF")]
        for command, more in unchanged:
            _, answer, err = self.hook("Bash", {"command": command, **more}, more={"agent_id": "a1"})
            new = answer.get("updatedInput", {})
            self.assertEqual((new.get("run_in_background"), new.get("timeout")), (more.get("run_in_background"), more.get("timeout")), f"{command}: {answer} {err}")

    def test_init_takes_main_from_origin(self):
        _, clone = self.machine()
        self.git("push", "-q", "origin", "main:other")
        self.there(clone.parent, "git", "fetch", "-q", "origin")
        self.there(clone.parent, AGENT, "task", "init", "--main", "other")
        self.assertEqual(self.there(clone.parent, "git", "rev-parse", "other"), self.there(clone.parent, "git", "rev-parse", "origin/other"))


if __name__ == "__main__":
    unittest.main()
