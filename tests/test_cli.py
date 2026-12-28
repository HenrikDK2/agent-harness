"""Core CLI and global harness tests for agent-harness."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
AGENT_BIN = ROOT / "bin" / "agent"


def run_agent(*args: str, cwd: Path | None = None, env: dict[str, str] | None = None, bin_path: Path = AGENT_BIN):
    run_env = dict(os.environ)
    run_env["AGENT_HARNESS_NO_SYNC"] = "1"
    if env is not None:
        run_env.update(env)
    return subprocess.run(
        [str(bin_path), *args],
        cwd=str(cwd) if cwd else None,
        capture_output=True,
        text=True,
        env=run_env,
    )


class AgentCliTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def test_help_and_unknown_command(self):
        res = run_agent("--help")
        self.assertEqual(res.returncode, 0)
        self.assertIn("usage: agent", res.stdout)
        bad = run_agent("nonexistent-subcmd")
        self.assertEqual(bad.returncode, 2)

    def test_read_ranges_multi_and_caps(self):
        f1 = self.dir / "a.txt"
        f2 = self.dir / "b.txt"
        f1.write_text("one\ntwo\nthree\nfour\n", encoding="utf-8")
        f2.write_text("alpha\nbeta\n", encoding="utf-8")

        r1 = run_agent("read", str(f1), "2-3")
        self.assertEqual(r1.returncode, 0)
        self.assertEqual(r1.stdout, "2: two\n3: three\n")

        r_multi = run_agent("read", f"{f1}:1-2", f"{f2}:2-2")
        self.assertEqual(r_multi.returncode, 0)
        self.assertIn("1: one\n2: two\n", r_multi.stdout)
        self.assertIn("2: beta\n", r_multi.stdout)

        r_bad = run_agent("read", f"{f1}:1-0")
        self.assertEqual(r_bad.returncode, 1)
        self.assertIn("invalid range", r_bad.stdout)

        big = self.dir / "min.js"
        big.write_text("NEEDLE" + "x" * 12000 + "\n", encoding="utf-8")
        r_cap = run_agent("read", str(big), "1-10")
        self.assertEqual(r_cap.returncode, 0)
        self.assertLessEqual(len(r_cap.stdout.encode("utf-8")), 8000)
        self.assertIn("capped at 8000 bytes", r_cap.stdout)

        binary = self.dir / "bin.dat"
        binary.write_bytes(b"\x00\x01\x02hello\n")
        r_bin = run_agent("read", str(binary))
        self.assertEqual(r_bin.returncode, 1)
        self.assertIn("binary file", r_bin.stderr)

    def test_find_patterns_globs_and_caps(self):
        (self.dir / "a.py").write_text("def hello():\n    return 'world'\n", encoding="utf-8")
        (self.dir / "b.txt").write_text("HELLO there\n", encoding="utf-8")

        r_py = run_agent("find", "-g", "*.py", "hello", str(self.dir))
        self.assertEqual(r_py.returncode, 0)
        self.assertIn("def hello", r_py.stdout)
        self.assertNotIn("HELLO there", r_py.stdout)

        r_ci = run_agent("find", "-i", "hello", str(self.dir))
        self.assertEqual(r_ci.returncode, 0)
        self.assertIn("def hello", r_ci.stdout)
        self.assertIn("HELLO there", r_ci.stdout)

        r_miss = run_agent("find", "NO_SUCH_MATCH_XYZ", str(self.dir))
        self.assertEqual(r_miss.returncode, 1)

        r_bad = run_agent("find", "[unclosed", str(self.dir / "a.py"))
        self.assertEqual(r_bad.returncode, 2)

        big = self.dir / "min.js"
        big.write_text("NEEDLE" + "x" * 12000 + "\n", encoding="utf-8")
        r_cap = run_agent("find", "NEEDLE", str(big))
        self.assertEqual(r_cap.returncode, 0)
        self.assertLessEqual(len(r_cap.stdout.encode("utf-8")), 8000)
        self.assertIn("NEEDLE", r_cap.stdout)

    def test_outline_languages_and_cap(self):
        py = self.dir / "mod.py"
        py.write_text("class Foo:\n    def bar(self):\n        pass\n\ndef top():\n    pass\n", encoding="utf-8")
        md = self.dir / "doc.md"
        md.write_text("# Title\n```md\n# Not a heading\n```\n## Section\n", encoding="utf-8")

        r_py = run_agent("outline", str(py))
        self.assertEqual(r_py.returncode, 0)
        self.assertIn("1: class Foo:", r_py.stdout)
        self.assertIn("2 bar", r_py.stdout)
        self.assertIn("5: def top():", r_py.stdout)

        r_md = run_agent("outline", str(md))
        self.assertEqual(r_md.returncode, 0)
        self.assertIn("1: # Title", r_md.stdout)
        self.assertIn("5: ## Section", r_md.stdout)
        self.assertNotIn("Not a heading", r_md.stdout)

        big_md = self.dir / "big.md"
        big_md.write_text("# " + "H" * 12000 + "\n", encoding="utf-8")
        r_cap = run_agent("outline", str(big_md))
        self.assertEqual(r_cap.returncode, 0)
        self.assertLessEqual(len(r_cap.stdout.encode("utf-8")), 8000)
        self.assertIn("outline capped at", r_cap.stdout)

    def test_symlinked_cli_runs_harness(self):
        bin_dir = self.dir / "local-bin"
        bin_dir.mkdir()
        link = bin_dir / "agent"
        link.symlink_to(AGENT_BIN)

        res = run_agent("harness", "doctor", cwd=self.dir, env={"HOME": str(self.dir), "PATH": f"{bin_dir}:{os.environ.get('PATH', '')}"}, bin_path=link)
        self.assertEqual(res.returncode, 0, res.stderr)
        self.assertIn(f"({ROOT.resolve()})", res.stdout)
        self.assertIn("cli: ok", res.stdout)
        self.assertIn("global_hosts:", res.stdout)

    def test_harness_sync_modes_and_conditionals(self):
        base_env = {
            "HOME": str(self.dir),
            "HARNESS_CLOUD": "0",
            "HARNESS_T3CODE": "0",
            "HARNESS_RUST": "0",
            "AGENT_ROLE": "",
            "CLAUDE_SUBAGENT": "",
            "OPENCODE_SUBAGENT": "",
            "CLAUDE_CODE_REMOTE": "",
            "T3CODE_THREAD_ID": "",
        }
        plain = run_agent("harness", "sync", cwd=self.dir, env=base_env)
        self.assertEqual(plain.returncode, 0, plain.stderr)
        self.assertIn("Workflows (lazy-loaded):", plain.stdout)
        self.assertIn("Quiet: ", plain.stdout)
        self.assertNotIn("Cloud session.", plain.stdout)
        self.assertNotIn("T3 Code session.", plain.stdout)
        self.assertNotIn("Rust repo.", plain.stdout)

        j_all = run_agent(
            "harness",
            "sync",
            "--json",
            cwd=self.dir,
            env={**base_env, "HARNESS_CLOUD": "1", "HARNESS_T3CODE": "1", "HARNESS_RUST": "1"},
        )
        self.assertEqual(j_all.returncode, 0, j_all.stderr)
        payload = json.loads(j_all.stdout)["hookSpecificOutput"]
        self.assertEqual(payload["hookEventName"], "SessionStart")
        ctx = payload["additionalContext"]
        self.assertIn("Quiet: ", ctx)
        self.assertIn("Cloud session.", ctx)
        self.assertIn("T3 Code session.", ctx)
        self.assertIn("Rust repo.", ctx)

        # Rust auto-detection via Cargo.toml
        (self.dir / "Cargo.toml").write_text("[workspace]\n", encoding="utf-8")
        r_rust = run_agent("harness", "sync", "--json", cwd=self.dir, env={**base_env, "HARNESS_RUST": ""})
        self.assertIn("Rust repo.", json.loads(r_rust.stdout)["hookSpecificOutput"]["additionalContext"])

        # Subagent silence for normal sync, quiet-only for --subagent
        sub_silent = run_agent("harness", "sync", "--json", cwd=self.dir, env={**base_env, "AGENT_ROLE": "worker"})
        self.assertEqual(sub_silent.stdout.strip(), "{}")
        sub_start = run_agent("harness", "sync", "--subagent", cwd=self.dir, env={**base_env, "AGENT_ROLE": "worker"})
        sub_payload = json.loads(sub_start.stdout)["hookSpecificOutput"]
        self.assertEqual(sub_payload["hookEventName"], "SubagentStart")
        self.assertTrue(sub_payload["additionalContext"].startswith("Quiet: "))

    def test_harness_guard(self):
        def run_guard(payload: str):
            return subprocess.run(
                [str(AGENT_BIN), "harness", "guard"],
                input=payload,
                capture_output=True,
                text=True,
            )

        for cmd, want in (
            ("cat README.md", "agent read"),
            ("head -n 20 foo.py", "agent read"),
            ("sed -n '1,20p' foo.py", "agent read"),
            ("rg TODO src/", "agent find"),
            ("LC_ALL=C grep -rn foo src/", "agent find"),
            ("git -C repo grep bar", "agent find"),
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

        # Non-Bash tools and malformed JSON fail open
        self.assertEqual(run_guard(json.dumps({"tool_name": "Read", "tool_input": {"file_path": "a"}})).returncode, 0)
        self.assertEqual(run_guard("{not json").returncode, 0)

    def cloud_setup(self, *, cwd=None, codex_home="", success=True):
        env = dict(
            os.environ,
            HOME=str(self.dir),
            CODEX_HOME=str(codex_home),
            XDG_CONFIG_HOME=str(self.dir / ".config"),
            HARNESS_REPO=str(ROOT.resolve()),
            GIT_ALLOW_PROTOCOL="file",
            AGENT_HARNESS_NO_SYNC="1",
        )
        # Isolate host paths even when running as root.
        setup = (ROOT / "cloud-setup.sh").read_text()
        setup = setup.replace("/usr/local/bin", str(self.dir / "system-bin"))
        setup = setup.replace("/workspace", str(self.dir / "workspace"))
        res = subprocess.run(["sh"], input=setup, cwd=cwd or self.dir, capture_output=True, text=True, env=env)
        self.assertEqual(res.returncode == 0, success, res.stderr)
        return res

    def test_cloud_setup_script(self):
        self.cloud_setup()
        self.assertTrue((self.dir / ".local/bin/agent").is_symlink())
        settings = json.loads((self.dir / ".claude/settings.json").read_text(encoding="utf-8"))
        self.assertEqual(settings["autoCompactWindow"], 400000)
        self.assertIn("harness guard", json.dumps(settings["hooks"]["PreToolUse"]))
        for role in ("reviewer", "scout", "runner"):
            self.assertTrue((self.dir / f".claude/agents/{role}.md").is_file())
        self.assertTrue((self.dir / ".gemini/config/hooks.json").is_file())
        self.assertTrue((self.dir / ".agents/skills/grill-me/SKILL.md").is_file())
        self.assertTrue((self.dir / ".agents/hooks.json").is_file())
        self.assertFalse((self.dir / "AGENTS.md").exists())
        text = (self.dir / ".codex/AGENTS.md").read_text()
        for rule in ("top-level agent defaults to lead", "Delegated agents read their own",
                     "agent harness doctor", "### Lead only", "Never implement", "run task tests yourself",
                     "Use subagents", "send a scout first", "select bands", "workers",
                     "fresh reviewer", "runner", "BLOCKED", "AGENTS.md"):
            self.assertIn(rule, text)
        docs = self.dir / ".config/agent-harness/docs/agents"
        self.assertIn(str(docs), text)
        for page in ("rules/shared.md", "rules/planning.md", "rules/token-quality.md",
                     "roles/lead.md", "providers/openai.md", "rules/cloud.md"):
            self.assertIn(page, text)
            self.assertTrue((docs / page).is_file())

    def test_cloud_codex_rerun(self):
        workspace = self.dir / "workspace"
        workspace.mkdir()
        local = workspace / "AGENTS.md"
        custom = b"Custom instructions\r\nLast line"
        local.write_bytes(custom)
        home = self.dir / "codex home"
        home.mkdir()
        global_file = home / "AGENTS.md"
        docs = self.dir / ".config/agent-harness/docs/agents"
        global_file.write_text(
            f"Before starting, read in full: `{docs}/rules/shared.md`, `{docs}/roles/lead.md`, "
            f"`{docs}/rules/planning.md`, `{docs}/rules/token-quality.md`, and `{docs}/providers/openai.md`.\n"
            "Use `agent read`, `agent find`, and `agent outline` for bounded lookups.\n"
        )
        self.cloud_setup(cwd=workspace, codex_home=home)
        self.assertFalse((self.dir / ".codex/AGENTS.md").exists())
        block = global_file.read_bytes()
        self.assertEqual(block.count(b"roles/lead.md"), 1)
        self.assertEqual(local.read_bytes(), block + custom)
        local.write_bytes(b"Prefix\n" + block.replace(b"Use subagents", b"Outdated") + custom)
        self.cloud_setup(cwd=workspace, codex_home=home)
        self.assertEqual(global_file.read_bytes(), block)
        self.assertEqual(local.read_bytes(), b"Prefix\n" + block + custom)
        doctor = run_agent("harness", "doctor", cwd=workspace, env={"CODEX_HOME": str(home)})
        self.assertIn("codex=managed", doctor.stdout)

    def test_cloud_codex_unmanaged(self):
        home = self.dir / ".codex"
        home.mkdir()
        path = home / "AGENTS.md"

        def status(expected):
            doctor = run_agent("harness", "doctor", cwd=self.dir, env={"CODEX_HOME": "", "HOME": str(self.dir)})
            self.assertEqual(doctor.returncode, 0, doctor.stderr)
            self.assertIn(f"codex={expected}", doctor.stdout)

        status("absent")
        broken = "<!-- agent-harness:begin -->\nInstructions\n"
        path.write_text(broken)
        status("unmanaged")
        self.assertIn("ambiguous", self.cloud_setup(success=False).stderr)
        self.assertEqual(path.read_text(), broken)
        target = self.dir / "personal"
        path.rename(target)
        path.symlink_to(target)
        self.assertIn("Skipping", self.cloud_setup().stderr)
        self.assertTrue(path.is_symlink())
        self.assertEqual(target.read_text(), broken)
        path.unlink()
        os.mkfifo(path)
        status("unmanaged")
        self.assertIn("Skipping", self.cloud_setup().stderr)
        self.assertTrue(path.is_fifo())

    def test_harness_check_paths(self):
        good = self.dir / "good.md"
        good.write_text("See docs/agents/rules/shared.md and roles/lead.md\n", encoding="utf-8")
        r_ok = run_agent("harness", "check-paths", str(good), cwd=self.dir)
        self.assertEqual(r_ok.returncode, 0, r_ok.stderr)

        bad = self.dir / "bad.md"
        bad.write_text("See docs/agents/rules/does-not-exist.md\n", encoding="utf-8")
        r_bad = run_agent("harness", "check-paths", str(bad), cwd=self.dir)
        self.assertEqual(r_bad.returncode, 1)
        self.assertIn("stale harness path", r_bad.stderr)


if __name__ == "__main__":
    unittest.main()
