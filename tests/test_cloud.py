"""A cloud machine: a clone that nobody set up, helpers that the app starts itself, and a PATH without `agent`."""

import json
import os
from pathlib import Path
import re
import shutil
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
        self.assertEqual(self.codex(app, task_name="door", message="gAAAAA" + "BnZ3Vlc3Mt" * 10 + "=="), "")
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

    def test_a_helper_is_sent_only_by_the_words_of_their_own(self):
        app = self.project()
        for prompt in ("Review subagent tasks.", "Fix the agent tasks list.", "Read my-agent task.", "Refactor.", "修复门。请检查。", "The subagent' task.", "'/a b/agent' tasks"):
            self.refused(*self.every_app(app, prompt))
        for prompt in ("`agent task`", "Run agent task.", "先运行agent task。", "'/home/Pat Smith/.local/bin/agent' task judge", '"/a b/agent" task'):
            self.assertEqual(self.every_app(app, prompt), [""] * 5, prompt)
        # A long single word of base64 is what Codex's server seals, in whatever form: it cannot be read, so it passes.
        self.assertEqual(self.codex(app, message="gAAAAA" + "Bn3_-x" * 20 + "=="), "")
        self.assertEqual(self.codex(app, message="eyJhbGciOiJkaXIifQ." + "Qm9+/3_-x" * 12 + ".dGFn"), "")
        for message in ("gAAAAABshort", "Refactor " * 30, "修复门。" * 40):
            self.refused(self.codex(app, message=message))

    def hooks(self, program, *words, path=None):
        path = os.pathsep.join(each for each in os.environ["PATH"].split(os.pathsep) if not (Path(each) / "agent").exists()) if path is None else path
        return self.run_in(self.home, str(program), "harness", "hooks", *words, PATH=path)

    def installed(self, folder):
        program = self.home / folder / "agent"
        program.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy(AGENT, program)
        return program

    def commands(self, file):
        said = json.loads((self.home / file).read_text())
        events = said["agent-harness"] if "agent-harness" in said else said["hooks"]
        return [hook["command"] for group in events["PreToolUse"] for hook in group["hooks"]]

    def test_a_path_with_blanks_is_written_as_a_shell_reads_it(self):
        (self.home / ".codex").mkdir()
        program = self.installed("o'brien and co/bin")
        self.hooks(program, "here")
        for file in (".claude/settings.json", ".codex/hooks.json", ".gemini/config/hooks.json"):
            line, = self.commands(file)
            done = subprocess.run(["sh", "-c", line], input="{}", env=self.env, capture_output=True, text=True, timeout=60)
            self.assertEqual(done.returncode, 0, f"{line}: {done.stderr}")
        word = re.findall(r"write `(.+)` for", (self.home / ".claude/CLAUDE.md").read_text())[0]
        self.assertIn("usage", self.run_in(self.home, "sh", "-c", f"{word} help"))
        was = (self.home / ".claude/settings.json").read_text()
        self.hooks(program, "here")
        self.assertEqual((self.home / ".claude/settings.json").read_text(), was)

    def test_codex_gets_a_guard_that_works_and_loses_no_hook(self):
        (self.home / ".codex").mkdir()
        file = self.home / ".codex/hooks.json"
        old, new = self.installed("old"), self.installed("new")
        hook = lambda command: {"type": "command", "command": command, "timeout": 10}
        theirs = ["mine", "wrap /x/agent harness guard", "/x/agent harness guard --mine", "cd /x; /x/agent harness guard"]
        gone, bare, right = "/gone/agent harness guard", "agent harness guard", f"{new} harness guard"

        def after(*groups, words=("here",), path=None):
            """Each group: its matcher or None, and its lines. What the list is after one run, in the same form."""
            start = [{"matcher": "compact", "hooks": [hook(right if words else bare)]}]  # There already, so only the other list is in question.
            file.write_text(json.dumps({"hooks": {"PreToolUse": [{**({} if matcher is None else {"matcher": matcher}), "hooks": [*map(hook, lines)]} for matcher, *lines in groups], "SessionStart": start}}))
            was = file.read_text()
            self.hooks(new, *words, path=path)
            now = [(group.get("matcher"), *(each["command"] for each in group["hooks"])) for group in json.loads(file.read_text())["hooks"]["PreToolUse"]]
            if now == list(groups):
                self.assertEqual(file.read_text(), was)
            return now

        # One that works: nothing changes, whatever else of ours there is.
        for held in ([(None, gone, *theirs), (None, right), (None, bare)], [(".*", right)], [("Bash", gone), ("", right)]):
            self.assertEqual(after(*held), held)
        # None works: the right line takes the place of the first of ours, and all else stays where it is.
        self.assertEqual(after((None, *theirs), (None, gone, f"{old} harness guard"), (None, bare)), [(None, *theirs), (None, right, f"{old} harness guard"), (None, bare)])
        self.assertEqual(after((None, *theirs)), [(None, *theirs), (None, right)])
        # One for some tools only is not enough, and is left as it is.
        for held in (right, gone):
            self.assertEqual(after(("Bash", held)), [("Bash", held), (None, right)])
        # On PATH the bare line works.
        on_path = os.pathsep.join([str(new.parent), os.environ["PATH"]])
        self.assertEqual(after((None, gone), (None, bare), words=(), path=on_path), [(None, gone), (None, bare)])
        self.assertEqual(after((None, gone), words=(), path=on_path), [(None, bare)])
        # A relative entry is no PATH: it holds in one folder only.
        file.write_text(json.dumps({"hooks": {"PreToolUse": [{"hooks": [hook(bare)]}]}}))
        self.run_in(new.parent, str(new), "harness", "hooks", "here", PATH=".")
        self.assertEqual(self.commands(".codex/hooks.json"), [right])

    def test_one_setup_of_an_empty_home_guards_all_three_apps(self):
        del self.env["CODEX_HOME"]
        program = self.installed("bin")
        self.hooks(program, "here")
        for file in (".claude/settings.json", ".codex/hooks.json", ".gemini/config/hooks.json"):
            self.assertEqual(self.commands(file), [f"{program} harness guard"], file)

    def test_claudes_file_is_left_alone_where_all_is_there(self):
        file = self.home / ".claude/settings.json"
        file.parent.mkdir()
        self.hooks(AGENT)
        said = json.loads(file.read_text())
        said["hooks"]["PreToolUse"].append({"hooks": [{"type": "command", "command": "mine"}]})
        file.write_text(json.dumps(said))  # As somebody else writes it, not as we do.
        was = file.read_text()
        self.hooks(AGENT)
        self.assertEqual(file.read_text(), was)

    def test_claude_keeps_what_the_user_put_beside_our_hook(self):
        file = self.home / ".claude/settings.json"
        file.parent.mkdir()
        hook = lambda command: {"type": "command", "command": command, "timeout": 10}
        group = {"matcher": "Bash", "hooks": [hook("mine"), hook("agent harness guard"), hook("'/a b/agent' harness guard"), hook("also mine")]}
        file.write_text(json.dumps({"hooks": {"PreToolUse": [group]}}))
        for _ in range(2):
            self.hooks(AGENT)
        groups = json.loads(file.read_text())["hooks"]["PreToolUse"]
        self.assertEqual(groups, [{"matcher": "Bash", "hooks": [hook("mine"), hook("also mine")]}, {"hooks": [hook("agent harness guard")]}])


if __name__ == "__main__":
    unittest.main()
