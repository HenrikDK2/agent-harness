"""Any thread can become the manager: what the user wants is in the project, not in a conversation."""

from datetime import datetime, timezone
import json
import os
from pathlib import Path
import re
import signal
import subprocess
import sys
import time
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
from task_case import AGENT, TaskCase


class Manager(TaskCase):
    def test_a_task_that_had_a_worker_is_not_put_back_by_the_order(self):
        for words in ("Mend the saw", "Mend the axe"):
            self.task("add", words, "--as", "small")
        self.task("after", "1", "2")
        said = self.task(who="lead")
        self.assertLess(said.index("start 2"), said.index("start 1"))
        self.book(lambda book: book["tasks"][0].update(tries=[{"who": "old", "at": 1.0, "failed": "the judge said: no"}]))
        said = self.task(who="lead")
        self.assertLess(said.index("start 1"), said.index("start 2"))
        self.assertIn("had a worker", self.task("after", "1", "2"))

    def test_the_app_wakes_the_lead_as_long_as_there_is_work(self):
        self.assertNotIn("schedule_task", self.task(who="lead"))
        self.task("add", "One", who="lead")
        self.assertIn("schedule_task", self.task(who="lead"))
        self.task("awake", "s-1", who="lead")
        self.assertNotIn("schedule_task", self.task(who="lead"))
        self.assertIn("`delete_scheduled_task` with s-1", self.task(who="next"))
        self.task("awake", "s-2", who="next")
        self.task("drop", "1", "no longer", who="next")
        self.assertIn("`delete_scheduled_task` with s-2", self.task(who="next"))
        self.task("awake", "off", who="next")
        self.assertNotIn("scheduled_task", self.task(who="next"))

    def test_only_what_nobody_else_can_decide_goes_to_the_user(self):
        self.task("add", "Fix the door")
        self.task("ask", "1", "Oak or pine?")
        self.assertIn("These questions are for YOU", self.task())
        self.task("ask", "1", "May I buy the wood?", "--only", "money")
        self.assertIn("Only the user can decide", self.task())
        self.assertIn("asked this already", self.task())
        self.task("tell", "1", "yes")
        self.assertIn("The user answered: yes", self.task("show", "1"))

    def test_the_summary_shows_work_on_its_way_once_and_keeps_it_on_the_page(self):
        self.task("add", "Draw a door")
        picture = self.repo / ".git/agent/pictures/1-now-1.png"
        self.write(str(picture), "a door")
        self.begin()
        self.book(lambda book: book["tasks"][0].update(added=book["tasks"][0]["added"] - 21 * 60))
        self.assertIn(f"![]({picture})", self.task())
        self.assertNotIn("every 20 minutes", self.task())  # Shown is told.
        self.assertIn("Latest summary", (self.repo / ".git/agent/results.html").read_text())

    def test_no_summary_before_its_time_or_without_news(self):
        self.task("add", "Draw a door")
        self.begin()
        picture = self.repo / ".git/agent/pictures/1-now-1.png"
        self.write(str(picture), "a door")
        self.assertNotIn("every 20 minutes", self.task())  # News, but too early.
        picture.unlink()
        self.book(lambda book: book["tasks"][0].update(added=book["tasks"][0]["added"] - 21 * 60))
        self.assertNotIn("every 20 minutes", self.task())  # Time, but no news.

    def test_a_question_for_the_user_holds_no_other_work_up(self):
        self.task("add", "Buy wood", "Fix the door", who="lead")
        self.task("ask", "1", "May I buy the wood?", "--only", "money", who="lead")
        self.assertIn("agent task start 2", self.task(who="lead"))

    def test_start_is_refused_when_the_command_missed_the_hook(self):
        self.task("add", "Fix the door")
        self.task(who="lead")
        del self.env["AGENT_DOOR"]  # As an app runs a command that no hook of the harness saw.
        self.assertIn("did not put this command into the closed room", self.task("start", "1", who="w1", code=1))
        self.assertEqual(self.one()["tries"], [])

    def test_only_a_provider_with_a_guard_is_named(self):
        home = self.repo.parent
        self.env["CODEX_HOME"] = str(home / ".codex")
        self.left(Claude=10, Codex=90, Google=80)
        self.task("add", "Fix the door", who="lead")
        self.assertIn("agent task start 1", self.task(who="lead"))
        self.assertEqual(self.named(), [])
        self.write(".claude/settings.json", '{"hooks": "agent harness guard"}', home)
        self.write(".codex/hooks.json", json.dumps({"hooks": {"PreToolUse": [{"hooks": [{"command": "agent harness guard"}]}]}}), home)
        self.write(".codex/config.toml", "[hooks.state]\n", home)
        self.assertEqual(self.named(), ["Claude"])  # Codex has the most left, but nobody trusted its hook. Google has none.
        self.write(".codex/config.toml", f'[hooks.state."{home}/.codex/hooks.json:pre_tool_use:0:0"]\ntrusted_hash = "x"\n', home)
        self.assertEqual(self.named(), ["Codex"])

    def empty(self, **files):
        """The project as a new one: nothing that git knows is code, and it has no check."""
        self.git("rm", "-qr", "a.txt", "b.txt", "check.sh")
        self.write(".agent.toml", 'workers = 2\ntimeout_minutes = 1\n')
        for name, text in {"README.md": "A game.\n", **files}.items():
            self.write(name, text)
        self.git("add", ".")
        self.git("commit", "-qm", "empty")

    def test_a_new_project_is_researched_before_any_code_and_workers_get_the_page(self):
        self.empty()
        self.task("add", "Make the game", "--as", "fix", who="lead", brief=False)
        self.task("add", "Write the story", "--as", "text", who="lead", brief=False)
        self.book(lambda book: [task.update(brief="Make it.") for task in book["tasks"]])
        said = self.task(who="lead")
        research = next(task for task in self.book()["tasks"] if task.get("fault") == "new project")
        self.assertEqual((self.book()["tasks"][0]["id"], research["kind"]), (research["id"], "answer"))
        self.assertIn("first: code waits for it", said)
        self.assertIn("(it needs: the research on how this project is built)", self.task("show", who="lead"))
        self.assertNotIn("no check", [task.get("fault") for task in self.book()["tasks"]])
        self.assertIn("first: the research", self.task("start", "1", who="w1", code=1))
        self.task("start", "2", who="w2")  # Text is no code.
        slot = self.begin(research["id"], "w3")
        self.write("ARCHITECTURE.md", "Parts: core, ui.\nSmall change: 20 seconds\n", slot)
        self.task("done", str(research["id"]), "Core and ui.\nDetails:\nchecked in two skeletons", cwd=slot, who="w3")
        self.verdict(research["id"], "yes")
        self.task(who="lead")
        self.assertEqual(sum(task.get("fault") == "new project" for task in self.book()["tasks"]), 1)
        said = self.task("start", "1", who="w1")
        self.assertIn("Read ARCHITECTURE.md first and keep to it.", said)
        self.assertIn("build its skeleton and its check first", said)
        self.took(59)  # A check covers more than one small change.
        self.assertEqual(self.repairs(), [])
        self.took(70)
        self.assertIn("The check takes 70 seconds", self.repairs()[0]["words"][0])

    def test_a_project_with_code_is_not_researched(self):
        self.empty(**{"main.c": "int main;\n"})
        self.task(who="lead")
        self.assertNotIn("new project", [task.get("fault") for task in self.book()["tasks"]])

    def test_a_dropped_research_stays_dropped(self):
        self.empty()
        self.task(who="lead")
        self.task("drop", "1", "A script of ten lines", who="lead")
        self.task(who="lead")
        self.assertEqual([(task["fault"], task["state"]) for task in self.book()["tasks"] if task.get("fault") == "new project"], [("new project", "dropped")])

    def took(self, seconds, kind="check"):
        """Three runs that took this long, and nothing older."""
        self.book(lambda book: book.update(events=[{"kind": kind, "at": time.time(), "seconds": seconds, "code": 0}] * 3))

    def repairs(self):
        self.task(who="lead")
        return [task for task in self.book()["tasks"] if task.get("fault") == "slow check"]

    def test_a_slow_build_is_one_step_and_again_only_when_much_slower(self):
        self.task("add", "Fix the door", who="lead")
        self.took(700, "proof")
        (step,) = self.repairs()
        self.assertIn("makes the quick build quick", step["words"][0])
        self.assertEqual(self.book()["tasks"][0]["id"], step["id"])  # Before the other work.
        self.assertEqual(len(self.repairs()), 1)
        self.book(lambda book: book["tasks"][0].update(state="accepted", closed=time.time() - 2 * 86400))
        self.took(900)
        self.assertEqual(self.repairs()[0]["state"], "accepted")
        self.took(1100)
        (again,) = self.repairs()
        self.assertEqual((again["state"], again["usual"]), ("open", 1100))

    def test_a_check_gets_one_repair_at_a_time(self):
        self.task(who="lead")
        self.took(700)
        (step,) = self.repairs()
        tools = self.repo.parent / "tools"
        self.write("cargo", "#!/bin/sh\nsleep 3\n", tools)
        (tools / "cargo").chmod(0o755)
        self.env["PATH"] = f"{tools}:{self.env['PATH']}"
        self.write(".agent.toml", f'check = "{self.check}"\ndaily = "cargo build --release"\n')
        self.git("commit", "-qam", "an optimized daily check")
        for _ in range(2):
            self.book(lambda book: book.update(daily=0))
            self.task("daily")
        faults = [task for task in self.book()["tasks"] if task.get("fault")]
        self.assertEqual([task["id"] for task in faults], [step["id"]])
        (also,) = faults[0]["words"][1:]
        self.assertTrue(also.startswith("Also in this check: The check or the daily check makes an optimized build"), also)

    def test_no_quick_build_step_where_testing_takes_long(self):
        self.task(who="lead")  # The list of tasks is there from here on.
        self.took(700)
        (step,) = self.repairs()  # The harness cannot tell which it is, so the step asks first.
        self.assertIn("whether building or testing takes it", step["words"][0])
        self.task("drop", str(step["id"]), "testing takes the time", who="lead")
        self.took(5000)
        self.assertEqual([task["state"] for task in self.repairs()], ["dropped"])

    def test_the_dearest_model_only_after_a_middle_one_failed(self):
        def start(key, who, name, code=0):
            session = f"{who}-0000-0000"
            note = self.repo.parent / f".claude/projects/app/{session}.jsonl"
            note.parent.mkdir(parents=True, exist_ok=True)
            note.write_text(f'{{"message":{{"model":"{name}"}}}}\n')
            self.env["CLAUDE_CODE_SESSION_ID"] = session
            return self.task("start", str(key), who=who, code=code)
        self.env.pop("CODEX_THREAD_ID", None)
        self.task("add", "Change a", "Change b")
        self.task(who="lead")
        self.assertIn("middle model", start(1, "w1", "claude-opus-5-6", code=1))
        self.assertEqual(self.one()["tries"], [])
        for who in ("w2", "w3"):  # Once can be an excuse.
            self.assertIn("middle model", start(1, "w1", "gpt-6.3-astra", code=1))
            start(1, who, "claude-sonnet-5-6")
            self.book(lambda book: book["tasks"][0]["tries"][-1].update(at=time.time() - 3600))
            self.task("stuck", "1", "It does not work", who=who, cwd=self.env_cache() / str(self.one()["slot"]))
        self.assertNotIn("middle model", start(1, "w1", "claude-opus-5-6", code=1))  # Only a reason is missing now.
        start(2, "lead", "claude-opus-5-6")  # Who works alone is not held up.

    def test_the_provider_with_the_most_left_works(self):
        def left(**each):
            state = {name: {"asked": time.time(), "at": time.time(), "week": week, "hours": hours} for name, (week, hours) in each.items()}
            self.write(".local/state/agent-harness/usage.json", json.dumps(state), self.repo.parent)

        def start(key, who, name, code=0):
            session = f"{who}-0000-0000"
            self.write(f".claude/projects/app/{session}.jsonl", f'{{"message":{{"model":"{name}"}}}}\n', self.repo.parent)
            self.env["CLAUDE_CODE_SESSION_ID"] = session
            return self.task("start", str(key), who=who, code=code)
        self.env.pop("CODEX_THREAD_ID", None)
        self.env.pop("CODEX_HOME", None)
        hooks = {"hooks": {"PreToolUse": [{"hooks": [{"command": "agent harness guard"}]}]}}
        for file in (".claude/settings.json", ".codex/hooks.json", ".gemini/config/hooks.json"):  # Only guarded apps get workers.
            self.write(file, json.dumps(hooks), self.repo.parent)
        self.write(".codex/config.toml", f'[hooks.state."{self.repo.parent}/.codex/hooks.json:pre_tool_use:0:0"]\ntrusted_hash = "x"\n', self.repo.parent)
        self.task("add", "Change a", "Change b")
        left(Claude=(88, None), Codex=(70, None), Google=(30, 87))
        self.assertIn("On Claude, others are refused", self.task(who="lead"))
        self.assertIn("again on Claude", start(1, "w1", "gpt-6.1-terra", code=1))
        self.assertEqual(self.one()["tries"], [])
        left(Claude=(88, 9), Codex=(83, 50), Google=(30, 87))  # Hardly anything of its five hours.
        self.assertIn("again on Codex", start(1, "w1", "claude-sonnet-5-6", code=1))
        start(1, "w1", "gpt-6.1-terra")
        left(Claude=(88, 9), Codex=(0, 50), Google=(30, 0))  # The only one with anything.
        start(2, "w2", "claude-sonnet-5-6")
        self.finish(1, "w1")
        self.write(".claude/projects/app/j-000-0000.jsonl", '{"model":"claude-opus-5-6"}', self.repo.parent)
        self.env["CLAUDE_CODE_SESSION_ID"] = "j-000-0000"
        self.assertIn("middle model", self.task("judge", who="j", code=1))

    def test_a_failed_task_goes_to_who_has_more_left(self):
        def left(**each):
            state = {name: {"asked": time.time(), "at": time.time(), "week": week, "hours": hours} for name, (week, hours) in each.items()}
            self.write(".local/state/agent-harness/usage.json", json.dumps(state), self.repo.parent)

        def start(who, name, code=0):
            session = f"{who}-0000-0000"
            self.write(f".claude/projects/app/{session}.jsonl", f'{{"message":{{"model":"{name}"}}}}\n', self.repo.parent)
            self.env["CLAUDE_CODE_SESSION_ID"] = session
            return self.task("start", "1", "--why", "another way", who=who, code=code)

        def tried(*tries):
            old = [{"who": "w0", "at": time.time() - 3600, "why": "", "failed": "the judge said: no", **each} for each in tries]
            self.book(lambda book: book["tasks"][0].update(state="open", slot=None, tries=old))
            return self.task(who="lead")
        for name in ("CODEX_THREAD_ID", "CODEX_HOME"):
            self.env.pop(name, None)
        hooks = {"hooks": {"PreToolUse": [{"hooks": [{"command": "agent harness guard"}]}]}}
        for file in (".claude/settings.json", ".codex/hooks.json"):
            self.write(file, json.dumps(hooks), self.repo.parent)
        self.write(".codex/config.toml", f'[hooks.state."{self.repo.parent}/.codex/hooks.json:pre_tool_use:0:0"]\ntrusted_hash = "x"\n', self.repo.parent)
        slugs = ("gpt-6.3-astra", "gpt-6.2-sol", "gpt-6.1-terra", "gpt-6-luna")
        self.write(".codex/models_cache.json", json.dumps({"models": [{"slug": slug} for slug in slugs]}), self.repo.parent)
        self.task("add", "Change a", "--as", "fix")
        left(Claude=(46, None), Codex=(92, None))
        sonnet, opus = {"model": "claude-sonnet-5-6"}, {"model": "claude-opus-5-6"}
        # As strong there as here, and the step up counts on.
        self.assertIn("failed 1 time on claude-sonnet-5-6: Codex is next, so start a NEW worker there, model gpt-6.2-sol, effort high.", tried({**sonnet, "effort": "medium"}))
        self.assertIn("model gpt-6.2-sol, effort xhigh.", tried({**sonnet, "effort": "medium"}, {**sonnet, "effort": "high"}))
        self.assertIn("but came nearer: Codex is next, so start a NEW worker there, model gpt-6.3-astra, effort high.", tried({**sonnet, "effort": "medium"}, {**opus, "effort": "high", "closer": "the colour"}))
        self.assertIn("model gpt-6.2-sol, effort medium.", tried({"model": "claude-haiku-5-5", "effort": "low"}))
        tried({**sonnet, "effort": "medium"})
        self.assertIn("again on Codex", start("w1", "claude-sonnet-5-6", code=1))
        start("w0", "claude-sonnet-5-6")  # The very worker who made it still knows the work.
        tried({**sonnet, "effort": "medium"})
        start("w2", "gpt-6.2-sol")
        # About as much left: it stays where it is, and nobody is sent back.
        left(Claude=(88, None), Codex=(92, None))
        self.assertIn("failed 1 time on claude-sonnet-5-6: start a NEW worker, same model, effort high.", tried({**sonnet, "effort": "medium"}))
        start("w3", "claude-sonnet-5-6")

    def test_everyone_sees_what_the_user_always_wants(self):
        self.task("always", "No windows on my screen", who="lead")
        self.task("add", "Change a")
        self.assertIn("No windows on my screen", self.task("start", "1", who="w1"))
        self.write("a.txt", "new\n", self.env_cache() / "1")
        self.task("done", "1", "Changed", cwd=self.env_cache() / "1", who="w1")
        self.assertIn("No windows on my screen", self.task("judge", who="j"))

    def test_a_standing_wish_goes_to_those_it_is_marked_for(self):
        self.assertIn("pass on in the words", self.task("always", "Say it shortly", who="lead"))
        self.book(lambda book: self.assertNotIn("always_for", book))  # A list as it was before there were marks.
        self.task("always", "Ask before you delete", "--for", "manager-only", who="lead")
        self.task("always", "Warm colours", "--for", "looked-at-work", who="lead")
        self.write("wish.png", "wanted", self.repo.parent)
        self.task("add", "Change a")
        self.task("add", "Make b look so", "--like", str(self.repo.parent / "wish.png"), "--apart")
        plain, looked = self.task("start", "1", who="w1"), self.task("start", "2", who="w2")
        for said, colours in ((plain, False), (looked, True)):
            self.assertIn("Say it shortly", said)
            self.assertEqual("Warm colours" in said, colours, said)
            self.assertNotIn("Ask before you delete", said)
            self.assertNotIn("is not for you", said)  # The manager has sorted them.
        slot = self.env_cache() / "1"
        self.write("a.txt", "new\n", slot)
        self.task("done", "1", "Changed", cwd=slot, who="w1")
        self.write("b.txt", "new\n", self.env_cache() / "2")
        self.task("done", "2", "Changed", cwd=self.env_cache() / "2", who="w2")
        judged = self.task("judge", who="j")  # Two tasks, and only one of them is looked at.
        self.assertEqual(judged.count("Say it shortly"), 1, judged)
        self.assertIn("Only for task 2, as that is looked at:\n  - Warm colours", judged)
        self.assertNotIn("Ask before you delete", judged)
        screen = self.task(who="lead")
        for part in ("- Say it shortly\n", "- Ask before you delete  [manager-only]", "- Warm colours  [looked-at-work]", "a mark says otherwise"):
            self.assertIn(part, screen)

    def test_a_wish_gets_its_mark_by_number_and_is_never_lost(self):
        self.task("always", "One", who="lead")
        self.task("always", "Two", who="lead")
        self.assertIn("is not for you", self.task("add", "Change a") and self.task("start", "1", who="w1"))
        self.assertIn("2. Two  [manager-only]", self.task("always", "2", "--for", "manager-only"))
        self.assertIn("2. Two  [manager-only]", self.task("always", "Two"))  # Said again, it keeps its mark.
        self.assertIn("Which one", self.task("always", "3", "--for", "manager-only", code=1))
        self.assertIn("--for is", self.task("always", "2", "--for", "me", code=1))
        self.assertIn("Which wish", self.task("always", "--for", "all-work", code=1))
        self.assertEqual("1. One\n2. Two", self.task("always", "2", "--for", "all-work").strip())
        self.task("always", "1", "--for", "manager-only")
        self.assertEqual("1. Two", self.task("always", "--drop", "1").strip())
        self.assertIn("1. Two\n2. One\nNot for all work?", self.task("always", "One"))  # A dropped wish leaves no mark behind.
        self.assertEqual(self.book()["always"], ["Two", "One"])

    def test_a_wish_for_the_manager_asks_no_photo_of_a_worker(self):
        self.write("wish.png", "wanted", self.repo.parent)
        picture = str(self.repo.parent / "wish.png")
        self.task("always", "All looks like a photo", "--for", "manager-only", who="lead")
        self.task("add", "Draw a stone", "--as", "art", "--like", picture)
        self.task("always", "1", "--for", "all-work", who="lead")
        self.assertIn("PHOTO", self.task("add", "Draw a tree", "--as", "art", "--like", picture, code=1))

    def test_the_start_text_says_each_thing_once(self):
        self.task("add", "Make a faster", "--as", "speed")
        self.task("add", "Why is b so", "--as", "answer")
        speed, answer = self.task("start", "1", who="w1"), self.task("start", "2", who="w2")
        for said in (speed, answer):
            self.assertNotIn("from ONE run, repair", said)  # Speed work says it itself, and an answer repairs nothing.
            self.assertIn("Wait in the call (10 min)", said)
        self.assertIn('agent task done 2 "THE RESULT"', answer)
        slot = self.env_cache() / "1"
        self.write("a.txt", "new\n", slot)
        self.task("proof", "1", "cat a.txt", cwd=slot, who="w1")
        self.task("done", "1", "Faster\nWish: none", cwd=slot, who="w1")
        self.task("done", "2", "Because.\nDetails:\nread it", cwd=self.env_cache() / "2", who="w2")
        judged = self.task("judge", who="j")
        self.assertNotIn("NO FILE WAS CHANGED", judged)  # An answer is meant to change none.
        self.task("judge", "1", "no", "broke: normal use is slower than before", "--checked", "the output and the change", who="j")
        again = self.task("start", "1", who="w3")
        self.assertEqual(again.count("broke: normal use is slower than before"), 1, again)

    def test_nobody_gives_up_after_a_minute(self):
        self.task("add", "Change a")
        self.task(who="lead")
        slot = self.begin()
        self.assertIn("Go on with it now", self.task("stuck", "1", "Not possible in this turn", who="w1", cwd=slot, code=1))
        self.assertEqual(self.one()["state"], "running")
        self.book(lambda book: book["tasks"][0]["tries"][-1].update(at=time.time() - 700))
        self.task("stuck", "1", "Three ways tried", who="w1", cwd=slot)
        slot = self.begin(1, "w2")
        self.task("stuck", "1", "TOOL MISSING: a way to bend stone", who="w2", cwd=slot)  # That is no excuse.

    def test_pictures_are_opened_before_anyone_says_that_they_are_right(self):
        def open_all(who, said):
            for picture in re.findall(r"^  (/\S+\.png)$", said, re.M):
                when = time.strftime("%Y-%m-%dT%H:%M:%S.000Z", time.gmtime())
                with open(self.repo.parent / f".codex/sessions/2026/12/30/rollout-{who}-0000-0000.jsonl", "a") as note:
                    note.write(json.dumps({"timestamp": when, "input": f'await tools.view_image({{path:"{picture}"}})'}) + "\n")

        def as_agent(who):
            self.env["CODEX_THREAD_ID"] = f"{who}-0000-0000"
            self.write(f".codex/sessions/2026/12/30/rollout-{who}-0000-0000.jsonl", '{"model":"gpt-6.1-terra"}\n', self.repo.parent)
        self.env.pop("CLAUDE_CODE_SESSION_ID", None)
        self.write("wish.png", "wanted", self.repo.parent)
        self.task("add", "Make it look so", "--like", str(self.repo.parent / "wish.png"), "--apart")
        as_agent("w1")
        slot = self.begin()
        self.task("proof", "1", "cat a.txt > ours.png; echo ours.png", cwd=slot, who="w1")
        self.write("a.txt", "new\n", slot)
        self.task("proof", "1", cwd=slot, who="w1")
        said = self.task("done", "1", "Changed", cwd=slot, who="w1", code=1)
        self.assertEqual(said.count(".png"), 2)
        open_all("w1", said)
        self.task("done", "1", "Changed", cwd=slot, who="w1")
        as_agent("j")
        self.assertIn("a sheet you made of several does not count", self.task("judge", who="j"))
        said = self.task("judge", "1", "yes", "--checked", "all of it", who="j", code=1)
        self.assertIn("You did not look", said)
        self.assertIn("a sheet you made of several does not count", said)
        open_all("j", said)
        self.assertIn("weakest", self.task("judge", "1", "yes", "--checked", "all of it", who="j", code=1))
        # What was accepted before is only needed to say that it fits there: a no is taken without it.
        self.write("other.png", "accepted", self.repo.parent)
        other = str(self.repo.parent / "other.png")
        self.book(lambda book: book.update(standard=[[99, other]]))
        self.assertIn(other, self.task("judge", "1", "yes", "--checked", "all of it", who="j", code=1))
        before = json.dumps(self.one())
        self.assertIn("Task 1: no", self.task("judge", "1", "no", "match: the edge is crooked", "--checked", "all of it", who="j"))
        self.book(lambda book: book.update(standard=[], tasks=[json.loads(before)]))
        yes = ("judge", "1", "yes", "--checked", "all of it", "--worst", "The edge is a little rough, which nobody minds")
        self.assertIn("first yes", self.task(*yes, who="j"))
        as_agent("k")
        self.task("judge", who="k")
        open_all("k", said)
        self.assertNotIn("first yes", self.task(*yes, who="k"))

    def test_a_proof_goes_on_without_its_worker(self):
        self.task("add", "Change a")
        slot, gate = self.begin(), self.repo.parent / "gate"
        command = f"echo x >> {gate}.runs; until [ -e {gate} ]; do sleep 0.1; done; echo it works"
        worker = subprocess.Popen([AGENT, "task", "proof", "1", command], cwd=slot, env={**self.env, "T3CODE_THREAD_ID": "w1"}, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
        self.until(lambda: Path(f"{gate}.runs").exists())
        self.assertIn("so its worker is there", self.task("stuck", "1", "gone", "--ended", who="lead", code=1))
        os.killpg(worker.pid, signal.SIGKILL)
        worker.wait()
        gate.touch()
        said = self.task("proof", "1", command, cwd=slot, who="w1")
        self.assertIn("you started before", said)
        self.assertIn("it works", said)
        self.assertEqual(Path(f"{gate}.runs").read_text(), "x\n")
        self.assertNotIn("you started before", self.task("proof", "1", cwd=slot, who="w1"))

    def test_a_new_manager_needs_no_explanation(self):
        self.task("goal", "A shop that sells", who="old")
        self.task("always", "Never push", who="old")
        self.task("always", "Leads on the light model", who="old")
        said = self.task(who="new")
        for part in ("GOAL: A shop that sells", "- Never push", "- Leads on the light model", '"you are the manager"'):
            self.assertIn(part, said)

    def test_work_goes_on_until_the_goal_is_reached(self):
        self.assertIn("Ask them once what they want", self.task())
        self.task("goal", "A shop that sells")
        self.assertIn("Compare the project with the goal", self.task())
        self.task("add", "A page")
        self.assertNotIn("Compare the project with the goal", self.task())
        self.task("drop", "1", "no")
        self.assertIn("Compare the project with the goal", self.task())
        self.task("goal", "--reached")
        said = self.task()
        self.assertNotIn("GOAL", said)
        self.assertIn("Nothing for you to do", said)

    def note(self, **entry):
        """What the app saves in its session file."""
        stamp = datetime.now(timezone.utc).isoformat().replace("+00:00", "Z")
        path = Path(self.env["HOME"]) / ".claude/projects/app/session-1.jsonl"
        path.parent.mkdir(parents=True, exist_ok=True)
        with open(path, "a") as notes:
            notes.write(json.dumps({"timestamp": stamp, **entry}) + "\n")

    def in_a_session(self):
        self.env.update(CLAUDE_CODE_SESSION_ID="session-1", CODEX_THREAD_ID="", AGENT_ID="")

    def test_the_lead_gets_its_long_texts_again_only_after_a_compaction(self):
        self.in_a_session()
        self.task("add", "Fix the door", who="lead")
        self.task("always", "Use oak", who="lead")
        whole = ("Did the user write?", "Use oak", "Workers and judges only run commands")
        for _ in range(2):  # No session file: whole each time.
            said = self.task(who="lead")
            for part in whole:
                self.assertIn(part, said)
        self.note(type="user")
        self.task(who="lead")
        self.note(type="user", message={"content": 'They wrote "compact_boundary".'})
        said = self.task(who="lead")
        for part in whole:
            self.assertNotIn(part, said)
        for part in ("All of it again: agent task help", "from the first screen still count", "its whole message the line under it"):
            self.assertIn(part, said)
        said = self.task("help", who="lead")
        self.assertIn("Did the user write?", said)
        self.assertIn("Use oak", said)
        self.note(type="system", subtype="compact_boundary")
        said = self.task(who="lead")
        for part in whole:
            self.assertIn(part, said)

    def test_a_helper_never_takes_the_place_of_the_lead(self):
        self.task("add", "Fix the door", who="lead")
        self.task(who="lead")
        helper = "thread:delegated-task:one"
        for who, agent in (("lead", "sub"), (helper, "")):
            self.env["AGENT_ID"] = agent
            said = self.task(who=who)
            self.assertIn("You are a helper", said)
            self.assertNotIn("Fix the door", said)
            self.assertEqual(self.book()["manager"], "lead")
        self.env["AGENT_ID"] = ""
        self.assertIn("THE MANAGER", self.task(who="lead"))
        self.assertIn("Fix the door", self.task("show", "1", who=helper))
        self.assertIn("THE MANAGER", self.task(who="another"))  # A new thread of the user's may take over.
        self.book(lambda book: book.pop("manager"))
        self.assertIn("THE MANAGER", self.task(who=helper))  # Nobody leads yet: it was started for that.

    def test_a_fresh_context_in_the_same_thread_is_still_the_manager(self):
        self.task("add", "Fix the door")
        self.in_a_session()
        self.note(type="user")
        self.task(who="lead")
        self.task("start", "1", who="w1")
        self.assertIn("All of it again", self.task(who="lead"))  # The short one.
        running = self.book()["tasks"][0]["tries"]
        self.env["CLAUDE_CODE_SESSION_ID"] = "session-2"
        self.write(".claude/projects/app/session-2.jsonl", "", Path(self.env["HOME"]))

        def guard(tool, **given):
            said = {"tool_name": tool, "tool_input": given, "session_id": "session-2", "cwd": str(self.repo)}
            return subprocess.run([AGENT, "harness", "guard"], env=self.env, cwd=self.repo, input=json.dumps(said), capture_output=True, text=True)
        self.assertEqual(guard("Bash", command="agent task").returncode, 0)  # Its first step.
        said = self.task(who="lead")
        self.assertNotIn("All of it again", said)
        self.assertIn("Did the user write?", said)
        book = self.book()
        self.assertEqual((book["manager"], book["sessions"]), ("lead", ["session-2"]))  # Workers report hand-ins to the manager.
        self.assertEqual((book["tasks"][0]["state"], book["tasks"][0]["tries"]), ("running", running))
        self.assertIn("You are the manager", guard("Write", file_path=str(self.repo / "a.txt")).stderr)

    def test_a_judge_gets_its_long_texts_once_and_show_only_what_is_new(self):
        self.task("add", "Fix the door")
        self.finish()
        self.in_a_session()
        self.note(type="user")
        self.assertIn("Only stop for failure in normal use", self.task("judge", who="j"))
        said = self.task("judge", who="j")
        self.assertIn("Next to judge", said)
        self.assertNotIn("Only stop for failure in normal use", said)
        self.assertIn("The user said", said)  # The task itself comes each time.
        self.assertIn("as your screen showed it", self.task("show", "1", who="j"))
        self.assertIn("The user said", self.task("show", "1", who="other"))
        self.note(type="compacted", payload={})
        self.assertIn("The user said", self.task("show", "1", who="j"))
        self.assertIn("Only stop for failure in normal use", self.task("judge", who="j"))

    def test_standing_wishes_can_be_seen_and_dropped(self):
        self.task("always", "One")
        self.task("always", "One")
        self.assertIn("2. Two", self.task("always", "Two"))
        self.assertIn("Which one", self.task("always", "--drop", "3", code=1))
        self.assertEqual("1. Two", self.task("always", "--drop", "1").strip())
        self.assertIn("at most", self.task("goal", "x" * 1001, code=1))

    def test_a_worker_cannot_change_them(self):
        self.task("add", "A page")
        slot = self.begin()
        self.assertIn("Only the manager", self.task("goal", "Mine", cwd=slot, who="w1", code=1))


if __name__ == "__main__":
    unittest.main()
