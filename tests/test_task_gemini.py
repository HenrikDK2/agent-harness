"""T3 Code gives its Antigravity agents a settings folder of their own, which has to get the hooks too."""

import os
import subprocess

from task_case import AGENT, TaskCase

REFUSED = "did not put this command into the closed room"
PLACED = "The hook is in place now. Start a new agent for this task."


class Gemini(TaskCase):
    def setUp(self):
        super().setUp()
        self.home = self.repo.parent
        self.env.pop("XDG_CONFIG_HOME", None)
        self.env.pop("GEMINI_HOME", None)
        self.ours = self.home / ".gemini/config/hooks.json"
        self.folder = self.home / ".t3/userdata/providers/antigravity/abc"
        self.link = self.folder / "config/hooks.json"

    def hooks(self):
        (self.home / ".gemini/config").mkdir(parents=True, exist_ok=True)
        run = subprocess.run([AGENT, "harness", "hooks"], env=self.env, capture_output=True, text=True)
        self.assertEqual(run.returncode, 0, run.stdout + run.stderr)

    def test_hooks_links_what_is_missing(self):
        self.write(".t3/userdata/providers/antigravity/abc/config/config.json", "{}", self.home)
        self.hooks()
        self.assertEqual(os.readlink(self.link), str(self.ours))
        self.hooks()
        self.assertEqual(os.listdir(self.folder), ["config"])
        self.assertEqual(sorted(os.listdir(self.folder / "config")), ["config.json", "hooks.json"])

    def test_a_file_or_a_link_stays(self):
        self.write(".t3/userdata/providers/antigravity/abc/config/hooks.json", "{}", self.home)
        other = self.home / ".t3/userdata/providers/antigravity/def/config/hooks.json"
        other.parent.mkdir(parents=True)
        other.symlink_to("gone")
        self.hooks()
        self.assertEqual((self.link.is_symlink(), self.link.read_text(), os.readlink(other)), (False, "{}", "gone"))

    def test_without_t3_nothing_is_made(self):
        self.hooks()
        self.assertFalse((self.home / ".t3").exists())

    def start(self, **env):
        self.env.update(env)
        self.env.pop("AGENT_DOOR", None)
        return self.task("start", "1", who="w1", code=1)

    def test_a_refused_agent_gets_the_link(self):
        self.task("add", "Fix the door")
        self.task(who="lead")
        self.hooks()  # Before T3 made this folder.
        (self.folder / "config").mkdir(parents=True)
        self.assertNotIn(PLACED, self.start())  # No Antigravity agent.
        self.assertNotIn(PLACED, self.start(GEMINI_HOME=str(self.home / "elsewhere")))
        self.assertFalse(self.link.is_symlink())
        said = self.start(GEMINI_HOME=str(self.folder))
        self.assertIn(REFUSED, said)
        self.assertIn(PLACED, said)
        self.assertEqual(os.readlink(self.link), str(self.ours))

    def test_without_the_guard_it_is_not_said(self):
        self.task("add", "Fix the door")
        self.task(who="lead")
        (self.folder / "config").mkdir(parents=True)
        said = self.start(GEMINI_HOME=str(self.folder))
        self.assertIn("agent harness hooks", said)
        self.assertNotIn(PLACED, said)
