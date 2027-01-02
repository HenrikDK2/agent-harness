"""The harness serves every provider alike. Only crates/base/src/provider.rs knows them by name."""
import json
import os
import re
import subprocess
import tempfile
import time
import unittest
from pathlib import Path

from task_case import TaskCase

ROOT = Path(__file__).resolve().parent.parent
AGENT = str(ROOT / "bin/agent")
PLACE = ROOT / "crates/base/src/provider.rs"
PROVIDERS = tuple(re.search(r"pub const ALL: \[Provider; \d\] = \[([^\]]+)\];", PLACE.read_text())[1].split(", "))
# Each app's settings folder, the variable that moves it, and its file of hooks.
FOLDERS = {"Claude": (".claude", "CLAUDE_CONFIG_DIR", "settings.json"), "Codex": (".codex", "CODEX_HOME", "hooks.json"),
           "Google": (".gemini", "GEMINI_HOME", "config/hooks.json")}
RULES = {"Claude": "CLAUDE.md", "Codex": "AGENTS.md", "Google": "GEMINI.md"}
SCOUTS = {"Claude": "agents/scout.md", "Codex": "agents/scout.toml", "Google": "config/plugins/agent-harness/agents/scout.md"}
DEAREST, MIDDLE = {"Claude": "claude-opus-9", "Codex": "gpt-9-astra", "Google": "gemini-4-carbon"}, {"Claude": "sonnet", "Codex": "sol", "Google": "helium"}
NAMES = re.compile(r"claude|codex|agy|google|claudeAgent|claudeWorker|codexWorker|antigravity|opus|sonnet|haiku|fable|astra|sol|terra|luna|neon|helium|carbon|"
                   r"(\.claude|\.codex|\.gemini)(/.*)?|CLAUDE_CONFIG_DIR|CODEX_HOME|GEMINI_HOME|CLAUDE_CODE_SESSION_ID|CODEX_THREAD_ID|ANTIGRAVITY_CONVERSATION_ID", re.I)
# Where a name stands outside that one place, and why it stays: {file: ((names,), why)}.
EXCEPTIONS = {}
LITERAL = re.compile(r"'(?:\\.|[^'\\])'|//[^\n]*|r(#*)\"(.*?)\"\1|\"((?:\\.|[^\"\\])*)\"", re.S)

# What the harness does for an app: the test that shows it, or why the app cannot.
HERE = "test_providers"
ALL_THREE_AT = lambda test: dict.fromkeys(PROVIDERS, test)
ALL_THREE = lambda test: ALL_THREE_AT(f"{HERE}.{test}")
FEATURES = {
    "guard, rules and skills installed, where the variable says": ALL_THREE("Each.test_installed_where_its_variable_says"),
    "a scout of the harness's own, the user's kept": ALL_THREE("Each.test_a_scout_of_the_users_stays"),
    "the strongest model is not taken for a helper": ALL_THREE("Each.test_no_helper_on_the_strongest"),
    "a scout takes the small model": ALL_THREE_AT("test_guard_models.Models.test_a_scout_is_small_whatever_an_agent_asks_for"),
    "paused workers stop, and with --finish they go on": ALL_THREE("Paused.test_each_is_stopped"),
    "less read back by each web search": {"Codex": "test_hooks.Hooks.test_agents_have_no_way_to_the_screen",
                                          "Claude": "no: Claude Code's WebSearch has no setting for how much it reads", "Google": "no: agy documents no setting for how much its search reads"},
    "kept off main by git, in T3 Code or not": ALL_THREE("Main.test_no_agent_moves_main_by_itself"),
    "a slim worker entry in T3 Code": {**ALL_THREE("Slim.test_each_that_can_gets_one"), "Google": "no: T3 Code's entry for agy takes no arguments and no variables"},
    "compaction and helper depth set": {**ALL_THREE("Each.test_long_sessions_and_deep_helpers"), "Google": "no: agy 1.6.7 documents no setting for when it compacts, nor a helper depth"},
    "commits carry no attribution line": {"Claude": "test_hooks.Hooks.test_what_the_user_has_survives", "Codex": "no: Codex 0.180.0 has no key for it", "Google": "no: agy 1.6.7 documents no key for it"},
    "a worker's writes to the user's settings go with its room": ALL_THREE_AT("test_break_in.BrokenInto.test_what_a_worker_a_judge_or_a_helper_writes_to_the_users_settings_goes_with_its_room"),
    "temporary files go with their task": ALL_THREE_AT("test_disk.Temporary.test_they_go_with_the_task_for_each"),
    "the user's refusals of commands hold in the room": {"Claude": "test_guard_room.Guarded.test_the_users_claude_and_antigravity_rules_still_hold", "Codex": "test_guard_room.Guarded.test_the_users_codex_rules_still_hold",
                                                         "Google": "test_guard_room.Guarded.test_the_users_claude_and_antigravity_rules_still_hold"},
}


