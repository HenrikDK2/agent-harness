"""The Good section is the finish line for new briefs."""

import json
import re
import time

from task_case import BRIEF, GOOD, TaskCase
from test_task_outline import PROOF, SAID


OLD = BRIEF.replace(GOOD, "The file should say what was asked for, and the other file should keep its old text.")


class Good(TaskCase):
    def add(self, good=GOOD, kind="fix"):
        self.task("add", "Fix the result in a.txt", "--as", kind, "--brief", BRIEF.replace(GOOD, good), brief=False)

    def test_new_good_has_two_to_eight_consecutive_checks(self):
        for invalid in (
            "The fix works perfectly and everything else still works well.",
            "1. Exactly one line",
            "1. Good\n2. Great",
            "1. Exactly one line\n3. Zero extra files",
            "1. Exactly one line\n2. ",
            "\n".join(f"{n}. Case {n} succeeds" for n in range(1, 10)),
        ):
            said = self.task("add", "Fix a.txt", "--as", "fix", "--brief", BRIEF.replace(GOOD, invalid), brief=False, code=1)
            self.assertIn("1. At 390, 768 and 1440 px nothing overlaps", said)
            self.assertEqual(len(said.splitlines()), 1)
        self.task("add", "Fix a.txt", "--as", "fix", brief=False)
        self.task(who="lead")
        screen = self.task(who="lead")
        self.assertIn("Good: use 2 to 8 numbered lines", screen)
        self.assertLess(250 + len(screen[screen.index("Now: "):]), 1850, screen)
        self.task("brief", "1", OLD, code=1)
        self.task("brief", "1", BRIEF)
        self.assertIn("Good is the finish line", self.task("start", "1", who="w1"))

    def test_reports_all_failed_commands_retries_failures_and_reuses_passes(self):
        calls = self.repo.parent / "calls"
        first = f"printf A >> '{calls}'; test \"$(tr -d '\\n' < a.txt)\" = fixed"
        second = f"printf B >> '{calls}'; test ! -e unexpected.txt"
        third = f"printf C >> '{calls}'; test \"$(tr -d '\\n' < b.txt)\" = right"
        self.add(f"1. a.txt says fixed $ {first}\n2. No unexpected file $ {second}\n3. b.txt says right $ {third}\n4. Check a.txt again $ {first}")
        slot = self.begin()
        self.write("a.txt", "wrong\n", slot)
        said = self.task("done", "1", "Tried the fix", cwd=slot, who="w1", code=1)
        for number in (1, 3, 4):
            self.assertIn(f"good {number}:", said)
        self.assertNotIn("good 2:", said)
        self.assertEqual(self.one()["issues"], [])
        self.assertEqual(self.one()["state"], "running")
        self.assertNotIn("failed", self.one()["tries"][-1])
        self.assertEqual(calls.read_text(), "ABC")
        logs = self.repo / ".git/agent/logs"
        self.assertEqual([path.name for path in logs.glob("1-good*.json")], ["1-good.json"])
        self.assertEqual(len(json.loads((logs / "1-good.json").read_text())), 1)
        self.task("done", "1", cwd=slot, who="w1", code=1)
        self.assertEqual(calls.read_text(), "ABCAC")
        self.write("a.txt", "fixed\n", slot)
        self.write("b.txt", "right\n", slot)
        self.task("done", "1", cwd=slot, who="w1")
        self.assertEqual(calls.read_text(), "ABCACABC")
        self.verdict(1, "yes")

    def test_quick_failure_stops_before_good(self):
        config = (self.repo / ".agent.toml").read_text()
        self.write(".agent.toml", config + 'quick = "sh check.sh {files}"\n')
        self.git("add", ".agent.toml")
        self.git("commit", "-qm", "Configure the quick check")
        calls = self.repo.parent / "calls"
        self.add(f"1. The check runs $ touch '{calls}'\n2. No other change")
        slot = self.begin()
        self.write("a.txt", "bug\n", slot)
        said = self.task("done", "1", "Changed a", cwd=slot, who="w1", code=1)
        self.assertIn("`quick` fails", said)
        self.assertFalse(calls.exists())

    def test_failed_proof_stops_before_good_on_an_unstaged_task(self):
        calls = self.repo.parent / "calls"
        self.add(f"1. The check runs $ touch '{calls}'\n2. No other change")
        slot = self.begin()
        self.write("a.txt", "fixed\n", slot)
        self.task("proof", "1", "false", cwd=slot, who="w1")
        said = self.task("done", "1", "Fixed a", cwd=slot, who="w1", code=1)
        self.assertIn("proof has not succeeded", said)
        self.assertFalse(calls.exists())

    def test_a_hand_in_only_to_land_skips_good(self):
        calls = self.repo.parent / "calls"
        self.add(f"1. The check runs $ touch '{calls}'; false\n2. No other change")
        slot = self.begin()
        # A judge already approved the work, as on a retry just to land it.
        self.book(lambda book: book["tasks"][0].update(passed=True, saw={}))
        self.write("a.txt", "fixed\n", slot)
        self.task("done", "1", "Fixed a", cwd=slot, who="w1")
        self.until(lambda: self.one()["state"] == "accepted")
        self.assertFalse(calls.exists())
        self.assertEqual(self.git("show", "main:a.txt"), "fixed\n")

    def test_a_good_command_can_be_the_task_proof(self):
        calls = self.repo.parent / "calls"
        command = f"tee -a '{calls}' < a.txt; test \"$(tr -d '\\n' < a.txt)\" = fixed"
        self.add(f"1. a.txt says fixed $ {command}\n2. No other change")
        slot = self.begin()
        self.task("proof", "1", command, cwd=slot, who="w1")
        self.write("a.txt", "fixed\n", slot)
        self.task("proof", "1", cwd=slot, who="w1")
        self.task("done", "1", "Fixed a", cwd=slot, who="w1")
        self.assertEqual(calls.read_text(), "one\nfixed\n")

    def test_first_verdict_covers_the_list_and_later_verdict_uses_issue_numbers(self):
        self.write("ARCHITECTURE.md", "Use the project's existing parser for all input.\n")
        self.git("add", "ARCHITECTURE.md")
        self.git("commit", "-qm", "Write the project rule")
        self.add()
        self.finish()
        said = self.task("judge", who="j")
        self.assertIn("Name every failure as `good N: WHAT`", said)
        self.assertIn("Is there a second system now", said)
        self.assertIn("Work that breaks the rules in ARCHITECTURE.md is a no", said)
        self.assertIn("Look for what the change could have broken", said)
        self.assertIn("`rule:`", said)
        self.assertIn("Missing 2", self.verdict(1, "no", "good 1: a has the wrong result", code=1))
        refused = self.verdict(1, "no", "could use an internal rename", code=1)
        self.assertIn("--left", refused)
        self.assertIn("`rule:`", refused)
        self.assertIn("Good 3", self.verdict(1, "no", "good 3: a made-up size", code=1))
        issues = ["good 1: a has the wrong result", "good 2: b is wrong too", "rule: a second parser duplicates the project parser"]
        self.verdict(1, "no", *issues, "--left", "an internal rename")
        self.assertEqual(self.one()["issues"][-1], issues)
        self.assertIn("an internal rename", self.one(2)["finds"][0])
        self.finish(who="w2", text="second result\n")
        self.assertIn("This is a second look", self.verdict(1, "no", "good 1: a new case", code=1))
        self.verdict(1, "no", "2: the old problem remains")
        self.assertIn("(was: good 2:", self.one()["issues"][-1][0])

    def test_lead_cannot_grow_good_after_a_no_without_user_words_or_a_new_method(self):
        self.add()
        self.finish()
        self.verdict(1, "no", "good 1: wrong result", "good 2: wrong old text")
        longer = BRIEF.replace(GOOD, GOOD + "\n3. Empty input prints usage.")
        self.assertIn("After a no", self.task("brief", "1", longer, code=1))
        self.task("tell", "1", "The manager, not the user: check empty input", who="lead")
        self.assertIn("After a no", self.task("brief", "1", longer, code=1))
        session = self.repo.parent / ".claude/projects/app/lead-session.jsonl"
        wish = "Show usage when the input is empty."
        stamp = time.strftime("%Y-%m-%dT%H:%M:%S.000Z", time.gmtime(time.time() + 2))
        self.write(str(session), json.dumps({"type": "user", "timestamp": stamp, "message": {"role": "user", "content": wish}}, separators=(",", ":")) + "\n")
        self.env["CLAUDE_CODE_SESSION_ID"] = "lead-session"
        self.task("tell", "1", wish, who="lead")
        self.task("brief", "1", longer)
        more = longer.replace("3. Empty input prints usage.", "3. Empty input prints usage.\n4. Input of one byte is accepted.")
        self.task("brief", "1", more, code=1)
        # At the third no another method begins, with a finish line of its own.
        self.book(lambda book: book["tasks"][0].update(tries=[{"who": "w", "at": time.time() + 3, "failed": "the judge said: no"}] * 3))
        self.assertIn("Method:", self.task("brief", "1", more, code=1))
        self.task("brief", "1", more + "\nMethod: read the input once into a.txt")
        self.assertIn("Input of one byte", self.one()["brief"])

    def test_old_book_and_exempt_briefs_keep_prose(self):
        self.task("add", "Fix a.txt", "--as", "fix", brief=False)
        self.book(lambda book: book["tasks"][0].update(brief=OLD))
        self.assertNotIn("finish line", self.task("start", "1", who="w1"))
        slot = self.env_cache() / str(self.one()["slot"])
        self.write("a.txt", "changed\n", slot)
        self.task("done", "1", "Changed a", cwd=slot, who="w1")
        self.verdict(1, "no", "it is still wrong")
        for key, kind in enumerate(("answer", "plan", "text", "speed"), 2):
            self.task("add", f"Task number {key}", "--as", kind, "--brief", OLD, brief=False)
        listed = OLD.replace("Now:", "fault 1: A failed case\nfault 2: B failed case\nNow:")
        self.task("add", "Repair the two faults", "--as", "fix", "--brief", listed, brief=False)
        self.assertFalse(self.one(6)["numbered_good"])

    def test_stage_lines_and_commands_wait_for_their_stage(self):
        prefix = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"
        (self.repo / "front.png").write_bytes(prefix + b"frontIEND\xaeB`\x82")
        proof = self.repo.parent / "proof.py"
        proof.write_text(PROOF)
        calls = self.repo.parent / "calls"
        stage_good = f"tool:\n1. A sample is shown $ printf A >> '{calls}'\noutline:\n2. The front silhouette matches $ printf B >> '{calls}'\n3. The outside edge follows the picture"
        self.task("add", "A knight", "--as", "art", "--like", "front.png", "--brief", BRIEF.replace(GOOD, stage_good), brief=False)
        for who, text in (("w1", "sample"), ("w2", "shape")):
            said = self.task("start", "1", who=who)
            self.assertIn("A sample is shown" if who == "w1" else "The front silhouette matches", said)
            self.assertNotIn("The front silhouette matches" if who == "w1" else "A sample is shown", said)
            task = self.one()
            slot = self.env_cache() / str(task["slot"])
            self.write("a.txt", text + "\n", slot)
            if who == "w1":
                self.task("proof", "1", "false", cwd=slot, who=who)
                said = self.task("done", "1", "Draw it", cwd=slot, who=who, code=1)
                self.assertIn("proof has not succeeded", said)
                self.assertFalse(calls.exists())
            shown = self.task("proof", "1", f"python3 {proof} good {' '.join(task['reference'])}", cwd=slot, who=who)
            self.assertIsNotNone(re.search(r"Open: (.+)", shown))
            self.task("done", "1", "Draw it", cwd=slot, who=who)
            if who == "w1":
                self.assertEqual(calls.read_text(), "A")
                said = self.task("judge", who="tool")
                self.assertNotIn("The front silhouette matches", said)
                self.assertIn("judged by its look: hold it against every word", said)
                self.assertIn("large shape > material and light", said)
                self.assertIn("Speed waits for the look", said)
                self.task("judge", "1", "yes", "--checked", "The sample was shown", who="tool")
        self.assertEqual(calls.read_text(), "AB")
        said = self.task("judge", who="shape")
        self.assertNotIn("A sample is shown", said)
        self.assertIn("outline: good N:", said)
        self.assertIn("outline: rule:", said)
        checked = ("--checked", f"1: {SAID}", "--worst", "The whole outline is clear")
        self.assertIn("Good 1", self.task("judge", "1", "no", "outline: good 1: wrong stage", *checked, who="shape", code=1))
        self.task("judge", "1", "no", "outline: good 3: the edge is jagged", "outline: match: the helmet is visibly too wide", "outline: rule: this duplicates the standing renderer", *checked, who="shape")
