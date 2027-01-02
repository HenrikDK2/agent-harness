import contextlib
import fcntl
import hashlib
import importlib.machinery
import importlib.util
import io
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import unittest
import unittest.mock
from pathlib import Path

import alone
import parallel

ROOT = Path(__file__).resolve().parent.parent
AGENT = str(ROOT / "bin/agent")


def setUpModule():
    """A home and a daemon of the tests' own, never the user's."""
    global OWN
    base = tempfile.TemporaryDirectory(ignore_cleanup_errors=True)
    unittest.addModuleCleanup(base.cleanup)
    unittest.addModuleCleanup(alone.end, base.name)
    OWN = alone.environment(base.name)


def run_agent(*args, cwd=None, stdin_text=None):
    return subprocess.run(
        [AGENT, *args],
        cwd=cwd or ROOT,
        env=OWN,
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
        self.assertEqual(run_agent("read", str(a)).stdout, "1: one\n\n  \nfour\n")
        self.assertTrue(run_agent("read", f"{a}:1-4", f"{a}:2-3").stdout.endswith("1: one\n\n  \nfour\n\n3:   \n"))

    def test_read_numbers_the_first_line_and_each_fifth(self):
        a = self.dir / "long.txt"
        a.write_text("".join("\n" if n == 10 else f"x{n}\n" for n in range(1, 17)))
        self.assertEqual(run_agent("read", f"{a}", "3-16").stdout, "3: x3\nx4\n5: x5\nx6\nx7\nx8\nx9\n\n11: x11\nx12\nx13\nx14\n15: x15\nx16\n")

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
        self.assertIn("target/clean-renderer/\n  render.rs\n", files_explicit.stdout)

        files_u = run_agent("files", "-u", cwd=repo)
        self.assertEqual(files_u.returncode, 0, files_u.stderr)
        self.assertIn("target/clean-renderer/\n  render.rs\n", files_u.stdout)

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

    def test_files_names_each_folder_once_and_paths_carry_no_dot(self):
        for name in ("top.txt", "z.txt", "a/one.txt", "a/two.txt", "a/b/three.txt"):
            (self.dir / name).parent.mkdir(parents=True, exist_ok=True)
            (self.dir / name).write_text("needle\n")
        said = run_agent("files", cwd=self.dir).stdout
        self.assertEqual(said, "top.txt\nz.txt\na/\n  one.txt\n  two.txt\na/b/\n  three.txt\n")
        self.assertEqual(run_agent("read", "./a/one.txt:1", cwd=self.dir).stdout, "@ a/one.txt\n1: needle\n")  # A whole file alone has no head.
        self.assertNotIn("./", run_agent("find", "needle", cwd=self.dir).stdout)

    def test_files_cut_off_counts_files_and_names_no_empty_folder(self):
        for folder in range(3):
            (self.dir / f"d{folder}").mkdir()
            for name in range(200):
                (self.dir / f"d{folder}/{name:03}").write_text("")
        lines = run_agent("files", cwd=self.dir).stdout.splitlines()
        listed = [line for line in lines[:-1] if line.startswith("  ")]
        self.assertLessEqual(len(lines) - 1, 400)
        self.assertEqual(lines[-1], f"... [truncated: {600 - len(listed)} more file(s); narrow path or pass -g GLOB]")
        self.assertTrue(lines[-2].startswith("  "), lines[-3:])

    def test_files_left_by_a_killed_test_run_go_with_the_next(self):
        holder = ("import parallel, sys, time\n"
                  "with parallel.run_folder(sys.argv[1]) as (folder, _):\n"
                  "    print(folder, flush=True)\n"
                  "    time.sleep(60)\n")
        run = subprocess.Popen([sys.executable, "-B", "-c", holder, str(self.dir)], cwd=ROOT / "tests", stdout=subprocess.PIPE, text=True)
        folder = Path(run.stdout.readline().strip())
        parallel.sweep(self.dir)
        self.assertTrue(folder.is_dir())  # It lives.
        run.kill()
        run.wait(30)
        run.stdout.close()
        parallel.sweep(self.dir)
        self.assertFalse(folder.exists())

    def test_find_order_is_stable(self):
        for name in ("a/b.txt", "a.txt", "a-b/c.txt", "z.txt", "B.txt"):
            (self.dir / name).parent.mkdir(exist_ok=True)
            (self.dir / name).write_text("needle\n")
        said = run_agent("find", "needle", cwd=self.dir).stdout
        self.assertEqual([line[2:] for line in said.splitlines() if line.startswith("@ ")],
                         ["B.txt", "a/b.txt", "a-b/c.txt", "a.txt", "z.txt"])

    def test_find_never_takes_the_memory_with_huge_files_or_the_whole_disk(self):
        (self.dir / "small.txt").write_text("needle\n")
        for name, megabytes in ("huge.txt", 17), ("giant.txt", 4000):
            with open(self.dir / name, "wb") as file:  # Takes no room on the disk.
                file.write(b"needle\n")
                file.truncate(megabytes << 20)
        run = run_agent("find", "needle", str(self.dir))
        self.assertEqual((run.returncode, run.stderr), (0, ""))
        self.assertIn("1:needle", run.stdout)
        self.assertRegex(run.stdout, r"\.\.\. \[over 16 MB, not searched: \S+(huge|giant)\.txt, \+1 more; to search one, name the file itself\]")
        self.assertIn("binary files also match", run_agent("find", "needle", str(self.dir / "huge.txt")).stdout)  # It was read.
        self.assertRegex(run_agent("find", "needle", str(self.dir / "giant.txt")).stdout, r"over 128 MB, not searched: \S+giant\.txt; read it with awk")

        many = self.dir / "many"
        many.mkdir()
        for number in range(20_001):
            (many / str(number)).touch()
        for project in False, True:
            if project:
                subprocess.run(["git", "init", "-q", str(many)], check=True)
            for run in run_agent("find", "needle", str(many)), run_agent("files", str(many)):
                self.assertNotEqual(run.returncode, 0)
                self.assertIn(f"files and folders are below {many}: name a smaller folder", run.stderr)

    def test_find_shortens_a_binary_file_name_between_letters(self):
        (self.dir / ("\u00fc" * 40 + ".bin")).write_bytes(b"needle\0\n")
        said = subprocess.run([AGENT, "find", "needle"], cwd=self.dir, capture_output=True, check=True).stdout
        self.assertIn("\u00fc.bin", said.decode())  # Half a letter would not decode.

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
        self.assertIn("pkg/\n  a.py\n  b.txt\n", r.stdout)
        self.assertNotIn(".git/config", r.stdout)
        self.assertNotIn("__pycache__", r.stdout)
        rg_glob = run_agent("files", str(self.dir), "-g", "*.py")
        self.assertEqual(rg_glob.returncode, 0, rg_glob.stderr)
        self.assertIn("pkg/\n  a.py\n", rg_glob.stdout)
        self.assertNotIn("b.txt", rg_glob.stdout)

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
        self.assertNotIn("new tests", bad.stderr)

        # New tests are counted over the whole change, in each language. One that goes makes room for another.
        subprocess.run(["git", "clean", "-fdq"], cwd=repo, check=True, env=env)
        (repo / "app.py").write_text("x = 1\n")
        (repo / "test_app.py").write_text("def test_old():\n    pass\n")
        subprocess.run(["git", "commit", "-qam", "a test"], cwd=repo, check=True, env=env)
        (repo / "new/deep").mkdir(parents=True)
        (repo / "new/deep/flow.rs").write_text("#[test]\nfn one() {}\n#[tokio::test(flavor = \"x\")]\nasync fn two() {}\n")
        self.assertEqual(run_agent("harness", "check", str(repo)).returncode, 0)
        for file, text in (("new/a.test.ts", "it('does', () => {})\n"), ("new/a.mjs", "test.each([1, 2])('does', () => {})\n"), ("new/deep/test_it.py", "class T:\n    def testIt(self):\n        pass\n"), ("test_app.py", "def test_old():\n    pass\n\n\nasync def test_more():\n    pass\n")):
            (repo / file).write_text(text)
            self.assertIn("3 new tests, more than 2", run_agent("harness", "check", str(repo)).stderr, file)
            subprocess.run(["git", "add", "."], cwd=repo, check=True, env=env)
            self.assertIn("3 new tests, more than 2", run_agent("harness", "check", str(repo)).stderr, file)
            subprocess.run(["git", "reset", "-q"], cwd=repo, check=True, env=env)
            (repo / "test_app.py").write_text("")
            self.assertEqual(run_agent("harness", "check", str(repo)).returncode, 0)
            (repo / file).unlink()
            (repo / "test_app.py").write_text("def test_old():\n    pass\n")

    def test_harness_doctor(self):
        r = run_agent("harness", "doctor")
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertIn("AGENTS.md:    ok", r.stdout)

    def test_ship_keeps_its_folder_locked_while_what_it_started_runs(self):
        script = ("import importlib.machinery, importlib.util, sys\n"
                  "from pathlib import Path\n"
                  "loader = importlib.machinery.SourceFileLoader('ship', sys.argv[1])\n"
                  "ship = importlib.util.module_from_spec(importlib.util.spec_from_loader('ship', loader))\n"
                  "loader.exec_module(ship)\n"
                  "ship.KEPT = Path(sys.argv[2])\n"
                  "with ship.kept_folder():\n"
                  "    ship.out('sh', '-c', 'echo $$ >&2; exec sleep 60')\n")
        release = subprocess.Popen([sys.executable, "-B", "-c", script, str(ROOT / "tests/ship"), str(self.dir)], stderr=subprocess.PIPE, text=True)
        child = int(release.stderr.readline())
        release.kill()
        release.wait(30)
        release.stderr.close()
        with open(self.dir / "lock", "w") as lock:
            with self.assertRaises(BlockingIOError):
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            os.kill(child, signal.SIGKILL)
            fcntl.flock(lock, fcntl.LOCK_EX)  # It is free once the last one is gone.

    def test_ship_releases_exactly_the_commit_from_its_kept_copy(self):
        loader = importlib.machinery.SourceFileLoader("ship", str(ROOT / "tests/ship"))
        ship = importlib.util.module_from_spec(importlib.util.spec_from_loader("ship", loader))
        loader.exec_module(ship)
        repo, ship.ROOT, ship.KEPT = self.dir / "repo", self.dir / "repo", self.dir / "kept"

        def git(*words):
            return subprocess.run(["git", *words], cwd=repo, env=OWN, check=True, capture_output=True, text=True).stdout.strip()

        def commit(**files):
            for name, text in files.items():
                (repo / name).write_text(text)
            git("add", ".")
            git("commit", "-qm", "c")
            return git("rev-parse", "HEAD")

        def holds(sha):
            copy, _ = ship.checked_out(sha)
            found = {str(each.relative_to(copy)): each.read_text() for each in copy.rglob("*") if each.is_file() and each.name != ".git"}
            self.assertEqual(found, {".gitignore": "ignored\n", "changed": "two\n", "deleted": "here\n", "same": "same\n"})
            return copy

        repo.mkdir()
        git("init", "-q")
        first = commit(**{".gitignore": "ignored\n", "changed": "one\n", "deleted": "here\n", "same": "same\n"})
        second = commit(changed="two\n")
        # Each new commit tells of its reviews at the end of its message, a merge too. To quote the lines is not enough.
        git("update-ref", "refs/remotes/origin/main", second)
        self.assertEqual(ship.unreviewed(second), "")
        told = "\n".join(f"Reviewed-{part}: a fresh agent, nothing left" for part in ("Suggestion", "Research", "Code"))
        for message, good in ((f"Good\n\nWhy.\n\n{told}\nCo-Authored-By: x <x@localhost>", True), (f"Quoted\n\n{told}\n\nThat is how.", False)):
            git("checkout", "-q", "--detach", second)
            git("commit", "-q", "--allow-empty", "-m", message)
            self.assertEqual(ship.unreviewed(git("rev-parse", "HEAD")), "" if good else 'Suggestion, Research, Code, for "Quoted"')
        git("checkout", "-q", "--detach", second)
        git("merge", "-q", "--no-ff", "-m", "Merged", git("commit-tree", f"{second}^{{tree}}", "-p", second, "-m", f"Good\n\n{told}"))
        self.assertIn('for "Merged"', ship.unreviewed(git("rev-parse", "HEAD")))
        git("checkout", "-q", "--detach", second)
        copy, _ = ship.checked_out(first)
        before = (copy / "same").stat().st_mtime_ns
        self.assertEqual(holds(second), copy)
        self.assertEqual((copy / "same").stat().st_mtime_ns, before)  # Cargo goes by the time: what did not change is not built again.
        (copy / "changed").write_text("edited\n")
        (copy / "deleted").unlink()
        (copy / "untracked").write_text("x")
        (copy / "ignored").write_text("x")
        holds(second)
        lock = Path(git("-C", str(copy), "rev-parse", "--absolute-git-dir")) / "index.lock"
        lock.write_text("")
        (copy / "changed").write_text("edited\n")
        holds(second)
        (copy / ".git").write_text("gitdir: /nowhere\n")
        holds(second)
        (copy / ".git").unlink()
        (copy / ".git").mkdir()
        holds(second)

    def test_ship_swaps_only_what_passed(self):
        """tests/ship with nothing outside: which steps it takes, when one fails and when the config repo is not ready for the program."""
        loader = importlib.machinery.SourceFileLoader("ship", str(ROOT / "tests/ship"))
        ship = importlib.util.module_from_spec(importlib.util.spec_from_loader("ship", loader))
        sys.dont_write_bytecode = True
        loader.exec_module(ship)

        reviews = {part: f"Reviewed-{part}: a fresh agent, two faults mended" for part in ("Suggestion", "Research", "Code")}

        def shipped(failing="", files=(), dead="", own=False, told="\n".join(["Mend it", "", *reviews.values()])):
            steps = []

            def run(command, **_):
                steps.append(" ".join(command))
                return subprocess.CompletedProcess(command, int(" ".join(command) == failing))

            def out(*command, **_):
                steps.append(" ".join(map(str, command)))
                changed = own or any("flake update" in each for each in steps)  # The update changes it, if nobody had before.
                return "a" * 40 if command[1] == "rev-parse" else told if command[1] == "log" else " M flake.lock" if command[1] == "status" and changed else ""
            ship.out = out
            ship.subprocess = type("Faked", (), {"run": staticmethod(run)})
            ship.build = lambda copy, folder, env: steps.append("build") or list(files)
            ship.KEPT = self.dir / "kept"  # Never the real one: a release that tests this holds it.
            ship.STATE = self.dir / "state"
            ship.release = lambda sha, files: steps.append("release")
            ship.activate = lambda sha, folder, program: steps.append("swap") or dead
            return ship.main(self.dir), steps

        (self.dir / "agent-harness.nix").write_text("harness = inputs.agent-harness; ln -s ${harness}/bin/agent\n")
        for failing in ("git merge-base --is-ancestor origin/main " + "a" * 40, "sh tests/build", "tests/check-harness", "bin/agent harness check ."):
            said, steps = shipped(failing)
            self.assertIn("NOT shipped", said, failing)
            self.assertEqual([each for each in steps if each in ("release", "swap") or "push" in each or "flake" in each], [], failing)
        for part in reviews:  # Nothing is even built that was not reviewed, all three ways.
            for instead in ("", f"Reviewed-{part}: yes"):
                # Also where a later commit was reviewed.
                said, steps = shipped(told="\0".join("\n".join(["Mend it", "", *each.values()]) for each in (reviews, {**reviews, part: instead})))
                self.assertIn(f"no review of: {part}, for \"Mend it\".", said)
                self.assertNotIn("sh tests/build", steps)
        program = self.dir / "agent-x86_64-linux"
        program.write_bytes(b"panicked at " + os.fsencode(Path.home()) + b"/.cargo/registry/src/lib.rs")
        said, steps = shipped(files=[program])
        self.assertIn("names the home folder", said)
        self.assertEqual([each for each in steps if each in ("release", "swap") or "push" in each], [])
        program.write_bytes(b"panicked at /cargo/registry/src/lib.rs")
        said, steps = shipped(files=[program])
        self.assertIsNone(said)
        tag, main = f"git push origin {'a' * 40}:refs/tags/build-{'a' * 12}", f"git push origin {'a' * 40}:refs/heads/main"
        order = ["sh tests/build", "tests/check-harness", "build", "bin/agent harness check .", tag, "swap", "release", main]
        self.assertEqual([each for each in steps if each in order], order)
        self.assertNotIn("nix flake update agent-harness --refresh", steps)
        (self.dir / "agent-harness.nix").write_text('(import "${inputs.agent-harness}/package.nix" { inherit pkgs; }).program\n')
        self.assertEqual([each for each in shipped()[1] if "flake update" in each or each.startswith("git commit") or each == "git push"],
                         ["nix flake update agent-harness --refresh", "git commit -m Update agent-harness flake.lock", "git push"])
        with contextlib.redirect_stdout(io.StringIO()) as printed:  # The user's own update must not go out under our name.
            said, steps = shipped(own=True)
        self.assertIsNone(said)
        self.assertIn("release", steps)
        self.assertEqual([each for each in steps if "flake update" in each or each.startswith("git commit") or each == "git push"], [])
        self.assertIn("flake.lock is left alone", printed.getvalue().splitlines()[-1])
        said, steps = shipped(dead="`agent task init` ended with 1")
        self.assertIn("the old version is live again", said)
        self.assertIn("agent task init", said)
        self.assertEqual([each for each in steps if each in ("release", main) or "flake" in each], [])

    def test_ship_tries_the_live_program_and_takes_a_dead_one_back(self):
        loader = importlib.machinery.SourceFileLoader("ship", str(ROOT / "tests/ship"))
        ship = importlib.util.module_from_spec(importlib.util.spec_from_loader("ship", loader))
        sys.dont_write_bytecode = True
        loader.exec_module(ship)
        env = {"HOME": str(self.dir), "XDG_CACHE_HOME": str(self.dir / "cache"), "XDG_RUNTIME_DIR": ""}
        boxes = [[], ship.BOX] if subprocess.run([*ship.BOX, "true"], capture_output=True).returncode == 0 else [[]]
        with unittest.mock.patch.dict(os.environ, env):
            self.addCleanup(lambda: unittest.mock.patch.dict(os.environ, env)(ship.end_daemon)())
            for box in boxes:
                self.assertIsNone(ship.trial(ROOT / "bin/agent", box))
            dead = self.dir / "dead"
            dead.write_text("#!/bin/sh\necho the command that could run this has ended >&2\nexit 1\n")
            dead.chmod(0o755)
            self.assertIn("`agent task init` ended with 1: the command", ship.trial(dead, []))
        swapped = []
        ship.swap = lambda *to: swapped.append(to)
        for failed, order in (("", ["new"]), ("it failed", ["new", "old"])):
            ship.trial = lambda program, box: failed
            swapped.clear()
            self.assertEqual(ship.tried(("new",), ("old",)) or "", failed)
            self.assertEqual(swapped, [(each,) for each in order])

    def test_the_release_source_holds_all_the_program_carries(self):
        held = [ROOT / each for each in re.search(r"fileset\.unions \[([^\]]*)\]", (ROOT / "package.nix").read_text())[1].split()]
        carried = [(code.parent / name).resolve() for code in (ROOT / "crates").rglob("*.rs") for name in re.findall(r'include_(?:str|bytes)!\((?:concat!\()?"([^"]+)"', code.read_text())]
        self.assertTrue(carried)
        for file in carried:
            self.assertTrue(any(file == each or each in file.parents for each in held), f"package.nix leaves out {file}")

    def test_cloud_setup_script(self):
        """The download against a local folder that stands for the release. The program that it puts there only says how it was called."""
        released = self.dir / "released"
        released.mkdir()
        name = f"agent-{os.uname().machine}-linux"
        program = '#!/bin/sh\necho "$@" >> "$HOME/called"\n'
        (released / name).write_text(program)
        (released / f"{name}.sha256").write_text(f"{hashlib.sha256(program.encode()).hexdigest()}  {name}\n")
        # A PATH where nobody can write and no `agent` is, and a `sudo` that asks for a password unless the test says else.
        locked = self.dir / "locked"
        locked.mkdir()
        (locked / "sudo").write_text('#!/bin/sh\n[ -n "$SUDO" ] || exit 1\nshift\nchmod u+w "$SYSTEM"\n"$@"\nchmod u-w "$SYSTEM"\n')
        (locked / "sudo").chmod(0o755)
        locked.chmod(0o555)
        base = [str(locked), *(each for each in os.environ["PATH"].split(os.pathsep) if os.path.isabs(each) and os.path.isdir(each) and not os.access(each, os.W_OK) and not os.path.exists(f"{each}/agent"))]
        shells = [found for found in map(shutil.which, ("sh", "dash", "bash")) if found]
        for number, shell in enumerate(shells):
            with self.subTest(shell=shell):
                self.set_up_by(shell, self.dir / f"machine{number}", released, program, base)

    def set_up_by(self, shell, home, released, program, base):
        system, mine, other, folder = (home / each for each in ("system-bin", "mine", "other", "folder"))
        for each in (system, mine, other, folder):
            each.mkdir(parents=True)
        setup = (ROOT / "cloud-setup.sh").read_text().replace("/usr/local/bin", str(system))
        installed, called = home / ".local/bin/agent", home / "called"
        env = dict(os.environ, HOME=str(home), HARNESS_RELEASE=released.as_uri(), SYSTEM=str(system), SUDO="")

        def install(*before, on_path=True, **more):
            """Twice: the second run says and does the same."""
            said = []
            for _ in range(2):
                called.unlink(missing_ok=True)
                res = subprocess.run([shell], input=setup, cwd=home, capture_output=True, text=True, env={**env, "PATH": os.pathsep.join([*map(str, before), *base]), **more})
                self.assertEqual(res.returncode, 0, res.stderr)
                self.assertEqual(len(res.stdout.splitlines()), 1, res.stdout)
                self.assertIn("`agent` is on PATH" if on_path else "`agent` is NOT on PATH", res.stdout)
                self.assertEqual(called.read_text(), "harness hooks\n" if on_path else "harness hooks here\n")
                links = {str(each): os.readlink(each) for each in home.rglob("*") if each.is_symlink()}
                said.append((res.stdout, links))
            self.assertEqual(said[0], said[1])
            return said[0]

        def other_program(at):
            at.write_text("#!/bin/sh\n")
            at.chmod(0o755)

        def reached(link, said):
            self.assertEqual(said[1].pop(str(link), None), str(installed), said)
            link.unlink()

        reached(system / "agent", install(system))
        self.assertEqual(installed.read_text(), program)
        self.assertTrue(os.access(installed, os.X_OK))
        self.assertTrue((home / ".local/state/agent-harness/throwaway").is_file())
        system.chmod(0o555)
        # Nowhere to write and `sudo` wants a password: the whole path, and it is said.
        said = install(system, on_path=False)
        self.assertIn(str(installed), said[0])
        # A relative or empty entry counts from one folder only.
        os.symlink(installed, home / "agent")
        install(system, "", ".", on_path=False)
        (home / "agent").unlink()
        # The first folder on PATH that can be written, else `sudo` where it asks nothing.
        reached(mine / "agent", install(system, mine))
        system.chmod(0o755)
        (system / "agent").unlink(missing_ok=True)
        system.chmod(0o555)
        said = install(system, SUDO="1")
        system.chmod(0o755)
        reached(system / "agent", said)
        # Found in the home: the system's folder gets the link too, as not every shell has the one in the home. Another
        # program's link further back stays, and one in the system's folder stays as well.
        other_program(home / "theirs")
        for where, more in ((mine, {str(system / "agent"): str(installed)}), (system, {})):
            os.symlink(home / "theirs", where / "agent")
            said = install(installed.parent, mine, system)
            self.assertEqual(said[1], {str(where / "agent"): str(home / "theirs"), **more})
            (where / "agent").unlink()
            (system / "agent").unlink(missing_ok=True)
        # A link to a folder is not ours, and nothing is made in that folder.
        for where in (mine, system):
            os.symlink(folder, where / "agent")
            said = install(mine, system)
            self.assertEqual(said[1].pop(str(where / "agent")), str(folder))
            self.assertEqual(list(folder.iterdir()), [])
            (where / "agent").unlink()
            (system / "agent").unlink(missing_ok=True)
            (mine / "agent").unlink(missing_ok=True)
        # Another program comes first: it stays, no link hides it, and the whole path is used.
        other_program(other / "agent")
        said = install(other, system, mine, on_path=False)
        self.assertEqual(said[1], {})
        self.assertIn(str(other / "agent"), said[0])
        (released / f"agent-{os.uname().machine}-linux").write_text(program + "# changed on the way\n")
        res = subprocess.run([shell], input=setup, cwd=home, capture_output=True, text=True, env={**env, "PATH": os.pathsep.join(base)})
        (released / f"agent-{os.uname().machine}-linux").write_text(program)
        self.assertNotEqual(res.returncode, 0)
        self.assertIn("nothing was installed", res.stderr)
        self.assertEqual(installed.read_text(), program)
        self.assertEqual([each.name for each in installed.parent.iterdir()], ["agent"])


if __name__ == "__main__":
    unittest.main()
