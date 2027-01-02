"""The hooks in the apps: the guard that keeps agents inside their bounds, and no way to the user's screen."""

import json
import os
from pathlib import Path
import subprocess
import tempfile
import tomllib
import unittest

ROOT = Path(__file__).resolve().parent.parent
AGENT = str(ROOT / "bin/agent")
RULES = f"<!-- agent-harness:begin -->\n{(ROOT / 'AGENTS.md').read_text().strip()}\n<!-- agent-harness:end -->\n"
SKILLS = sorted(each.name for each in (ROOT / "skills").iterdir())
SKILL_FOLDERS = (".agents/skills", ".claude/skills", ".gemini/config/skills")
# What cloud-setup.sh wrote before the program did.
SETTINGS = {"skillListingMaxDescChars": 120, "disableClaudeAiConnectors": True, "enableArtifact": False, "enableWorkflows": False,
            "attribution": {"commit": "", "pr": ""}, "autoCompactWindow": 333000, "env": {"CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH": "2"}}
NO_SCREEN = '[ -z "$CLAUDE_ENV_FILE" ] || echo "unset DISPLAY WAYLAND_DISPLAY" >> "$CLAUDE_ENV_FILE"'


def hook(command):
    return {"type": "command", "command": command, "timeout": 10}


CLAUDE_HOOKS = {"PreToolUse": [{"hooks": [hook("agent harness guard")]}], "SessionStart": [{"hooks": [hook(NO_SCREEN), hook("agent harness guard")]}]}
GEMINI_HOOKS = {"agent-harness": {"PreToolUse": [{"matcher": ".*", "hooks": [hook("agent harness guard")]}], "PreInvocation": [hook("agent harness guard")]}}
CODEX_SETTINGS = {"model_auto_compact_token_limit": 300000, "model_context_window": 350000, "agents": {"max_depth": 2}, "tools": {"web_search": {"context_size": "low"}}}
# What the harness writes beside what a test names, the scout among it.
BESIDE = {".codex/hooks.json", ".codex/config.toml", ".codex/agents/scout.toml", ".claude/agents/scout.md", ".gemini/config/plugins/agent-harness/plugin.json", ".gemini/config/plugins/agent-harness/agents/scout.md"}


def text(settings):
    return json.dumps(settings, indent=2) + "\n"


