"""The user says an app does not work: its provider is left out, everywhere and until they say otherwise."""

import json
import time
import unittest

from task_case import AGENT, TaskCase

DAY = 86400
WORKERS = {"Claude": "claude-sonnet-9", "Codex": "gpt-9-terra", "Google": "gemini-9-flash-medium"}


class Off(TaskCase):
    def setUp(self):
        super().setUp()
        self.home = self.repo.parent
        for app in ("settings", ".gemini/config/hooks"):  # Only guarded apps get workers.
            self.write(f"{app if '/' in app else '.claude/' + app}.json", '{"hooks": "agent harness guard"}', self.home)

    def weeks(self, google=(23, 43 * 3600), **each):
        """What each has left and when it ends: Google in its last day or two, as on the day this was wanted."""
        now = time.time()
        each = {"Claude": (80, 6 * DAY), "Codex": (60, 5 * DAY), "Google": google, **each}
        state = {name: {"asked": now, "at": now, "week": week, "ends": int(now + ends), "hours": None} for name, (week, ends) in each.items() if week is not None}
        self.write(".local/state/agent-harness/usage.json", json.dumps(state), self.home)

    def usage(self, *args, code=0, **more):
        return self.call([AGENT, "usage", *args], more.get("cwd"), more.get("who"), code).strip()

    def on(self, name):
        """The agents that run from here on are of this provider."""
        self.env["AGENT_MODEL"] = WORKERS[name]

    def test_it_counts_as_run_out_until_switched_on_again(self):
        for left in (43, 20):
            self.weeks(google=(23, left * 3600))
            self.assertIn("Use Google.", self.usage()) if left == 20 else None
            self.assertEqual(self.usage("off", "google"), "Google is off for every project on this computer until `agent usage on Google`. Its agents at work hand in and stop.")
            said = self.usage()
            self.assertIn("Use Claude.", said)
            self.assertIn("Google off, by the user, 0m ago", said)
            self.assertEqual(self.usage("on", "Google"), "Google is on again.")
            self.assertNotIn("off", self.usage())

    def test_names_and_all_three(self):
        self.weeks()
        self.assertEqual(self.usage("off", "Gemini", code=1), "agent task: There is no Gemini. The providers: Claude, Codex, Google.")
        self.usage("off", "Google")
        self.usage("off", "Codex")
        self.assertIn("Claude stays on", self.usage("off", "Claude", code=1))
        self.assertIn("usage [off NAME | on NAME]", self.usage("of", "Google", code=1))

    def test_a_refresh_neither_asks_nor_forgets(self):
        (self.home / ".gemini/antigravity-cli").mkdir(parents=True)
        tools = self.home / "tools"
        self.write("agy", f"#!/bin/sh\ntouch {self.home}/asked\n", tools)
        (tools / "agy").chmod(0o755)
        self.env["PATH"] = f"{tools}:{self.env['PATH']}"
        file = self.home / ".local/state/agent-harness/usage.json"
        self.usage("off", "Google")  # No numbers for it at all.
        self.assertIn("Google off, by the user", self.usage())
        self.assertFalse((self.home / "asked").exists())
        kept = json.loads(file.read_text())
        kept["Google"].update(asked=0, at=0, week=23)
        file.write_text(json.dumps(kept))
        self.assertIn("Google off, by the user", self.usage())
        self.assertIn("off", json.loads(file.read_text())["Google"])
        self.assertFalse((self.home / "asked").exists())
        self.usage("on", "Google")
        self.usage()
        self.assertTrue((self.home / "asked").exists())

    def test_workers_and_the_lead_follow(self):
        self.task("add", "Change a", "Change b", "Change c")
        self.task(who="lead")
        for left in (43, 20):
            self.weeks(google=(23, left * 3600))
            self.usage("off", "Google", who="lead")
            screen = self.task(who="lead")
            self.assertIn("On Claude, others are refused", screen)
            self.assertIn("Google off, by the user", screen)
            self.on("Google")
            self.assertEqual(self.task("start", "1", who="g", code=1).strip(), "agent task: Google is switched off by the user. Do not work on it. Report exactly this and stop: start task 1 again on Claude.")
            self.usage("on", "Google", who="lead")
        self.weeks(google=(23, 20 * 3600))
        del self.env["AGENT_MODEL"]
        self.write(".claude/projects/app/cccc-0000-0000.jsonl", "{\"model\":\"claude-sonnet-9\"}", self.home)
        self.env["CLAUDE_CODE_SESSION_ID"] = "cccc-0000-0000"
        self.assertIn("again on Google", self.task("start", "1", who="c", code=1))
        self.usage("off", "Google", who="lead")
        self.task("start", "1", who="c")
        self.usage("on", "Google", who="lead")
        self.assertIn("On Google, others are refused", self.task(who="lead"))

    def test_work_in_hand_is_told_to_stop_and_may_be_handed_in(self):
        self.task("add", "Change a")
        self.task(who="lead")
        self.weeks(google=(23, 20 * 3600))
        self.on("Google")
        slot = self.begin(1, "g")
        self.usage("off", "Google", who="lead")
        self.assertIn("Google is switched off by the user. Hand in what you have, then stop. The next one runs on Claude.", self.task(cwd=slot, who="g"))
        self.write("a.txt", "fixed\n", slot)
        self.task("done", "1", "Fix it", cwd=slot, who="g")
        self.assertEqual(self.one()["state"], "judging")

    def test_the_judge_is_never_the_maker(self):
        self.task("add", "Change a")
        self.task(who="lead")
        for maker, other in (("Codex", "Claude"), ("Claude", "Codex")):
            self.weeks(**{other: (50, 5 * DAY)})
            self.on(maker)
            self.book(lambda book: book["tasks"][0].update(state="judging", tries=[{"who": "w", "at": time.time(), "why": "", "model": WORKERS[maker]}], looked=None))
            self.usage("off", "Google", who="lead")
            screen = self.task(who="lead")
            self.assertIn(f"on {other}, new after 20 tasks", screen)
            self.assertIn("such as Sonnet or Sol", screen)
            self.on("Google")
            self.assertEqual(self.task("judge", who="j", code=1).strip(), f"agent task: Google is switched off by the user. Look at nothing. Report exactly this and stop: send the same to a new judge on {other}.")
        # Made by all that are left: a new one.
        self.weeks()
        self.usage("off", "Google", who="lead")
        self.usage("off", "Codex", who="lead")
        self.assertIn("a NEW agent that did not work on it, on Claude, new after", self.task(who="lead"))
        self.assertIn("such as Sonnet, medium", self.task(who="lead").replace(" or Neon", ""))

    def test_a_failed_task_is_not_sent_to_the_model_of_an_app_that_is_off(self):
        self.task("add", "Change a")
        self.task(who="lead")
        self.weeks(google=(23, 20 * 3600))
        self.book(lambda book: book["tasks"][0].update(tries=[{"who": "w", "at": time.time(), "why": "", "failed": "no", "model": "gemini-9-flash", "effort": "low"}]))
        self.assertIn("on gemini-9-flash: start a NEW worker, same model", self.task(who="lead"))
        self.usage("off", "Google", who="lead")
        said = self.task(who="lead")
        self.assertIn("on gemini-9-flash: Claude is next, so start a NEW worker there, model sonnet, effort high.", said)

    def test_no_warning_that_it_does_not_answer(self):
        (self.home / ".gemini/antigravity-cli").mkdir(parents=True)
        self.weeks()
        file = self.home / ".local/state/agent-harness/usage.json"
        kept = json.loads(file.read_text())
        kept["Google"]["failing"] = time.time() - 2 * DAY
        file.write_text(json.dumps(kept))
        self.assertIn("cannot be read", self.task(who="lead"))
        self.usage("off", "Google")
        self.assertNotIn("cannot be read", self.task(who="lead"))

    def test_only_the_lead_or_the_user_switches(self):
        self.task("add", "Change a")
        self.task(who="lead")
        slot = self.begin(1, "w1")
        for who, cwd in (("w1", slot), ("j", None), ("lead", slot)):
            self.assertIn("Only the manager or the user", self.usage("off", "Google", who=who, cwd=cwd, code=1))
        self.env["AGENT_ID"] = "helper"
        self.assertIn("Only the manager or the user", self.usage("off", "Google", who="lead", code=1))
        del self.env["AGENT_ID"]
        self.usage("off", "Google", who="lead")
        self.usage("on", "Google", cwd=self.home)  # The user's own terminal, anywhere.

    def test_the_lead_finds_it(self):
        self.assertIn("The user says an app does not work or is not to be used: agent usage off NAME", self.task("help"))
        self.assertNotIn("usage off", self.task(who="lead"))


if __name__ == "__main__":
    unittest.main()
