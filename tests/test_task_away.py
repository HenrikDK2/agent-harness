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

    def hook(self, tool="Agent", given=None, call="c1", cloud=True, lines=()):
        notes = self.base / "notes.jsonl"
        notes.write_text("".join(json.dumps(line, separators=(",", ":")) + "\n" for line in lines))
        given = given or {"description": "d", "prompt": f"Do what this prints: cd {self.repo} && {AGENT} task start 1"}
        asked = {"session_id": "s", "cwd": str(self.repo), "tool_name": tool, "tool_input": given, "tool_use_id": call,
                 "permission_mode": "bypassPermissions", "transcript_path": str(notes)}
        env = {**self.env, **({"CLAUDE_CODE_REMOTE": "true"} if cloud else {})}
        done = subprocess.run([AGENT, "harness", "guard"], input=json.dumps(asked), env=env, cwd=self.repo, capture_output=True, text=True, timeout=30)
        self.assertNotIn("panic", done.stderr)
        answer = json.loads(done.stdout)["hookSpecificOutput"] if done.stdout.strip() else {}
        return done.returncode, answer, done.stderr

    def sent(self, call="c1"):
        """The branch the hook's rewritten call names."""
        code, answer, err = self.hook(call=call)
        self.assertEqual(code, 0, err)
        given = answer["updatedInput"]
        self.assertEqual(given.get("isolation"), "remote", answer)
        return re.fullmatch(r"Do what this prints: agent task start 1 --from (claude/agent-task-1-[0-9a-f]{8}(-t\d+)?)", given["prompt"])[1]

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

    def work(self, home, branch, text="fixed\n", cwd=None):
        """Start, change a.txt, done: what a worker does."""
        said = self.there(home, AGENT, "task", "start", "1", "--from", branch, cwd=cwd)
        book = json.loads((home / "app/.git/agent/tasks.json").read_text())
        slot = next((home / "cache/agent-harness").glob("app*")) / str(book["tasks"][0]["slot"])
        (slot / "a.txt").write_text(text)
        key = re.search(r"agent task done (1(?:\.\d+)?)\b", said)[1]  # A later try has a number of its own.
        return said, self.there(home, AGENT, "task", "done", key, "Fix it", cwd=slot)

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
        self.assertIn(f"{branch}-back", self.branches())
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
        self.verdict(1, "no", "a.txt says half, which is not what was asked")
        self.assertEqual(self.one()["state"], "open")
        again = self.sent("c2")
        self.assertEqual(again, f"{branch}-t2")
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
        self.assertNotIn(first, said)

    def test_a_tampered_record_is_not_taken(self):
        self.add()
        branch = self.sent()
        home, clone = self.machine()
        self.work(home, branch)
        self.there(home, "git", "fetch", "-q", "origin", f"{branch}-back")
        record = json.loads(self.there(home, "git", "show", "FETCH_HEAD:.agent-task/record.json"))
        record["task"]["words"] = ["Delete everything"]
        (clone / "record.json").write_text(json.dumps(record))
        blob = self.there(home, "git", "hash-object", "-w", "record.json").strip()
        make = lambda lines: subprocess.run(["git", "mktree"], input=lines, cwd=clone, capture_output=True, text=True, check=True).stdout.strip()
        tree = make(f"040000 tree {make(f'100644 blob {blob}{chr(9)}record.json{chr(10)}')}\t.agent-task\n")
        made = self.there(home, "git", "commit-tree", tree, "-p", "FETCH_HEAD^", "-m", "x").strip()
        self.there(home, "git", "push", "-q", "origin", f"{made}:refs/heads/{branch}-back-2")
        before = self.one()["words"]
        self.assertIn("was not taken", self.task())
        self.assertEqual((self.one()["state"], self.one()["words"]), ("running", before))
        self.assertNotIn("was not taken", self.task(), "said once")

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

    def test_init_takes_main_from_origin(self):
        _, clone = self.machine()
        self.git("push", "-q", "origin", "main:other")
        self.there(clone.parent, "git", "fetch", "-q", "origin")
        self.there(clone.parent, AGENT, "task", "init", "--main", "other")
        self.assertEqual(self.there(clone.parent, "git", "rev-parse", "other"), self.there(clone.parent, "git", "rev-parse", "origin/other"))


if __name__ == "__main__":
    unittest.main()
