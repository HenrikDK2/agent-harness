"""A refactor of a whole project: the program makes the tasks, notes what was read, keeps the plan file and brings it back."""

from pathlib import Path
import json
import shutil
import unittest

from task_case import AGENT, TaskCase


class Refactor(TaskCase):
    def setUp(self):
        super().setUp()
        for folder in ("one", "two", "three", "four", "five", "six"):
            self.write(f"{folder}/{folder}.py", "".join(f"value_{n} = {n}\n" for n in range(2000)))
        self.git("add", ".")
        self.git("commit", "-qm", "the project")

    def start(self, *more, limit="4000"):
        said = self.task("add", "refactor it all, says me@home.example", "--as", "refactor", *more, who="lead")
        self.assertIn("The program measured", said)
        self.assertIn("ask the user everything", self.task(who="lead"))
        self.task("speed", "none", "--limit", limit, who="lead")
        return self.docs()

    def docs(self):
        """The documents and rules first: no wave before that task is done."""
        self.task(who="lead")
        self.assertEqual(self.tasks(), [])
        self.through(next(task for task in self.book()["tasks"] if task.get("docs")), edit=lambda slot: None)
        return self.task(who="lead")

    def tasks(self, state="open"):
        return [task for task in self.book()["tasks"] if task.get("scope") and task["state"] == state]

    def read(self, slot, task, who):
        for name in task["scope"]:
            total = len((slot / name).read_text().splitlines()) if (slot / name).exists() else 0
            for first in range(1, total + 1, 200):
                self.call([AGENT, "read", name, str(first), str(first + 199)], slot, who, 0)

    def through(self, task, who="w1", edit=None):
        """The worker reads all, changes something and hands in; then the judge says yes."""
        key = task["id"]
        slot = self.begin(key, who)
        self.read(slot, task, who)
        if edit is None:
            name = task["scope"][0]
            edit = lambda slot: self.write(name, (slot / name).read_text() + f"done_{key} = True\n", slot)
        edit(slot)
        said = self.task("done", str(key), "done", cwd=slot, who=who)
        if self.one(key)["state"] == "judging":
            self.verdict(key, "yes")
        self.until(lambda: self.one(key)["state"] == "accepted")

    def plan(self, name="REFACTOR.md"):
        return self.git("show", f"main:{name}")

    def test_the_whole_way_and_on_in_a_clone(self):
        said = self.start()
        self.assertIn("refactor: 0 of 9 files, wave 1 of", said)
        first = self.tasks()
        self.assertGreater(len(first), 1)
        self.through(first[0])
        said = self.task(who="lead")
        self.assertIn(f"refactor: {len(first[0]['scope'])} of", said)
        self.assertIn("- [x]", self.plan())
        data = self.plan("REFACTOR.json")
        for private in ("home.example", self.tmp.name):
            self.assertNotIn(private, data + self.plan())

        # Stopped in the middle of the second task, then another machine.
        second = self.tasks()[0]
        slot = self.begin(second["id"], "w1")
        self.write("half.py", "half = 1\n", slot)
        self.git("add", ".", cwd=slot)
        self.git("commit", "-qm", "half", cwd=slot)
        base = Path(self.tmp.name)
        self.git("init", "-q", "--bare", "-b", "main", str(base / "origin.git"))
        self.git("remote", "add", "origin", str(base / "origin.git"))
        self.write(".local/state/agent-harness/throwaway", "", base)
        self.assertIn("may I push these branches", self.task(who="lead"))
        said = self.task("push", "yes", who="lead")
        self.assertIn(f"agent-work/{second['id']}", said)

        other = base / "elsewhere"
        other.mkdir()
        self.git("clone", "-q", str(base / "origin.git"), str(other / "app"))
        self.repo = other / "app"
        self.env.update(HOME=str(other), XDG_CACHE_HOME=str(other / "cache"))
        for name in ("cache/agent-harness-walls", ".local/state/agent-harness/problems.json"):
            source = base / name
            (other / name).parent.mkdir(parents=True, exist_ok=True)
            (shutil.copytree if source.is_dir() else shutil.copy)(source, other / name)
        said = self.task(who="lead")
        self.assertIn("taken from its plan file", said)
        self.assertEqual([task["state"] for task in self.book()["tasks"]].count("accepted"), 2)
        self.assertEqual(self.one(second["id"])["scope"], second["scope"])
        self.assertIn(f"agent-work/{second['id']}", self.git("branch", "--list", "agent-work/*"))

        for _ in range(20):
            open_tasks = self.tasks()
            if not open_tasks:
                break
            self.through(open_tasks[0])
            said = self.task(who="lead")
        self.assertIn("The refactor is done", said)
        self.assertIn("closed", self.plan())
        self.assertNotIn("The refactor is done", self.task(who="lead"))

    def test_done_is_refused(self):
        self.start(limit="1000")
        task = self.tasks()[0]
        key = task["id"]
        slot = self.begin(key, "w1")
        name = task["scope"][0]
        self.call([AGENT, "read", name, "1", "300"], slot, "w1", 0)
        said = self.task("done", str(key), "done", cwd=slot, who="w1", code=1)
        self.assertIn(f"{name} 301-", said)
        self.read(slot, task, "w1")
        said = self.task("done", str(key), "done", cwd=slot, who="w1", code=1)
        self.assertIn("more than 1000", said)
        for each in task["scope"]:
            self.write(each, "# TODO later\nx = thing.unwrap()\n", slot)
        said = self.task("done", str(key), "done", cwd=slot, who="w1", code=1)
        self.assertIn("TODO", said)
        self.assertIn("panics or swallowed errors", said)

    def test_slower_is_refused_and_the_users_computer_pushes_nothing(self):
        self.write("speed.sh", "test ! -e slow || sleep $(cat slow)\n")
        self.git("add", ".")
        self.git("commit", "-qm", "speed")
        self.task("add", "refactor it", "--as", "refactor", who="lead")
        self.task("speed", "test ! -e /home/example/x", who="lead")
        self.task(who="lead")
        self.assertNotIn("/home/example", self.plan("REFACTOR.json") + self.plan())  # The repository may be public.
        self.task("speed", "sh speed.sh", "--limit", "4000", who="lead")
        self.docs()
        self.assertIn("user's computer", self.task("push", "yes", who="lead", code=1))
        task = self.tasks()[0]
        slot = self.begin(task["id"], "w1")
        self.read(slot, task, "w1")
        self.write("slow", "1", slot)
        self.assertIn("slower:", self.task("done", str(task["id"]), "done", cwd=slot, who="w1", code=1))
        # The whole computer is busy now: main is as slow, so the work is not.
        self.write("slow", "2")  # More than the copy takes, so a loaded test machine does not decide.
        self.task("done", str(task["id"]), "done", cwd=slot, who="w1")

    def hook(self, slot, tool, given, **more):
        """The guard on a call of a helper in the worker's copy."""
        call = {"hook_event_name": "PreToolUse", "tool_name": tool, "cwd": str(slot), "tool_input": given, "session_id": "s", "agent_id": "scout", **more}
        return self.call([AGENT, "harness", "guard"], slot, "w1", 0, stdin=json.dumps(call))

    def test_what_a_scout_reads_counts(self):
        self.start()
        first, second = self.tasks()[:2]
        slot = self.begin(first["id"], "w1")
        name = first["scope"][0]
        self.assertIn("A `scout` reads every line", self.task(cwd=slot, who="w1"))
        self.assertIn("Send a scout", self.task("done", str(first["id"]), "done", cwd=slot, who="w1", code=1))
        # agy's own read names the path and the lines otherwise, its numbers as words.
        read = lambda tool, given: self.call([AGENT, "harness", "guard"], slot, "w1", 0, stdin=json.dumps(
            {"conversationId": "s", "toolCall": {"name": tool, "args": given}}))
        read("read_file", {"Path": str(slot / name), "StartLine": "1", "EndLine": "3"})
        self.assertIn(f"{name} 4-", self.task("done", str(first["id"]), "done", cwd=slot, who="w1", code=1))
        read("view_file", {"AbsolutePath": str(slot / name), "StartLine": 4})
        # With no last line it shows 800 lines.
        self.assertIn(f"{name} 804-", self.task("done", str(first["id"]), "done", cwd=slot, who="w1", code=1))
        for name in first["scope"]:
            self.hook(slot, "Read", {"file_path": str(slot / name)})
        self.task("done", str(first["id"]), "done", cwd=slot, who="w1")
        slot = self.begin(second["id"], "w2")
        for name in second["scope"]:
            self.assertNotIn("deny", self.hook(slot, "Bash", {"command": f"agent read {name} 1 200"}))
        self.read(slot, second, "w2")
        self.task("done", str(second["id"]), "done", cwd=slot, who="w2")

    def test_a_read_that_shows_nothing_counts_nothing(self):
        self.start()
        task = self.tasks()[0]
        slot = self.begin(task["id"], "w1")
        self.task("pause", "stop", who="lead")
        for name in task["scope"]:
            self.hook(slot, "Read", {"file_path": str(slot / name)})
        self.task("resume", who="lead")
        slot = self.begin(task["id"], "w1")
        for name in task["scope"]:
            self.write(name, "".join(f"value_{n} = '{'x' * 80}'\n" for n in range(2000)), slot)
            self.hook(slot, "Read", {"file_path": str(slot / name), "offset": 1, "limit": 2000})
        said = self.task("done", str(task["id"]), "done", cwd=slot, who="w1", code=1)
        for name in task["scope"]:
            self.assertIn(f"{name} 1-", said)

    def test_the_size_limit_holds_after_and_repeats_are_named(self):
        self.start(limit="2500")
        task = self.tasks()[0]
        slot = self.begin(task["id"], "w1")
        self.read(slot, task, "w1")
        name = task["scope"][0]
        block = "".join(f"a_rather_long_name_{n} = some_function({n})\n" for n in range(8))
        self.write(name, (slot / name).read_text() + block, slot)
        self.write(task["scope"][1], (slot / task["scope"][1]).read_text() + block, slot)
        said = self.task("done", str(task["id"]), "done", cwd=slot, who="w1", code=1)
        self.assertIn("repeated blocks", said)
        self.assertIn(f"{name}:", said)
        self.assertIn(f"and {task['scope'][1]}:", said) if name < task["scope"][1] else self.assertIn(f"{task['scope'][1]}:", said)

        # Also a task that is no part of the refactor.
        self.task("add", "make one longer", who="lead")
        key = self.book()["tasks"][-1]["id"]
        slot = self.begin(key, "w2")
        self.write("one/one.py", (slot / "one/one.py").read_text() + "more = 1\n" * 600, slot)
        self.assertIn("one/one.py: 2600 lines, more than 2500", self.call([AGENT, "harness", "check", "."], slot, "w2", 1))
        self.assertIn("one/one.py: 2600 lines", self.task("done", str(key), "done", cwd=slot, who="w2", code=1))

    def test_a_file_changed_outside_is_open_again_and_skipping_needs_a_reason(self):
        self.start()
        task = self.tasks()[0]
        self.through(task)
        name = task["scope"][0]
        before = self.task(who="lead")
        self.write(name, "changed = True\n")
        self.git("commit", "-qam", "by hand")
        self.assertIn(f"refactor: {len(task['scope']) - 1} of", self.task(who="lead"), before)
        self.task("skip", "two", "", who="lead", code=1)
        self.assertIn("Tell the user", self.task("skip", "two", "made by a tool", who="lead"))
        self.assertIn("of 8 files", self.task(who="lead"))
        self.task("as", "refactor", str(self.tasks()[0]["id"]), who="lead", code=1)


if __name__ == "__main__":
    unittest.main()
