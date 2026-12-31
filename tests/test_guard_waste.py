"""Optimized builds and all tests at once: refused where agents work side by side. The build tools are stand-ins that only wait."""

import json
from pathlib import Path
import shutil
import subprocess
import time

from task_case import AGENT, TaskCase


class Waste(TaskCase):
    def setUp(self):
        super().setUp()
        self.env = {name: value for name, value in self.env.items() if not name.startswith(("AGENT_", "CLAUDE", "CODEX", "T3CODE"))}
        tools = Path(self.tmp.name) / "tools"
        # The quick build of a project whose dependencies are optimized: the compiler gets the flags, not the build tool.
        for name, does in {"cargo": '[ "$1 $2" = "build --quiet" ] && rustc -C opt-level=3\nsleep 3\n', "rustc": "sleep 3\n"}.items():
            self.write(name, f"#!/bin/sh\n{does}", tools)
            (tools / name).chmod(0o755)
        self.env["PATH"] = f"{tools}:{self.env['PATH']}"

    def walled(self):
        for note in Path(self.env["XDG_CACHE_HOME"]).glob("agent-harness-walls/*"):
            note.unlink()

    def hook(self, command, cwd, who="w1"):
        given = {"tool_name": "Bash", "tool_input": {"command": command}, "session_id": who, "cwd": str(cwd), "permission_mode": "bypassPermissions"}
        env = {**self.env, "T3CODE_THREAD_ID": who}
        return subprocess.run([AGENT, "harness", "guard"], input=json.dumps(given), env=env, cwd=cwd, capture_output=True, text=True, timeout=30)

    def as_app(self, command, cwd):
        said = self.hook(command, cwd)
        self.assertEqual(said.returncode, 0, said.stderr)
        added = json.loads(said.stdout)["hookSpecificOutput"]["updatedInput"]["command"]
        return subprocess.run(["bash", "-c", added], env={**self.env, "T3CODE_THREAD_ID": "w1"}, cwd=cwd, capture_output=True, text=True, timeout=30)

    def checked(self, seconds):
        self.book(lambda book: book["events"].append({"kind": "check", "code": 0, "seconds": seconds, "at": int(time.time())}))

    def test_in_a_workers_copy(self):
        self.task("add", "Fix it")
        slot = self.begin()
        self.write("build.sh", "cargo build --release\n", slot)
        self.walled()
        self.checked(200)
        self.checked(200)
        for command, why in {"cargo build --release": "optimized build", "sh build.sh": "optimized build", "cargo test": "runs all tests"}.items():
            done = self.as_app(command, slot)
            self.assertEqual(done.returncode, 2, f"{command}\n{done.stderr}")
            self.assertIn(why, done.stderr, command)
        for command in ("cargo build --quiet", "cargo test one_name"):
            done = self.as_app(command, slot)
            self.assertEqual((done.returncode, done.stderr), (0, ""), command)

    def test_all_tests_that_take_seconds_pass(self):
        self.task("add", "Fix it")
        slot = self.begin()
        self.walled()
        self.checked(5)
        done = self.as_app("cargo test", slot)
        self.assertEqual((done.returncode, done.stderr), (0, ""))

    def test_a_proof_is_stopped_and_the_check_is_not(self):
        self.write("check.sh", "cargo build --release\n")
        self.git("commit", "-qam", "optimized check")
        self.task("add", "Fix it", "--proof", "cargo run --release")
        slot = self.begin()
        self.write("a.txt", "fixed\n", slot)
        self.assertIn("makes an optimized build", self.task("done", "1", "Fix it", cwd=slot, who="w1", code=None))
        self.assertEqual([each for each in self.book()["events"] if each["kind"] == "proof"], [])  # A stopped proof is not a slow one.
        repair = self.one(2)  # The check ran to its end, and the lead has a step: repair it.
        self.assertIn("optimized build", json.dumps(repair))
        self.assertEqual([each["code"] for each in self.book()["events"] if each["kind"] == "check"], [0])

    # ---- a project that is not under agent task

    def plain_copy(self):
        shutil.rmtree(self.repo / ".git/agent")
        copy = Path(self.tmp.name) / "copy"
        self.git("worktree", "add", "-q", "-b", "other", str(copy))
        return copy

    def test_without_agent_task(self):
        copy = self.plain_copy()
        for command, cwd, code in (("cargo build --release", copy, 2), (f"cd {copy} && cargo build -r", self.repo, 2), ("cargo build --release", self.repo, 0),
                                   ("cargo build", copy, 0), ("cargo test one_name", copy, 0)):
            said = self.hook(command, cwd)
            self.assertEqual(said.returncode, code, f"{command} in {cwd}: {said.stderr}")
        # One that runs until this test is over, however long the hook takes on a busy computer.
        self.write("tools/cargo", "#!/bin/sh\nread -r _\n", Path(self.tmp.name))
        running = subprocess.Popen(["cargo", "test"], cwd=self.repo, env=self.env, stdin=subprocess.PIPE)
        self.addCleanup(running.communicate)
        said = self.hook("cargo build", copy)
        self.assertEqual(said.returncode, 2, said.stdout)
        self.assertIn("put it under `agent task` first", said.stderr)
        self.assertEqual(self.hook("cargo build", self.repo).returncode, 0)  # The main checkout is never refused.
