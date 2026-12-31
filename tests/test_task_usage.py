"""Which provider works next: what would be left unused at the end of its week goes first."""

import calendar
import json
import time
import unittest

from task_case import AGENT, TaskCase

DAY = 86400


class Usage(TaskCase):
    def setUp(self):
        super().setUp()
        self.home = self.repo.parent
        for app in (".claude", ".gemini/config"):  # Only guarded apps get workers.
            self.write(f"{app}/{'settings' if app == '.claude' else 'hooks'}.json", '{"hooks": "agent harness guard"}', self.home)

    def weeks(self, **each):
        """NAME=(percent of the week left, seconds until it ends or None[, percent of the 5 hours left])."""
        now = time.time()
        state = {name: {"asked": now, "at": now, "week": week, "ends": ends and int(now + ends), "hours": hours[0] if hours else None} for name, (week, ends, *hours) in each.items()}
        self.write(".local/state/agent-harness/usage.json", json.dumps(state), self.home)

    def usage(self):
        return self.call([AGENT, "usage"], None, None, 0).strip()

    def test_more_left_for_the_time_goes_first(self):
        self.weeks(Claude=(80, 6 * DAY), Codex=(78, -100), Google=(50, 3 * DAY))
        self.assertEqual(self.usage(), "Use Google. Left of the week: Google 50%, ends in 3d (score 1.17); Claude 80%, ends in 6d (score 0.93); Codex 78% (score 0.78)")

    def test_a_week_that_ends_within_a_day_goes_first_and_the_soonest(self):
        self.weeks(Claude=(80, 6 * DAY), Google=(31, 22 * 3600))
        self.assertEqual(self.usage(), "Use Google. Left of the week: Google 31%, ends in 22h; Claude 80%, ends in 6d (score 0.93)")
        self.weeks(Claude=(2, 3 * 3600), Google=(31, 22 * 3600))
        self.assertIn("Use Claude.", self.usage())

    def test_what_has_run_out_or_rests_comes_last(self):
        self.weeks(Claude=(80, None), Google=(1, 3 * 3600))
        self.assertEqual(self.usage(), "Use Claude. Left of the week: Claude 80% (score 0.80); Google 1%, ends in 3h")
        self.weeks(Claude=(80, 3600, 9), Google=(30, None, 50))
        self.assertIn("Use Google. Left of the week: Google 30% (score 0.30); Claude 80%, 9% of its 5 hours, ends in 1h", self.usage())

    def test_a_score_near_the_best_may_go_on_but_not_past_an_end_within_a_day(self):
        def start(key, who, code=0):
            self.write(f".claude/projects/app/{who}-0000-0000.jsonl", '{"model":"claude-sonnet-5-6"}', self.home)
            self.env["CLAUDE_CODE_SESSION_ID"] = f"{who}-0000-0000"
            return self.task("start", key, who=who, code=code)
        self.env.pop("CODEX_THREAD_ID", None)
        self.task("add", "Change a", "Change b")
        self.task(who="lead")
        self.weeks(Claude=(80, 6 * DAY), Google=(50, 3 * DAY))  # 0.93 of 1.17
        self.assertIn("again on Google", start("1", "w1", code=1))
        self.weeks(Claude=(92, 6 * DAY), Google=(50, 3 * DAY))  # 1.07 of 1.17
        start("1", "w1")
        self.weeks(Claude=(80, 6 * DAY), Google=(2, 23 * 3600))  # 0.93, and Google only 0.15
        self.assertIn("again on Google", start("2", "w2", code=1))

    def app(self, name, script):
        tools = self.home / "tools"
        self.write(name, f"#!/bin/sh\n{script}\n", tools)
        (tools / name).chmod(0o755)
        if str(tools) not in self.env["PATH"]:
            self.env["PATH"] = f"{tools}:{self.env['PATH']}"

    def test_start_does_not_wait_for_a_provider_that_is_slow_to_answer(self):
        self.write(".claude.json", "{}", self.home)
        self.app("claude", "touch asked; exec sleep 12")  # A slow computer: longer than an app waits for a command.
        self.task("add", "Change a")
        self.assertIn("TASK 1", self.task("start", "1", who="w1"))
        self.assertFalse((self.home / "asked").exists())

    def asked(self):
        file = self.home / ".local/state/agent-harness/usage.json"
        file.unlink(missing_ok=True)
        self.usage()
        return json.loads(file.read_text())

    def test_the_end_of_the_week_is_read_as_claude_writes_it(self):
        self.env["TZ"] = "CET-1CEST,M3.5.0,M10.5.0/3"
        self.write(".claude.json", "{}", self.home)

        def ends(resets):
            self.app("claude", f"echo 'Current week (all models): 21% used · day 2 of 7 · resets {resets} (Europe/Copenhagen)'")
            return self.asked()["Claude"]["ends"]
        self.assertEqual(ends("Jan 5, 2027, 8pm"), calendar.timegm((2027, 1, 5, 19, 0, 0)))
        self.assertEqual(ends("Jul 5, 2027, 8:30pm"), calendar.timegm((2027, 7, 5, 18, 30, 0)))
        year = time.gmtime().tm_year
        self.assertEqual(ends("Jan 5, 12am"), min((calendar.timegm((year + add, 1, 4, 23, 0, 0)) for add in (-1, 0, 1)), key=lambda at: abs(at - time.time())))
        soon = ends("8pm")
        self.assertTrue(0 < soon - time.time() <= DAY + 3600 and time.gmtime(soon).tm_hour in (18, 19), soon)
        self.assertEqual([ends("in 3 days"), ends("Jan 5, 2027, 20:00")], [None, None])

    def test_the_end_of_the_week_is_read_from_codex_and_google_and_no_mark_goes_along(self):
        self.write(".codex/auth.json", "{}", self.home)
        (self.home / ".gemini/antigravity-cli").mkdir(parents=True)
        self.app("codex", """echo '{"id":2,"result":{"rateLimits":{"primary":{"usedPercent":22,"windowDurationMins":10080,"resetsAt":1799200091}}}}'""")
        week = '{"window":"weekly","remaining_fraction":0.3077,"reset_time":"2027-01-02T01:24:47Z"}'
        self.app("agy", f"""[ -z "${{AGY_CLI_FORCE_FILE_TOKEN_STORAGE+x}}${{ANTIGRAVITY_AGENT+x}}" ] || exit 1
echo '{{"command":{{"data":{{"groups":[{{"name":"Gemini Models","buckets":[{week}]}}]}}}}}}'""")
        self.env.update(AGY_CLI_FORCE_FILE_TOKEN_STORAGE="true", ANTIGRAVITY_AGENT="1")  # As in an agent of Gemini.
        known = self.asked()
        self.assertEqual((known["Codex"]["ends"], known["Google"]["ends"]), (1799200091, calendar.timegm((2027, 1, 2, 1, 24, 47))))
        self.assertEqual((known["Codex"]["week"], known["Google"]["week"]), (78, 31))


if __name__ == "__main__":
    unittest.main()
