"""A start on a strongest model is put on the middle one, unless the user named it in their last message, it is a review of
another provider's work, or `agent task` printed it after failures."""
import json
import os
import subprocess
import tempfile
import unittest
from pathlib import Path

AGENT = str(Path(__file__).resolve().parent.parent / "bin/agent")
FABLE = "claude-fable-9"
OPUS, SONNET, ASTRA, SOL = "claude-opus-9-1", "claude-sonnet-9-2", "gpt-9-astra", "gpt-9.1-sol"
T3 = "mcp__t3-code__"


def user(text, **more):
    return {"type": "user", "message": {"role": "user", "content": text}, "entrypoint": "t3-code", "isSidechain": False, **more}


def said(model):
    return {"type": "assistant", "message": {"role": "assistant", "model": model, "content": []}, "isSidechain": False}


def queued(text, **more):
    return {"type": "attachment", "attachment": {"type": "queued_command", "commandMode": "prompt", "prompt": text, **more}}


RESULT = {"type": "user", "message": {"role": "user", "content": [{"type": "tool_result", "content": "use opus"}]}, "toolUseResult": {}}


class Models(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.home = Path(tmp.name)
        self.env = {**os.environ, "HOME": str(self.home), "XDG_CACHE_HOME": str(self.home / "cache"), "CODEX_HOME": str(self.home / ".codex")}
        self.env.pop("CLAUDE_PROJECT_DIR", None)
        for name, slugs in (("claudeAgent", [OPUS, "claude-sonnet-8", SONNET, "claude-haiku-9"]), ("codex", [ASTRA, "gpt-9-sol", SOL, "gpt-9-luna"]), ("antigravity", ["gemini-4-neon", "gemini-4-carbon", "gemini-helium"])):
            self.write(f".t3/caches/{name}.json", json.dumps({"models": [{"slug": slug} for slug in slugs]}, indent=2))

    def write(self, name, text):
        file = self.home / name
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(text)
        return file

    def notes(self, *lines, name="notes.jsonl"):
        return str(self.write(name, "".join(json.dumps(line, separators=(",", ":")) + "\n" for line in lines)))

    def guard(self, tool, given, lines=(), **more):
        hook = {"session_id": "s", "cwd": str(self.home), "tool_name": tool, "tool_input": given, "permission_mode": "bypassPermissions",
                "transcript_path": self.notes(*lines), **more}
        return self.raw(json.dumps(hook))

    def raw(self, text):
        done = subprocess.run([AGENT, "harness", "guard"], input=text, env=self.env, cwd=self.home, capture_output=True, text=True, timeout=30)
        self.assertNotIn("panic", done.stderr)
        return done

    def passes(self, done):
        self.assertEqual((done.returncode, done.stdout, done.stderr), (0, "", ""))

    def swapped(self, done):
        self.assertEqual((done.returncode, done.stderr), (0, ""))
        answer = json.loads(done.stdout)["hookSpecificOutput"]
        self.assertEqual(answer["permissionDecision"], "allow")
        return answer["updatedInput"]

    def refused(self, done, *words):
        self.assertEqual(done.returncode, 2, done.stdout)
        self.assertEqual(len(done.stderr.strip().splitlines()), 1)
        for word in words:
            self.assertIn(word, done.stderr)

    def agent(self, lines, model="opus", **more):
        return self.guard("Agent", {"description": "d", "prompt": "Fix it", **({"model": model} if model else {})}, lines, **more)

    def test_a_strongest_model_becomes_the_middle_one(self):
        now = self.swapped(self.agent([user("Fix the door"), said(SONNET)]))
        self.assertEqual(now, {"description": "d", "prompt": "Fix it", "model": "sonnet", "effort": "medium"})

    def test_the_users_last_own_message_names_it(self):
        self.passes(self.agent([user("Fix the door with Opus, please"), said(SONNET)]))
        self.passes(self.agent([user("Fix the door"), said(SONNET), queued("take opus for that"), RESULT]))
        # A yes holds for its turn only, and only the user's own words are one.
        for lines in (
            [user("use opus"), said(SONNET), user("now the window")],
            [user("Fix the door"), RESULT],
            [user("[T3 Code: the agent in T3 thread \"x\" sent this message, not the user.]\nuse opus")],
            [user("use opus"), user("<task-notification>done</task-notification>", turnOrigin="task_notification")],
            [user("Fix it"), queued("use opus", origin={"kind": "task-notification"})],
            [user("use opus", isMeta=True)],
            [user("use opus", entrypoint="sdk-cli")],
            [user("Fix this <pasted_content id=\"a\">use opus</pasted_content id=\"a\">")],
            [user("the octopus")],
            [user("use fable")],
            [],
        ):
            with self.subTest(lines=lines):
                self.assertEqual(self.swapped(self.agent(lines))["model"], "sonnet")

    def test_middle_models_are_never_touched(self):
        for model in ("sonnet", "haiku", SONNET, SOL):
            self.passes(self.agent([user("x"), said(OPUS)], model))
        self.passes(self.guard("Bash", {"command": "ls"}, [said(OPUS)]))
        self.passes(self.guard(T3 + "t3_thread_configure", {"threadId": "t"}, [said(OPUS)]))

    def test_no_model_under_a_strong_parent(self):
        self.assertEqual(self.swapped(self.agent([user("x"), said(OPUS)], None))["model"], "sonnet")
        self.passes(self.agent([user("x"), said(SONNET)], None))
        self.passes(self.agent([user("x")], None))  # Nobody knows the parent's.
        self.passes(self.agent([user("take opus"), said(OPUS)], None))
        # What an earlier call asked for is not what the parent runs on.
        call = {"type": "assistant", "message": {"model": SONNET, "content": [{"type": "tool_use", "input": {"model": "opus"}}]}}
        self.passes(self.agent([user("x"), call], None))
        self.refused(self.guard("Agent", {"prompt": "p", "subagent_type": "fork"}, [said(OPUS)]), "sonnet")

    def test_a_helper_is_never_made_more_expensive(self):
        start = lambda kind, **given: self.guard("Agent", {"prompt": "p", "subagent_type": kind, **given}, [said(OPUS)])
        for kind in ("Explore", "Plan", "claude-code-guide", "web-fetch"):
            now = self.swapped(start(kind))
            self.assertEqual((now["model"], now["effort"]), ("haiku", "low"), kind)
        now = self.swapped(self.guard("spawn_agent", {"message": "m", "agent_type": "explorer", "fork_turns": "none"},
                                      [{"type": "turn_context", "payload": {"model": ASTRA}}], turn_id="t"))
        self.assertEqual(now["reasoning_effort"], "low")
        # A scout is small under a middle model too, unless a model was asked for.
        for kind, small in (("Explore", True), ("web-fetch", True), ("Plan", False), ("general-purpose", False)):
            done = self.guard("Agent", {"prompt": "p", "subagent_type": kind}, [said(SONNET)])
            self.assertEqual(self.swapped(done)["model"], "haiku") if small else self.passes(done)
        effort = lambda prompt="p", **given: self.swapped(self.guard("Agent", {"prompt": prompt, "subagent_type": "Explore", **given}, [said(SONNET)]))["effort"]
        self.assertEqual((effort(), effort("Where is the door made?"), effort(model="haiku")), ("low",) * 3)
        some = "Where is the door made? Who opens it?"
        self.assertEqual((effort(some), effort(some, model="sonnet", effort="low"), effort("Compare a.rs with b.rs"), effort("word " * 100)), ("medium",) * 4)
        for much in ("Where? Who calls it? What tests it? What else?", "Read:\n- a\n- b\n- c\n- d", "Compare a.rs, b.rs, src/c.rs and d.rs.", "word " * 300):
            self.assertEqual(effort(much), "high", much[:40])
        self.passes(self.guard("Agent", {"prompt": "p", "subagent_type": "Explore", "model": "haiku", "effort": "high"}, [said(SONNET)]))
        self.passes(self.guard("Agent", {"prompt": "p", "subagent_type": "Explore"}, [said("claude-haiku-9")]))
        now = self.swapped(self.guard("spawn_agent", {"message": "m", "agent_type": "explorer", "fork_turns": "none"},
                                      [{"type": "turn_context", "payload": {"model": SOL}}], turn_id="t"))
        self.assertEqual((now["model"], now["reasoning_effort"]), ("gpt-9-luna", "low"))
        # One whose own definition names a model keeps it, wherever the definition lies and whatever its file is called.
        self.write(".claude/agents/a.md", "---\nname: tidy\nmodel: haiku\n---\nTidy.\n")
        self.write("app/.claude/agents/more/b.md", "---\nname: Explore\nmodel: sonnet\n---\nLook.\n")
        self.write("app/.claude/agents/c.md", "---\nname: heir\nmodel: inherit\n---\nx\n")
        self.passes(start("tidy"))
        self.passes(self.guard("Agent", {"prompt": "p", "subagent_type": "Explore"}, [said(OPUS)], cwd=str(self.home / "app")))
        self.assertEqual(self.swapped(self.guard("Agent", {"prompt": "p", "subagent_type": "heir"}, [said(OPUS)], cwd=str(self.home / "app")))["model"], "sonnet")
        self.passes(start("someplugin:helper"))  # A plugin's definition is not looked for, so it may name one.

    def test_a_scout_is_small_whatever_an_agent_asks_for(self):
        """The user: "when using scouts, prefer haiku/luna (if available)". Only their own word gives a scout more."""
        for asked in ("sonnet", "opus", SONNET, OPUS):
            for kind in ("scout", "Explore", "web-fetch", "claude-code-guide"):
                start = lambda lines: self.guard("Agent", {"prompt": "p", "subagent_type": kind, "model": asked}, lines)
                self.assertEqual(self.swapped(start([user("x"), said(OPUS)]))["model"], "haiku", (asked, kind))
                self.passes(start([user("Take opus and sonnet for the scouts"), said(OPUS)])) if kind == "claude-code-guide" else None
        self.passes(self.guard("Agent", {"prompt": "p", "subagent_type": "Plan", "model": "sonnet"}, [user("x"), said(OPUS)]))
        # Codex, also by its name alone: a lead gave no type and sealed the message, and the scout ran on the strongest,
        # as some task of the project had earned that one.
        self.write("app/.git/agent/tasks.json", json.dumps({"tasks": [{"id": 1, "state": "open", "dearest": True}]}))
        sealed = "g" * 200
        spawn = lambda parent, **given: self.guard("spawn_agent", {"message": sealed, "fork_turns": "none", **given}, [{"type": "turn_context", "payload": {"model": parent}}],
                                                   turn_id="t", cwd=str(self.home / "app"))
        for parent in (ASTRA, SOL):
            for given in ({"task_name": "explore"}, {"task_name": "find_callers"}, {"agent_type": "scout", "task_name": "n"}, {"agent_type": "scout", "model": SOL}, {"task_name": "scout", "model": ASTRA}):
                self.assertEqual(self.swapped(spawn(parent, **given))["model"], "gpt-9-luna", (parent, given))
            self.refused(spawn(parent, task_name="explore", fork_turns="all"), "gpt-9-luna", "fork_turns")
        self.passes(spawn(SOL, task_name="finder_screen"))
        # Codex 0.180 puts the group before the name. Six scouts ran on their parents' models for that.
        turn = [{"type": "turn_context", "payload": {"model": SOL}}]
        for name in ("collaborationspawn_agent", "collaboration.spawn_agent", "collaboration__spawn_agent"):
            given = {"agent_type": "scout", "task_name": "scout", "message": sealed}
            self.refused(self.guard(name, given, turn, turn_id="t"), "gpt-9-luna", "fork_turns")
            self.assertEqual(self.swapped(self.guard(name, {**given, "fork_turns": "none"}, turn, turn_id="t"))["model"], "gpt-9-luna")
        self.passes(self.guard("mcp__other__spawn_agent", given, turn, turn_id="t"))
        # Google.
        start = lambda model, **given: json.loads(self.raw(json.dumps({"rootConversationId": "r", "conversationId": "r", "modelName": model, "toolCall": {
            "name": "invoke_subagent", "args": {"Subagents": [{"Prompt": "p", **given}]}}})).stdout or "{}").get("overwrite", {"Subagents": [None]})["Subagents"][0]
        for given in ({}, {"Model": "inherit"}, {"Model": "flash"}, {"Model": "pro"}):
            self.assertEqual(start("gemini-4-neon", TypeName="scout", **given)["Model"], "flash_lite", given)
        self.assertIsNone(start("gemini-4-neon", TypeName="scout", Model="flash_lite"))
        self.assertIsNone(start("gemini-4-helium", TypeName="research"))
        self.assertEqual(start("gemini-4-neon")["Model"], "flash")
        self.assertIsNone(start("gemini-4-helium"))

    def test_a_no_before_the_name_is_no_yes(self):
        for words in ("I want you to stop using opus for everything.", "Don't use Opus.", "don’t use opus", "Never take opus for this",
                      "no opus please", "This is not a job for claude-opus-9.1", "Use opus. Or rather, do not use opus!"):
            with self.subTest(words=words):
                self.assertEqual(self.swapped(self.agent([user(words)]))["model"], "sonnet")
        for words in ("Not this one. Use opus for the walls", "No!\nuse opus", "No, use opus", "use opus, not sonnet", "Use opus for the notes"):
            with self.subTest(words=words):
                self.passes(self.agent([user(words)]))

    def test_a_review_of_another_providers_work(self):
        task = lambda role, instance, model: {"task": "Look", "role": role, "target": {"providerInstanceId": instance, "model": model}}
        self.passes(self.guard(T3 + "delegate_task", task("review", "codex", ASTRA), [user("x")]))
        now = self.swapped(self.guard(T3 + "delegate_task", task("review", "claudeAgent", OPUS), [user("x")]))
        self.assertEqual(now["target"], {"providerInstanceId": "claudeAgent", "model": SONNET, "options": {"effort": "medium"}})
        self.passes(self.guard(T3 + "delegate_task", task("review", "antigravity", OPUS), [user("x")]))  # A lent one is another app's too.
        now = self.swapped(self.guard(T3 + "delegate_task", task("implementation", "codex", ASTRA), [user("x")]))
        self.assertEqual(now["target"], {"providerInstanceId": "codex", "model": SOL, "options": {"reasoningEffort": "medium"}})

    def test_each_t3_tool(self):
        chosen = {"instanceId": "claudeAgent", "model": OPUS}
        middle = {"instanceId": "claudeAgent", "model": SONNET, "options": {"effort": "medium"}}
        for tool in ("t3_thread_launch", "t3_thread_configure"):
            self.assertEqual(self.swapped(self.guard(T3 + tool, {"title": "t", "modelSelection": chosen}, [user("x")])), {"title": "t", "modelSelection": middle})
        threads = {"threads": [{"prompt": "a", "target": {"model": OPUS}}, {"prompt": "b", "target": {"model": SONNET}}]}
        now = self.swapped(self.guard("mcp__t3_code_direct__create_threads", threads, [user("x")]))
        self.assertEqual([each["target"]["model"] for each in now["threads"]], [SONNET, SONNET])
        now = self.swapped(self.guard(T3 + "delegate_task", {"task": "t"}, [said(OPUS)]))
        self.assertEqual(now["target"]["model"], SONNET)

    def test_codex(self):
        turn = {"type": "turn_context", "payload": {"model": ASTRA, "turn_id": "t"}}
        words = lambda text: {"type": "response_item", "payload": {"type": "message", "role": "user", "content": [{"type": "input_text", "text": text}]}}
        spawn = lambda lines, **given: self.guard("spawn_agent", {"message": "m", "task_name": "n", **given}, lines, turn_id="t")
        now = self.swapped(spawn([words("x"), turn], model=ASTRA, fork_turns="none"))
        self.assertEqual((now["model"], now["reasoning_effort"], now["message"]), (SOL, "medium", "m"))
        self.passes(spawn([words("use astra"), turn, words("<environment_context>y</environment_context>")]))
        self.refused(spawn([words("x"), turn]), SOL, "fork_turns")  # A full fork takes no model.
        agents = {"type": "session_meta", "payload": {"thread_source": "subagent"}}
        self.assertEqual(self.swapped(spawn([agents, words("use astra"), turn], model=ASTRA, fork_turns="none"))["model"], SOL)

    def test_a_start_that_agent_task_printed_after_failures(self):
        repo = self.home / "app"
        self.write("app/.git/agent/tasks.json", json.dumps({"tasks": [{"id": 1, "state": "open", "dearest": True}, {"id": 2, "state": "open"}, {"id": 4, "state": "review"}]}))
        start = lambda key: self.guard("Agent", {"prompt": f"Do what this prints: cd {repo} && agent task start {key}", "model": "opus"}, [user("x")])
        self.passes(start(1))
        for key in (2, 3, 11):
            self.assertEqual(self.swapped(start(key))["model"], "sonnet")
        # A review that it printed is the strongest's too, also on the lead's own app: another maker may have run out.
        review = lambda key: self.guard(T3 + "delegate_task", {"task": f"cd {repo} && agent task review {key}", "role": "review", "target": {"providerInstanceId": "claudeAgent", "model": OPUS}}, [user("x")])
        self.passes(review(4))
        for key in (1, 2):
            self.assertEqual(self.swapped(review(key))["target"]["model"], SONNET)

    def test_one_the_user_wants_never_used_is_never_started(self):
        repo = self.home / "app"
        self.write("app/.git/agent/tasks.json", json.dumps({"tasks": [{"id": 1, "state": "open", "dearest": True}]}))
        printed = f"Do what this prints: cd {repo} && agent task start 1"
        for model in ("fable", FABLE):
            self.assertEqual(self.swapped(self.agent([user("use fable")], model))["model"], "sonnet")
            self.assertEqual(self.swapped(self.guard("Agent", {"prompt": printed, "model": model}, [user("x")]))["model"], "sonnet")
            self.assertEqual(self.swapped(self.guard("Agent", {"prompt": "p", "model": model, "subagent_type": "Explore"}, [user("use fable")]))["model"], "haiku")
        self.assertEqual(self.swapped(self.agent([user("use fable"), said(FABLE)], None))["model"], "sonnet")
        target = {"providerInstanceId": "claudeAgent", "model": FABLE}
        turn = {"type": "turn_context", "payload": {"model": ASTRA, "turn_id": "t"}}
        words = {"type": "response_item", "payload": {"type": "message", "role": "user", "content": [{"type": "input_text", "text": "use fable"}]}}
        for lines, more in (([user("use fable")], {}), ([words, turn], {"turn_id": "t"})):
            for role in ("review", "implementation"):
                now = self.swapped(self.guard(T3 + "delegate_task", {"task": printed, "role": role, "target": target}, lines, **more))
                self.assertEqual(now["target"]["model"], SONNET)

    def test_where_the_input_cannot_be_changed(self):
        helpers = {"Subagents": [{"Prompt": "p", "Model": "gemini-4-carbon"}, {"Prompt": "p", "Model": "gemini-4-carbon", "TypeName": "research"}]}
        done = self.raw(json.dumps({"rootConversationId": "r", "conversationId": "r", "toolCall": {"name": "invoke_subagent", "args": helpers}}))
        said_so = json.loads(done.stdout)  # agy takes a changed input as `overwrite`.
        first, second = (each["Model"] for each in said_so["overwrite"]["Subagents"])
        # agy takes a tier, not a model's name.
        self.assertEqual((first, second), ("flash", "flash_lite"), done.stderr)
        # Under the strongest, a helper that names none or `inherit` would run on it too.
        inherit = {"Subagents": [{"Prompt": "p"}, {"Prompt": "p", "Model": "inherit"}]}
        for model, wanted in (("gemini-4-carbon", ["flash", "flash"]), ("gemini-4-neon", ["flash", "flash"]), ("gemini-4-helium", None)):
            done = self.raw(json.dumps({"rootConversationId": "r", "conversationId": "r", "modelName": model, "toolCall": {"name": "invoke_subagent", "args": inherit}}))
            swapped = json.loads(done.stdout or "{}").get("overwrite")
            self.assertEqual(swapped and [each["Model"] for each in swapped["Subagents"]], wanted, done.stderr)
        # Codex that may ask the user: "allow" would answer for them.
        self.refused(self.guard("spawn_agent", {"message": "m", "model": ASTRA, "fork_turns": "none"}, turn_id="t", permission_mode="default"), SOL)

    def test_broken_input(self):
        self.assertEqual(self.swapped(self.agent([], transcript_path="/nowhere"))["model"], "sonnet")
        self.passes(self.agent([], "sonnet", transcript_path="/nowhere"))
        self.passes(self.guard(T3 + "delegate_task", {"task": "t", "target": "opus?"}, [said(SONNET)]))
        for text in ('{"tool_name":"Agent","tool_input":', '{"tool_name":"Agent","tool_input":[]}'):
            self.passes(self.raw(text))


if __name__ == "__main__":
    unittest.main()
