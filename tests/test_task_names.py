"""A file name is any bytes: it goes from the worker's copy to main as it is."""

import os
import subprocess
import unittest

from task_case import TaskCase

NAME = b"caf\xff \xc3\xa9.txt"  # One byte that is not UTF-8, and one letter that is.


class NamesTest(TaskCase):
    def test_a_name_that_is_not_utf8_lands(self):
        self.task("add", "Write the menu")
        slot = self.begin()
        self.write(os.fsdecode(NAME), "coffee\n", slot)
        self.task("done", "1", "Written", cwd=slot, who="w1")
        self.verdict(1, "yes")
        listed = subprocess.run(["git", "ls-tree", "-z", "--name-only", "main"], cwd=self.repo, env=self.env, capture_output=True, check=True).stdout
        self.assertIn(NAME, listed.split(b"\0"))
        self.assertEqual(self.one()["state"], "accepted")
        self.task("show", "1")


if __name__ == "__main__":
    unittest.main()
