"""A task that keeps failing climbs: effort high, then xhigh, then stronger models, until nothing stronger is there."""

import json
import time

from task_case import BRIEF, TaskCase

MIDDLE = "claude-sonnet-9"
NEXT = "claude-opus-9"


class ClimbTests(TaskCase):
    def setUp(self):
        super().setUp()
        for name in ("CLAUDE_EFFORT", "AGENT_ID", "AGENT_MODEL"):
            self.env.pop(name, None)
        self.task("add", "Change a", "--as", "fix")
        self.task(who="lead")

    def start(self, who, model="", effort="", key=1, code=0):
        """`start` by a worker whose app says this much about it."""
        before = dict(self.env)
        if model:
            session = who.replace(":", "-") + "-0000000000"
            self.write(f".claude/projects/app/{session}.jsonl", f'{{"message":{{"model":"{model}"}}}}\n', self.repo.parent)
            self.env["CLAUDE_CODE_SESSION_ID"] = session
        if effort:
            self.env["CLAUDE_EFFORT"] = effort
        said = self.task("start", str(key), "--why", "another way", who=who, code=code)
        self.env = before
        return said

    def refused(self, who, model="", effort="", issue='said: "Change a" was missed in a.txt', closer=""):
        """One try that the judge refuses."""
        self.start(who, model, effort)
        slot = self.env_cache() / str(self.one()["slot"])
        self.write("a.txt", f"by {who}\n", slot)
        self.task("done", "1", "Change a\nNew 1: a wholly other way", cwd=slot, who=who)
        self.verdict(1, "no", issue, *(("--closer", closer) if closer else ()))
        return self.task(who="lead")

    def tries(self, *tries, key=1):
        self.book(lambda book: book["tasks"][key - 1].update(state="open", slot=None, tries=[{"who": "w0", "at": time.time() - 3600, "why": "", **each} for each in tries]))
        return self.task(who="lead")

    def test_each_start_line_names_the_model(self):
        self.task("add", "Move b", "--as", "small", "--new")
        said = self.task(who="lead")
        self.assertRegex(said, r"agent task start 1(?:\n       title[^\n]*)?\n       model sonnet, effort medium")
        self.assertRegex(said, r"agent task start 2(?:\n       title[^\n]*)?\n       model haiku, effort low")
        for choice in ("Choose model", "Model and effort by", "refused until"):
            self.assertNotIn(choice, said)
        failed = {"model": MIDDLE, "effort": "xhigh", "failed": "could not do it"}
        self.assertNotIn("model sonnet", self.tries({**failed, "effort": "medium"}).split("agent task start 1")[1].split("Task 2")[0])
        self.assertNotIn("dearest", {key for key, value in self.one().items() if value})
        self.assertRegex(self.tries(failed), r"agent task start 1[^\n]*(?:\n       title[^\n]*)?\n       model opus, effort xhigh")
        self.assertIs(self.one()["dearest"], True)

    def test_codex_works_on_sol_and_terra_lies_between_luna_and_sol(self):
        slugs = ("gpt-9.3-astra", "gpt-9.1-sol", "gpt-9.2-sol", "gpt-9.1-terra", "gpt-9-luna")
        self.write(".codex/models_cache.json", json.dumps({"models": [{"slug": slug} for slug in slugs]}), self.repo.parent)
        self.env["AGENT_MODEL"] = "gpt-9.3-astra"
        self.task("add", "Move b", "--as", "small", "--new")
        said = self.task(who="lead")
        self.assertRegex(said, r"agent task start 1(?:\n       title[^\n]*)?\n       model gpt-9.2-sol, effort medium")
        self.assertRegex(said, r"agent task start 2(?:\n       title[^\n]*)?\n       model gpt-9-luna, effort low")
        # Terra can be chosen from the start, for a task between the two. What is new is Sol's.
        self.assertIn("model gpt-9.2-sol, effort medium (easier than that: gpt-9.1-terra, medium)", said)
        self.assertIn("model gpt-9-luna, effort low (harder than that: gpt-9.1-terra, medium)", said)
        self.book(lambda book: book["tasks"][0].update(kind="feature"))
        self.assertIn("model gpt-9.2-sol, effort medium\n", self.task(who="lead") + "\n")
        self.assertNotIn("easier than that", self.task(who="lead"))
        self.start("w1", "gpt-9.1-terra", "medium", key=2)  # Nobody refuses it.
        no = lambda model, effort: {"model": model, "effort": effort, "failed": "the judge said: no"}
        next_is = lambda key, model, *tries: self.assertIn(f"start a NEW worker, model {model}, effort medium.", self.tries(*tries, key=key))
        next_is(1, "gpt-9.2-sol", no("gpt-9.1-terra", "xhigh"))
        next_is(2, "gpt-9.1-terra", no("gpt-9-luna", "low"))
        next_is(2, "gpt-9.2-sol", no("gpt-9-luna", "low"), no("gpt-9.1-terra", "medium"))
        next_is(2, "sonnet", *[{**no("claude-haiku-9", "xhigh"), "failed": "could not do it"}] * 3)  # Never at once the strongest.

    def test_each_step_up_to_the_end(self):
        self.assertNotIn("NEW worker", self.task(who="lead"))
        said = self.refused("w1", MIDDLE, "medium")
        self.assertIn(f"Task 1 failed 1 time on {MIDDLE}: start a NEW worker, same model, effort high.\n", said)
        self.assertNotIn("still there?", said)
        self.assertEqual((self.one()["tries"][0]["model"], self.one()["tries"][0]["effort"]), (MIDDLE, "medium"))
        said = self.refused("w2", MIDDLE, "high", "1: it still does")
        self.assertIn(f"Task 1 failed 2 times on {MIDDLE}: start a NEW worker, same model, effort xhigh or its highest. Work out why first: agent task show 1", said)
        # The third no: no fourth try as it is.
        said = self.refused("w3", MIDDLE, "xhigh", "1: it still does")
        self.assertIn("Task 1 failed 3 times, so another try will not help", said)
        for way in ("Cut it smaller", "Ask the user ONE question", "agent task drop 1"):
            self.assertIn(way, said)
        self.assertNotIn("Start a new worker", said)
        self.assertIn("Trying again will not help", self.start("w4", NEXT, "xhigh", code=1))
        # The user said more, so it goes on, one step higher.
        self.task("tell", "1", "The middle of it matters most", who="lead")
        said = self.task(who="lead")
        self.assertIn(f"Task 1 failed 3 times: start a NEW worker on a stronger model than {MIDDLE}, effort xhigh or its highest. Work out why first", said)
        self.assertIn("No stronger one?", said)
        # On the model that was to be left: sent back once, and only once, as there may be none stronger.
        said = self.start("w4", MIDDLE, "xhigh", code=1)
        self.assertEqual(said.strip(), f"agent task: You are {MIDDLE}, and task 1 failed on it. Do not work on it. Report exactly this and stop: start task 1 again on a stronger model than {MIDDLE}, effort xhigh.")
        self.start("w4", MIDDLE, "xhigh")

    def typed(self, *messages):
        """The lead's session: what the user typed there, and what T3 Code says in their place."""
        stamp = time.strftime("%Y-%m-%dT%H:%M:%S.000Z", time.gmtime(time.time() + 2))
        turns = ("[T3 Code: the agent in T3 thread x sent this message, not the user.] make the middle bold now please", *messages)
        lines = [{"type": "user", "timestamp": stamp, "message": {"role": "user", "content": words}} for words in turns]
        self.write(".claude/projects/app/lead-session.jsonl", "".join(json.dumps(line, separators=(",", ":")) + "\n" for line in lines), self.repo.parent)
        self.env["CLAUDE_CODE_SESSION_ID"] = "lead-session"

    def lead_says(self, words, *typed, code=0):
        before = dict(self.env)
        self.typed(*typed)
        said = self.task("tell", "1", words, who="lead", code=code)
        self.env = before
        return said

    def test_what_the_lead_says_is_not_the_users_word(self):
        self.refused("w1", MIDDLE, "medium")
        said = self.lead_says("make the middle bold now please, and keep what is there", "go on then")
        self.assertIn("counts as yours, not the user's", said)
        task = self.one()
        self.assertEqual((len(task["issues"]), task.get("helped", 0)), (1, 0))
        self.assertTrue(task["words"][-1].startswith("The manager, not the user: make the middle bold"))
        # So the next look is a second one: nothing new holds it back.
        self.start("w2", MIDDLE, "high")
        self.write("a.txt", "by w2\n", self.env_cache() / str(self.one()["slot"]))
        self.task("done", "1", "Change a", cwd=self.env_cache() / str(self.one()["slot"]), who="w2")
        self.assertIn("Manager notes are marked above", self.task("judge", who="judge"))
        self.verdict(1, "no", 'said: "make the middle bold now please" was missed', "1: it still does")
        self.assertEqual(len(self.one()["issues"][-1]), 1)
        self.lead_says("Try it with the other tool")
        self.assertIn("another try will not help", self.refused("w3", MIDDLE, "xhigh", "1: it still does"))
        self.assertIn("another try will not help", self.lead_says("Once more, with care") + self.task(who="lead"))

    def test_a_codex_lead_is_told_apart_from_the_user_too(self):
        self.refused("w1", MIDDLE, "medium")
        stamp = time.strftime("%Y-%m-%dT%H:%M:%S.000Z", time.gmtime(time.time() + 2))
        turns = ("Delegated task finished. Read the result: make the middle bold", "[T3 Code: the agent in T3 thread x sent this message, not the user.] make the end bold too", "Write the middle one bold, will you")
        lines = [{"timestamp": stamp, "type": "response_item", "payload": {"type": "message", "role": "user", "content": [{"type": "input_text", "text": words}]}} for words in turns]
        self.write(".codex/sessions/2026/01/01/rollout-lead-session.jsonl", "".join(json.dumps(line, separators=(",", ":")) + "\n" for line in lines), self.repo.parent)
        self.env.update(CODEX_THREAD_ID="lead-session", CLAUDE_CODE_SESSION_ID="")
        for words, theirs in (("read the result: make the middle bold", False), ("make the end bold too", False), ("'Write the middle one bold, will you'. In a.txt.", True)):
            said = self.task("tell", "1", words, who="lead")
            self.assertEqual("counts as yours" not in said, theirs, words)
        self.assertGreater(self.one()["helped"], 0)

    def test_what_the_user_says_opens_it_and_the_old_issues_stay(self):
        for number, effort in enumerate(("medium", "high", "xhigh")):
            self.refused(f"w{number + 1}", MIDDLE, effort, "1: it still does" if number else 'said: "Change a" was missed in a.txt')
        said = self.lead_says("User: 'Make the middle one bold, will you'. Look at a.txt first.", "Make the middle one bold, will you")
        self.assertNotIn("counts as yours", said)
        self.assertNotIn("another try will not help", self.task(who="lead"))
        self.start("w4", NEXT, "xhigh")
        slot = self.env_cache() / str(self.one()["slot"])
        self.write("a.txt", "by w4\n", slot)
        self.task("done", "1", "Change a\nNew 1: a wholly other way", cwd=slot, who="w4")
        self.verdict(1, "no", 'said: "Look at a.txt first." was missed', "the end is too long", 'said: "Make the middle one bold, will you" was missed')
        self.assertEqual(len(self.one()["issues"][-1]), 1)
        self.assertFalse(self.one()["fresh"])

    def lock_with_three_noes(self):
        for number in range(3):
            issue = "1: it still does" if number else 'said: "Change a" was missed in a.txt'
            self.refused(f"w{number + 1}", issue=issue)

    def test_enough_puts_the_hand_in_online_and_files_one_follow_up(self):
        self.lock_with_three_noes()
        said = self.task(who="lead")
        ways = ("--enough", "Cut it smaller", "Try another method", "Ask the user ONE question")
        self.assertEqual(sorted(said.index(way) for way in ways), [said.index(way) for way in ways])
        self.assertLess(len(said), 1850)
        self.task("tell", "1", "Use the part that works", "--enough", who="lead")
        self.assertEqual(self.one()["state"], "judging")
        self.assertIn("Only stop for failure in normal use", self.task("judge", who="j"))
        issues = self.one()["issues"][-1]
        self.verdict(1, "yes")
        self.until(lambda: self.one()["state"] not in ("queued", "building"))
        self.assertEqual(self.one()["state"], "accepted", self.one().get("sent_back"))
        self.assertEqual((self.repo / "a.txt").read_text(), "by w3\n")
        follow = self.one(2)
        self.assertEqual((follow["kind"], follow["remainder_of"], follow["behind"]), ("fix", 1, [1]))
        self.assertEqual(self.one()["follow_up"], 2)
        self.assertEqual(len(self.book()["tasks"]), 2)
        self.assertIn("a.txt", follow["brief"])
        self.assertEqual(follow["issues"], [issues])
        # What was open is all of it: a first look names nothing else.
        said = self.start("w4", key=2)
        for issue in issues:
            self.assertIn(issue, said)
        slot = self.env_cache() / str(self.one(2)["slot"])
        self.write("a.txt", "by w4\n", slot)
        self.task("done", "2", "Change a\nNew 1: a wholly other way", cwd=slot, who="w4")
        self.verdict(2, "no", "the end is too long", "1: it still does")

    def test_a_breakage_no_locks_it_again_and_closes_enough(self):
        self.lock_with_three_noes()
        self.task("tell", "1", "Use the part that works", "--enough", who="lead")
        self.verdict(1, "no", """broke: the former value no longer loads $ test "$(tr -d '\\n' < a.txt)" != "by w3" """)
        self.assertIn("Trying again will not help", self.start("w4", code=1))
        self.assertIn("ended in breakage", self.task("tell", "1", "Try once more", "--enough", who="lead", code=1))
        self.assertEqual(len(self.book()["tasks"]), 1)

    def test_enough_refuses_breakage_an_outline_and_a_missing_hand_in(self):
        self.lock_with_three_noes()
        self.book(lambda book: book["tasks"][0]["issues"][-1].append("broke: crash"))
        self.assertIn("last no found breakage", self.task("tell", "1", "Use what works", "--enough", code=1))
        self.book(lambda book: (book["tasks"][0]["issues"][-1].pop(), book["tasks"][0].update(kind="screen")))
        self.assertIn("outline still needs approval", self.task("tell", "1", "Use what works", "--enough", code=1))
        self.book(lambda book: book["tasks"][0].update(kind="fix", reference=["x.png"]))
        self.assertIn("does not match its reference", self.task("tell", "1", "Use what works", "--enough", code=1))
        self.book(lambda book: book["tasks"][0].update(reference=[]))
        self.git("branch", "-D", "agent-work/1")
        self.assertIn("no hand-in", self.task("tell", "1", "Use what works", "--enough", code=1))

    def test_old_book_can_open_once_for_a_different_method(self):
        self.lock_with_three_noes()
        issues = self.one()["issues"]
        self.assertNotIn("another_method", self.one())
        self.assertIn("Method:", self.task("brief", "1", BRIEF, who="lead", code=1))
        self.assertIn("is locked", self.task("as", "small", "1", who="lead", code=1))
        self.task("brief", "1", BRIEF + "\nMethod: replace the input parser with the existing reader.", who="lead")
        self.assertEqual(self.one()["issues"], issues)
        self.assertNotIn("another try will not help", self.task(who="lead"))
        for number in range(3):
            said = self.refused(f"w{number + 4}", issue="1: it still does")
        self.assertIn("another try will not help", said)
        self.assertIn("tried already", self.task("brief", "1", BRIEF + "\nMethod: load it from b.txt.", who="lead", code=1))

    def test_split_reopens_when_accepted_and_asking_keeps_the_lock(self):
        self.lock_with_three_noes()
        self.task("ask", "1", "Would a smaller result help?", "--only", "wish", who="lead")
        self.assertEqual(self.one()["state"], "asking")
        self.lead_says("Go on using your own judgment")
        self.assertIn("another try will not help", self.task(who="lead"))
        self.task("add", "One part in b.txt", "--as", "fix", "--before", "1", who="lead")
        self.assertIn("needs 2 first", self.start("w4", code=1))
        self.finish(2, "part", "a result of its own\n", file="b.txt")
        self.verdict(2, "yes")
        self.until(lambda: self.one(2)["state"] == "accepted")
        self.assertNotIn("another try will not help", self.task(who="lead"))

    def test_enough_looks_again_at_an_old_hand_in_on_main(self):
        self.book(lambda book: book["tasks"][0].update(kind="plain"))
        self.lock_with_three_noes()
        self.assertEqual((self.repo / "a.txt").read_text(), "by w3\n")
        for field in ("copy", "first_closed", "another_method"):
            self.book(lambda book: book["tasks"][0].pop(field, None))
        def forget_branch_marker(book):
            for tried in book["tasks"][0]["tries"]:
                tried.pop("handed_branch", None)
        self.book(forget_branch_marker)
        self.task("tell", "1", "Use the part that works", "--enough", who="lead")
        self.assertEqual(self.one()["state"], "judging")
        self.verdict(1, "yes")
        self.assertEqual((self.one()["state"], self.one(2)["remainder_of"]), ("accepted", 1))

    def test_repassing_a_stage_does_not_reset_the_noes(self):
        before = time.time() - 90
        tries = [
            {"at": before, "ended": "All before use is right. Now use."},
            {"at": before + 1, "failed": "the judge said: no"},
            {"at": before + 2, "failed": "the judge said: no"},
            {"at": before + 3, "ended": "All before use is right. Now use."},
            {"at": before + 4, "failed": "the judge said: no"},
        ]
        self.book(lambda book: book["tasks"][0].update(kind="screen"))
        self.assertIn("another try will not help", self.tries(*tries))
        self.assertNotIn("another try will not help", self.tries(*tries[:-2], {**tries[-1], "at": before + 4}, {**tries[-2], "at": before + 5, "ended": "All before finish is right. Now finish."}))

    def test_dropped_or_previously_accepted_parts_do_not_unlock_it(self):
        self.lock_with_three_noes()
        self.task("add", "One part in b.txt", "--as", "fix", "--before", "1", who="lead")
        def set_part(book, state):
            part = next(each for each in book["tasks"] if each["id"] == 2)
            part.update(state=state, closed=time.time(), first_closed=time.time() - 3600, told=True)
        for state in ("dropped", "accepted"):
            with self.subTest(state=state):
                self.book(lambda book: set_part(book, state))
                self.assertIn("another try will not help", self.task(who="lead"))

    def test_the_waiting_worker_stops_when_a_stronger_model_is_due(self):
        said = self.refused("thread:w1", MIDDLE, "xhigh")
        self.assertIn("a stronger model", said)
        self.assertNotIn("t3_thread_send", said)
        said = self.task("wait", "1", who="thread:w1", code=1)
        self.assertIn("needs a stronger model", said)
        self.assertEqual((self.one()["state"], len(self.one()["tries"])), ("open", 1))

    def test_work_the_judge_sees_after_landing_waits_too(self):
        self.book(lambda book: book["tasks"][0].update(kind="plain"))
        self.start("w1", MIDDLE, "medium")
        slot = self.env_cache() / str(self.one()["slot"])
        self.write("a.txt", "fixed\n", slot)
        said = self.task("done", "1", "Change a", cwd=slot, who="w1")
        self.assertIn("agent task wait 1", said)
        self.until(lambda: self.one()["state"] == "judging")
        self.verdict(1, "no", 'said: "Change a" was missed in a.txt')
        self.assertIn('said: "Change a" was missed in a.txt', self.task("wait", "1", who="w1"))

    def test_the_manager_messages_the_recent_worker_after_a_no(self):
        self.refused("w1", MIDDLE, "medium")
        said = self.refused("thread:w2", MIDDLE, "medium", "1: it still does")
        self.assertIn('t3_thread_send (thread ID w2, mode auto): "agent task start 1"', said)
        self.assertNotIn("NEW worker", said)
        self.assertNotIn("t3_thread_send", self.task(who="lead"))
        said = self.task("start", "1", who="thread:w2")
        self.assertIn("it still does", said)
        self.assertEqual(self.one()["tries"][-1]["who"], "thread:w2")

    def test_the_manager_starts_new_when_the_worker_is_cold_or_interrupted(self):
        self.refused("thread:w1", MIDDLE, "medium")
        for interrupted in (False, True):
            def unavailable(book):
                task = book["tasks"][0]
                task.update(sent=0, waited=time.time() if interrupted else time.time() - 56 * 60)
                task["tries"][-1].update(at=task["waited"], verdict_interrupted=interrupted)

            self.book(unavailable)
            said = self.task(who="lead")
            self.assertNotIn("t3_thread_send", said)
            self.assertIn("agent task start 1", said)

    def test_an_active_worker_can_continue_when_the_manager_would_switch_provider(self):
        self.refused("thread:w1", MIDDLE, "medium")
        for path in (".claude/settings.json", ".gemini/config/hooks.json"):
            self.write(path, '{"hooks":"agent harness guard"}', self.repo.parent)
        now = time.time()
        usage = {app: dict(asked=now, at=now, week=week) for app, week in (("Claude", 30), ("Google", 80))}
        self.write(".local/state/agent-harness/usage.json", json.dumps(usage), self.repo.parent)
        said = self.task(who="lead")
        self.assertIn("Google is next", said)
        self.assertNotIn("t3_thread_send", said)
        self.env["AGENT_MODEL"] = MIDDLE
        self.assertIn('said: "Change a" was missed in a.txt', self.task("wait", "1", who="thread:w1"))

    def test_the_manager_messages_the_worker_when_the_builder_sends_work_back(self):
        self.start("thread:w1", MIDDLE, "medium")

        def sent_back(book):
            task = book["tasks"][0]
            task.update(state="open", slot=None, sent=0, sent_back="The check failed")
            task["tries"][-1]["sent_back"] = True

        self.book(sent_back)
        self.assertIn('t3_thread_send (thread ID w1, mode auto): "agent task start 1"', self.task(who="lead"))

    def test_where_none_is_stronger_another_way_is_asked_for_and_nobody_is_sent_back(self):
        self.write(".codex/models_cache.json", json.dumps({"models": [{"slug": "gpt-9.3-astra"}, {"slug": "gpt-9.2-sol"}]}), self.repo.parent)
        self.env["AGENT_MODEL"] = TOP = "gpt-9.3-astra"
        said = self.tries(*[{"model": model, "effort": "xhigh", "failed": "the judge said: no"} for model in ("gpt-9.2-sol", TOP)])
        self.assertIn(f"Task 1 failed 2 times, and none is stronger than {TOP}: start a NEW worker, effort xhigh or its highest, that goes another way, or split the task. Work out why first", said)
        self.assertRegex(said, rf"agent task start 1[^\n]*(?:\n       title[^\n]*)?\n       model {TOP}, effort xhigh")
        for wrong in ("stronger model than", "No stronger one?"):
            self.assertNotIn(wrong, said)
        self.start("w1", TOP, "xhigh")
        self.assertEqual(self.one()["state"], "running")

    def test_a_model_the_user_wants_never_used_is_never_asked_for(self):
        no = lambda model, **more: {"model": model, "effort": "xhigh", "failed": "the judge said: no", **more}
        fable = "claude-fable-9"
        for tries in ((no(MIDDLE), no(NEXT)), (no(MIDDLE), no(fable)), (no(NEXT), no(fable)), (no(MIDDLE), no(fable, closer="half of it"))):
            said = self.tries(*tries)
            self.assertNotIn("fable", said.lower())
            self.assertIn("opus", said)
        self.tries()
        self.assertIn("which the user wants never used", self.start("w1", fable, "medium", code=1))
        self.assertEqual(self.one()["state"], "open")

    def test_a_no_that_came_nearer_climbs_no_step(self):
        self.refused("w1", MIDDLE, "medium")
        said = self.refused("w2", MIDDLE, "high", "broke: still too even $ grep -qx one a.txt", closer="the edge reaches the frame now")
        self.assertIn(f"Task 1 came nearer, the judge says, so no step up: same model ({MIDDLE}), effort high.\n", said)
        self.assertNotIn("Work out why", said)
        self.assertNotIn("--why", said)
        self.assertIn("The judge found the last one nearer. Keep this: the edge reaches the frame now", self.start("w3", MIDDLE, "high"))
        slot = self.env_cache() / str(self.one()["slot"])
        self.write("a.txt", "by w3\n", slot)
        self.task("done", "1", "Change a", cwd=slot, who="w3")
        self.assertIn("Beside the last try", self.task("judge", who="j"))
        self.verdict(1, "no", "1: it still does")
        # The third no ends it, nearer or not.
        self.assertIn("failed 3 times, so another try will not help", self.task(who="lead"))

    def test_nearer_noes_count_to_three_too(self):
        first = {"model": MIDDLE, "effort": "medium", "failed": "the judge said: no"}
        nearer = {**first, "effort": "high", "closer": "a little"}
        self.assertIn("came nearer, the judge says, so no step up", self.tries(first, nearer))
        self.assertIn("another try will not help", self.tries(first, nearer, nearer))
        # A stage that passed, or work that landed and came back, starts the count anew.
        self.assertNotIn("another try will not help", self.tries(first, first, {"ended": "All before strike is right. Now strike."}, first))

    def test_a_stronger_one_that_came_nearer_goes_on(self):
        said = self.tries({"model": MIDDLE, "effort": "xhigh", "failed": "the judge said: no"}, {"model": NEXT, "effort": "xhigh", "failed": "the judge said: no", "closer": "half of it"})
        self.assertIn(f"so no step up: same model ({NEXT}), effort xhigh or its highest.", said)
        self.assertNotIn("No stronger one?", said)
        self.start("w1", NEXT, "xhigh")  # Not sent off.

    def test_only_a_judge_who_said_no_before_can_say_nearer(self):
        self.start("w1")
        slot = self.env_cache() / str(self.one()["slot"])
        self.write("a.txt", "by w1\n", slot)
        self.task("done", "1", "Change a", cwd=slot, who="w1")
        said = self.task("judge", who="j")
        self.assertNotIn("--closer", said)
        for answer in (("no", 'said: "Change a" was missed in a.txt'), ("yes",)):
            said = self.task("judge", "1", *answer, "--closer", "much", "--checked", "a.txt", who="j", code=1)
            self.assertIn("`--closer` goes with a no only, on work a judge said no to before", said)

    def test_a_stronger_model_goes_on_from_there(self):
        said = self.tries({"model": MIDDLE, "effort": "xhigh", "failed": "could not do it"})
        # It ran as high as can be asked for, so the stronger model at once: and after one that gave up it may be the strongest.
        self.assertIn(f"Task 1 failed 1 time: start a NEW worker on a stronger model than {MIDDLE}, effort xhigh or its highest.", said)
        self.start("w1", NEXT, "xhigh")
        self.assertEqual(self.one()["tries"][-1]["model"], NEXT)

    def test_a_failure_at_high_skips_that_step(self):
        said = self.tries({"model": MIDDLE, "effort": "high", "failed": "the judge said: no"})
        self.assertIn(f"Task 1 failed 1 time on {MIDDLE}: start a NEW worker, same model, effort xhigh or its highest.", said)

    def test_nobody_knows_the_model(self):
        said = self.refused("w1")
        self.assertIn("Task 1 failed 1 time: start a NEW worker, same model, effort high.", said)
        self.assertEqual((self.one()["tries"][0]["model"], self.one()["tries"][0]["effort"]), ("", ""))
        # A list of before has no such fields, and its failures count. Workers that gave up, not noes of the judge.
        said = self.tries({"failed": "could not do it"}, {"failed": "could not do it"})
        self.assertIn("failed 2 times: start a NEW worker, same model, effort xhigh or its highest.", said)
        said = self.tries(*[{"failed": "could not do it"}] * 3)
        self.assertIn("start a NEW worker on a stronger model than the one before, effort xhigh or its highest.", said)
        self.start("w2", MIDDLE)  # Nobody knows that it is the one, so it is not held up.
        said = self.tries(*[{"failed": "could not do it"}] * 4)
        self.assertIn("another try will not help", said)
        said = self.tries(*[{"failed": "could not do it"}] * 5)
        self.assertIn("another try will not help", said)
        # Where each was another model, only the eighth is the end.
        said = self.tries(*[{"model": f"claude-{each}-9", "failed": "could not do it"} for each in range(7)])
        self.assertIn("start a NEW worker on a stronger model than claude-6-9", said)
        said = self.tries(*[{"model": f"claude-{each}-9", "failed": "could not do it"} for each in range(8)])
        self.assertIn("another try will not help", said)

    def test_what_is_no_failure(self):
        said = self.tries({"ended": "went silent"}, {"ended": "stopped"}, {"failed": "the user said: more of it"},
                          {"failed": "error: check.sh", "sent_back": True}, {"ended": "Waits for the tool of task 9."})
        self.assertNotIn("NEW worker", said)
        said = self.tries({"failed": "the user said: more of it"}, {"model": MIDDLE, "failed": "I could not do it"})
        self.assertIn(f"Task 1 failed 1 time on {MIDDLE}: start a NEW worker, same model, effort high.", said)
        # Work that is sent back again and again still ends.
        said = self.tries(*[{"failed": "error: check.sh", "sent_back": True}] * 4)
        self.assertIn("another try will not help", said)
        said = self.tries(*[{"failed": "error: check.sh", "sent_back": True}] * 5)
        self.assertIn("another try will not help", said)

    def test_the_next_tool_begins_a_step_higher(self):
        missing = "TOOL MISSING: it must draw the thing, hand drawing was tried, it cost an hour"
        self.start("w1", MIDDLE, "medium")
        self.task("stuck", "1", missing, who="w1")
        said = self.task(who="lead")
        self.assertNotIn("NEW worker", said)  # The waiting task did not fail, and the first tool is the manager's choice.

        def made(book):
            tool = next(task for task in book["tasks"] if task["id"] == 2)
            tool.update(state="accepted", told=True, tries=[{"who": "w2", "at": time.time(), "why": "", "model": MIDDLE, "effort": "high"}])
        self.book(made)
        self.start("w3", MIDDLE, "medium")
        self.task("stuck", "1", missing, who="w3")
        self.task("brief", "3", BRIEF)
        said = self.task(who="lead")
        self.assertIn(f"Task 3 had a tool made that fell short on {MIDDLE}: start a NEW worker, same model, effort xhigh or its highest.", said)
        self.assertNotIn("Task 1 failed", said)

        def made_again(book):
            tool = next(task for task in book["tasks"] if task["id"] == 3)
            tool.update(state="accepted", told=True, tries=[{"who": "w4", "at": time.time(), "why": "", "model": MIDDLE, "effort": "xhigh"}])
        self.book(made_again)
        self.start("w5", MIDDLE, "medium")
        self.task("stuck", "1", missing, who="w5")
        self.task("brief", "4", BRIEF)
        self.assertIn(f"Task 4 had a tool made that fell short: start a NEW worker on a stronger model than {MIDDLE}, effort xhigh or its highest.", self.task(who="lead"))
        # None stronger was taken, and that tool fell short too: the circle ends.
        self.book(lambda book: next(task for task in book["tasks"] if task["id"] == 4).update(state="accepted", told=True, tries=[{"who": "w6", "at": time.time(), "why": "", "model": MIDDLE, "effort": "xhigh"}]))
        self.start("w7", MIDDLE, "medium")
        self.task("stuck", "1", missing, who="w7")
        self.task("brief", "5", BRIEF)
        self.assertIn("Task 5 follows tools that fell short, so another try will not help", self.task(who="lead"))
        self.assertIn("Trying again will not help", self.start("w8", NEXT, "xhigh", key=5, code=1))

    def test_codex_and_antigravity_say_it_their_way(self):
        session = "0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0"
        turn = '{"type":"turn_context","payload":{"model":"gpt-9","collaboration_mode":{"settings":{"reasoning_effort":"low"}},"effort":"%s"}}\n'
        self.write(f".codex/sessions/2026/12/30/rollout-{session}.jsonl", turn % "medium" + turn % "high", self.repo.parent)
        self.env["CODEX_THREAD_ID"] = session
        self.task("start", "1", who="w1")
        self.assertEqual((self.one()["tries"][0]["model"], self.one()["tries"][0]["effort"]), ("gpt-9", "high"))
        del self.env["CODEX_THREAD_ID"]
        self.task("add", "Change b", "--as", "fix")
        self.env["AGENT_MODEL"] = "gemini-9-flash-medium"
        self.task("start", "2", who="w2")
        self.assertEqual((self.one(2)["tries"][0]["model"], self.one(2)["tries"][0]["effort"]), ("gemini-9-flash", "medium"))
