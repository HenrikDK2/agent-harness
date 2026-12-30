import json
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
AGENT = str(ROOT / "bin/agent")


def run_agent(*args, cwd=None, stdin_text=None):
    return subprocess.run(
        [AGENT, *args],
        cwd=cwd or ROOT,
        input=stdin_text,
        capture_output=True,
        text=True,
    )


class AgentCliTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def test_empty_lines_carry_no_number(self):
        a = self.dir / "gaps.txt"
        a.write_text("one\n\n  \nfour\n")
        self.assertEqual(run_agent("read", str(a)).stdout, "1: one\n\n3:   \n4: four\n")
        self.assertTrue(run_agent("read", f"{a}:1-4", f"{a}:2-3").stdout.endswith("1: one\n\n3:   \n4: four\n\n3:   \n"))

    def test_read_bounded_and_multi_target(self):
        a = self.dir / "a.txt"
        b = self.dir / "b.txt"
        a.write_text("\n".join(f"line-{i}" for i in range(1, 501)) + "\n")
        b.write_text("alpha\nbeta\ngamma\n")

        r = run_agent("read", str(a))
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertIn("... [truncated:", r.stdout)

        r2 = run_agent("read", f"{a}:1-2", f"{b}:2-3")
        self.assertEqual(r2.returncode, 0, r2.stderr)
        self.assertIn("1: line-1", r2.stdout)
        self.assertIn("2: beta", r2.stdout)

    def test_find_and_path_hint(self):
        f = self.dir / "sample.py"
        f.write_text("def greet():\n    return 'hello'\n")
        r = run_agent("find", "greet", str(self.dir))
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertIn("greet", r.stdout)

        hint = run_agent("find", str(f))
        self.assertEqual(hint.returncode, 1)
        self.assertIn("usage: agent find REGEX [PATH...]", hint.stderr)

    def test_find_and_files_gitignored_no_ignore(self):
        repo = self.dir / "igrepo"
        repo.mkdir()
        subprocess.run(["git", "init", "-q"], cwd=repo, check=True)
        (repo / ".gitignore").write_text("target/\n")
        sub = repo / "target/clean-renderer"
        sub.mkdir(parents=True)
        (sub / "render.rs").write_text("fn clean_draw() {}\n")

        skipped = run_agent("find", "clean_draw", cwd=repo)
        self.assertEqual(skipped.returncode, 1)
        self.assertIn("-u", skipped.stderr)

        found_u = run_agent("find", "-u", "clean_draw", cwd=repo)
        self.assertEqual(found_u.returncode, 0, found_u.stderr)
        self.assertIn("target/clean-renderer/render.rs", found_u.stdout)

        found_explicit = run_agent("find", "clean_draw", "target/clean-renderer", cwd=repo)
        self.assertEqual(found_explicit.returncode, 0, found_explicit.stderr)
        self.assertIn("render.rs", found_explicit.stdout)

        files_explicit = run_agent("files", "target/clean-renderer", cwd=repo)
        self.assertEqual(files_explicit.returncode, 0, files_explicit.stderr)
        self.assertIn("target/clean-renderer/render.rs", files_explicit.stdout)

        files_u = run_agent("files", "-u", cwd=repo)
        self.assertEqual(files_u.returncode, 0, files_u.stderr)
        self.assertIn("target/clean-renderer/render.rs", files_u.stdout)

    def test_through_links(self):
        for name, target in (("one", AGENT), ("two", "one")):
            (self.dir / name).symlink_to(target)
        (self.dir / "a.txt").write_text("x\n")
        for name in ("one", "two"):
            r = subprocess.run([str(self.dir / name), "read", "a.txt"], cwd=self.dir, capture_output=True, text=True)
            self.assertEqual((r.returncode, r.stdout), (0, "1: x\n"), r.stderr)

    def test_files_names_with_spaces_and_missing_folders(self):
        (self.dir / "a b.txt").write_text("x\n")
        self.assertIn("a b.txt", run_agent("files", "-g", "a b*", cwd=self.dir).stdout)
        self.assertIn("not found: nope", run_agent("files", "nope", cwd=self.dir).stderr)

    def test_find_order_is_stable(self):
        for name in ("a/b.txt", "a.txt", "a-b/c.txt", "z.txt", "B.txt"):
            (self.dir / name).parent.mkdir(exist_ok=True)
            (self.dir / name).write_text("needle\n")
        said = run_agent("find", "needle", cwd=self.dir).stdout
        self.assertEqual([line[2:].removeprefix("./") for line in said.splitlines() if line.startswith("@ ")],
                         ["B.txt", "a/b.txt", "a-b/c.txt", "a.txt", "z.txt"])

    def test_outline_python(self):
        f = self.dir / "mod.py"
        f.write_text("class Foo:\n    def bar(self):\n        pass\n")
        r = run_agent("outline", str(f))
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertIn("class Foo", r.stdout)
        self.assertIn("bar", r.stdout)

    def test_files_lists_bounded(self):
        (self.dir / ".git").mkdir()
        (self.dir / ".git/config").write_text("x\n")
        (self.dir / "__pycache__").mkdir()
        (self.dir / "__pycache__/a.pyc").write_bytes(b"\x00")
        (self.dir / "pkg").mkdir()
        (self.dir / "pkg/a.py").write_text("a = 1\n")
        (self.dir / "pkg/b.txt").write_text("hi\n")
        r = run_agent("files", str(self.dir))
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertIn("pkg/a.py", r.stdout)
        self.assertIn("pkg/b.txt", r.stdout)
        self.assertNotIn(".git/config", r.stdout)
        self.assertNotIn("__pycache__", r.stdout)
        rg_glob = run_agent("files", str(self.dir), "-g", "*.py")
        self.assertEqual(rg_glob.returncode, 0, rg_glob.stderr)
        self.assertIn("pkg/a.py", rg_glob.stdout)
        self.assertNotIn("pkg/b.txt", rg_glob.stdout)

    def test_harness_guard(self):
        def run_guard(payload):
            return run_agent("harness", "guard", stdin_text=payload)

        for cmd, want in (
            ("grep -rn foo src/", "agent find"),
            ("rg bar .", "agent find"),
            ("cat README.md", "agent read"),
            ("head -n 20 a.py", "agent read"),
            ("tail -n 20 a.py", "agent read"),
            ("sed -n '1,10p' a.py", "agent read"),
            ("git -C repo grep bar", "agent find"),
            ("cd /tmp/work && ls -la && cat a.py b.py", "agent read"),
            ("grep -rn backoff /tmp/work || echo NONE", "agent find"),
            ("python3 -c \"import os; print(list(os.walk('.')))\"", "agent files"),
            ("python3 -c \"print(open('a.py').read())\"", "agent files"),
        ):
            r = run_guard(json.dumps({"tool_name": "Bash", "tool_input": {"command": cmd}}))
            self.assertEqual(r.returncode, 2, (cmd, r.stdout, r.stderr))
            self.assertIn(want, r.stderr)

        for allowed in (
            "agent read README.md 1-20",
            "git status",
            "git diff HEAD",
            "tail -f app.log",
            "sed -i 's/a/b/g' foo.txt",
            "cat a.txt > b.txt",
            "rg foo src/ | wc -l",
        ):
            r = run_guard(json.dumps({"tool_name": "Bash", "tool_input": {"command": allowed}}))
            self.assertEqual(r.returncode, 0, (allowed, r.stdout, r.stderr))

        for never in ("git push -f origin main", "cd x && git push --force-with-lease", "git push origin +main", "rm -rf build/*", 'rm -r "$OUT"', "ls\nrm -rf ~/old*"):
            self.assertEqual(run_guard(json.dumps({"tool_name": "Bash", "tool_input": {"command": never}})).returncode, 2, never)
        for fine in ("git push origin main", "rm a.txt", "rm -r build", 'd=$(mktemp -d); touch $d/a; rm -rf "$d"', "git commit -m 'never rm -rf *'", "git push origin fix-form", "git stash list"):
            self.assertEqual(run_guard(json.dumps({"tool_name": "Bash", "tool_input": {"command": fine}})).returncode, 0, fine)

        self.assertEqual(run_guard(json.dumps({"tool_name": "Read", "tool_input": {"file_path": "a"}})).returncode, 0)
        self.assertEqual(run_guard("{not json").returncode, 0)

    def test_harness_check(self):
        repo = self.dir / "repo"
        repo.mkdir()
        (repo / "app.py").write_text("x = 1\n")
        (repo / "test_app.py").write_text("import unittest\n")
        env = dict(
            os.environ,
            GIT_AUTHOR_NAME="t",
            GIT_AUTHOR_EMAIL="t@e",
            GIT_COMMITTER_NAME="t",
            GIT_COMMITTER_EMAIL="t@e",
        )
        subprocess.run(["git", "init", "-q"], cwd=repo, check=True, env=env)
        subprocess.run(["git", "add", "."], cwd=repo, check=True, env=env)
        subprocess.run(["git", "commit", "-q", "-m", "init"], cwd=repo, check=True, env=env)

        self.assertEqual(run_agent("harness", "check", str(repo)).returncode, 0)

        (repo / "bench_tmp.py").write_text("pass\n")
        (repo / "app.py").write_text("import os\nHMAC_SECRET_ENV = 'X'\nk = os.getenv(HMAC_SECRET_ENV)\n")
        (repo / "new_audit.py").write_text("import os\nk = os.environ.get('NEW_FILE_SECRET')\n")
        (repo / "test_app.py").write_text("import time\ntime.sleep(0.1)\n")
        bad = run_agent("harness", "check", str(repo))
        self.assertEqual(bad.returncode, 1)
        self.assertIn("bench_tmp.py", bad.stderr)
        self.assertIn("HMAC_SECRET_ENV", bad.stderr)
        self.assertIn("NEW_FILE_SECRET", bad.stderr)
        self.assertIn("time.sleep", bad.stderr)

    def test_harness_doctor(self):
        r = run_agent("harness", "doctor")
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertIn("AGENTS.md:    ok", r.stdout)

    def test_cloud_setup_script(self):
        origin = self.dir / "origin-harness"
        origin.mkdir()
        for rel in ("AGENTS.md", "bin/agent", "lib/agent.sh", "lib/harness.py", "lib/hooks.py","cloud-setup.sh"):
            dst = origin / rel
            dst.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(ROOT / rel, dst)
        env = dict(
            os.environ,
            GIT_AUTHOR_NAME="test",
            GIT_AUTHOR_EMAIL="test@example.com",
            GIT_COMMITTER_NAME="test",
            GIT_COMMITTER_EMAIL="test@example.com",
            HOME=str(self.dir),
            CODEX_HOME=str(self.dir / ".codex"),
            XDG_CONFIG_HOME=str(self.dir / ".config"),
            HARNESS_REPO=str(origin),
            GIT_ALLOW_PROTOCOL="file",
        )
        subprocess.run(["git", "init", "-b", "main", "-q"], cwd=origin, check=True, env=env)
        subprocess.run(["git", "add", "."], cwd=origin, check=True, env=env)
        subprocess.run(["git", "commit", "-q", "-m", "snapshot"], cwd=origin, check=True, env=env)

        setup = (ROOT / "cloud-setup.sh").read_text()
        setup = setup.replace("/usr/local/bin", str(self.dir / "system-bin"))
        res = subprocess.run(["sh"], input=setup, cwd=self.dir, capture_output=True, text=True, env=env)
        self.assertEqual(res.returncode, 0, res.stderr)
        self.assertTrue((self.dir / ".local/bin/agent").is_symlink())
        settings = json.loads((self.dir / ".claude/settings.json").read_text(encoding="utf-8"))
        self.assertEqual(settings["autoCompactWindow"], 400000)
        self.assertIn("harness guard", json.dumps(settings["hooks"]["PreToolUse"]))
        rules = (ROOT / "AGENTS.md").read_text(encoding="utf-8").strip()
        for target in (
            self.dir / ".claude/CLAUDE.md",
            self.dir / ".gemini/GEMINI.md",
            self.dir / ".codex/AGENTS.md",
        ):
            self.assertIn(rules, target.read_text(encoding="utf-8"))


if __name__ == "__main__":
    unittest.main()