class Hooks(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.home = Path(self.tmp.name)
        self.env = {**{name: value for name, value in os.environ.items() if name != "XDG_CONFIG_HOME"}, "HOME": str(self.home), "CODEX_HOME": str(self.home / ".codex")}

    def install(self):
        run = subprocess.run([AGENT, "harness", "hooks"], env=self.env, capture_output=True, text=True)
        self.assertEqual(run.returncode, 0, run.stdout + run.stderr)
        self.assertNotIn("Traceback", run.stderr)

    def lead(self):
        """A project whose manager is this thread."""
        folder = self.home / "app"
        folder.mkdir()
        git = {f"GIT_{who}_{what}": "t@t" for who in ("AUTHOR", "COMMITTER") for what in ("NAME", "EMAIL")}
        self.env = {**{name: value for name, value in self.env.items() if not name.startswith(("T3CODE", "CLAUDE", "CODEX_THREAD"))}, **git, "CLAUDE_CODE_SESSION_ID": "lead"}
        # No daemon and no notes of the user's session: the one that runs there may be of another build.
        self.env.update(XDG_RUNTIME_DIR="", XDG_CACHE_HOME=str(self.home / "cache"))
        (folder / ".agent.toml").write_text('check = "true"\nworkers = 2\n')

        def run(*command):
            done = subprocess.run(command, cwd=folder, env=self.env, capture_output=True, text=True)
            self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
            return done.stdout
        for command in (("git", "init", "-qb", "main"), ("git", "add", "."), ("git", "commit", "-qm", "first"), (AGENT, "task", "init"), (AGENT, "task")):
            run(*command)
        return lambda *args: run(AGENT, "task", *args)

    def test_nobody_edits_where_others_work(self):
        task = self.lead()
        app = self.home / "app"

        def guard(tool, session="w", **given):
            run = subprocess.run([AGENT, "harness", "guard"], env=self.env, cwd=app, capture_output=True, text=True,
                                 input=json.dumps({"tool_name": tool, "tool_input": given, "session_id": session, "cwd": str(app)}))
            self.assertNotIn("Traceback", run.stderr)
            return run.stderr if run.returncode == 2 else ""
        self.assertIn("the user's own checkout", guard("Write", "lead", file_path=str(app / "a.py")))
        self.assertIn("in your own copy", guard("Edit", file_path="a.py"))
        self.assertEqual(guard("Edit", file_path=str(self.home / "elsewhere.py")), "")
        # What git leaves out is nobody's work, what it tracks is, whatever the rules say.
        (app / ".gitignore").write_text("out/\n*.log\n!keep.log\n")
        (app / "held.log").write_text("")
        subprocess.run(["git", "add", "-f", "held.log"], cwd=app, env=self.env, check=True)
        for name in ("out/deep/a.py", "sub/a.log"):
            self.assertEqual(guard("Edit", file_path=name), "", name)
        for name in ("keep.log", "held.log", "out.py"):
            self.assertIn("in your own copy", guard("Edit", file_path=name), name)
        for command in ("git stash drop", "git stash clear"):
            self.assertIn("saved work", guard("Bash", command=command), command)
        task("add", "small x: Fix the door", "--new", "Doors")
        copy = Path(task("start", "1").split("cd ", 1)[1].split()[0])
        self.assertEqual(guard("Edit", file_path=str(copy / "a.py")), "")
        for command in ("stash", "stash pop", "stash drop"):
            self.assertIn("All workers share one", guard("Bash", command=f"git -C {copy} {command}"), command)

    def test_the_guard_decides_with_a_daemon_after_one_was_killed_and_with_none(self):
        env = {name: value for name, value in self.env.items() if name not in ("XDG_CACHE_HOME", "XDG_RUNTIME_DIR")}

        def guard(**more):
            said = json.dumps({"tool_name": "Bash", "tool_input": {"command": "cat x"}})
            run = subprocess.run([AGENT, "harness", "guard"], env={**env, **more}, input=said, capture_output=True, text=True, timeout=60)
            self.assertEqual((run.returncode, run.stdout), (2, ""), run.stderr)
            self.assertIn("agent read", run.stderr)
        guard(AGENT_ROOM="none")  # Nothing can be started from in there.
        guard()
        guard()
        subprocess.run(["pkill", "-KILL", "-f", f"__daemon {self.home}/"])
        guard()

    def there(self):
        """All in the home: a file's text, or where a link leads."""
        found = {}
        for path in sorted(self.home.rglob("*")):
            if path.is_symlink():
                found[str(path.relative_to(self.home))] = f"-> {os.readlink(path)}"
            elif path.is_file():
                found[str(path.relative_to(self.home))] = path.read_text()
        return found

    def test_an_empty_home_gets_all_that_the_apps_read(self):
        del self.env["CODEX_HOME"]
        harness = ".config/agent-harness"
        want = {
            f"{harness}/AGENTS.md": (ROOT / "AGENTS.md").read_text(),
            **{f"{harness}/skills/{name}/SKILL.md": (ROOT / "skills" / name / "SKILL.md").read_text() for name in SKILLS},
            **{f"{folder}/{name}": f"-> {self.home}/{harness}/skills/{name}" for folder in SKILL_FOLDERS for name in SKILLS},
            ".claude/settings.json": text({**SETTINGS, "hooks": CLAUDE_HOOKS}),
            ".claude/CLAUDE.md": RULES,
            ".gemini/GEMINI.md": RULES,
            ".gemini/config/hooks.json": text(GEMINI_HOOKS),
            ".codex/AGENTS.md": RULES,
        }
        # One run is enough: Codex has its hook from the first one, as a cloud machine sets up only once.
        self.install()
        first = self.there()
        self.assertEqual({name: first[name] for name in want}, want)
        self.assertEqual(set(first) - set(want), BESIDE)
        run = subprocess.run([AGENT, "harness", "doctor"], env=self.env, cwd=self.home, capture_output=True, text=True)
        self.assertIn("AGENTS.md:    ok", run.stdout, run.stderr)
        self.install()
        codex = self.there()
        codex.pop(".local/state/agent-harness/walls-worked", None)  # The doctor above may have found walls here, and keeps that.
        self.assertEqual({name: codex[name] for name in want}, want)
        self.assertEqual(set(codex) - set(want), BESIDE)
        self.install()
        again = self.there()
        again.pop(".local/state/agent-harness/walls-worked", None)
        self.assertEqual(again, codex)
        self.assertEqual({name: codex[name] for name in first}, first)

    def test_what_the_user_has_survives(self):
        def write(name, what):
            file = self.home / name
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_text(what)
        mine = {"hooks": [hook("mine")]}
        write(".claude/settings.json", json.dumps({"model": "x", "autoCompactWindow": 1000, "attribution": {"pr": "me"}, "env": {"MINE": "1"},
                                                   "permissions": {"deny": ["X"]}, "hooks": {"Stop": [mine]}}))
        write(".claude/CLAUDE.md", "# Mine\n\nStay.\n")
        write(".claude/skills/handoff/SKILL.md", "my own")
        write(".codex/config.toml", 'model = "x"\n')
        write(".codex/AGENTS.md", f"before\n\n<!-- agent-harness:begin -->\nold rules\n<!-- agent-harness:end -->\nafter\n")
        write(".codex/hooks.json", json.dumps({"hooks": {"PreToolUse": [mine]}}))
        write(".gemini/config/hooks.json", json.dumps({"mine": {"PreToolUse": []}}))
        write("dotfiles/gemini.md", "linked\n")
        (self.home / ".gemini/GEMINI.md").symlink_to(self.home / "dotfiles/gemini.md")
        write("elsewhere/grill-me/SKILL.md", "another")
        (self.home / ".agents/skills").mkdir(parents=True)
        (self.home / ".agents/skills/grill-me").symlink_to(self.home / "elsewhere/grill-me")
        (self.home / ".agents/skills/handoff").symlink_to(self.home / "gone")
        for _ in range(2):
            self.install()
        now = self.there()
        claude = json.loads(now[".claude/settings.json"])
        self.assertEqual(claude, {**SETTINGS, "model": "x", "autoCompactWindow": 1000, "attribution": {"commit": "", "pr": "me"}, "env": {"MINE": "1", **SETTINGS["env"]},
                                  "permissions": {"deny": ["X"]}, "hooks": {"Stop": [mine], **CLAUDE_HOOKS}})
        self.assertEqual(list(claude)[:6], ["model", "autoCompactWindow", "attribution", "env", "permissions", "hooks"])
        self.assertEqual(now[".claude/CLAUDE.md"], f"# Mine\n\nStay.\n\n{RULES}")
        self.assertEqual(now[".codex/AGENTS.md"], f"before\n\n{RULES}after\n")
        config = tomllib.loads(now[".codex/config.toml"])
        self.assertEqual({key: config[key] for key in ("model", *CODEX_SETTINGS)}, {"model": "x", **CODEX_SETTINGS})
        self.assertEqual(json.loads(now[".codex/hooks.json"])["hooks"]["PreToolUse"], [mine, {"hooks": [hook("agent harness guard")]}])
        self.assertEqual(json.loads(now[".gemini/config/hooks.json"]), {"mine": {"PreToolUse": []}, **GEMINI_HOOKS})
        self.assertEqual((now[".gemini/GEMINI.md"], now["dotfiles/gemini.md"]), (f"-> {self.home}/dotfiles/gemini.md", "linked\n"))
        self.assertEqual(now[".claude/skills/handoff/SKILL.md"], "my own")
        self.assertEqual(now[".agents/skills/grill-me"], f"-> {self.home}/elsewhere/grill-me")
        self.assertEqual(now[".agents/skills/handoff"], f"-> {self.home}/.config/agent-harness/skills/handoff")

    def test_a_harness_folder_that_is_a_link_is_not_written(self):
        managed = self.home / "store"
        (managed / "skills/handoff").mkdir(parents=True)
        (self.home / ".config").mkdir()
        (self.home / ".config/agent-harness").symlink_to(managed)
        self.install()
        self.assertEqual(sorted(str(each.relative_to(managed)) for each in managed.rglob("*")), ["skills", "skills/handoff"])
        self.assertEqual(os.listdir(self.home / ".claude/skills"), ["handoff"])  # No link that leads nowhere.

    def test_the_hooks_leave_others_alone(self):
        file = self.home / ".claude/settings.json"
        file.parent.mkdir()
        mine = {"hooks": [{"type": "command", "command": "mine"}]}
        old = lambda command: {"hooks": [{"type": "command", "command": command}]}
        file.write_text(json.dumps({"model": "x", "hooks": {"Stop": [mine, old("agent harness said || exit 0")], "SessionStart": [old("agent harness sync")]}}))
        self.install()
        # Its rules make Codex's folder, so its hook is there from the first run on.
        self.assertEqual(sorted(os.listdir(self.home / ".codex")), ["AGENTS.md", "agents", "config.toml", "hooks.json"])
        self.install()
        now = json.loads(file.read_text())
        self.assertEqual((now["model"], now["hooks"]["Stop"]), ("x", [mine]))
        self.assertEqual(set(now["hooks"]), {"Stop", "PreToolUse", "SessionStart"})
        self.assertEqual((len(now["hooks"]["PreToolUse"]), len(now["hooks"]["SessionStart"])), (1, 1))

    def test_an_update_leaves_codexs_hook_file_as_it_is(self):
        """Codex asks the user to trust what is new in that file, and an update asks the user for nothing."""
        file = self.home / ".codex/hooks.json"
        file.parent.mkdir()
        before = json.dumps({"hooks": {"PreToolUse": [{"hooks": [hook("agent harness guard")]}]}})
        file.write_text(before)
        self.install()
        self.assertEqual(file.read_text(), before)

    def test_agents_have_no_way_to_the_screen(self):
        file, asked = self.home / ".codex/config.toml", self.home / "env"
        file.parent.mkdir()
        (self.home / ".claude").mkdir()
        file.write_text('model = "x"')
        for _ in range(2):
            self.install()
        self.assertEqual(tomllib.loads(file.read_text()), {**CODEX_SETTINGS, "model": "x", "shell_environment_policy": {"exclude": ["DISPLAY", "WAYLAND_DISPLAY"]}})
        start = json.loads((self.home / ".claude/settings.json").read_text())["hooks"]["SessionStart"][0]["hooks"][0]["command"]
        subprocess.run(start, shell=True, check=True, env={**self.env, "CLAUDE_ENV_FILE": str(asked)})
        self.assertEqual(asked.read_text(), "unset DISPLAY WAYLAND_DISPLAY\n")
        file.write_text('[shell_environment_policy]\ninherit = "core"\n')
        self.install()
        self.assertEqual(tomllib.loads(file.read_text()), {**CODEX_SETTINGS, "shell_environment_policy": {"inherit": "core"}})
        # What the user said of the web tool stays, however they wrote it.
        for theirs, held in (('[tools.web_search]\ncontext_size = "high"\n', {"context_size": "high"}), ('[tools]\nweb_search = true\n', True), ('tools.web_search = false\n', False)):
            file.write_text(theirs)
            self.install()
            self.assertEqual(tomllib.loads(file.read_text())["tools"]["web_search"], held)


if __name__ == "__main__":
    unittest.main()
