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
            self.weeks(google=(None, 0), Codex=(23, left * 3600))
            self.assertEqual(self.usage("off", "codex"), "Codex is off for every project on this computer until `agent usage on Codex`. Nothing new starts on it.")
            said = self.usage()
            self.assertIn("Use Claude.", said)
            self.assertIn("Codex off, by the user, 0m ago", said)
            self.assertEqual(self.usage("on", "Codex"), "Codex is on again.")
            self.assertNotIn("off", self.usage())
        self.weeks()
        self.assertEqual(self.usage("off", "Gemini", code=1), "agent task: There is no Gemini. The providers: Claude, Codex, Google.")
        self.usage("off", "Google")
        self.usage("off", "Codex")
        self.assertIn("Claude stays on", self.usage("off", "Claude", code=1))
        self.assertIn("usage [off NAME | on NAME]", self.usage("of", "Google", code=1))

    def agy(self, own, lent):
        """Antigravity as it answers, with what is left of both its limits: (week, five hours) each, as parts of one."""
        bucket = lambda window, left: {"window": window, "remaining_fraction": left, "reset_time": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(time.time() + 3 * DAY))}
        groups = [{"name": name, "buckets": [bucket("weekly", week), bucket("5h", hours)]} for name, (week, hours) in (("Gemini Models", own), ("Claude and GPT models", lent))]
        self.write("agy", f"#!/bin/sh\necho asked >> {self.home}/asked\necho '{json.dumps({'command': {'data': {'groups': groups}}})}'\n", self.home / "tools")
        (self.home / "tools/agy").chmod(0o755)
        (self.home / ".gemini/antigravity-cli").mkdir(parents=True, exist_ok=True)
        if not self.env["PATH"].startswith(str(self.home)):
            self.env["PATH"] = f"{self.home / 'tools'}:{self.env['PATH']}"
        self.older(asked=0)

    def older(self, **how):
        file = self.home / ".local/state/agent-harness/usage.json"
        known = json.loads(file.read_text())
        for name in ("Google", "Antigravity"):
            known.setdefault(name, {}).update(how)
        file.write_text(json.dumps(known))

    def test_what_antigravity_lends_goes_first_until_it_is_used_up(self):
        self.weeks()
        self.write(".t3/caches/antigravity.json", json.dumps({"models": [{"slug": slug} for slug in ("gemini-4-neon", "gemini-helium", "claude-opus-5-5", "claude-sonnet-5-5")]}), self.home)
        self.new("Change a")
        first = "Antigravity, model claude-sonnet-5-5, effort medium"
        # However little is left, and however much another has that ends sooner. Then, without anybody's word, no more.
        for lent, says in (((1, 1), first), ((0.01, 0.01), first), ((0.5, 0), ": Claude, model"), ((0, 1), ": Claude, model"), ((1, 1), first)):
            self.agy((0, 0), lent)
            self.assertIn(says, self.task(who="lead"), lent)
        self.assertIn("Use what Antigravity has of other makers' models, before all else. Left of the week: ", self.usage())
        # Its work is looked at by another maker. Where none has room, by a lent one.
        self.env["ANTIGRAVITY_CONVERSATION_ID"] = "w"  # It tells no command which model runs it.
        self.begin()
        self.assertIn("Handed in", self.item(1, "a.txt", "x\n"))
        del self.env["ANTIGRAVITY_CONVERSATION_ID"]
        self.assertEqual(self.one()["tries"][0]["model"], "claude-sonnet-5-5")
        self.assertIn("Antigravity, model claude-opus-5-5, effort medium", self.task(who="lead"))
        self.task("fail", "1", "1", "no", who="r1")
        self.assertIn("model claude-sonnet-5-5, effort high", self.task(who="lead"))

    def test_antigravity_is_never_off_for_good(self):
        self.weeks()
        self.agy((0.5, 0.5), (0.4, 0))
        said = self.usage("off", "antigravity")
        self.assertIn("never switched off for good. It is left alone for 1h, and then used again by itself. It says: ", said)
        self.assertIn("other makers 40%, 0% of its 5 hours", said)
        self.assertIn("Google did not work, and is tried again in", self.usage())
        self.assertNotIn("Use Google", self.usage())
        (self.home / "asked").unlink()
        self.older(off=time.time() - 3601, asked=0)  # An hour later, or switched off by an earlier harness.
        self.assertIn("Google 50%", self.usage())
        self.assertTrue((self.home / "asked").exists())
        # It is out anyway: nothing has to be switched, its limit brings it back.
        self.agy((0, 0), (0, 0))
        self.assertIn("used again by itself once its limit resets", self.usage("off", "Google"))
        self.agy((0.9, 0.9), (0, 0))
        self.assertIn("Google 90%", self.usage())
        # A worker that ends at once although something is left: a pause, without anybody's word.
        self.new("Change a")
        self.env["ANTIGRAVITY_CONVERSATION_ID"] = "w"
        self.begin()
        del self.env["ANTIGRAVITY_CONVERSATION_ID"]
        self.assertNotIn(": Google, model", self.task("gone", "1", who="lead"))
        self.assertIn("Google did not work", self.usage())

    def test_neither_work_nor_a_review_goes_to_it(self):
        self.weeks(google=(50, 20 * 3600), Codex=(None, 0))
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
