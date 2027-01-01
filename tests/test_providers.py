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
SEND = {"Claude": "subagent_type `scout`", "Codex": "spawn_agent, agent_type `scout`", "Google": "invoke_subagent, TypeName `scout`"}
DEAREST, MIDDLE = {"Claude": "claude-opus-9", "Codex": "gpt-9-astra", "Google": "gemini-4-carbon"}, {"Claude": "sonnet", "Codex": "sol", "Google": "neon"}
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
    "told to send a scout": ALL_THREE("Each.test_told_to_send_a_scout"),
    "a start text holds only the rules that fit the task": ALL_THREE_AT("test_task_start_text.StartText.test_only_what_is_new_or_fell_short_is_researched"),
    "a scout of the harness's own, the user's kept": ALL_THREE("Each.test_a_scout_of_the_users_stays"),
    "the strongest model is not taken for a helper": ALL_THREE("Each.test_no_helper_on_the_strongest"),
    "a scout takes the small model": ALL_THREE_AT("test_guard_models.Models.test_a_scout_is_small_whatever_an_agent_asks_for"),
    "paused workers stop": ALL_THREE("Paused.test_each_is_stopped"),
    "in the provider's cloud, a machine for each worker": {"Claude": "test_task_away.Away.test_the_whole_way",
                                                         "Codex": "no: Codex cloud documents no way for a running agent to start another machine, so workers stay ordinary helpers",
                                                         "Google": "no: Jules documents no way for a running agent to start another machine, so workers stay ordinary helpers"},
    "the lead's wait is put in the background for as long as the app lets it": {"Claude": "test_task_away.Away.test_the_leads_wait_runs_in_the_background_as_long_as_it_may",
                                                                             "Codex": "no: `wait` is the same there; only Claude ends a background command by itself after a time",
                                                                             "Google": "no: `wait` is the same there; only Claude ends a background command by itself after a time"},
    "finishing first stops no worker": ALL_THREE("Paused.test_finishing_first_stops_none"),
    "told again who it is after the conversation was shortened": {"Claude": "test_fewer_tokens.Shortened.test_claude_hears_who_it_is",
                                                                 "Codex": "test_fewer_tokens.Shortened.test_codex_hears_it_with_its_next_call",
                                                                 "Google": "test_fewer_tokens.Shortened.test_google_hears_it_after_its_checkpoint"},
    "only a scout searches the web": ALL_THREE_AT("test_fewer_tokens.Web.test_only_a_scout_searches"),
    "pages opened count toward the scout": ALL_THREE_AT("test_fewer_tokens.Web.test_to_open_a_page_is_a_round_of_looking"),
    "less read back by each web search": {"Codex": "test_hooks.Hooks.test_agents_have_no_way_to_the_screen",
                                          "Claude": "no: Claude Code's WebSearch has no setting for how much it reads", "Google": "no: agy documents no setting for how much its search reads"},
    "each role has a profile, and its waste is found": ALL_THREE("Waste.test_each_app_is_measured_and_judged"),
    "kept off main by git, in T3 Code or not": ALL_THREE("Main.test_no_agent_moves_main_by_itself"),
    "a scout only looks, and not for ever": {**ALL_THREE("Each.test_a_scout_only_looks"), "Google": "no: agy's hook does not say which type of helper calls"},
    "a slim worker entry in T3 Code": {**ALL_THREE("Slim.test_each_that_can_gets_one"), "Google": "no: T3 Code's entry for agy takes no arguments and no variables"},
    "compaction and helper depth set": {**ALL_THREE("Each.test_long_sessions_and_deep_helpers"), "Google": "no: agy 1.6.7 documents no setting for when it compacts, nor a helper depth"},
    "what is judged by its look goes from large to small, speed after it": ALL_THREE_AT("test_task_look.Look.test_a_feature_seen_in_pictures_goes_from_large_to_small"),
    "a fault named twice in a row needs another method": ALL_THREE_AT("test_task_look.Look.test_a_fault_that_came_back_needs_another_method"),
    "what was tried is read again after a compaction": ALL_THREE_AT("test_task_look.Look.test_after_a_compaction_the_fault_and_what_was_tried"),
    "a real piece passes by its form, then its look": ALL_THREE_AT("test_task_look.Look.test_a_real_piece_passes_in_two_parts"),
    "a brief gives only the stage that is on": ALL_THREE_AT("test_task_look.Look.test_a_brief_gives_only_the_stage_that_is_on"),
    "free places go to begun work first, the lead hears of a waiting wish": ALL_THREE_AT("test_task_finish_order.Finish.test_free_places_are_filled_begun_work_first_and_the_lead_hears_of_the_new_wish_once"),
    "now goes first": ALL_THREE_AT("test_task_finish_order.Finish.test_now_goes_first"),
    "the third no of the judge leads to ways out": ALL_THREE_AT("test_task_finish_order.Finish.test_the_third_no_shows_the_ways_out_and_a_first_stage_pass_starts_anew"),
    "a brief has a finish line, and the judge holds work against it": ALL_THREE_AT("test_task_good.Good.test_lead_cannot_grow_good_after_a_no_without_user_words_or_a_new_method"),
    "only what the user typed counts as theirs": {"Claude": "test_task_climb.ClimbTests.test_what_the_lead_says_is_not_the_users_word",
                                                  "Codex": "test_task_climb.ClimbTests.test_a_codex_lead_is_told_apart_from_the_user_too",
                                                  "Google": "no: agy's session file cuts the middle out of each message, so whose words they are is lost there, and all count as the user's"},
    "a brief that repeats a rule is refused once": ALL_THREE_AT("test_task_finish_order.Finish.test_a_brief_that_repeats_a_rule_is_refused_once"),
    "a new screen is asked about before it is built": ALL_THREE_AT("test_task_finish_order.Finish.test_a_new_screen_nobody_said_the_use_of_is_asked_about_once"),
    "one command shows what came in": ALL_THREE_AT("test_task_finish_order.Finish.test_one_call_shows_both_workers_that_finished"),
    "commits carry no attribution line": {"Claude": "test_hooks.Hooks.test_what_the_user_has_survives", "Codex": "no: Codex 0.180.0 has no key for it", "Google": "no: agy 1.6.7 documents no key for it"},
    "talk of its workers is counted": {"Claude": "test_task_problems.Problems.test_a_proof_already_says_it_and_working_is_no_talk",
                                       "Codex": "test_task_problems.Problems.test_the_text_of_a_codex_worker_counts_and_no_file_counts_nothing",
                                       "Google": "test_task_problems.Problems.test_the_text_of_a_google_worker_counts"},
    "speed work is measured by the program, main against the work": ALL_THREE_AT("test_task_speed.Speed.test_a_failing_run_on_main_is_no_number"),
    "no agent waits for a measurement": ALL_THREE_AT("test_task_speed.Speed.test_no_agent_waits_for_the_numbers"),
    "a proven part lands and the same task goes on": ALL_THREE_AT("test_task_speed.Speed.test_a_proven_part_lands_and_two_small_ones_end_it"),
    "a list of faults is judged and landed fault by fault": ALL_THREE_AT("test_task_faults.Faults.test_the_proven_faults_land_and_the_rest_stays_in_the_task"),
    "a judge cannot widen a closed issue or call it broken what never worked": ALL_THREE_AT("test_task_faults.Faults.test_a_case_that_works_is_closed_and_a_rarer_one_is_its_own_task"),
    "a trade-off without damage goes on the bug list": ALL_THREE_AT("test_task_faults.Faults.test_a_trade_without_damage_is_a_find"),
    "slow or look work filed as a fix is refused once": ALL_THREE_AT("test_task_faults.Faults.test_slow_or_look_work_filed_as_fix_is_refused_once"),
    "the lead sees the short part of an answer": ALL_THREE_AT("test_task_answers.Answers.test_the_lead_sees_the_short_part_and_where_the_rest_is"),
    "an answer without the part for the user is refused once": ALL_THREE_AT("test_task_answers.Answers.test_an_answer_without_the_short_part_is_refused_once"),
    "a judge corrects a small mistake in an answer": ALL_THREE_AT("test_task_answers.Answers.test_a_yes_with_corrections_changes_the_kept_answer"),
    "finds of an answer become tasks only on confirmation": ALL_THREE_AT("test_task_answers.Answers.test_finds_are_offered_and_added_only_on_confirmation"),
    "an unknown left open is no reason for a no": ALL_THREE_AT("test_task_answers.Answers.test_an_unknown_left_open_is_accepted"),
    "what stayed of a list of faults is named to the next worker": ALL_THREE_AT("test_task_faults.Faults.test_the_next_worker_can_take_over_what_stayed"),
    "work that cannot be measured goes back to a worker": ALL_THREE_AT("test_task_speed.Speed.test_what_the_computer_refuses_goes_back_too"),
    "a refactor goes through every file": ALL_THREE_AT("test_refactor.Refactor.test_the_whole_way_and_on_in_a_clone"),
    "doubles are named at the start": ALL_THREE_AT("test_doubles.Doubles.test_the_brief_names_what_is_there"),
    "doubles are asked about at done": ALL_THREE_AT("test_doubles.Doubles.test_a_second_one_is_refused_once_and_the_judge_sees_why"),
    "a new screen file turns the task into a screen": ALL_THREE_AT("test_layout_first.Layout.test_the_guard_for_each"),
    "a screen's alignment and spacing are measured at proof and done": ALL_THREE_AT("test_layout.Screens.test_a_screen_is_measured_refused_once_and_the_judge_sees_what_stayed"),
    "lines read are noted for a refactor": ALL_THREE_AT("test_refactor.Refactor.test_what_a_scout_reads_counts"),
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

    def later(self):
        for note in (self.home / "cache").rglob("looks/*"):
            os.utime(note, (time.time() - 5,) * 2)

    def test_installed_where_its_variable_says(self):
        for app, (usual, variable, hooks) in FOLDERS.items():
            for folder, env in ((self.home / usual, {}), (self.home / "moved" / app, {variable: str(self.home / "moved" / app)})):
                with self.subTest(app=app, moved=bool(env)):
                    self.install(**env)
                    self.assertIn("harness guard", (folder / hooks).read_text())
                    self.assertIn("agent-harness:begin", (folder / RULES[app]).read_text())
                    self.assertIn("scout", (folder / SCOUTS[app]).read_text())

    def test_told_to_send_a_scout(self):
        for app in PROVIDERS:
            with self.subTest(app=app):
                said = []
                for _ in range(7):
                    self.later()
                    said.append(self.guard(app, "Bash", {"command": f"agent find {app} src"}))
                self.assertEqual(said[:6], [""] * 6 if app != "Google" else said[:1] * 6)
                self.assertIn(SEND[app], said[6])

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

    def test_a_scout_only_looks(self):
        self.install()
        may = ["agent find 'a|b' src | sort | uniq -c", "agent read a.rs:1-9 2>&1", "git -C x log -3 --oneline", "git status 2>/dev/null",
               "ls src | wc -l", "jq '.a > 1' x.json", "awk -F: '$2 > 3 {print $1}' x"]
        not_ = ["echo a > b", "agent read a >> b", "rm x", "git commit -m x", "git diff --output=x", "sort -o x y", "uniq a b", "awk '{print > \"f\"}' x",
                "awk 'BEGIN{system(\"rm x\")}'", "awk -f p x", "echo \"$(rm x)\"", "ls `rm x`", "cat <(rm x)", "ls && make", "find . -delete"]
        for app in ("Claude", "Codex"):
            for command, allowed in [(each, True) for each in may] + [(each, False) for each in not_]:
                with self.subTest(app=app, command=command):
                    self.later()
                    said = self.guard(app, "Bash", {"command": command}, agent="scout")
                    self.assertEqual("a scout only looks" not in said, allowed, said)
                    for note in (self.home / "cache").rglob("looks/*"):
                        note.unlink()
            with self.subTest(app=app):
                self.assertIn("a scout only looks", self.guard(app, "Write", {"file_path": "x", "content": "y"}, agent="scout"))
                self.assertNotIn("a scout only looks", self.guard(app, "Write", {"file_path": "x", "content": "y"}, agent="general-purpose"))
                for _ in range(41):
                    self.later()
                    said = self.guard(app, "Read", {"file_path": "a"}, agent="scout")
                self.assertIn("Stop looking: answer now", said)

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
        self.task("add", "do it", who="lead", brief=True)
        self.task("start", "1", who="w1")
        slot = self.env_cache() / "1"
        self.task("pause", "stop for now", who="lead")
        for app in PROVIDERS:
            with self.subTest(app=app):
                if app == "Google":
                    hook = {"invocationNum": 1, "conversationId": "w1", "workspacePaths": [str(slot)]}
                else:
                    hook = {"session_id": "w1", "cwd": str(slot), "tool_name": "Read", "tool_input": {"file_path": "a.txt"}, **({"turn_id": "t"} if app == "Codex" else {})}
                said = self.call([AGENT, "harness", "guard"], slot, "w1", None, json.dumps(hook))
                self.assertIn({"Claude": '"continue": false', "Codex": "Paused. End your turn.", "Google": '"terminationBehavior": "terminate"'}[app], said)

    def test_finishing_first_stops_none(self):
        self.task("add", "do it", who="lead", brief=True)
        self.task("start", "1", who="w1")
        slot = self.env_cache() / "1"
        self.task("pause", "finish what you have", "--finish", who="lead")
        for app in PROVIDERS:
            with self.subTest(app=app):
                if app == "Google":
                    hook = {"invocationNum": 1, "conversationId": "w1", "workspacePaths": [str(slot)]}
                else:
                    hook = {"session_id": "w1", "cwd": str(slot), "tool_name": "Read", "tool_input": {"file_path": "a.txt"}, **({"turn_id": "t"} if app == "Codex" else {})}
                said = self.call([AGENT, "harness", "guard"], slot, "w1", None, json.dumps(hook))
                for stops in ('"continue": false', "Paused", '"terminationBehavior": "terminate"'):
                    self.assertNotIn(stops, said)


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


