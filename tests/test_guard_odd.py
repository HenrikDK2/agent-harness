"""The guard on odd input. Each answer is what the Python guard of 925cc35 said, or a stricter one where the two differ. Never
may a command of a project go through without the walls."""

import json
from pathlib import Path
import subprocess
import unittest

from task_case import AGENT, TaskCase

# A command, and whether Codex's own rule refuses it. All others get the walls.
REFUSED, WALLED = True, False
ODD = [
    ('echo "a; rm -f b', REFUSED),
    ("echo 'a; rm -f b", REFUSED),
    ('echo "unclosed', WALLED),
    ("echo \\", WALLED),
    ("echo ${a; rm -f b", REFUSED),
    ("echo $(rm -f a", REFUSED),
    ("echo `rm -f a", REFUSED),
    ("cat <<E\nrm -f a\nE", WALLED),
    ("cat <<E\n$(rm -f a)", REFUSED),
    ("cat <<-E\n\tx\n\tE\nrm -f a", REFUSED),
    ("cat <<A <<'B'\n`rm -f a`\nA\nx\nB", REFUSED),
    ("cat <<A <<'B'\nx\nA\n$(rm -f a)\nB", WALLED),
    ("cat <<''\nrm -f a\n\necho", WALLED),
    ("echo $(echo $(echo $(rm -f a)))", REFUSED),
    ('echo "$(echo "$(rm -f a)")"', REFUSED),
    ('echo "`rm -f a`"', REFUSED),
    ('echo "$((1+(2)))"', WALLED),
    ("diff <(rm -f a) b", REFUSED),
    ("case x in a) rm -f b;; esac", REFUSED),
    ("case x in (a) rm -f b;; esac", REFUSED),
    ("case x in (a|b) rm -f c;; esac", REFUSED),
    ("case x in (a) :;; (b|c) rm -f d;; esac", REFUSED),
    ("case x\nin (a) rm -f b;; esac", REFUSED),
    ("echo $(case x in (a) rm -f b;; esac)", REFUSED),
    ("echo $(case x in a|b) rm -f b;; esac)", REFUSED),
    ('echo "$(case x in a) rm -f b;; esac)"', REFUSED),
    ("rm -f $(case x in a) echo b;; esac)", REFUSED),
    ("(case x in (a) echo;; esac); echo 'rm -f a'", WALLED),
    ("case x in a|b) echo;; *) rm -f c;& esac", REFUSED),
    ("2>&1 rm -f a", REFUSED),
    ("rm>x -f a", REFUSED),
    ("r\\\nm -f a", WALLED),
    ("rm \\\n-f a", REFUSED),
    ("echo a#; rm -f b", REFUSED),
    # Stricter than the Python guard: the shell takes this `#` as part of the word, so the `rm` runs.
    ("echo a\u00a0#; rm -f b", REFUSED),
    ("sh -c \"sh -c 'rm -f a'\"", REFUSED),
    ("sudo " * 10 + "true", REFUSED),
    ("true; " * 20000 + "rm -f a", REFUSED),
    ("true " + "a " * 100000, WALLED),
    ("$(" * 3000, WALLED),
    ("echo " + '"$(' * 3000, WALLED),
    ("<<E " * 200 + "\n" * 200, WALLED),
]


class Odd(TaskCase):
    def setUp(self):
        super().setUp()
        self.env = {name: value for name, value in self.env.items() if not name.startswith(("AGENT_", "CLAUDE", "CODEX", "T3CODE"))}
        for note in Path(self.env["XDG_CACHE_HOME"]).glob("agent-harness-walls/*"):
            note.unlink()
        self.task("add", "Fix it")

    def guard(self, hook):
        return subprocess.run([AGENT, "harness", "guard"], input=hook, env=self.env, cwd=self.repo, capture_output=True, timeout=30)

    def codex(self, command):
        return self.guard(json.dumps({"session_id": "s", "turn_id": "t", "cwd": str(self.repo), "permission_mode": "bypassPermissions",
                                      "tool_name": "Bash", "tool_input": {"command": command}}).encode())

    def test_odd_commands(self):
        for command, refused in ODD:
            with self.subTest(command=command[:60]):
                said = self.codex(command)
                self.assertEqual(said.returncode, 2 if refused else 0, said.stderr)
                self.assertEqual(b" room run " in said.stdout, not refused, said.stderr)

    def test_a_name_that_is_no_utf8_is_refused(self):
        # The Python guard could not read this input and let it through. An answer cannot carry these bytes, so here it is refused.
        said = self.guard(b'{"tool_name":"Bash","tool_input":{"command":"touch caf\xe9"},"session_id":"m","cwd":"' + str(self.repo).encode() + b'"}')
        self.assertEqual((said.returncode, said.stdout), (2, b""), said.stderr)
        self.assertIn(b"guard failed", said.stderr)

    def test_a_fault_of_the_guard_refuses(self):
        # A rule of the user's that cannot be read as one, and `permissions` of the wrong kind.
        self.env["HOME"] = self.tmp.name
        for permissions in ({"deny": [7]}, {"ask": 7}, []):
            self.write(".claude/settings.json", json.dumps({"permissions": permissions}), Path(self.tmp.name))
            said = self.guard(json.dumps({"tool_name": "Bash", "tool_input": {"command": "true"}, "cwd": str(self.repo)}).encode())
            self.assertEqual((said.returncode, said.stdout), (2, b""), said.stderr)
            self.assertIn(b"guard failed", said.stderr)


if __name__ == "__main__":
    unittest.main()
