"""The user says an app does not work: its provider is left out, everywhere and until they say otherwise."""

import calendar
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
        self.older(off=time.time() - 3601, until=0, asked=0)  # An hour later, or switched off by an earlier harness.
        self.assertIn("Google 50%", self.usage())
        self.assertTrue((self.home / "asked").exists())
        # It is out anyway: nothing has to be switched, its limit brings it back.
        self.agy((0, 0), (0, 0))
        self.assertIn("used again by itself once its limit resets", self.usage("off", "Google"))
        self.agy((0.9, 0.9), (0, 0))
        self.assertIn("Google 90%", self.usage())
        # A worker that ends at once although something is left: a pause, without anybody's word. The second one is longer.
        self.new("Change a")
        for left in ("9m", "59m"):
            self.env["ANTIGRAVITY_CONVERSATION_ID"] = "w"
            self.begin()
            del self.env["ANTIGRAVITY_CONVERSATION_ID"]
            self.assertNotIn(": Google, model", self.task("gone", "1", who="lead"))
            self.assertIn(f"Google did not work, and is tried again in {left}", self.usage())
            self.older(until=time.time() - 1)
        # One that was named and never began is known as well.
        self.assertIn(": Google, model", self.task(who="lead"))
        self.assertNotIn(": Google, model", self.task("gone", "1", who="lead"))

    def alter(self, change):
        file = self.repo / ".git/agent/tasks.json"
        book = json.loads(file.read_text())
        change(book["tasks"][0])
        file.write_text(json.dumps(book))

    def test_a_limit_met_later_sends_the_next_one_elsewhere_at_the_same_size(self):
        """As it happened: the app was asked just before without an answer, and its old number said that much was left."""
        self.weeks(google=(90, 5 * DAY), Claude=(50, 6 * DAY), Codex=(40, 5 * DAY))
        self.write(".t3/caches/antigravity.json", json.dumps({"models": [{"slug": slug} for slug in ("gemini-4-neon", "gemini-helium", "claude-opus-5-5", "claude-sonnet-5-5")]}), self.home)
        self.new("Change a")
        for fails, lent, own in ((0, "claude-sonnet-5-5, effort medium", "gemini-helium, effort medium"), (1, "claude-sonnet-5-5, effort high", "gemini-helium, effort xhigh"), (2, "claude-opus-5-5, effort high", "gemini-4-neon, effort high")):
            self.agy((0.9, 0.9), (0.7, 0.4))
            self.alter(lambda task: task.update(fails=fails))
            self.assertIn(f"Antigravity, model {lent}", self.task(who="lead"))
            self.env["ANTIGRAVITY_CONVERSATION_ID"] = "w"
            self.begin(who=f"w{fails}")
            del self.env["ANTIGRAVITY_CONVERSATION_ID"]
            self.assertIn(self.one()["tries"][-1]["model"], lent)
            self.alter(lambda task: task["tries"][-1].update(at=time.time() - 1400))
            self.agy((0.9, 0.9), (0.5, 0))
            self.older(asked=time.time() - 60, at=time.time() - 2400)
            self.assertIn(f": Google, model {own}", self.task("gone", "1", who="lead"))
        # It gives no answer: left alone until it does. A silent one is asked again soon, and what it said before stays.
        self.agy((0.9, 0.9), (0.5, 0.5))
        self.assertIn("Antigravity, model", self.task(who="lead"))
        self.env["ANTIGRAVITY_CONVERSATION_ID"] = "w"
        self.begin(who="w4")
        del self.env["ANTIGRAVITY_CONVERSATION_ID"]
        self.alter(lambda task: task["tries"][-1].update(at=time.time() - 1400))
        self.write("agy", "#!/bin/sh\nexit 1\n", self.home / "tools")
        self.older(asked=0, at=time.time() - 2400)
        self.assertNotIn("Antigravity, model", self.task("gone", "1", who="lead"))
        self.assertIn("other makers did not work, and is tried again in", self.usage())
        # One that answered only a moment ago, and then no more, is known to be silent too. A slow one is not asked so soon.
        self.agy((0.9, 0.9), (0.5, 0.5))
        self.older(asked=time.time() - 31, slow=True)
        self.assertNotIn("Antigravity, model", self.task(who="lead"))
        self.older(slow=False)
        self.assertIn("Antigravity, model", self.task(who="lead"))
        self.env["ANTIGRAVITY_CONVERSATION_ID"] = "w"
        self.begin(who="w5")
        del self.env["ANTIGRAVITY_CONVERSATION_ID"]
        self.alter(lambda task: task["tries"][-1].update(at=time.time() - 1400))
        self.write("agy", "#!/bin/sh\nexit 1\n", self.home / "tools")
        self.older(asked=time.time() - 15, at=time.time() - 15)
        self.assertNotIn("Antigravity, model", self.task("gone", "1", who="lead"))
        # While its app is asked, its work gets through and a reviewer begins: that one stays.
        self.agy((0.9, 0.9), (0.5, 0.5))
        self.assertIn("Antigravity, model", self.task(who="lead"))
        self.env["ANTIGRAVITY_CONVERSATION_ID"] = "w"
        self.begin(who="w6")
        del self.env["ANTIGRAVITY_CONVERSATION_ID"]
        file = self.repo / ".git/agent/tasks.json"
        book = json.loads(file.read_text())
        book["tasks"][0].update(state="review", reviewer="r9", looks={"app": "Claude", "model": "claude-opus-5-5", "at": time.time()})
        self.write("later.json", json.dumps(book), self.home)
        self.write("agy", f"#!/bin/sh\ncp {self.home}/later.json {file}\nexit 1\n", self.home / "tools")
        self.older(asked=0)
        self.assertIn("claude-opus-5-5 reviews it", self.task("gone", "1", who="lead"))
        self.assertEqual(self.one()["reviewer"], "r9")

    def test_a_reviewer_that_meets_its_limit_is_followed_by_one_of_the_same_size(self):
        self.weeks(google=(90, 5 * DAY), Claude=(50, 6 * DAY), Codex=(None, 0))
        self.write(".t3/caches/antigravity.json", json.dumps({"models": [{"slug": slug} for slug in ("gemini-4-neon", "gemini-helium", "claude-opus-5-5", "claude-sonnet-5-5")]}), self.home)
        self.agy((0.9, 0.9), (0.5, 0.5))
        self.new("Change a", "Change b")
        for key in (1, 2):
            self.begin(key, f"w{key}")
        # Nobody told what Google has left: it is asked to review all the same, and nothing lands without that.
        file = self.home / ".local/state/agent-harness/usage.json"
        known = json.loads(file.read_text())
        self.write("agy", "#!/bin/sh\nexit 1\n", self.home / "tools")
        file.write_text(json.dumps({"Claude": known["Claude"]}))
        self.assertIn("Handed in", self.item(1, "a.txt", "x\n"))
        # That one never answers, and ends at once: not the same one again and again.
        self.assertIn(": Google, model gemini-4-neon", self.task(who="lead"))
        self.assertNotIn(": Google, model", self.task("gone", "1", who="lead"))
        self.agy((0.9, 0.9), (0.5, 0.5))
        # A review needs another maker, so all are asked whose numbers are old, also while something is lent.
        self.write("claude", f"#!/bin/sh\ntouch {self.home}/claude-asked\necho 'Current week (all models): 50% used'\n", self.home / "tools")
        (self.home / "tools/claude").chmod(0o755)
        known["Claude"].update(asked=time.time() - 9000, at=time.time() - 9000)
        file.write_text(json.dumps(known))
        self.assertRegex(self.task(who="lead"), "Start a NEW reviewer.*: Google, model gemini-4-neon")
        self.assertTrue((self.home / "claude-asked").exists())
        self.env["ANTIGRAVITY_CONVERSATION_ID"] = "r"
        self.task("review", "1", who="r1")
        del self.env["ANTIGRAVITY_CONVERSATION_ID"]
        self.alter(lambda task: task["looks"].update(at=time.time() - 1400))
        self.env["ANTIGRAVITY_CONVERSATION_ID"] = "r"
        self.task("review", "1", who="r1")  # Once more, as its app cut its memory short: still the same one.
        del self.env["ANTIGRAVITY_CONVERSATION_ID"]
        said = self.task(who="lead")
        self.assertIn("gemini-4-neon reviews it, since 23 min", said)
        self.assertNotIn("DO NOW", said)
        self.agy((0.9, 0), (0.5, 0.5))
        self.assertRegex(self.task("gone", "1", who="lead"), "Start a NEW reviewer.*: Antigravity, model claude-opus-5-5")
        # Nobody has anything left: nothing starts, nothing lands without its review, and it says who is back first.
        self.agy((0.9, 0), (0.5, 0))
        known = json.loads(file.read_text())
        known["Claude"].update(hours=0, back=int(time.time() + 9000))
        file.write_text(json.dumps(known))
        for t3 in (False, True):
            if t3:
                self.write(".t3/userdata/settings.json", "{}", self.home)
            said = self.task(who="lead")
            self.assertIn('NO USAGE LEFT at any provider, so these wait: 1 "', said)
            self.assertIn("First back: Claude, at", said)
            self.assertNotIn("DO NOW", said)
            self.assertNotIn("Nothing is open", said)
            self.assertEqual("schedule_task" in said, t3)
        # There it goes on by itself: one wake-up a minute after, the same one however often this is said.
        call = json.loads(next(line for line in said.splitlines() if '"runAt"' in line))
        self.assertEqual(call["schedule"], {"type": "once", "runAt": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(known["Claude"]["back"] + 60))})
        self.assertIn(call["clientRequestId"], self.task(who="lead"))
        # What is lent is back sooner. That helps only where there is a model of another maker.
        lent = json.loads(file.read_text())
        lent["Antigravity"]["back"] = int(time.time() + 600)
        file.write_text(json.dumps(lent))
        self.assertIn("First back: Antigravity, at", self.task(who="lead"))
        models = self.home / ".t3/caches/antigravity.json"
        kept = models.read_text()
        models.unlink()
        self.assertIn("First back: Claude, at", self.task(who="lead"))
        models.write_text(kept)
        # Its limit begins anew while the app's own still holds: the app is asked at once.
        lent["Antigravity"].update(asked=time.time() - 60, back=int(time.time()) - 5)
        file.write_text(json.dumps(lent))
        (self.home / "asked").unlink()
        self.task(who="lead")
        self.assertTrue((self.home / "asked").exists())
        self.assertIn("Every provider has run out of usage", self.task("land", "1", who="lead", code=1))
        self.assertIn("Handed in", self.item(1, "b.txt", "x\n", who="w2", key=2))
        # The limit begins anew: what was said before that no longer counts, however fresh. Still nothing? Later, never in the past.
        known["Claude"].update(asked=time.time() - 60, at=time.time() - 60, back=int(time.time()) - 5)
        for used, says in ((100, "NO USAGE LEFT"), (50, "DO NOW")):
            file.write_text(json.dumps({**json.loads(file.read_text()), "Claude": known["Claude"]}))
            self.write("claude", f"#!/bin/sh\necho 'Current session: {used}% used'\necho 'Current week (all models): 50% used'\n", self.home / "tools")
            said = self.task(who="lead")
            self.assertIn(says, said)
            if used == 100:
                call = json.loads(next(line for line in said.splitlines() if '"runAt"' in line))
                self.assertGreater(calendar.timegm(time.strptime(call["schedule"]["runAt"], "%Y-%m-%dT%H:%M:%SZ")), time.time() + 60)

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
