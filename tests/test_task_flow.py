"""The whole way of a wish: added, worked on, checked, reviewed, on main. And what happens when a step fails."""

import json
import os
from pathlib import Path
import subprocess
import tempfile
import time
import unittest

ROOT = Path(__file__).resolve().parent.parent
AGENT = str(ROOT / "bin/agent")


class FlowCase(unittest.TestCase):
    """A throwaway project whose check finds the word bug in any file."""

    check = "sh check.sh {files}"
    more = ""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(ignore_cleanup_errors=True)
        self.addCleanup(self.tmp.cleanup)
        base = self.home = Path(self.tmp.name).resolve()
        self.repo = base / "app"
        self.repo.mkdir()
        (base / "tmp").mkdir()  # In place of /tmp, so that no test sweeps the computer's.
        told = ("XDG_DATA_HOME", "XDG_CONFIG_HOME", "T3CODE_THREAD_ID", "CLAUDECODE", "CLAUDE_CODE_SESSION_ID", "CLAUDE_CONFIG_DIR", "CODEX_THREAD_ID", "CODEX_HOME", "AGENT_ID", "AGENT_MODEL", "AGENT_ROOM")
        self.env = {key: value for key, value in os.environ.items() if key not in told}
        self.env.update(HOME=str(base), XDG_CACHE_HOME=str(base / "cache"), GIT_CONFIG_NOSYSTEM="1", GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@t",
                        GIT_COMMITTER_NAME="t", GIT_COMMITTER_EMAIL="t@t", AGENT_DOOR="1", XDG_RUNTIME_DIR="", AGENT_TEST_TMP=str(base / "tmp"))
        # Without walls: test_break_in.py tries those.
        boot = Path("/proc/sys/kernel/random/boot_id").read_text().strip()
        self.write(f"cache/agent-harness-walls/{os.stat('/proc/self/ns/user').st_ino}", f"{boot} no\n", base)
        # Claude and Google are signed in, and ask the guard. Codex is not there.
        self.write(".claude.json", "{}", base)
        self.write(".claude/settings.json", '{"hooks": "agent harness guard"}', base)
        self.write(".gemini/antigravity-cli/x", "", base)
        self.write(".gemini/config/hooks.json", '{"hooks": "agent harness guard"}', base)
        self.left(Claude=60, Google=50)
        self.git("init", "-q", "-b", "main")
        self.write("check.sh", '[ $# = 0 ] || ! grep -Hn bug -- "$@" 2>/dev/null | sed "s/^/error: /" | grep .\n')
        self.write("a.txt", "one\n")
        self.write("b.txt", "one\n")
        self.write("live/c.txt", "one\n")
        self.write(".agent.toml", f'check = "{self.check}"\nworkers = 2\ntimeout_minutes = 1\ndirect = ["live/"]\n{self.more}')
        self.git("add", ".")
        self.git("commit", "-qm", "first")
        self.task("init")

    def call(self, command, cwd=None, who=None, code=0):
        env = {**self.env, **({"T3CODE_THREAD_ID": who} if who else {})}
        run = subprocess.run(command, cwd=cwd or self.repo, env=env, capture_output=True, text=True)
        said = run.stdout + run.stderr
        if code is not None:
            self.assertEqual(run.returncode, code, f"{command}\n{said}")
        return said

    def git(self, *args, **more):
        return self.call(["git", *args], **more)

    def task(self, *args, **more):
        return self.call([AGENT, "task", *args], **more)

    def write(self, name, text, cwd=None):
        file = (cwd or self.repo) / name
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(text)

    def left(self, **weeks):
        """What each provider has left of its week, as if just asked."""
        now = time.time()
        said = {name: {"asked": now, "at": now, "week": week, "hours": None} for name, week in weeks.items()}
        self.write(".local/state/agent-harness/usage.json", json.dumps(said), self.home)

    def book(self):
        return json.loads((self.repo / ".git/agent/tasks.json").read_text())

    def one(self, key=1):
        return next(each for each in self.book()["tasks"] if each["id"] == key)

    def copy(self, key=1):
        return next((self.home / "cache/agent-harness").glob("app-*")) / str(self.one(key)["slot"])

    def main(self, name):
        return self.git("show", f"main:{name}")

    def begun(self, *wishes, who="w1"):
        self.task("add", *wishes, "--new", "Shapes", who="lead")
        self.task("start", "1", who=who)
        return self.copy()

    def item(self, number, name, text, who="w1", code=0, key=1):
        copy = self.copy(key)
        self.write(name, text, copy)
        return self.task("done", str(key), str(number), f"wrote {name}", cwd=copy, who=who, code=code)


