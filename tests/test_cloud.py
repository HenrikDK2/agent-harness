"""A cloud machine: a clone that nobody set up, helpers that the app starts itself, and a PATH without `agent`."""

import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parent.parent
AGENT = str(ROOT / "bin/agent")
RULES = (ROOT / "AGENTS.md").read_text()


class Cloud(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.home = Path(self.tmp.name).resolve()
        git = {f"GIT_{who}_{what}": "t@t" for who in ("AUTHOR", "COMMITTER") for what in ("NAME", "EMAIL")}
        outside = ("T3CODE", "CLAUDE", "CODEX", "XDG_CONFIG")
        self.env = {**{name: value for name, value in os.environ.items() if not name.startswith(outside)}, **git, "HOME": str(self.home),
                    "XDG_RUNTIME_DIR": "", "XDG_CACHE_HOME": str(self.home / "cache"), "CODEX_HOME": str(self.home / ".codex")}

    def run_in(self, folder, *command, **env):
        done = subprocess.run(command, cwd=folder, env={**self.env, **env}, capture_output=True, text=True, timeout=90)
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
        return done.stdout

    def project(self, name="app", settings='check = "true"\nworkers = 8\n'):
        """A clone as a cloud has it: what is committed and no list of tasks."""
        folder = self.home / name
        (folder / "sub").mkdir(parents=True)
        (folder / "sub/a.py").write_text("")
        if settings:
            (folder / ".agent.toml").write_text(settings)
        for command in (("init", "-qb", "main"), ("add", "."), ("commit", "-qm", "first")):
            self.run_in(folder, "git", *command)
        return folder

    def guard(self, folder, said):
        """Why the call is refused, or nothing."""
        run = subprocess.run([AGENT, "harness", "guard"], cwd=folder, env=self.env, input=json.dumps(said), capture_output=True, text=True, timeout=60)
        self.assertNotIn("panicked", run.stderr)
        if "toolCall" in said:
            self.assertEqual(run.returncode, 0, run.stderr)
            answer = json.loads(run.stdout or "{}")
            return answer.get("reason", "") if answer.get("decision") == "deny" else ""
        self.assertIn(run.returncode, (0, 2), run.stderr)
        return run.stderr if run.returncode == 2 else ""

    def claude(self, folder, tool="Agent", **given):
        return self.guard(folder, {"session_id": "s", "tool_name": tool, "tool_input": given, "cwd": str(folder)})

    def codex(self, folder, **given):
        return self.guard(folder, {"session_id": "s", "turn_id": "t", "tool_name": "spawn_agent", "tool_input": given, "cwd": str(folder)})

    def antigravity(self, folder, *entries, **args):
        args = args or {"Subagents": [{"TypeName": "self", "Role": "r", **entry} for entry in entries]}
        return self.guard(folder, {"toolCall": {"name": "invoke_subagent", "args": args}, "rootConversationId": "r", "conversationId": "r", "cwd": str(folder)})

    def every_app(self, folder, prompt):
        return [self.claude(folder, prompt=prompt), self.claude(folder, "Task", prompt=prompt), self.codex(folder, message=prompt),
                self.codex(folder, items=[{"type": "text", "text": prompt}]), self.antigravity(folder, {"Prompt": prompt})]

    def refused(self, *answers):
        for answer in answers:
            self.assertIn("`agent task`", answer)
            self.assertEqual(len(answer.strip().splitlines()), 1, answer)

    def test_a_fresh_clone_starts_no_helper_that_is_not_sent_to_agent_task(self):
        app = self.project()
        self.assertFalse((app / ".git/agent").exists())
        for folder in (app, app / "sub"):
            self.refused(*self.every_app(folder, "Review the change and say what is wrong."))
        # One of several is enough.
        self.refused(self.antigravity(app, {"Prompt": "Do what this prints: agent task judge"}, {"Prompt": "Fix the door."}))
        self.assertEqual(self.every_app(app, f"Do what this prints: cd {app} && agent task start 1"), [""] * 5)
        self.assertEqual(self.every_app(app, f"Do what this prints: cd {app} && /home/x/.local/bin/agent task judge"), [""] * 5)

    def test_helpers_that_only_look_something_up_pass(self):
        app = self.project()
        for kind in ("Explore", "Plan", "claude-code-guide", "web-fetch"):
            self.assertEqual(self.claude(app, prompt="Where is the door?", subagent_type=kind), "", kind)
        self.assertEqual(self.codex(app, message="Where is the door?", agent_type="explorer"), "")
        self.assertEqual(self.antigravity(app, {"Prompt": "Where is the door?", "TypeName": "research"}), "")
        self.refused(self.claude(app, prompt="Fix the door.", subagent_type="general-purpose"),
                     self.codex(app, message="Fix the door.", agent_type="worker"),
                     self.antigravity(app, {"Prompt": "Where?", "TypeName": "research"}, {"Prompt": "Fix the door."}))

    def test_a_call_in_a_form_nobody_knows_passes(self):
        app = self.project()
        self.assertEqual(self.claude(app, description="x"), "")
        self.assertEqual(self.claude(app, prompt=["x y"]), "")
        # Codex's newer form hands the hook what only its server can read.
        self.assertEqual(self.codex(app, task_name="door", message="gAAAAABnZ3Vlc3MtdGhpcy1pcy1ub3QtdGV4dA=="), "")
        self.assertEqual(self.codex(app, items=[{"type": "image"}]), "")
        self.assertEqual(self.antigravity(app, Subagents='[{"Prompt": "a b"}]'), "")
        self.assertEqual(self.antigravity(app, {"Task": "a b"}), "")
        self.assertEqual(self.antigravity(app, Other="a b"), "")

    def test_a_project_without_agent_toml_starts_what_it_likes(self):
        self.assertEqual(self.every_app(self.project(settings=""), "Fix the door."), [""] * 5)
        self.assertEqual(self.every_app(self.home, "Fix the door."), [""] * 5)

    def test_edits_in_a_fresh_clone_are_as_before(self):
        app = self.project()
        self.assertEqual(self.claude(app, "Edit", file_path=str(app / "sub/a.py")), "")

    def test_what_agent_task_says_to_start_passes_and_a_workers_copy_is_as_before(self):
        app = self.project()

        def task(*args):
            return self.run_in(app, AGENT, "task", *args, CLAUDE_CODE_SESSION_ID="lead")
        task("init")
        task("add", "Fix the door", "--as", "small")
        said = task()
        lines = re.findall(r"Do what this prints: (cd .*)", said)
        self.assertTrue(lines, said)
        for line in [*lines, f"cd {app} && agent task judge"]:
            self.assertEqual(self.every_app(app, f"Do what this prints: {line}"), [""] * 5, line)
        lead = re.search(r"let a lead split it.*", said)[0]
        self.assertIn("agent task add", lead)
        self.assertEqual(self.every_app(app, lead), [""] * 5)
        self.refused(*self.every_app(app, "Fix the door."))
        out = task("start", "1")
        copy = next(Path(line.split()[-1]) for line in out.splitlines() if "/agent-harness/" in line and Path(line.split()[-1]).is_dir())
        self.assertEqual(self.every_app(copy, "Fix the door."), [""] * 5)

    def test_hooks_name_the_whole_path_where_agent_is_not_on_path(self):
        (self.home / ".codex").mkdir()
        bare = {"type": "command", "command": "agent harness guard", "timeout": 10}
        (self.home / ".codex/hooks.json").write_text(json.dumps({"hooks": {"PreToolUse": [{"hooks": [bare]}, {"hooks": [{**bare, "command": "mine"}]}]}}))
        path = os.pathsep.join(each for each in os.environ["PATH"].split(os.pathsep) if not (Path(each) / "agent").exists())
        lines = lambda file: [hook["command"] for group in json.loads((self.home / file).read_text())["hooks"]["PreToolUse"] for hook in group["hooks"]]
        gemini = lambda: json.loads((self.home / ".gemini/config/hooks.json").read_text())["agent-harness"]["PreToolUse"][0]["hooks"][0]["command"]
        rules = (".claude/CLAUDE.md", ".gemini/GEMINI.md", ".codex/AGENTS.md")
        # On PATH, `here` changes Claude's line alone, so what Codex was asked to trust stays.
        self.run_in(self.home, AGENT, "harness", "hooks", "here", PATH=os.pathsep.join([str(ROOT / "bin"), path]))
        self.assertEqual((lines(".codex/hooks.json"), gemini()), (["agent harness guard", "mine"], "agent harness guard"))
        for file in rules:
            self.assertNotIn(AGENT, (self.home / file).read_text(), file)
        for _ in range(2):
            self.run_in(self.home, AGENT, "harness", "hooks", "here", PATH=path)
        line = f"{AGENT} harness guard"
        self.assertEqual((lines(".claude/settings.json"), lines(".codex/hooks.json"), gemini()), ([line], [line, "mine"], line))
        for file in rules:
            named = [each for each in (self.home / file).read_text().splitlines() if AGENT in each]
            self.assertEqual(len(named), 1, file)
            self.assertIn(RULES.strip(), (self.home / file).read_text(), file)


if __name__ == "__main__":
    unittest.main()