def named():
    """Each string in the program's own source that is nothing but a provider's name, folder or variable."""
    for file in sorted(ROOT.glob("crates/*/src/**/*.rs")):
        if file == PLACE:
            continue
        for found in LITERAL.finditer(file.read_text().split("\n#[cfg(test)]")[0]):
            text = found[2] if found[2] is not None else found[3]
            if text is not None and NAMES.fullmatch(text):
                yield str(file.relative_to(ROOT)), text


class Providers(unittest.TestCase):
    def test_only_one_place_names_them(self):
        found = set(named())
        allowed = {(file, text) for file, (texts, _) in EXCEPTIONS.items() for text in texts}
        self.assertEqual(sorted(found - allowed), [], "name them through `Provider` in crates/base/src/provider.rs")
        self.assertEqual(sorted(allowed - found), [], "an exception that nothing needs any more")

    def test_each_feature_is_there_for_each_or_says_why(self):
        self.assertEqual(sorted(PROVIDERS), sorted(FOLDERS), "a new provider: give it each feature below, or say why it cannot have it")
        for feature, each in FEATURES.items():
            self.assertEqual(sorted(each), sorted(PROVIDERS), feature)
            for app, shown in each.items():
                with self.subTest(feature=feature, app=app):
                    if shown.startswith("no: "):
                        self.assertGreater(len(shown), 24, "a reason")
                    else:
                        module, kind, test = shown.split(".")
                        source = (ROOT / "tests" / f"{module}.py").read_text()
                        self.assertRegex(source, rf"(?s)\nclass {kind}\(.*\n    def {test}\(")


class Each(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.home = Path(tmp.name)
        away = {name for _, name, _ in FOLDERS.values()} | {"XDG_CONFIG_HOME", "CLAUDE_PROJECT_DIR"}
        self.env = {**{name: value for name, value in os.environ.items() if name not in away}, "HOME": str(self.home), "XDG_CACHE_HOME": str(self.home / "cache")}
        for name, slugs in (("claudeAgent", ["claude-sonnet-9"]), ("codex", ["gpt-9-sol"]), ("antigravity", ["gemini-4-neon", "gemini-helium"])):
            self.write(f".t3/caches/{name}.json", json.dumps({"models": [{"slug": slug} for slug in slugs]}))

    def write(self, name, text):
        file = self.home / name
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(text)

    def install(self, **env):
        done = subprocess.run([AGENT, "harness", "hooks"], env={**self.env, **env}, capture_output=True, text=True, timeout=30)
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)

    def guard(self, app, tool, given, agent=None, **more):
        """What the guard says to this call, in the words of the app."""
        if app == "Google":
            tool = {"Bash": "run_command", "Read": "view_file", "Write": "write_file"}.get(tool, tool)
            given = {"CommandLine": given["command"], "Cwd": str(self.home)} if "command" in given else given
            hook = {"conversationId": "c", "cwd": str(self.home), "modelName": "gemini-4-neon", "toolCall": {"name": tool, "args": given}}
        else:
            line = {"type": "assistant", "message": {"model": "claude-sonnet-9"}} if app == "Claude" else {"type": "turn_context", "payload": {"model": "gpt-9-sol"}}
            self.write("notes.jsonl", json.dumps(line, separators=(",", ":")) + "\n")
            hook = {"session_id": "s", "cwd": str(self.home), "tool_name": tool, "tool_input": given, "transcript_path": str(self.home / "notes.jsonl"),
                    **({"turn_id": "t"} if app == "Codex" else {}), **({"agent_id": "h", "agent_type": agent} if agent else {}), **more}
        done = subprocess.run([AGENT, "harness", "guard"], input=json.dumps(hook), env=self.env, cwd=self.home, capture_output=True, text=True, timeout=30)
        self.assertNotIn("panic", done.stderr)
        return done.stdout + done.stderr

    def test_installed_where_its_variable_says(self):
        for app, (usual, variable, hooks) in FOLDERS.items():
            for folder, env in ((self.home / usual, {}), (self.home / "moved" / app, {variable: str(self.home / "moved" / app)})):
                with self.subTest(app=app, moved=bool(env)):
                    self.install(**env)
                    self.assertIn("harness guard", (folder / hooks).read_text())
                    self.assertIn("agent-harness:begin", (folder / RULES[app]).read_text())
                    self.assertIn("scout", (folder / SCOUTS[app]).read_text())

    def test_codex_s_scout_names_the_small_model_itself(self):
        """A hook that is not asked left it on its parent's."""
        self.write(".codex/models_cache.json", json.dumps({"models": [{"slug": slug} for slug in ("gpt-9-sol", "gpt-8-luna", "gpt-9-luna")]}))
        self.install()
        self.assertIn('\nmodel = "gpt-9-luna"\nmodel_reasoning_effort = "low"\n', (self.home / ".codex/agents/scout.toml").read_text().split("[features]")[0])

    def test_a_scout_of_the_users_stays(self):
        for app, (usual, _, _) in FOLDERS.items():
            with self.subTest(app=app):
                self.write(f"{usual}/{SCOUTS[app]}", "mine\n")
                self.install()
                self.assertEqual((self.home / usual / SCOUTS[app]).read_text(), "mine\n")

    def test_no_helper_on_the_strongest(self):
        calls = {"Claude": ("Agent", {"prompt": "p", "model": "claude-opus-9"}), "Codex": ("spawn_agent", {"message": "m", "model": "gpt-9-astra", "fork_turns": "none"}),
                 "Google": ("invoke_subagent", {"Subagents": [{"Prompt": "p", "Model": "gemini-4-carbon"}]})}
        for app, (tool, given) in calls.items():
            with self.subTest(app=app):
                said = self.guard(app, tool, given)
                self.assertIn("flash" if app == "Google" else MIDDLE[app], said)
                self.assertNotIn(DEAREST[app], said)

    def test_long_sessions_and_deep_helpers(self):
        self.install()
        claude = json.loads((self.home / ".claude/settings.json").read_text())
        self.assertEqual((claude["autoCompactWindow"], claude["env"]["CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH"]), (333000, "2"))
        codex = (self.home / ".codex/config.toml").read_text()
        self.assertIn("model_auto_compact_token_limit = 300000\n", codex)
        self.assertIn("max_depth = 2\n", codex)
        # Only the 150,000 that one version set by itself is replaced, a value of the user's own stays.
        for held, claude_after, codex_after in ((183000, 333000, 183000), (150000, 150000, 300000), (300000, 300000, 300000), (400000, 400000, 400000)):
            self.write(".codex/config.toml", f"model_auto_compact_token_limit = {held}\n[profiles.big]\nmodel_auto_compact_token_limit = 400000\n")
            self.write(".claude/settings.json", json.dumps({"autoCompactWindow": held}))
            self.install()
            self.assertEqual(json.loads((self.home / ".claude/settings.json").read_text())["autoCompactWindow"], claude_after)
            codex = (self.home / ".codex/config.toml").read_text()
            self.assertIn(f"model_auto_compact_token_limit = {codex_after}\n", codex)
            # Codex shortens at 90 % of the window at the latest, so 300,000 needs a larger one.
            self.assertEqual(codex.count("model_context_window = 350000\n"), int(codex_after == 300000))
            self.assertIn("[profiles.big]\nmodel_auto_compact_token_limit = 400000\n", codex)


