"""A group uses the normal worker, copy, check and landing of a task."""

import json
import re
import time

from task_case import AGENT, TaskCase


class Groups(TaskCase):
    def setUp(self):
        super().setUp()
        self.files = [f"src/{area}/lib/file{n}.txt" for area in ("gate", "roof") for n in range(5)]
        for file in self.files:
            self.write(file, "first\n")
        self.git("add", "src")
        self.git("commit", "-qm", "two areas")

    def add(self, *files, kind="small"):
        self.task("add", *(f"Improve {file}" for file in files), "--as", kind, brief=False, who="lead")

    def groups(self):
        return [task for task in self.book()["tasks"] if task.get("group") and task["state"] != "dropped"]

    def group(self, *ids):
        said = self.task("group", *map(str, ids), who="lead")
        return int(re.search(r"Grouped as task (\d+)", said)[1])

    def branch(self, key, file, content):
        self.git("switch", "-q", "-c", f"agent-work/{key}", "main")
        self.write(file, content)
        self.env["GIT_COMMITTER_DATE"] = f"@{int(time.time()) - 3600} +0000"  # Members were worked on before the group.
        self.git("commit", "-qam", f"work on {key}")
        del self.env["GIT_COMMITTER_DATE"]
        self.git("switch", "-q", "main")

    def test_threshold_areas_and_exclusions(self):
        self.add(*self.files[:2], *self.files[5:7])
        self.task(who="lead")
        self.assertEqual(self.groups(), [])
        self.add(self.files[2])
        self.add(self.files[3], kind="screen")
        self.book(lambda book: book["tasks"].append({"id": 20, "state": "open", "fault": "main fails", "words": ["repair main"]}))
        self.task(who="lead")
        self.assertEqual([task["group"] for task in self.groups()], [[1, 2, 5], [3, 4]])
        self.assertEqual(self.one(6)["state"], "open")
        self.assertEqual(self.one(20)["state"], "open")
        self.assertIn("in group 7", self.task("show", "1"))
        self.assertNotRegex(self.task("show"), r"(?m)^\s*1\s+")
        self.assertIn("Start the group", self.task("start", "1", who="worker", code=1))

    def test_returned_work_is_grouped_and_goes_first_but_a_big_job_stays_alone(self):
        self.add(*self.files)
        def returned(book):
            for task in book["tasks"]:
                task["brief"] = "Goal: it works."
                if task["id"] < 6:
                    task.update(first=time.time(), tries=[{"at": time.time() - 60, "who": "w9", "failed": "it broke"}])
            book["tasks"][5]["kind"] = "rework"
            book.setdefault("events", []).append({"at": time.time(), "kind": "check", "seconds": 1900, "code": 1, "state": "x", "task": 6})
        self.book(returned)
        said = self.task(who="lead")
        came, new = self.groups()
        self.assertEqual(came["group"], [1, 2, 3, 4, 5])
        self.assertEqual(new["group"], [7, 8, 9, 10])
        self.assertEqual(self.one(6)["state"], "open")
        self.assertLess(said.index(f"agent task start {came['id']}"), said.index("agent task start 6"))

    def test_pause_limits_grouping_and_keeps_dependency_order(self):
        self.add(*self.files[:5], *self.files[5:7])
        self.task("after", "1", "2", "--needs", "the result in the other file", who="lead")
        self.task("pause", "These first", "1", "2", "3", "4", "5", "--these", who="lead")
        screen = self.task(who="lead")
        group, = self.groups()
        self.assertEqual(group["group"], [2, 1, 3, 4, 5])
        self.assertIn(f"agent task start {group['id']}", screen)
        self.assertEqual(self.one(6)["state"], "open")

    def test_new_work_joins_only_before_start_and_words_follow_it(self):
        self.add(*self.files[:4], self.files[5])
        self.task(who="lead")
        group, = self.groups()
        key = group["id"]
        self.add(self.files[4])
        self.task(who="lead")
        self.assertIn(7, self.one(key)["group"])
        slot = self.begin(key)
        self.task("tell", "1", "Keep the old gate too", who="lead")
        self.assertIn("Keep the old gate too", self.task(cwd=slot, who="w1"))
        self.task("add", f"Retest {self.files[0]}", "--as", "small", brief=False, who="lead")
        self.task(who="lead")
        self.assertNotIn(8, self.one(key)["group"])

    def test_merge_conflicts_land_once_leave_member_and_run_proofs(self):
        self.add(*self.files[:3])
        self.branch(1, self.files[0], "one\n")
        self.branch(2, self.files[0], "two\n")
        self.branch(3, self.files[2], "three\n")
        self.book(lambda book: [task.update(proof="echo yes >> \"$HOME/proofs\"") for task in book["tasks"]])
        key = self.group(1, 2, 3)
        said = self.task("start", str(key), who="w1")
        self.assertRegex(said, r"2 .*conflicts at [0-9a-f]+ in " + re.escape(self.files[0]))
        slot = self.env_cache() / str(self.one(key)["slot"])
        self.assertEqual((slot / self.files[0]).read_text(), "one\n")
        self.assertEqual((slot / self.files[2]).read_text(), "three\n")
        self.task("done", str(key), "Finish the parts", "--left", "2", "Conflict needs its own fix", cwd=slot, who="w1")
        self.until(lambda: self.one(key)["state"] == "accepted")
        self.assertEqual(self.one(1)["landed"], self.one(key)["landed"])
        self.assertEqual(self.one(3)["landed"], self.one(key)["landed"])
        self.assertEqual(self.one(2)["state"], "open")
        self.assertIn("Conflict needs its own fix", self.task("show", "2"))
        self.assertEqual((self.repo.parent / "proofs").read_text().splitlines(), ["yes", "yes"])
        self.assertEqual(self.git("show", f"agent-work/2:{self.files[0]}").strip(), "two")

    def test_missing_answer_is_refused_once(self):
        self.add(*self.files[:2])
        key = self.group(1, 2)
        slot = self.begin(key)
        self.write(self.files[0], "fixed\n", slot)
        said = self.task("done", str(key), "Handled both", cwd=slot, who="w1", code=1)
        self.assertIn("Say what became of 2", said)
        self.task("done", str(key), cwd=slot, who="w1")
        self.until(lambda: self.one(2)["state"] == "accepted")

    def test_all_proof_failures_are_reported_and_left_is_repeatable(self):
        self.add(*self.files[:3])
        self.book(lambda book: [task.update(proof=f"echo refused-{task['id']}; exit 1") for task in book["tasks"][:2]])
        key = self.group(1, 2, 3)
        slot = self.begin(key)
        for file in self.files[:3]:
            self.write(file, "fixed\n", slot)
        said = self.task("done", str(key), "Finish the parts", cwd=slot, who="w1", code=1)
        self.assertIn("refused-1", said)
        self.assertIn("refused-2", said)
        self.task("done", str(key), "--left", "1", "Proof one failed", "--left", "2", "Proof two failed", cwd=slot, who="w1")
        self.until(lambda: self.one(3)["state"] == "accepted")
        self.assertEqual(self.one(1)["group_left_reason"], "Proof one failed")
        self.assertEqual(self.one(2)["group_left_reason"], "Proof two failed")

    def test_two_failed_tries_dissolve_and_keep_branches(self):
        self.add(*self.files[:5])
        self.branch(1, self.files[0], "saved for later\n")
        self.task(who="lead")
        group, = self.groups()
        key = group["id"]
        for attempt in (1, 2):
            who = f"w{attempt}"
            self.begin(key, who)
            self.book(lambda book: next(task for task in book["tasks"] if task["id"] == key)["tries"][-1].update(at=time.time() - 700))
            self.task("stuck", str(key) + (".2" if attempt == 2 else ""), "Needs a different approach", who=who)
        self.assertEqual(self.groups(), [])
        self.assertEqual(self.one(1)["state"], "open")
        self.assertEqual(self.git("show", f"agent-work/1:{self.files[0]}").strip(), "saved for later")
        self.task(who="lead")
        self.assertEqual(self.groups(), [])

    def test_drop_member_and_dissolve_by_hand(self):
        self.add(*self.files[:3])
        key = self.group(1, 2, 3)
        self.task("drop", "1", "Unwanted", who="lead")
        self.assertEqual(self.one(key)["group"], [2, 3])
        self.task("group", "off", str(key), who="lead")
        self.assertEqual(self.one(1)["state"], "dropped")
        self.assertEqual([self.one(i)["state"] for i in (2, 3)], ["open", "open"])

    def test_manual_group_changes_and_pause_can_select_a_member(self):
        self.add(*self.files[:4])
        key = self.group(1, 2, 3)
        self.task("group", str(key), "2", "3", "4", "--name", "Roof and gate", who="lead")
        self.assertEqual(self.one(key)["group"], [2, 3, 4])
        self.assertEqual(self.one(key)["name"], "Roof and gate")
        self.assertEqual(self.one(1)["state"], "open")
        self.task("pause", "Only the third task", "3", "--these", who="lead")
        self.assertIn("agent task start 3", self.task(who="lead"))
        self.assertEqual(self.one(key)["group"], [2, 4])

    def test_failed_joint_queue_becomes_a_group(self):
        self.add(*self.files[:5])
        for key, file in enumerate(self.files[:5], 1):
            self.branch(key, file, "bug\n")
        base = self.git("rev-parse", "main").strip()
        def queued(book):
            for task in book["tasks"]:
                task.update(state="queued", finished="Handed in", brought=[base], queued=task["id"])
        self.book(queued)
        self.task("build", who="lead")
        group, = self.groups()
        self.assertEqual(group["group"], [1, 2, 3, 4, 5])
        self.assertTrue(all(self.one(i)["state"] == "grouped" for i in range(1, 6)))

    def test_names_use_members_disambiguate_and_stay_when_one_joins(self):
        self.add(*self.files[:8])
        names = ["Weather fog near", "Water light near", "Live fire near", "Distant lights",
                 "Weather fog far", "Water light far", "Live fire far", "Garden lamps"]
        for key, name in enumerate(names, 1):
            self.task("name", str(key), name, who="lead")
        first = self.group(1, 2, 3, 4)
        second = self.group(5, 6, 7, 8)
        self.assertEqual(self.one(first)["name"], "Weather fog, Water light, Live fire")
        self.assertEqual(self.one(second)["name"], "Weather fog, Water light, Live fire, Garden lamps")
        self.add(self.files[8])
        self.task(who="lead")
        self.assertIn(11, self.one(second)["group"])
        self.assertEqual(self.one(second)["name"], "Weather fog, Water light, Live fire, Garden lamps")
        self.task("add", f"Clean {self.files[4]}", f"Improve {self.files[9]}", "--as", "small", brief=False, who="lead")
        third = self.group(12, 13)
        self.assertEqual(self.one(third)["name"], "Clean, Improve")

    def reviewed_group(self):
        self.task("add", f"Repair the gate in {self.files[0]}", f"Restore the latch in {self.files[1]}",
                  "--as", "fix", who="lead")
        self.task("name", "1", "Repair the gate", "2", "Restore the latch", who="lead")
        return self.group(1, 2)

    def hand_in_group(self, key, who="w1", *flags):
        slot = self.begin(key, who)
        for file in self.files[:2]:
            self.write(file, f"fixed by {who}\n", slot)
        return self.task("done", str(key), "Finish the parts", *flags, cwd=slot, who=who)

    def test_reviewed_group_waits_and_yes_lands_all(self):
        key = self.reviewed_group()
        self.book(lambda book: [task.update(proof="echo yes >> \"$HOME/proofs\"") for task in book["tasks"][:2]])
        self.hand_in_group(key)
        self.assertEqual(self.one(key)["state"], "judging")
        self.assertEqual(self.git("show", f"main:{self.files[0]}").strip(), "first")
        shown = self.task("judge", who="j")
        self.assertIn("1 Repair the gate", shown)
        self.assertIn("2 Restore the latch", shown)
        self.assertIn(f"Repair the gate in {self.files[0]}", shown)
        self.assertIn(f"Restore the latch in {self.files[1]}", shown)
        self.assertIn("Brief: Goal:", shown)
        self.assertNotIn("(no branch)", shown)
        self.task("judge", str(key), "yes", "--checked", "the group's change and both user requests", who="j")
        self.until(lambda: self.one(2)["state"] == "accepted")
        self.assertEqual(self.one(1)["landed"], self.one(2)["landed"])
        self.assertEqual((self.repo.parent / "proofs").read_text().splitlines(), ["yes", "yes"])

    def test_member_proof_pictures_go_to_the_group_judges(self):
        key = self.reviewed_group()
        self.book(lambda book: [task.update(proof=f"echo picture-{task['id']} > shot.png; echo shot.png") for task in book["tasks"][:2]])
        self.hand_in_group(key)
        shown = self.task("judge", who="j")
        self.assertIn("1-after-1.png", shown)
        self.assertIn("2-after-1.png", shown)
        self.verdict(key, "yes", checked="the change and both member proof pictures")
        self.until(lambda: self.one(key)["state"] == "accepted")

    def test_review_no_names_members_and_two_noes_dissolve(self):
        key = self.reviewed_group()
        self.hand_in_group(key)
        self.task("judge", who="j")
        said = self.task("judge", str(key), "no", "broke: the latch gets stuck", "--checked", "both changes", who="j", code=1)
        self.assertIn("Name an included member", said)
        issue = "2: broke: the latch gets stuck"
        self.task("judge", str(key), "no", issue, "--checked", "both changes", who="j")
        self.assertEqual(self.one(key)["state"], "open")
        self.assertEqual(self.one(key)["issues"][-1], [issue])
        self.hand_in_group(key, "w2")
        self.task("judge", who="j")
        self.task("judge", str(key), "no", issue, "--checked", "both changes", who="j")
        self.assertEqual(self.one(key)["state"], "dropped")
        self.assertEqual([self.one(i)["state"] for i in (1, 2)], ["open", "open"])

    def test_review_is_skipped_when_judges_are_off(self):
        key = self.reviewed_group()
        self.task("judges", "off", "Land what passes the check", who="lead")
        self.hand_in_group(key)
        self.until(lambda: self.one(key)["state"] == "accepted")
        self.assertEqual([self.one(i)["state"] for i in (1, 2)], ["accepted", "accepted"])

    def test_left_members_do_not_require_review(self):
        self.add(self.files[0])
        self.task("add", f"Restore the latch in {self.files[1]}", "--as", "fix", who="lead")
        key = self.group(1, 2)
        self.hand_in_group(key, "w1", "--left", "2", "The latch is unfinished")
        self.until(lambda: self.one(key)["state"] == "accepted")
        self.assertEqual(self.one(2)["state"], "open")

    def test_models_guard_and_weekly_fallback(self):
        home = self.repo.parent
        self.write(".claude/settings.json", '{"hooks": "agent harness guard"}', home)
        hook = home / ".codex/hooks.json"
        self.write(".codex/hooks.json", '{"hooks":{"PreToolUse":[{"hooks":[{"command":"agent harness guard"}]}]}}', home)
        self.write(".codex/config.toml", f'[hooks.state."{hook}:pre_tool_use:0:0"]\ntrusted_hash = "sha256:test"\n', home)
        self.write(".t3/caches/claudeAgent.json", '{"models":[{"slug":"claude-opus-9-1"},{"slug":"claude-fable-9"}]}', home)
        self.write(".t3/caches/codex.json", '{"models":[{"slug":"gpt-9-astra"}]}', home)
        self.add(*self.files[:5])
        self.left(Claude=40)
        said = self.task(who="lead")
        group, = self.groups()
        key = group["id"]
        self.assertRegex(said, r"model (claude-)?opus[^,]*, effort high")
        self.assertNotIn("fable", said.lower())
        prompt = next(line.strip().partition("Do what this prints: ")[2] for line in said.splitlines() if f"agent task start {key}" in line)
        hook_in = {"session_id": "lead", "cwd": str(self.repo), "tool_name": "Agent", "tool_input": {"prompt": prompt, "model": "opus", "effort": "high"}}
        self.assertEqual(self.call([AGENT, "harness", "guard"], self.repo, "lead", 0, json.dumps(hook_in)), "")
        self.left(Claude=19)
        said = self.task(who="lead")
        self.assertRegex(said, r"model (claude-)?sonnet[^,]*, effort medium")
        self.left(Claude=19, Codex=40)
        said = self.task(who="lead")
        self.assertRegex(said, r"model gpt-9-astra, effort high")
        self.write(".gemini/config/hooks.json", '{"hooks": "agent harness guard"}', home)
        self.write(".t3/caches/antigravity.json", '{"models":[{"slug":"gemini-4-carbon"}]}', home)
        self.left(Google=41)
        self.assertIn("model gemini-4-carbon, effort high", self.task(who="lead"))
        self.left(Claude=19)
        self.env["AGENT_MODEL"] = "claude-sonnet-9"
        self.begin(key)

    def test_a_big_job_that_failed_a_slow_check_goes_to_the_strongest(self):
        self.add(self.files[0], kind="fix")
        self.add(self.files[5], kind="small")
        event = lambda task: {"at": time.time(), "kind": "check", "seconds": 1900, "code": 1, "state": "x", "task": task}
        def failed(book):
            book.setdefault("events", []).extend([event(1), event(2)])
            book["tasks"][0]["brief"] = "Goal: it works."
        self.book(failed)
        said = self.task(who="lead")
        self.assertRegex(said, r"agent task start 1[^\n]*(\n       title[^\n]*)?\n       model (claude-)?opus[^,]*, effort high")
        self.assertNotRegex(said, r"agent task start 2[^\n]*(\n       title[^\n]*)?\n       model (claude-)?opus")
        self.write(".claude/projects/app/w1-0000000000.jsonl", '{"message":{"model":"claude-opus-9"}}\n', self.repo.parent)
        self.env["CLAUDE_CODE_SESSION_ID"] = "w1-0000000000"
        self.task("start", "1", who="w1")
        self.assertEqual(self.one(1)["state"], "running")
