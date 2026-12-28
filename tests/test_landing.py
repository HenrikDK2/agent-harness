"""Exercise the installed reference-transaction hook with real worktrees."""
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

BIN = Path(__file__).resolve().parents[1] / "bin"
MAIN = "refs/heads/main"


class LandingTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.home = Path(temp.name)
        link = self.home / ".local/bin/agent"
        link.parent.mkdir(parents=True)
        link.symlink_to(BIN / "agent")
        self.env = {
            "HOME": str(self.home),
            "PATH": f"{BIN}:{os.environ['PATH']}",
            "GIT_CONFIG_NOSYSTEM": "1",
            "AGENT_HARNESS_NO_SYNC": "1",
        }

        self.main = self.home / "main checkout"
        self.topic = self.home / "topic"
        self.main.mkdir()
        self.git("init", "-b", "main")
        self.git("config", "user.name", "Test")
        self.git("config", "user.email", "test@example.invalid")
        gate = self.main / "check"
        gate.write_text('#!/bin/sh\ngit rev-parse HEAD >> "$HOME/runs"\ntest ! -f "$HOME/fail"\n')
        gate.chmod(0o755)
        self.git("add", "check")
        self.git("commit", "-m", "base")
        self.base = self.git("rev-parse", MAIN)

    def command(self, *args: str, cwd: Path, success: bool = True) -> str:
        result = subprocess.run(args, cwd=cwd, env=self.env, text=True, capture_output=True)
        self.assertEqual(result.returncode == 0, success, (args, result.stdout, result.stderr))
        return result.stdout.strip()

    def git(self, *args: str, cwd: Path | None = None, success: bool = True) -> str:
        return self.command("git", *args, cwd=cwd or self.main, success=success)

    def landing(self, *args: str, cwd: Path | None = None, success: bool = True):
        self.command("agent", "harness", "landing", *args, cwd=cwd or self.topic, success=success)

    def candidate(self) -> str:
        self.landing("install", "check", cwd=self.main)
        self.git("worktree", "add", "-b", "topic", str(self.topic))
        (self.topic / "change").write_text("candidate")
        self.git("add", "change", cwd=self.topic)
        self.git("commit", "-m", "candidate", cwd=self.topic)
        return self.git("rev-parse", "HEAD", cwd=self.topic)

    def blocked(self, *args: str):
        self.git(*args, success=False)
        self.assertEqual(self.git("rev-parse", MAIN), self.base)

    def test_exact_reviewed_and_checked_commit_lands(self):
        sha = self.candidate()
        self.landing("accept", sha, "review-42")
        self.landing("gate", sha)
        self.assertEqual((self.home / "runs").read_text().splitlines(), [sha])
        self.git("merge", "--ff-only", sha)
        self.assertEqual(self.git("rev-parse", MAIN), sha)
        self.assertEqual((self.main / "change").read_text(), "candidate")
        self.assertEqual(self.git("status", "--porcelain"), "")

    def test_land_checks_evidence_before_merging(self):
        sha = self.candidate()
        self.landing("land", sha, cwd=self.main, success=False)
        self.landing("accept", sha, "review-42")
        self.landing("land", sha, cwd=self.main, success=False)
        self.assertEqual(self.git("rev-parse", MAIN), self.base)
        self.assertEqual(self.git("status", "--porcelain"), "")
        self.assertFalse((self.main / "change").exists())

    def test_land_requires_main_and_an_active_hook(self):
        sha = self.candidate()
        self.landing("accept", sha, "review-42")
        self.landing("gate", sha)
        self.landing("land", sha, success=False)
        hook = self.main / ".git/hooks/reference-transaction"
        hook.chmod(0o644)
        self.landing("land", sha, cwd=self.main, success=False)
        self.assertEqual(self.git("rev-parse", MAIN), self.base)
        self.assertEqual(self.git("status", "--porcelain"), "")
        hook.chmod(0o755)
        untracked = self.main / "untracked"
        untracked.write_text("local work")
        self.landing("land", sha, cwd=self.main, success=False)
        self.assertEqual(self.git("rev-parse", MAIN), self.base)
        self.assertEqual(untracked.read_text(), "local work")
        untracked.unlink()
        self.landing("land", sha, cwd=self.main)
        self.assertEqual(self.git("rev-parse", MAIN), sha)
        self.assertEqual((self.main / "change").read_text(), "candidate")
        self.assertEqual(self.git("status", "--porcelain"), "")

    def test_no_review(self):
        sha = self.candidate()
        self.landing("accept", sha[:12], "review-42", success=False)
        self.landing("accept", sha, "", success=False)
        self.landing("gate", sha, success=False)
        self.assertFalse((self.home / "runs").exists())
        self.blocked("merge", "--ff-only", sha)

    def test_failed_gate(self):
        sha = self.candidate()
        self.landing("accept", sha, "review-42")
        (self.home / "fail").touch()
        self.landing("gate", sha, success=False)
        self.assertEqual((self.home / "runs").read_text().splitlines(), [sha])
        self.blocked("update-ref", MAIN, sha)

    def test_wrong_or_dirty_checkout(self):
        sha = self.candidate()
        self.landing("accept", sha, "review-42")
        self.landing("gate", sha, cwd=self.main, success=False)
        (self.topic / "change").write_text("dirty")
        self.landing("gate", sha, success=False)
        self.assertFalse((self.home / "runs").exists())
        self.blocked("update-ref", MAIN, sha)

    def test_amended_commit_cannot_reuse_evidence(self):
        sha = self.candidate()
        self.landing("accept", sha, "review-42")
        self.landing("gate", sha)
        self.git("commit", "--amend", "-m", "replacement", cwd=self.topic)
        replacement = self.git("rev-parse", "HEAD", cwd=self.topic)
        self.assertNotEqual(sha, replacement)
        self.landing("gate", replacement, success=False)
        self.blocked("update-ref", MAIN, replacement)

    def test_merge_commit_cannot_be_accepted(self):
        sha = self.candidate()
        self.git("switch", "-c", "integration", self.base, cwd=self.topic)
        self.git("merge", "--no-ff", "-m", "merge", sha, cwd=self.topic)
        merge = self.git("rev-parse", "HEAD", cwd=self.topic)
        self.landing("accept", merge, "review-42", success=False)
        self.blocked("update-ref", MAIN, merge)

    def test_direct_main_writes(self):
        sha = self.candidate()
        self.blocked("commit", "--allow-empty", "-m", "direct")
        self.blocked("update-ref", "-d", MAIN)
        self.blocked("update-ref", MAIN, sha)

    def test_preserve_existing_hook(self):
        hook = self.main / ".git/hooks/reference-transaction"
        hook.parent.mkdir(exist_ok=True)
        original = b"#!/bin/sh\nexit 0\n"
        hook.write_bytes(original)
        hook.chmod(0o755)
        self.landing("install", "check", cwd=self.main, success=False)
        self.assertEqual(hook.read_bytes(), original)