class Paused(TaskCase):
    def test_each_is_stopped(self):
        self.new("do it")
        slot = self.begin()
        for app, way in [(app, way) for way in ("--finish", "") for app in PROVIDERS]:
            with self.subTest(app=app, way=way):
                self.task("pause", "stop for now", *([way] if way else []), who="lead")
                if app == "Google":
                    hook = {"invocationNum": 1, "conversationId": "w1", "workspacePaths": [str(slot)]}
                else:
                    hook = {"session_id": "w1", "cwd": str(slot), "tool_name": "Read", "tool_input": {"file_path": "a.txt"}, **({"turn_id": "t"} if app == "Codex" else {})}
                said = self.call([AGENT, "harness", "guard"], slot, "w1", None, json.dumps(hook))
                self.assertEqual({"Claude": '"continue": false', "Codex": "Paused. End your turn.", "Google": '"terminationBehavior": "terminate"'}[app] in said, not way, said)

class Main(TaskCase):
    def test_no_agent_moves_main_by_itself(self):
        marks = {"Claude": "CLAUDECODE", "Codex": "CODEX_THREAD_ID", "Google": "ANTIGRAVITY_CONVERSATION_ID"}
        self.git("switch", "-qc", "side")
        self.git("commit", "-q", "--allow-empty", "-m", "next")
        for app in PROVIDERS:
            with self.subTest(app=app):
                for name in marks.values():
                    self.env.pop(name, None)
                self.env[marks[app]] = "1"
                self.assertIn("Not allowed: agents change main", self.call(["git", "update-ref", "refs/heads/main", "side"], None, None, None))


class Slim(TaskCase):
    def test_each_that_can_gets_one(self):
        home = self.repo.parent
        file = home / ".t3/userdata/settings.json"
        self.new("do it")
        for app, usual, worker, session in (("Claude", "claudeAgent", "claudeWorker", "CLAUDE_CODE_SESSION_ID"), ("Codex", "codex", "codexWorker", "CODEX_THREAD_ID")):
            with self.subTest(app=app):
                self.write(".t3/userdata/settings.json", json.dumps({"providerInstances": {usual: {"driver": usual, "usageAccess": "allowed"}}}), home)
                self.write(".claude.json", "{}", home)
                self.write(".codex/auth.json", "{}", home)
                self.env[session] = "s"
                self.task(who="lead")
                del self.env[session]
                self.assertIn(worker, json.loads(file.read_text())["providerInstances"])


if __name__ == "__main__":
    unittest.main()
