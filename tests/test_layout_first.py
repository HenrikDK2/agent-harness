"""Whatever people look at goes through the layout stage first, decided by the program."""

import json
import subprocess
import unittest

from task_case import AGENT, BRIEF, TaskCase

PNG = 'printf "\\211PNG\\r\\n\\032\\n0000IHDRxIEND" > shot.png; echo shot.png'

# Said by who files a task. People see something new in each of the first, in none of the second.
SEEN = [
    "our own storyboard solution that opens in the browser", "build a web page that lists the open orders", "add a settings window to the app", "I want a dashboard for the build times",
    "create an admin panel for users", "make a desktop app for tagging photos", "add a new login screen", "we need a UI for editing the rules", "design a popup that warns before deleting",
    "give me a website for the club", "add an onboarding dialog", "write a small web app to compare two runs", "a viewer for the logs that runs in the browser", "add a new page with the price list",
    "I want our own editor for the level files", "build an overlay that shows the frame rate", "create a GUI for the converter", "make a front-end for the search", "new dashboard with latency charts",
    "add a statistics page", "a report usable in a browser, with filters", "I need a window where I can pick the files", "add a graphical interface to the installer", "build us a landing page",
]
UNSEEN = [
    "add an endpoint that returns the open orders", "the settings page crashes on save", "fix the login screen redirect loop", "add a --json flag to the status command",
    "add a page size option to the list API", "cache the dashboard queries so they load faster", "add a window function to the report SQL", "make the app start two seconds faster",
    "add a retry to the browser download helper", "the UI tests are flaky, make them stable", "add dark mode to the existing settings page", "add a column to the orders table",
    "create an app token for the CI", "add a sliding window rate limit", "rename the dashboard service to metrics", "make the parser accept a new screen size in the config",
    "add a webhook that fires when a page is published", "write a migration for the user table", "add a new field to the API response for the editor", "support pagination in the search endpoint",
    "log every dialog event to the audit trail", "the website deploy fails on main", "add a health check to the app server", "the export should include the page numbers",
]