class Waste(Each):
    """What each role carries is measured from the files of its own app, and the largest waste is told."""

    def session(self, app, key, command):
        """One session of 45 calls of the model, with a tool that it never uses, in the form of the app."""
        lines = []
        if app == "Claude":
            lines.append({"type": "attachment", "attachment": {"type": "prompt_snapshot", "tools": [{"name": "Bash"}, {"name": "Skill", "about": "x" * 4000}]}})
            for round in range(45):
                call = [{"type": "tool_use", "name": "Bash", "input": {"command": command}}] if not round else []
                usage = {"input_tokens": 1000, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 29000}
                lines += [{"type": "assistant", "message": {"id": f"m{round}", "model": "claude-sonnet-9", "usage": usage, "content": call}}] * 2
            file = f".claude/projects/p/{key}.jsonl"
        elif app == "Codex":
            lines.append({"type": "turn_context", "payload": {"model": "gpt-9-sol"}})
            lines.append({"type": "response_item", "payload": {"type": "additional_tools", "tools": [{"name": "functions"}, {"name": "clock", "about": "x" * 4000}]}})
            lines.append({"type": "response_item", "payload": {"type": "custom_tool_call", "name": "exec", "input": command}})
            for round in range(45):
                info = {"last_token_usage": {"input_tokens": 30000, "cached_input_tokens": 29000}, "total_token_usage": {"total_tokens": round}}
                lines += [{"type": "event_msg", "payload": {"type": "token_count", "info": info}}] * 2
            file = f".codex/sessions/2026/01/01/rollout-{key}.jsonl"
        else:
            call = {"type": "PLANNER_RESPONSE", "created_at": "2026-01-01T00:00:00Z", "model": "gemini-4-neon", "input_tokens": 1000, "cache_read_tokens": 29000, "content": "SECRET"}
            lines = [{**call, "tool_calls": [{"name": "run_command", "args": {"CommandLine": command}}]}] + [call] * 129
            # Where T3 Code's agents of Google's write: a folder of their own each.
            file = f".t3/userdata/providers/antigravity/abc/antigravity-acp/brain/{key}/.system_generated/logs/transcript.jsonl"
        self.write(file, "".join(json.dumps(line, separators=(",", ":")) + "\n" for line in lines))

    def waste(self, *words, **env):
        done = subprocess.run([AGENT, "usage", "waste", *words], env={**self.env, **env}, cwd=self.home, capture_output=True, text=True, timeout=60)
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
        return done.stdout

    def test_each_app_is_measured_and_judged(self):
        for app in PROVIDERS:
            for number in range(5):
                self.session(app, f"{app}-secret-{number}", "agent task pass 1")
        said = self.waste()
        for name, unused in (("Claude judge", "Skill"), ("Codex judge", "clock")):
            self.assertIn(f"{name}: carries {unused}, unused in 5 sessions", said)
        self.assertIn("Claude judge: starts with 30k, budget 18k", said)
        self.assertIn("Google judge: takes 130 rounds, budget 60", said)
        self.assertIn("Google judge: starts with 30k, budget 18k", said)
        self.assertIn("full + ", said)
        state = (self.home / ".local/state/agent-harness/carried.json").read_text()
        self.assertNotIn("SECRET", state)
        self.assertNotIn("agent task", state)
        self.assertEqual(self.waste(), said)  # Nothing is read twice.

    def test_a_release_tells_the_change_since_the_last(self):
        for number in range(3):
            self.session("Claude", f"a-{number}", "agent task done 1 x")
        self.assertNotIn("release", self.waste("release"))
        self.assertIn("as at the last release", self.waste("release"))

    def test_the_users_other_projects_hear_nothing(self):
        for number in range(3):
            self.session("Claude", f"a-{number}", "agent task done 1 x")
        self.write(".local/state/agent-harness/usage.json", "{}")
        for env, shown in (({}, True), ({"CLAUDECODE": "1"}, False)):
            done = subprocess.run([AGENT, "usage"], env={**{name: value for name, value in self.env.items() if name not in ("CLAUDECODE", "CODEX_THREAD_ID", "ANTIGRAVITY_CONVERSATION_ID")}, **env, "PATH": "/nowhere"},
                                  cwd=self.home, capture_output=True, text=True, timeout=60)
            self.assertEqual("Largest waste:" in done.stdout, shown, done.stdout + done.stderr)
            self.assertLessEqual(len(done.stdout.partition("Largest waste:")[2].strip().splitlines()), 3)

    def test_every_role_has_what_it_starts_with(self):
        done = subprocess.run([AGENT, "usage", "starts"], env=self.env, cwd=self.home, capture_output=True, text=True, timeout=30)
        self.assertEqual(len(json.loads(done.stdout)), 5 * len(PROVIDERS), done.stdout + done.stderr)


class Slim(TaskCase):
    def test_each_that_can_gets_one(self):
        home = self.repo.parent
        file = home / ".t3/userdata/settings.json"
        self.task("add", "do it", who="lead", brief=True)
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
