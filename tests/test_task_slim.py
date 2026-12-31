"""The second Claude entry in T3 Code's settings, for workers only."""

import json
import os
import time

from task_case import TaskCase

USUAL = {"driver": "claudeAgent", "usageAccess": "allowed"}
NAMED = "delegate_task on claudeWorker"


class Slim(TaskCase):
    def setUp(self):
        super().setUp()
        self.home = self.repo.parent
        self.file = self.home / ".t3/userdata/settings.json"
        self.task("add", "do it", who="lead", brief=True)

    def settings(self, usual=USUAL, **more):
        entries = {"codex": {"driver": "codex"}, **({"claudeAgent": usual} if usual else {}), **more}
        self.write(".t3/userdata/settings.json", json.dumps({"z": 1.5, "secret": "S3CRET", "providerInstances": entries, "a": [None, True]}, indent=2) + "\n", self.home)
        self.write(".claude.json", "{}", self.home)

    def entry(self):
        return json.loads(self.file.read_text())["providerInstances"].get("claudeWorker")

    def lead(self, **env):
        self.env.update(env)
        said = self.task(who="lead")
        self.assertNotIn("S3CRET", said)
        return said

    def untouched(self, **env):
        before = self.file.read_bytes()
        said = self.lead(**env)
        self.assertEqual(self.file.read_bytes(), before)
        return said

    def test_added_once_and_named(self):
        self.settings()
        self.file.chmod(0o640)
        before = json.loads(self.file.read_text())
        self.assertIn(NAMED, self.lead())
        after = json.loads(self.file.read_text())
        new = after["providerInstances"].pop("claudeWorker")
        self.assertEqual(json.dumps(after), json.dumps(before))  # Same values in the same order.
        self.assertEqual(self.file.stat().st_mode & 0o777, 0o640)
        self.assertEqual(os.listdir(self.file.parent), ["settings.json"])
        self.assertEqual((new["driver"], new["enabled"], [each["name"] for each in new["environment"]]),
                         ("claudeAgent", True, ["CLAUDE_CODE_DISABLE_AUTO_MEMORY", "CLAUDE_CODE_DISABLE_GIT_INSTRUCTIONS"]))
        self.assertIn("--disable-slash-commands", new["config"]["launchArgs"])
        self.untouched()

    def test_after_the_user_changed_it(self):
        self.settings()
        self.lead()
        for change in ({"enabled": False}, {"config": {"launchArgs": ""}}):
            said = json.loads(self.file.read_text())
            said["providerInstances"]["claudeWorker"].update(change)
            self.file.write_text(json.dumps(said))
            said = self.untouched()
            self.assertEqual(NAMED in said, "config" in change and self.entry()["enabled"])
        self.settings()  # Removed.
        self.assertNotIn(NAMED, self.untouched())

    def test_one_that_was_there_does_not_come_back(self):
        self.settings(claudeWorker={"driver": "claudeAgent", "enabled": False})
        self.untouched()
        self.settings()
        self.untouched()

    def test_the_one_of_an_earlier_version_lets_scouts_through_once(self):
        old = "--chrome --disallowedTools=Agent,AskUserQuestion,Skill --disable-slash-commands"
        entry = {**USUAL, "displayName": "Mine", "config": {"launchArgs": old, "homePath": "~/w"}}
        self.settings(claudeWorker=entry)
        self.write(".local/state/agent-harness/t3-worker", "", self.home)
        before = json.loads(self.file.read_text())
        self.lead()
        before["providerInstances"]["claudeWorker"]["config"]["launchArgs"] = "--chrome --disallowedTools=AskUserQuestion,Skill --disable-slash-commands"
        self.assertEqual(json.loads(self.file.read_text()), before)  # And nothing else.
        self.settings(claudeWorker=entry)  # The user wants it so.
        self.untouched()

    def test_one_that_was_removed_stays_away_after_an_update(self):
        self.settings()
        self.write(".local/state/agent-harness/t3-worker", "", self.home)
        self.untouched()

    def test_own_program_and_account_are_taken_over(self):
        own = {**USUAL, "config": {"binaryPath": "/opt/claude", "homePath": "~/work", "launchArgs": "--chrome"},
               "environment": [{"name": "CLAUDE_CONFIG_DIR", "value": "/c", "sensitive": False}]}
        self.settings(own)
        self.lead()
        new = self.entry()
        self.assertEqual((new["config"]["binaryPath"], new["config"]["homePath"], new["environment"][0]), ("/opt/claude", "~/work", own["environment"][0]))
        self.assertTrue(new["config"]["launchArgs"].startswith("--chrome --disallowedTools="))

    def test_what_cannot_be_taken_over_adds_nothing(self):
        for usual in (None, {"driver": "codex"}, {**USUAL, "enabled": False}, {**USUAL, "newKey": 1}, {**USUAL, "config": []},
                      {**USUAL, "environment": [{"name": "ANTHROPIC_API_KEY", "value": "", "sensitive": True}]},
                      {**USUAL, "config": {"launchArgs": "--disallowedTools=Bash"}}):
            self.settings(usual)
            self.assertNotIn(NAMED, self.untouched())

    def test_broken_unknown_linked_or_missing(self):
        self.assertNotIn(NAMED, self.lead())  # No T3.
        self.assertFalse((self.home / ".t3").exists())
        for text in ("{", "[]", '{"providers": {}}', '{"providerInstances": []}'):
            self.write(".t3/userdata/settings.json", text, self.home)
            self.untouched()
        self.settings()
        real = self.home / "real.json"
        self.file.rename(real)
        self.file.symlink_to(real)
        self.untouched()
        self.assertTrue(self.file.is_symlink())

    def test_only_a_lead_outside_a_room(self):
        self.settings()
        before = self.file.read_bytes()
        self.task(cwd=self.repo)  # Not in T3.
        self.untouched(AGENT_ID="helper")
        del self.env["AGENT_ID"]
        self.untouched(AGENT_ROOM=str(self.repo))
        self.assertEqual(self.file.read_bytes(), before)

    def test_a_claude_judge_is_sent_to_it(self):
        self.settings()
        self.task("start", "1", who="w1")
        slot = self.env_cache() / "1"
        self.write("a.txt", "new\n", slot)
        self.task("done", "1", "Changed", cwd=slot, who="w1")
        self.book(lambda book: book["tasks"][0]["tries"][-1].update(model="gpt-6.1-terra"))  # So another provider judges.
        self.write(".claude/settings.json", '{"hooks": "agent harness guard"}', self.home)
        left = {"asked": time.time(), "at": time.time(), "week": 50, "hours": 50}
        self.write(".local/state/agent-harness/usage.json", json.dumps({"Claude": left}), self.home)
        self.assertIn(f"on Claude: {NAMED}", self.lead())