class Flow(FlowCase):
    def test_a_bundle_goes_all_the_way(self):
        said = self.task("add", "make a", "make b", "--new", "Shapes", who="lead")
        self.assertIn("Claude, model sonnet, effort medium", said)
        self.assertIn("agent task start 1", said)
        said = self.task("start", "1", who="w1")
        self.assertIn("1. make a", said)
        self.assertIn("2. make b", said)
        self.assertIn("Still open:\n  2. make b", self.item(1, "a.txt", "new\n"))
        self.assertIn("1 of 2 items done", self.task(who="lead"))
        self.assertIn("Handed in", self.item(2, "b.txt", "new\n"))
        self.assertEqual(self.main("a.txt"), "one\n")
        said = self.task(who="lead")
        self.assertIn("reviewer", said)
        self.assertIn("Google, model neon", said)
        self.task("pass", "1", who="w1", code=1)
        said = self.task("review", "1", who="r1")
        self.assertIn("The worker: wrote a.txt", said)
        self.assertIn("is on main", self.task("pass", "1", who="r1"))
        self.assertEqual(self.main("a.txt") + self.main("b.txt"), "new\nnew\n")
        self.assertEqual((self.repo / "a.txt").read_text(), "new\n")
        self.assertEqual(self.git("status", "--porcelain"), "")
        self.assertEqual(self.git("rev-list", "--count", "main").strip(), "2")
        self.assertEqual(self.git("branch", "--list", "agent-work/*"), "")
        self.assertEqual((self.one()["state"], self.one()["slot"]), ("accepted", None))
        self.assertIn("Nothing is open", self.task(who="lead"))

    def test_a_small_change_needs_no_review(self):
        said = self.task("quick", "fix a", who="lead")
        self.assertIn(str(self.copy()), said)
        self.write("a.txt", "fixed\n", self.copy())
        self.assertIn("On main", self.task("done", "1", "fixed a", cwd=self.copy(), who="lead"))
        self.assertEqual(self.main("a.txt"), "fixed\n")
        self.assertIn("fixed a", self.git("log", "-1", "--format=%s", "main"))

    def test_wishes_join_what_is_open(self):
        self.begun("make a")
        said = self.task("add", "make b", who="lead", code=1)
        self.assertIn("--to 1   Shapes (1 items)", said)
        self.assertIn("nothing to start", self.task("add", "make b", "--to", "1", who="lead"))
        self.assertIn("2. make b", self.item(1, "a.txt", "new\n"))
        self.assertIn("Handed in", self.item(2, "b.txt", "new\n"))
        self.assertIn("takes nothing more", self.task("add", "make c", "--to", "1", who="lead", code=1))
        self.assertIn("more than 10", self.task("add", *["x"] * 11, "--new", "Big", who="lead", code=1))

    def test_only_the_failed_item_is_done_again(self):
        self.begun("make a", "make b", "make c")
        for number, name in enumerate(("a.txt", "b.txt", "c.txt"), 1):
            self.item(number, name, "new\n")
        said = self.task("fail", "1", "2", "b is empty when opened", who="r1")
        self.assertIn("The other 2 are on main", said)
        self.assertEqual((self.main("a.txt"), self.main("b.txt"), self.main("c.txt")), ("new\n", "one\n", "new\n"))
        said = self.task(who="lead")
        self.assertIn("try 2 of 3", said)
        self.assertIn("Claude, model sonnet, effort xhigh", said)
        said = self.task("start", "1", who="w2")
        self.assertIn("b is empty when opened", said)
        self.assertNotIn("make a", said)
        self.assertEqual((self.copy() / "b.txt").read_text(), "new\n")  # Its work goes on from what was there.
        self.item(2, "b.txt", "better\n", who="w2")
        said = self.task("fail", "1", "2", "still empty", who="r1")
        said = self.task(who="lead")
        self.assertIn("Claude, model opus, effort high", said)
        self.assertTrue(self.one()["dearest"])
        self.task("start", "1", who="w3")
        self.item(2, "b.txt", "best\n", who="w3")
        self.assertIn("third try", self.task("fail", "1", "2", "no", who="r1"))
        said = self.task(who="lead")
        self.assertIn("Ask the user", said)
        self.task("tell", "1", "empty is right", who="lead")
        self.assertIn("The user said: empty is right", self.task("start", "1", who="w4"))
        self.item(2, "b.txt", "\n", who="w4")
        self.task("pass", "1", who="r1")
        self.assertEqual((self.main("b.txt"), self.one()["state"]), ("\n", "accepted"))

    def test_items_that_hang_together_wait_together(self):
        self.begun("make a", "make a better")
        self.item(1, "a.txt", "new\n")
        self.item(2, "a.txt", "newer\n")
        self.assertIn("hang together", self.task("fail", "1", "1", "wrong", who="r1"))
        self.assertEqual(self.main("a.txt"), "one\n")
        said = self.task("start", "1", who="w2")
        self.assertIn("1. make a", said)
        self.assertIn("2. (done", said)
        self.assertEqual((self.copy() / "a.txt").read_text(), "newer\n")

    def test_a_failing_check_goes_back_and_then_up(self):
        self.begun("make a")
        said = self.item(1, "a.txt", "bug\n", code=1)
        self.assertIn("error: a.txt:1:bug", said)
        self.assertEqual(self.one()["state"], "running")
        self.item(1, "a.txt", "bug 2\n", code=1)
        self.assertIn("stronger worker", self.item(1, "a.txt", "bug 3\n", code=1))
        self.assertEqual((self.one()["state"], self.one()["fails"]), ("waiting", 1))
        self.assertIn("the check failed 3 times", self.task("start", "1", who="w2"))
        self.assertIn("Handed in", self.item(1, "a.txt", "fine\n", who="w2"))

    def test_what_main_fails_with_already_is_not_the_workers(self):
        self.write("a.txt", "bug\n")
        self.git("commit", "-qam", "a fault of the user's")
        self.begun("make a")
        self.assertIn("Handed in", self.item(1, "a.txt", "bug\nmore\n"))

    def test_a_lost_worker_is_no_failure(self):
        copy = self.begun("make a", "make b")
        self.item(1, "a.txt", "new\n")
        self.write("b.txt", "half\n", copy)
        said = self.task("gone", "1", who="lead")
        self.assertIn("effort medium", said)
        self.task("start", "1", who="w2")
        self.assertEqual((self.copy() / "b.txt").read_text(), "half\n")
        self.assertEqual(self.one()["fails"], 0)

    def test_a_conflict_is_solved_by_the_worker(self):
        self.begun("make a")
        self.write("a.txt", "the user's\n")
        self.git("commit", "-qam", "meanwhile")
        said = self.item(1, "a.txt", "new\n", code=1)
        self.assertIn("changed the same places", said)
        self.assertIn("Still in conflict", self.task("done", "1", cwd=self.copy(), who="w1", code=1))
        self.write("a.txt", "both\n", self.copy())
        self.assertIn("Handed in", self.task("done", "1", cwd=self.copy(), who="w1"))
        self.task("pass", "1", who="r1")
        self.assertEqual((self.main("a.txt"), self.one()["fails"]), ("both\n", 0))

    def test_main_that_moved_after_the_hand_in(self):
        self.begun("make a")
        self.item(1, "a.txt", "new\n")
        self.write("b.txt", "the user's\n")
        self.git("commit", "-qam", "beside")
        self.task("pass", "1", who="r1")
        self.assertEqual((self.main("a.txt"), self.main("b.txt")), ("new\n", "the user's\n"))

    def test_a_conflict_after_the_review(self):
        self.begun("make a")
        self.item(1, "a.txt", "new\n")
        self.write("a.txt", "the user's\n")
        self.git("commit", "-qam", "the same")
        self.assertIn("not on main yet", self.task("pass", "1", who="r1"))
        self.assertIn("effort medium", self.task(who="lead"))
        self.assertIn("a.txt", self.task("start", "1", who="w2"))
        self.write("a.txt", "both\n", self.copy())
        self.assertIn("On main", self.task("done", "1", cwd=self.copy(), who="w2"))
        self.assertEqual(self.main("a.txt"), "both\n")

    def test_the_users_unsaved_edits_are_never_written_over(self):
        self.begun("make a")
        self.item(1, "a.txt", "new\n")
        self.write("a.txt", "the user types\n")
        self.assertIn("unsaved edits", self.task("pass", "1", who="r1"))
        self.assertEqual((self.repo / "a.txt").read_text(), "the user types\n")
        self.assertEqual(self.main("a.txt"), "one\n")
        self.assertIn("agent task land 1", self.task(who="lead"))
        self.git("checkout", "a.txt")
        self.task("land", "1", who="lead")
        self.assertEqual(self.main("a.txt"), "new\n")

    def test_live_files(self):
        copy = self.begun("make c")
        self.write("live/c.txt", "seen live\n")
        self.write("live/d.txt", "new\n")
        said = self.task("done", "1", "1", "shaped c", "--live", "live/c.txt", str(self.repo / "live/d.txt"), cwd=copy, who="w1")
        self.assertIn("Handed in", said)
        self.write("live/c.txt", "seen live\nand more\n")  # Somebody's later edit stays, unsaved.
        self.task("pass", "1", who="r1")
        self.assertEqual((self.main("live/c.txt"), self.main("live/d.txt")), ("seen live\n", "new\n"))
        self.assertEqual((self.repo / "live/c.txt").read_text(), "seen live\nand more\n")
        self.assertEqual(self.git("status", "--porcelain"), " M live/c.txt\n")
        self.task("quick", "x", who="lead")
        self.assertIn("no live file", self.task("done", "2", "x", "--live", "a.txt", cwd=self.copy(2), who="lead", code=1))

    def test_nobody_to_review(self):
        self.left(Claude=60, Google=0)
        self.begun("make a")
        self.assertIn("No other provider had room", self.item(1, "a.txt", "new\n"))
        self.assertEqual(self.main("a.txt"), "new\n")

    def test_secrets_stay_out(self):
        copy = self.begun("make a")
        self.write(".env", "KEY=1\n", copy)
        self.assertIn("look like secrets: .env" if False else "look like secrets", self.item(1, "a.txt", "new\n", code=1))
        (copy / ".env").unlink()
        self.assertIn("Handed in", self.item(1, "a.txt", "new\n"))

    def test_places_pause_and_drop(self):
        for number in range(3):
            self.task("add", f"make {number}", "--new", f"B{number}", who="lead")
        said = self.task(who="lead")
        self.assertIn('WAITS for a free place: 3 "B2"', said)
        self.task("start", "1", who="w1")
        self.task("start", "2", who="w2")
        self.assertIn("As many workers", self.task("start", "3", who="w3", code=1))
        self.write("a.txt", "half\n", self.copy(1))
        self.task("pause", "stop all of it", who="lead")
        self.assertIn("PAUSED", self.task(who="lead"))
        self.assertEqual([each["state"] for each in self.book()["tasks"]], ["waiting"] * 3)
        self.assertIn("half", self.git("show", "agent-work/1:a.txt"))
        self.assertIn("paused", self.task("start", "1", who="w1", code=1))
        self.task("resume", who="lead")
        self.task("drop", "3", "not wanted", who="lead")
        self.assertEqual(self.one(3)["state"], "dropped")
        self.assertIn("nothing to start", self.task("start", "3", who="w1", code=1))

    def test_an_earlier_list_is_put_aside(self):
        old = {"next": 41, "paused": "", "events": [], "tasks": [{"id": 40, "words": ["old wish"], "state": "open", "tries": []}]}
        self.write(".git/agent/tasks.json", json.dumps(old))
        said = self.task(who="lead")
        self.assertIn("1 unfinished wishes", said)
        self.assertIn("old wish", (self.repo / ".git/agent/tasks-before-reset.json").read_text())
        self.assertNotIn("unfinished wishes", self.task(who="lead"))
        self.task("add", "x", "--new", "X", who="lead")
        self.assertEqual(self.book()["tasks"][0]["id"], 41)

    def test_a_project_that_does_not_use_it(self):
        other = self.home / "other"
        other.mkdir()
        self.git("init", "-q", "-b", "main", cwd=other)
        self.git("commit", "-q", "--allow-empty", "-m", "x", cwd=other)
        self.assertIn("Just do the work here", self.task(cwd=other, code=1))


class Again(FlowCase):
    check = "sh check.sh {files}"
    more = 'again = "sh again.sh {problems}"\nstyle = "^error: .*ugly"\n'

    def test_main_is_asked_only_for_what_is_new(self):
        self.write("again.sh", 'for each; do file=${each#error: }; file=${file%%:*}; grep -q "bug old" "$file" && echo "$each" || echo "ok: $each"; done\n')
        self.write("a.txt", "bug old\n")
        self.git("add", ".")
        self.git("commit", "-qm", "old fault")
        self.begun("make a")
        self.assertIn("Handed in", self.item(1, "a.txt", "bug old\nnew\n"))
        self.task("pass", "1", who="r1")
        self.task("quick", "b", who="lead")
        said = self.item(1, "b.txt", "bug new\n", who="lead", key=2, code=1)
        self.assertIn("b.txt:1:bug new", said)

    def test_style_fails_nothing(self):
        self.begun("make a")
        self.assertIn("Handed in", self.item(1, "a.txt", "ugly bug\n"))


if __name__ == "__main__":
    unittest.main()