class Layout(TaskCase):
    def running(self, words="Export the storyboard", kind="feature"):
        self.task("add", words, "--as", kind)
        return self.begin()

    def screen(self, stage=0):
        task = self.one()
        self.assertEqual((task["kind"], task["stage"], task.get("new_screen")), ("screen", stage, True))

    def test_the_storyboard_that_was_a_white_reader(self):
        slot = self.running()
        self.write("index.html", "<h1>storyboard</h1>\n", slot)
        self.write("app.css", "h1 { color: black }\n", slot)
        said = self.task("done", "1", "Built it", cwd=slot, who="w1", code=1)
        self.assertIn("task 1 is `screen` now, at stage layout", said)
        self.screen()
        said = self.task("done", "1", "Built it", cwd=slot, who="w1", code=1)
        self.assertIn("The judge has to see it", said)
        said = self.task("proof", "1", "true", cwd=slot, who="w1")
        self.assertNotIn("`screen` now", said)
        said = self.task("done", "1", "Built it", cwd=slot, who="w1", code=1)
        self.assertIn("prints no path of a picture", said)

    def test_the_proof_says_it_too(self):
        slot = self.running()
        self.write("web/Main.tsx", "export const Main = () => null\n", slot)
        said = self.task("proof", "1", "true", cwd=slot, who="w1")
        self.assertIn("`screen` now", said)
        self.screen()

    def test_the_user_sees_the_first_picture_once(self):
        slot = self.running()
        self.write("index.html", "<h1>storyboard</h1>\n", slot)
        self.task("done", "1", "Built it", cwd=slot, who="w1", code=1)
        self.task("proof", "1", PNG, cwd=slot, who="w1")
        self.task("done", "1", "Built it", cwd=slot, who="w1", code=None)
        said = self.task("done", "1", "Built it", cwd=slot, who="w1", code=None)
        self.assertEqual(self.one()["state"], "judging", said)
        said = self.task(who="lead")
        self.assertRegex(said, r"Paste to the user now.*\n\s+First picture of the new screen, Export the storyboard: !\[\]\(\S+\.png\)")
        self.assertNotIn("First picture of the new screen", self.task(who="lead"))

    def test_what_is_no_new_screen(self):
        self.write("web/site.css", "a { color: red }\n")
        self.write("web/old.html", "<p>old</p>\n")
        self.git("add", ".")
        self.git("commit", "-qm", "web")
        slot = self.running("An API for the export")
        self.write("api.py", "def export():\n    return []\n", slot)
        self.write("web/site.css", "a { color: blue }\n", slot)
        self.git("mv", "web/old.html", "old.html", cwd=slot)
        for name in ("docs/guide.html", "tests/page.html", "fixtures/a.vue", "report.html", "coverage/index.html", "dist/app.css", "app.min.css", "Button.test.tsx"):
            self.write(name, "<p>x</p>\n", slot)
        said = self.task("proof", "1", "true", cwd=slot, who="w1")
        self.assertNotIn("`screen` now", said)
        self.assertEqual(self.one()["kind"], "feature")

    def guard(self, app, file, slot, who="w1", tool="Write"):
        """What the guard says to a write of this file, in the words of the app."""
        path = str(slot / file)
        if app == "Google":
            hook = {"conversationId": "c", "cwd": str(slot), "modelName": "gemini-4-neon", "toolCall": {"name": "write_file", "args": {"Path": path, "Content": "x"}}}
        elif app == "Codex":
            hook = {"session_id": "s", "turn_id": "t", "cwd": str(slot), "tool_name": "apply_patch", "tool_input": {"command": f"*** Begin Patch\n*** Add File: {file}\n+x\n*** End Patch"}}
        else:
            hook = {"session_id": "s", "cwd": str(slot), "tool_name": tool, "tool_input": {"file_path": path, "content": "x"}}
        run = subprocess.run([AGENT, "harness", "guard"], input=json.dumps(hook), env={**self.env, "T3CODE_THREAD_ID": who}, cwd=slot, capture_output=True, text=True, timeout=30)
        self.assertNotIn("panic", run.stderr)
        return run.returncode, run.stdout + run.stderr

    def test_the_guard_for_each(self):
        for app in ("Claude", "Codex", "Google"):
            with self.subTest(app=app):
                self.setUp()
                slot = self.running()
                for quiet in ("api.py", "docs/a.html", "a.txt"):
                    self.assertNotIn("screen", self.guard(app, quiet, slot)[1])
                self.assertEqual(self.one()["kind"], "feature")
                code, said = self.guard(app, "web/index.html", slot)
                self.screen()
                self.assertIn("task 1 is `screen` now, at stage layout", said)
                if app == "Claude":  # The write goes on.
                    self.assertEqual(code, 0, said)
                    self.assertIn("additionalContext", json.loads(said)["hookSpecificOutput"])
                    self.assertNotIn("permissionDecision", said)
                else:
                    self.assertIn("make it again", said)
                    self.assertTrue(code == 2 or json.loads(said)["decision"] == "deny", said)
                self.assertNotIn("screen", self.guard(app, "web/index.html", slot)[1])

    def test_the_guard_leaves_a_screen_that_is_there(self):
        self.write("page.html", "<p>x</p>\n")
        self.git("add", ".")
        self.git("commit", "-qm", "page")
        slot = self.running()
        self.assertNotIn("screen", self.guard("Claude", "page.html", slot, tool="Edit")[1])
        (slot / "page.html").unlink()
        self.assertNotIn("screen", self.guard("Claude", "page.html", slot)[1])
        self.assertEqual(self.one()["kind"], "feature")

    def test_a_component_split_in_two_or_a_repair_is_no_new_screen(self):
        for kind in ("rework", "fix"):
            with self.subTest(kind=kind):
                self.setUp()
                slot = self.running("Split the list from its row", kind)
                self.assertNotIn("screen", self.guard("Claude", "web/Row.tsx", slot)[1])
                self.write("web/Row.tsx", "export const Row = () => null\n", slot)
                self.assertNotIn("`screen` now", self.task("proof", "1", "true", cwd=slot, who="w1"))
                self.assertEqual(self.one()["kind"], kind)

    def test_set_apart_it_stays(self):
        self.task("add", "a mail template", "--as", "feature", "--apart")
        slot = self.begin()
        self.write("mail.html", "<p>x</p>\n", slot)
        self.assertNotIn("`screen` now", self.task("proof", "1", "true", cwd=slot, who="w1"))

    def test_words_are_refused_once(self):
        words = "our own storyboard solution that opens in the browser"
        said = self.task("add", words, "--as", "feature", code=1)
        self.assertIn("Nothing added. People look at it? --as screen. Only the inside of one? The same again.", said)
        self.assertEqual(self.book()["tasks"], [])
        self.task("add", words, "--as", "feature")
        self.assertEqual(self.one()["kind"], "feature")

    def test_words_at_as_and_brief(self):
        self.task("add", "the export", "--as", "feature", brief=False)
        brief = BRIEF + "\nAlso: build a web page that shows it"
        self.assertIn("Nothing saved. People look at it?", self.task("brief", "1", brief, code=1))
        self.task("brief", "1", brief)
        self.task("add", "add a new dashboard for the team", "--as", "screen", brief=False)
        self.assertIn("Nothing chosen. People look at it?", self.task("as", "feature", "2", code=1))
        self.task("as", "feature", "2")
        self.assertEqual(self.one(2)["kind"], "feature")

    def test_false_alarms(self):
        def refused(words):
            run = subprocess.run([AGENT, "task", "add", words, "--as", "feature", "--new"], cwd=self.repo, env=self.env, capture_output=True, text=True, timeout=30)
            return "People look at it?" in run.stdout + run.stderr

        missed = [words for words in SEEN if not refused(words)]
        alarms = [words for words in UNSEEN if refused(words)]
        print(f"\nmissed {len(missed)} of {len(SEEN)}: {missed}\nfalse alarms {len(alarms)} of {len(UNSEEN)}: {alarms}")
        self.assertLessEqual(len(missed), 2)
        self.assertLessEqual(len(alarms), 2)


if __name__ == "__main__":
    unittest.main()
