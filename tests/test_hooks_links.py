"""T3 Code gives its Antigravity agents a settings folder of their own, which has to get the hooks too."""

import os
import subprocess
import unittest

from task_case import AGENT, TaskCase


class Links(TaskCase):
    def setUp(self):
        super().setUp()
        self.write(".claude/settings.json", "{}", self.home)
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


if __name__ == "__main__":
    unittest.main()
