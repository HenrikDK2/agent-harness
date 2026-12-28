"""Exercise the installed reference-transaction hook with real worktrees."""
import os
from pathlib import Path
import select
import shutil
import signal
import subprocess
import sys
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
        return self.topic_commit()

    def topic_commit(self) -> str:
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

    def test_land_preserves_ignored_file_in_candidate_path(self):
        sha = self.candidate()
        self.landing("accept", sha, "review-42")
        self.landing("gate", sha)
        (self.main / ".git/info/exclude").write_text("/change\n")
        ignored = self.main / "change"
        ignored.write_text("private user data")
        index_tree = self.git("write-tree")
        self.assertEqual(self.git("status", "--porcelain"), "")
        self.landing("land", sha, cwd=self.main, success=False)
        self.assertEqual(ignored.read_text(), "private user data")
        self.assertEqual(self.git("write-tree"), index_tree)
        self.assertEqual(self.git("rev-parse", MAIN), self.base)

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

    def test_gate_reads_isolated_files_during_source_edit(self):
        self.candidate()
        (self.topic / "check").write_text(
            '#!/bin/sh\nset -eu\n'
            'git rev-parse origin/main > "$HOME/gate-base"\n'
            'printf "ready\\n" > "$HOME/ready"\n'
            'read -r go < "$HOME/proceed"\n'
            'cat change > "$HOME/gate-read"\n'
            'printf "ready\\n" > "$HOME/ready"\n'
            'read -r go < "$HOME/proceed"\n'
            'test "$(cat "$HOME/gate-read")" = candidate\n'
        )
        self.git("add", "check", cwd=self.topic)
        self.git("commit", "--amend", "--no-edit", cwd=self.topic)
        sha = self.git("rev-parse", "HEAD", cwd=self.topic)
        self.landing("accept", sha, "review-42")
        ready = self.home / "ready"
        proceed = self.home / "proceed"
        os.mkfifo(ready)
        os.mkfifo(proceed)

        with ready.open("rb+", buffering=0) as reader, proceed.open("rb+", buffering=0) as writer:
            with subprocess.Popen(
                ("agent", "harness", "landing", "gate", sha), cwd=self.topic,
                env=self.env, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                text=True, start_new_session=True,
            ) as gate:
                try:
                    self.assertTrue(select.select([reader], [], [], 10)[0], "gate did not start")
                    self.assertEqual(reader.read(6), b"ready\n")
                    change = self.topic / "change"
                    change.write_text("concurrent edit")
                    writer.write(b"go\n")
                    self.assertTrue(select.select([reader], [], [], 10)[0], "gate did not read")
                    self.assertEqual(reader.read(6), b"ready\n")
                    change.write_text("candidate")
                    writer.write(b"go\n")
                    stdout, stderr = gate.communicate(timeout=10)
                    self.assertEqual(gate.returncode, 0, (stdout, stderr))
                finally:
                    if gate.poll() is None:
                        os.killpg(gate.pid, signal.SIGKILL)

        self.assertEqual((self.home / "gate-read").read_text(), "candidate")
        self.assertEqual((self.home / "gate-base").read_text().strip(), self.base)
        self.landing("land", sha, cwd=self.main)
        self.assertEqual(self.git("rev-parse", MAIN), sha)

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

    def test_checked_out_main_protects_against_branch_copy_and_rename(self):
        sha = self.candidate()
        for operation in ("-C", "-M"):
            for checkout in (self.main, self.topic):
                with self.subTest(operation=operation, checkout=checkout):
                    self.git("branch", operation, "topic", "main", cwd=checkout, success=False)
                    self.assertEqual(self.git("rev-parse", MAIN), self.base)
                    self.assertEqual(self.git("rev-parse", "refs/heads/topic"), sha)
        self.assertEqual(self.git("status", "--porcelain"), "")
        self.assertEqual(self.git("status", "--porcelain", cwd=self.topic), "")

    def test_pack_refs_and_gc_keep_main_protected(self):
        sha = self.candidate()
        loose = self.main / ".git" / MAIN
        self.git("pack-refs", "--all", "--no-prune")
        self.assertTrue(loose.exists())
        self.assertIn(f"{self.base} {MAIN}\n", (self.main / ".git/packed-refs").read_text())
        self.blocked("update-ref", "-d", MAIN, self.base)
        self.assertTrue(loose.exists())
        self.git("pack-refs", "--all")
        self.assertFalse(loose.exists())
        self.blocked("update-ref", "-d", MAIN, self.base)

        self.landing("accept", sha, "review-42")
        self.landing("gate", sha)
        self.landing("land", sha, cwd=self.main)
        self.assertTrue(loose.exists())
        self.git("gc")
        self.assertFalse(loose.exists())
        self.assertEqual(self.git("rev-parse", MAIN), sha)
        self.git("update-ref", "-d", MAIN, sha, success=False)
        self.assertEqual(self.git("rev-parse", MAIN), sha)

    def test_install_requires_main_in_primary_checkout(self):
        self.git("switch", "--detach")
        self.landing("install", "check", cwd=self.main, success=False)
        self.assertFalse((self.main / ".git/hooks/reference-transaction").exists())

    def test_install_publishes_prerequisites_before_hook(self):
        program = """
from pathlib import Path
import runpy
import sys

main = runpy.run_path(sys.argv[1])["main"]
state = main.__globals__
original = state["write_file"]
def fail_hook_write(folder, name, data, **options):
    if name == state["HOOK"]:
        config = Path(".git") / state["STATE"]
        assert (config / "gate").read_bytes() == b"check"
        assert (config / state["HOOK_PROGRAM"]).read_bytes() == Path(sys.argv[1]).read_bytes()
        raise PermissionError("injected hook publication failure")
    original(folder, name, data, **options)
state["write_file"] = fail_hook_write
try:
    main(["install", "check"])
except PermissionError as error:
    assert str(error) == "injected hook publication failure"
else:
    raise AssertionError("injected failure did not run")
"""
        self.command(sys.executable, "-IB", "-c", program, str(BIN.parent / "lib/landing.py"), cwd=self.main)
        hook = self.main / ".git/hooks/reference-transaction"
        self.assertFalse(hook.exists())
        self.landing("install", "check", cwd=self.main)
        self.assertTrue(hook.is_file())

    def test_installed_hook_survives_installer_source_removal(self):
        with tempfile.TemporaryDirectory(dir=self.home) as copied:
            source = Path(copied)
            (source / "bin").mkdir()
            (source / "lib").mkdir()
            shutil.copy2(BIN / "agent", source / "bin/agent")
            shutil.copy2(BIN.parent / "lib/landing.py", source / "lib/landing.py")
            self.command(str(source / "bin/agent"), "harness", "landing", "install", "check", cwd=self.main)

        sha = self.topic_commit()
        self.blocked("update-ref", MAIN, sha)
        self.landing("accept", sha, "review-42")
        self.landing("gate", sha)
        self.landing("land", sha, cwd=self.main)
        self.assertEqual(self.git("rev-parse", MAIN), sha)

    def test_preserve_existing_hook(self):
        hook = self.main / ".git/hooks/reference-transaction"
        hook.parent.mkdir(exist_ok=True)
        original = b"#!/bin/sh\nexit 0\n"
        hook.write_bytes(original)
        hook.chmod(0o755)
        self.landing("install", "check", cwd=self.main, success=False)
        self.assertEqual(hook.read_bytes(), original)
