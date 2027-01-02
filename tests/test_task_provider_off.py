"""The user says an app does not work: its provider is left out, everywhere and until they say otherwise."""

import json
import time
import unittest

from task_case import AGENT, TaskCase

DAY = 86400


class Off(TaskCase):
    def setUp(self):
        super().setUp()
        (self.home / ".gemini/antigravity-cli/x").unlink()
        (self.home / ".gemini/antigravity-cli").rmdir()  # Or the real one here would be asked.

    def weeks(self, google=(23, 43 * 3600), **each):
        """What each has left and when it ends: Google in its last day or two, as on the day this was wanted."""
        now = time.time()
        each = {"Claude": (80, 6 * DAY), "Codex": (60, 5 * DAY), "Google": google, **each}
        state = {name: {"asked": now, "at": now, "week": week, "ends": int(now + ends), "hours": None} for name, (week, ends) in each.items() if week is not None}
        self.write(".local/state/agent-harness/usage.json", json.dumps(state), self.home)

    def usage(self, *args, code=0, **more):
        return self.call([AGENT, "usage", *args], more.get("cwd"), more.get("who"), code).strip()

    def test_it_counts_as_run_out_until_switched_on_again(self):
        for left in (43, 20):
            self.weeks(google=(23, left * 3600))
            self.assertIn("Use Google.", self.usage()) if left == 20 else None
            self.assertEqual(self.usage("off", "google"), "Google is off for every project on this computer until `agent usage on Google`. Nothing new starts on it.")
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

    def test_neither_work_nor_a_review_goes_to_it(self):
        self.weeks(google=(50, 20 * 3600))
        self.new("Change a")
        self.assertIn(": Google, model", self.task(who="lead"))
        self.usage("off", "Google", who="lead")
        self.assertIn(": Claude, model", self.task(who="lead"))
        self.begin()
        self.assertIn("No other provider had room to review it", self.item(1, "a.txt", "x\n"))

    def test_only_the_lead_or_the_user_switches(self):
        self.new("Change a")
        self.task(who="lead")
        slot = self.begin(1, "w1")
        for who, cwd in (("w1", slot), ("j", None), ("lead", slot)):
            self.assertIn("Only the manager or the user", self.usage("off", "Google", who=who, cwd=cwd, code=1))
        self.env["AGENT_ID"] = "helper"
        self.assertIn("Only the manager or the user", self.usage("off", "Google", who="lead", code=1))
        del self.env["AGENT_ID"]
        self.usage("off", "Google", who="lead")
        self.usage("on", "Google", cwd=self.home)  # The user's own terminal, anywhere.

if __name__ == "__main__":
    unittest.main()
