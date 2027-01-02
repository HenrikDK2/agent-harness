"""How agents work, held by the guard and not by words in the rules: who looks things up, what is too costly to run, who starts
helpers, and what an agent hears after its conversation was shortened."""

import json
import os
from pathlib import Path
import subprocess
import time

from task_case import AGENT, TaskCase

SONNET, HAIKU, SOL = "claude-sonnet-9-2", "claude-haiku-9", "gpt-9.1-sol"
APPS = ("Claude", "Codex", "Google")


class Ways(TaskCase):
    def setUp(self):
        super().setUp()
        self.transcript = self.home / "said.jsonl"
        self.runs_on(SONNET)

    def runs_on(self, model, start=None):
        lines = [*([start] if start else []), {"type": "assistant", "message": {"model": model}}, {"type": "turn_context", "payload": {"model": model}}]
        self.transcript.write_text("".join(json.dumps(line, separators=(",", ":")) + "\n" for line in lines))

    def hook(self, hook, who="lead", cwd=None):
        """The guard's exit code and answer."""
        env = {**self.env, "T3CODE_THREAD_ID": who}
        run = subprocess.run([AGENT, "harness", "guard"], input=json.dumps(hook), env=env, cwd=cwd or self.repo, capture_output=True, text=True, timeout=30)
        self.assertNotIn("panicked", run.stderr)
        said = json.loads(run.stdout) if run.stdout.startswith("{") else {}
        return 2 if said.get("decision") == "deny" else run.returncode, said.get("reason") or run.stderr, said

    def guard(self, tool, given, app="Claude", who="lead", cwd=None, sub=None, later=True):
        """Why a call is refused, or nothing. A while after the call before, or side by side with it."""
        for note in (self.home / "cache").rglob("looks/*") if later else ():
            os.utime(note, (time.time() - 5,) * 2)
        cwd = str(cwd or self.repo)
        if app == "Google":
            hook = {"toolCall": {"name": tool, "args": {**given, "Cwd": cwd}}, "conversationId": sub or who, "rootConversationId": who, "cwd": cwd, "modelName": "gemini-9-neon"}
        else:
            hook = {"tool_name": tool, "tool_input": given, "session_id": who, "cwd": cwd, "transcript_path": str(self.transcript), "permission_mode": "bypassPermissions",
                    **({"turn_id": "t"} if app == "Codex" else {}), **({"agent_id": sub} if sub else {})}
        code, why, _ = self.hook(hook, who)
        return why if code == 2 else ""

    def bash(self, command, **more):
        return self.guard("Bash", {"command": command}, **more)

    def afresh(self):
        for note in (self.home / "cache").rglob("looks/*"):
            note.unlink()

    # ---- who looks things up

    def test_only_scouts_search_the_web(self):
        searches = [("Claude", "WebSearch", {"query": "q"}), ("Google", "search_web", {"query": "q"}), *(("Codex", name, {"search_query": [{"q": "a"}]}) for name in ("webrun", "web__run", "web.run"))]
        for app, tool, given in searches:
            for who in ("lead", "w1"):
                for _ in range(2):  # No second try gets through.
                    self.assertIn("only scouts search the web", self.guard(tool, given, app, who), (app, tool))
            self.assertEqual(self.guard(tool, given, app, sub="scout"), "", app)
            self.assertEqual(self.guard(tool, given, app, "thread:delegated-task:7"), "", app)
        self.assertEqual(self.guard("WebFetch", {"url": "https://a.b/c", "prompt": "p"}), "")  # A page that is known.
        self.assertEqual(self.guard("webrun", {"open": [{"ref_id": "https://a.b/c"}]}, "Codex"), "")
        self.runs_on(HAIKU)  # The small model is no dearer than a scout.
        self.assertEqual(self.guard("WebSearch", {"query": "q"}), "")
        self.runs_on(SOL, {"type": "session_meta", "payload": {"thread_source": "subagent"}})
        self.assertEqual(self.guard("webrun", {"search_query": [{"q": "a"}]}, "Codex"), "")

    def test_who_reads_many_files_is_told_of_scouts_ever_less_often(self):
        reads = {"Claude": lambda n: ("Read", {"file_path": f"/x/{n}"}), "Codex": lambda n: ("Bash", {"command": f"agent read /x/{n}:1-9"}), "Google": lambda n: ("read_file", {"Path": f"/x/{n}"})}
        for app, read in reads.items():
            self.afresh()
            told = [number for number in range(1, 20) if "scouts do it far cheaper" in self.guard(*read(number), app, later=False)]
            self.assertEqual(told, [6, 17], app)
        self.afresh()
        self.assertEqual(["far cheaper" in self.bash("agent find 'a|b' src") for _ in range(12)], [False] * 10 + [True, False])  # Rounds of looking around.
        for between in (("Edit", {"file_path": "/x/a", "old_string": "a", "new_string": "b"}), ("Agent", {"prompt": "Look", "subagent_type": "Explore", "model": "haiku"})):
            self.afresh()
            for number in range(10):
                self.assertNotIn("far cheaper", self.guard("Read", {"file_path": f"/x/{number}"}), between)
                if number == 4:
                    self.guard(*between)
        self.afresh()
        for _ in range(12):
            self.assertEqual(self.bash("sh check.sh && agent read out.log"), "")  # Work, not looking around.

    def test_who_has_to_read_it_is_left_alone(self):
        self.begun("Draw a circle")
        many = lambda who, **more: [why for number in range(14) if "far cheaper" in (why := self.guard("Read", {"file_path": f"/x/{number}"}, who=who, later=False, **more))]
        self.assertEqual((many("w1"), many("thread:delegated-task:7"), many("other", sub="a1")), ([], [], []))
        self.assertTrue(many("lead"))
        self.item(1, "a.txt", "round\n")
        self.task("review", "1", who="r1")
        self.assertEqual(many("r1"), [])

    # ---- what costs too much

    def checked(self, seconds):
        book = self.book()
        book["events"].append({"kind": "check", "code": 0, "seconds": seconds, "at": int(time.time())})
        (self.repo / ".git/agent/tasks.json").write_text(json.dumps(book))

    def test_no_costly_build_and_no_whole_check_in_a_copy(self):
        copy = self.begun("Draw a circle")
        optimized = ["cargo build --release", "cargo bench", "cmake -B out -DCMAKE_BUILD_TYPE=Release", "zig build -Doptimize=ReleaseFast", "dotnet build -c Release", f"cd {copy} && cargo run -r"]
        for command in optimized:
            self.assertIn("optimized build", self.bash(command, who="w1", cwd=self.repo if "cd " in command else copy), command)
            if "cd " not in command:
                self.assertEqual(self.bash(command), "", command)  # The lead, for a release.
                self.assertIn("optimized build", self.bash(command, sub="a1"), command)
        for command in ("sh check.sh", "sh check.sh a.txt", "cd . && nice sh check.sh a.txt | wc -l"):
            self.assertIn("whole check", self.bash(command, who="w1", cwd=copy), command)
        for command in ("cargo build", "cargo test one_name", "cargo test", "cargo check --release", "echo 'cargo build --release'", "sh other.sh"):
            self.assertEqual(self.bash(command, who="w1", cwd=copy), "", command)
        self.checked(200)
        for command in ("cargo test", "pytest -q", "go test ./..."):
            self.assertIn("runs all tests, which takes about 3 min", self.bash(command, who="w1", cwd=copy), command)
        self.assertEqual(self.bash("cargo test one_name", who="w1", cwd=copy), "")

    def test_without_agent_task_a_linked_copy_builds_quickly_and_alone(self):
        (self.repo / ".git/agent").rename(self.home / "away")
        copy = self.home / "copy"
        self.git("worktree", "add", "-q", "-b", "other", str(copy))
        for command, cwd, refused in (("cargo build --release", copy, True), (f"cd {copy} && cargo build -r", self.repo, True), ("cargo build --release", self.repo, False), ("cargo build", copy, False)):
            self.assertEqual(bool(self.bash(command, cwd=cwd)), refused, (command, cwd))
        self.write("tools/cargo", "#!/bin/sh\nread -r _\n", self.home)
        (self.home / "tools/cargo").chmod(0o755)
        running = subprocess.Popen([str(self.home / "tools/cargo"), "test"], cwd=self.repo, stdin=subprocess.PIPE)
        self.addCleanup(running.communicate)
        self.assertIn("put it under `agent task` first", self.bash("cargo build", cwd=copy))
        self.assertEqual(self.bash("cargo build"), "")

    # ---- who starts helpers

    def test_work_goes_through_agent_task_and_scouts_start_freely(self):
        starts = f"Do what this prints: cd {self.repo} && agent task start 1"
        for app, tool, shape in (("Claude", "Agent", lambda words, kind: {"prompt": words, "subagent_type": kind, "model": "sonnet"}),
                                 ("Codex", "spawn_agent", lambda words, kind: {"message": words, "agent_type": kind, "model": SOL, "fork_turns": "none"}),
                                 ("Google", "invoke_subagent", lambda words, kind: {"Subagents": [{"Prompt": words, "TypeName": kind}]})):
            self.assertIn("work goes through `agent task`", self.guard(tool, shape("Rewrite the editor", "worker"), app), app)
            self.assertNotIn("goes through", self.guard(tool, shape(starts, "worker"), app), app)
            self.assertNotIn("goes through", self.guard(tool, shape("Where is the editor?", "scout"), app), app)
        copy = self.begun("Draw a circle")
        self.assertNotIn("goes through", self.guard("Agent", {"prompt": "Look at this", "subagent_type": "general-purpose", "model": "sonnet"}, who="w1", cwd=copy))

    # ---- after the conversation was shortened

    def test_each_hears_again_who_it_is(self):
        copy = self.begun("Draw a circle")
        self.task("quick", "Mend the sign", who="q1")
        self.task(who="boss")
        def anew(who, source="compact", cwd=None):
            return self.hook({"hook_event_name": "SessionStart", "source": source, "session_id": who, "cwd": str(cwd or self.repo)}, who)[2].get("hookSpecificOutput", {}).get("additionalContext", "")
        for who, cwd in (("w1", self.repo), ("", copy)):
            said = anew(who, cwd=cwd)
            self.assertIn("You are the worker of bundle 1", said)
            self.assertIn(str(copy), said)
        self.assertIn("agent task done 2", anew("q1"))
        self.assertIn("You lead this project's tasks", anew("boss"))
        self.assertEqual([anew("someone"), *(anew("w1", source) for source in ("startup", "resume", "clear"))], [""] * 4)
        # Google's app writes a line, which the hook before its next call of the model finds. Codex's finds its own before a tool call.
        said = self.home / "google.jsonl"
        said.write_text('{"step_index":1,"type":"PLANNER_RESPONSE","content":"a \\"type\\":\\"CHECKPOINT\\" said"}\n')
        google = {"invocationNum": 3, "conversationId": "c", "cwd": str(self.repo), "transcriptPath": str(said)}
        self.assertNotIn("injectSteps", self.hook(google, "w1")[2])
        with said.open("a") as file:
            file.write('{"step_index":7,"source":"SYSTEM","type":"CHECKPOINT","status":"DONE","content":"Resuming"}\n')
        self.assertIn("worker of bundle 1", json.dumps(self.hook(google, "w1")[2]))
        self.assertNotIn("injectSteps", self.hook(google, "w1")[2])  # Once.
        codex = {"session_id": "s", "turn_id": "t", "cwd": str(self.repo), "tool_name": "Bash", "tool_input": {"command": "ls"}, "transcript_path": str(self.transcript), "permission_mode": "bypassPermissions"}
        self.assertNotIn("shortened", json.dumps(self.hook(codex, "w1")[2]))
        with self.transcript.open("a") as file:
            file.write(json.dumps({"timestamp": "2026-12-31T10:00:00.000Z", "type": "compacted", "payload": {"message": "", "replacement_history": ["x" * 300_000]}}, separators=(",", ":")) + "\n")
        self.assertNotIn("shortened", json.dumps(self.hook({**codex, "agent_id": "a", "agent_type": "scout"}, "w1")[2]))
        self.assertIn("worker of bundle 1", json.dumps(self.hook(codex, "w1")[2]))
        self.assertNotIn("shortened", json.dumps(self.hook(codex, "w1")[2]))
        self.item(1, "a.txt", "round\n")
        self.task("review", "1", who="r1")
        self.assertIn("agent task review 1", anew("r1"))
