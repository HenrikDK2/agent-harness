#!/usr/bin/env python3
"""A passing check is answered from the store only while its inputs are the same."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

AGENT = Path(__file__).resolve().parents[1]/"bin/agent"

STRIP = '''import io, sys, tokenize
for t in tokenize.tokenize(io.BytesIO(sys.stdin.buffer.read()).readline):
    if t.type not in (tokenize.COMMENT, tokenize.NL):
        print(t.type, repr(t.string))
'''
TEST = '''import unittest, src
class T(unittest.TestCase):
    def test(self):
        self.assertEqual(src.double(2), 4)
'''
OK = "import unittest\nclass T(unittest.TestCase):\n    def test(self):\n        pass\n"


def command(*modules):
    return ["python3","-m","unittest",*modules]


COMMENTS = {"*.py":["python3","strip.py"]}
CHECKS = {
    "docs":{"run":command("docs_check"),"only":["docs/*","docs_check.py"]},
    "lint":{"run":command("lint"),"ignore":["docs/*"]},
    "test_a":{"run":command("test_a"),"only":["src.py","test_a.py"],"comments":COMMENTS},
    "test_b":{"run":command("test_b"),"only":["src.py","test_b.py"],"comments":COMMENTS},
    "package":{"run":command("test_a","test_b"),"ignore":["docs/*"],"comments":COMMENTS},
}


class Project(unittest.TestCase):
    config = {"checks":list(CHECKS.values())}

    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)/"project"
        self.root.mkdir()
        self.env = {k:v for k,v in os.environ.items() if k not in ("AGENT_ROLE","OPENCODE_SESSION_ID","AGENT_FORCE")}
        self.env.update(XDG_CACHE_HOME=temp.name+"/cache",PYTHONDONTWRITEBYTECODE="1")
        for name,text in {".gitignore":"__pycache__/\n","docs/a.md":"page\n","src.py":"def double(n):\n    return n * 2\n",
                          "test_a.py":TEST,"test_b.py":TEST,"lint.py":OK,"docs_check.py":OK,"strip.py":STRIP,
                          ".agent-checks.json":json.dumps(self.config)}.items():
            self.write(name,text)
        self.git("init","-q")
        self.commit()

    def write(self,name,text):
        path = self.root/name
        path.parent.mkdir(exist_ok=True)
        path.write_text(text)

    def git(self,*args):
        subprocess.run(["git","-c","user.name=t","-c","user.email=t@t",*args],cwd=self.root,check=True,capture_output=True)

    def commit(self):
        self.git("add","-A")
        self.git("commit","-qm","c")

    def run_check(self,name,*flags,env=None):
        done = subprocess.run([str(AGENT),"run","--format","check",*flags,"--",*CHECKS[name]["run"]],cwd=self.root,
                              env=dict(self.env,**(env or {})),capture_output=True,text=True)
        self.assertIn(done.stdout.split(" ")[0],("PASS","FAILED"),done.stdout+done.stderr)
        return "cached" if "already passed at" in done.stdout else "ran" if not done.returncode else "failed"

    def ran(self,title):
        seen = [name for name in CHECKS if self.run_check(name)=="ran"]
        print(f"  {title}: ran {', '.join(seen) or 'nothing'}",flush=True)
        return seen


class Reuse(Project):
    def test_changes(self):
        self.assertEqual(self.ran("first run"),list(CHECKS))
        self.assertEqual(self.ran("unchanged repeat"),[])
        self.write("docs/a.md","new page\n"); self.commit()
        self.assertEqual(self.ran("docs only"),["docs"])
        self.write("src.py","def double(n):\n    # twice\n    return n * 2\n"); self.commit()
        self.assertEqual(self.ran("comment only"),["lint"])
        self.write("test_b.py",TEST.replace("(2), 4","(3), 6")); self.commit()
        self.assertEqual(self.ran("one test"),["lint","test_b","package"])
        self.write("src.py","def double(n):\n    return n + n\n")    # not committed
        self.assertEqual(self.ran("code"),["lint","test_a","test_b","package"])

    def test_code_is_never_answered_from_the_store(self):
        self.ran("first run")
        for body in ("n + n","n << 1","2 * n"):
            self.write("src.py",f"def double(n):\n    return {body}\n")
            self.assertEqual(self.run_check("test_a"),"ran",body)
        self.write("src.py","def double(n):\n    return n\n")
        self.assertEqual(self.run_check("test_a"),"failed")

    def test_force_environment_and_failures(self):
        self.assertEqual(self.run_check("test_a"),"ran")
        self.assertEqual(self.run_check("test_a"),"cached")
        self.assertEqual(self.run_check("test_a","--force"),"ran")
        self.assertEqual(self.run_check("test_a",env={"MODE":"other"}),"ran")
        self.assertEqual(self.run_check("test_a",env={
            "MODE":"other",
            "T3CODE_THREAD_ID":"thread-1",
            "T3_ACP_MCP_AUTHORIZATION":"tok-1",
            "T3_ACP_MCP_ENDPOINT":"http://127.0.0.1:1",
            "ANTIGRAVITY_CONVERSATION_ID":"conv-1",
        }),"cached")
        # Flaky: the same inputs fail once, so their passes are no proof.
        self.write("test_a.py","import os, unittest\nclass T(unittest.TestCase):\n    def test(self):\n"
                               "        self.assertFalse(os.path.exists('../flake'))\n")
        flake = self.root.parent/"flake"
        flake.touch()
        self.assertEqual(self.run_check("test_a"),"failed")
        flake.unlink()
        self.assertEqual(self.run_check("test_a"),"ran")
        self.assertEqual(self.run_check("test_a"),"ran")


class OwnCommand(Project):
    """A committed command in any language, through the path workers use."""
    config = {"checks":[{"run":["sh","check.sh"],"ignore":["docs/*"]}]}

    def check(self,*flags,env=None):
        return subprocess.run([str(AGENT),"check",*flags,"--","sh","check.sh"],cwd=self.root,
                              env=dict(self.env,**(env or {})),capture_output=True,text=True)

    def test_check_reuse_and_force(self):
        self.write("check.sh","exit 0\n")
        self.assertNotIn("already passed",self.check().stdout)    # uncommitted
        self.assertIn("with uncommitted changes",self.check().stdout)
        self.commit()
        self.assertIn("already passed",self.check().stdout)
        self.assertNotIn("already passed",self.check("--force").stdout)
        self.assertNotIn("already passed",self.check(env={"AGENT_FORCE":"1"}).stdout)
        self.write("check.sh","exit 1\n")
        for _ in range(2):
            done = self.check()
            self.assertEqual(done.returncode,1,done.stdout+done.stderr)

    def test_pass_is_reported_with_its_commit(self):
        self.write("check.sh","exit 0\n"); self.commit()
        self.assertNotIn("already passed",self.check().stdout)
        first = subprocess.run(["git","rev-parse","HEAD"],cwd=self.root,capture_output=True,text=True).stdout.strip()
        self.write("docs/a.md","more\n"); self.commit()
        self.assertIn("already passed at "+first,self.check().stdout)

    def test_check_key_ignores_only_codex_trace_variables(self):
        self.write("check.sh","exit 0\n")
        self.commit()
        trace = dict.fromkeys(("CODEX_TOOL_CALL_ID","CODEX_SESSION_ID","CODEX_THREAD_ID","STILRA_SESSION"),"first")
        env = dict(trace,RUSTFLAGS="-C opt-level=1",CODEX_CI="1")
        probe = ("import sys; sys.path.insert(0,sys.argv[1]); import reuse; "
                 "print(reuse.fingerprint(['sh','check.sh'],'check') or '')")

        def pass_key(values):
            return subprocess.check_output([sys.executable,"-B","-c",probe,AGENT.parent.parent/"lib"],
                                           cwd=self.root,env=dict(self.env,**values),text=True).strip()

        first = self.check(env=env)
        self.assertEqual(first.returncode,0,first.stderr)
        self.assertNotIn("already passed at",first.stdout)
        key = pass_key(env)
        self.assertRegex(key,r"^[0-9a-f]{64}$")
        changed_trace = dict(env,**dict.fromkeys(trace,"second"))
        self.assertEqual(pass_key(changed_trace),key)
        reused = self.check(env=changed_trace)
        self.assertEqual(reused.returncode,0,reused.stderr)
        self.assertIn("already passed at",reused.stdout)
        for field,value in (("RUSTFLAGS","-C opt-level=2"),("CODEX_CI","0")):
            with self.subTest(field=field):
                different = dict(changed_trace,**{field:value})
                self.assertNotEqual(pass_key(different),key)
                checked = self.check(env=different)
                self.assertEqual(checked.returncode,0,checked.stderr)
                self.assertNotIn("already passed at",checked.stdout)


class NoBindings(Project):
    config = {}

    def test_every_change_is_code(self):
        def check():
            done = subprocess.run([str(AGENT),"run","--format","check","--",*command("test_a")],
                                  cwd=self.root,env=self.env,capture_output=True,text=True,check=True)
            return "already passed" in done.stdout
        self.assertFalse(check())
        self.assertTrue(check())
        self.write("docs/a.md","new\n")
        self.assertFalse(check())
        self.write("src.py","def double(n):\n    # c\n    return n * 2\n")
        self.assertFalse(check())


class EdgeCases(Project):
    config = {
        "never": [command("docs_check")],
        "checks": [
            {"run": command("test_a"), "only": ["src.py", "test_a.py"], "comments": COMMENTS},
        ],
    }

    def test_never_raw_uncommitted_and_assume_unchanged(self):
        def run_check(*args):
            return subprocess.run([str(AGENT), *args], cwd=self.root, env=self.env,
                                  capture_output=True, text=True, check=True).stdout
        # never: True must never reuse.
        self.assertNotIn("already passed", run_check("run", "--format", "check", "--", *command("docs_check")))
        self.assertNotIn("already passed", run_check("run", "--format", "check", "--", *command("docs_check")))
        # --raw must bypass reuse cache.
        self.assertNotIn("already passed", run_check("check", "--", *command("test_a")))
        self.assertIn("already passed", run_check("check", "--", *command("test_a")))
        self.assertNotIn("already passed", run_check("check", "--raw", "--", *command("test_a")))
        # Uncommitted .agent-checks.json must still invalidate when modified.
        self.write(".agent-checks.json", json.dumps({"checks": []}))
        self.assertNotIn("already passed", run_check("check", "--", *command("test_a")))
        self.git("checkout", "--", ".agent-checks.json")
        self.assertIn("already passed", run_check("check", "--", *command("test_a")))
        # --assume-unchanged files must not fool reuse snapshot.
        self.git("update-index", "--assume-unchanged", "src.py")
        self.write("src.py", "def double(n):\n    return n + n\n")
        self.assertNotIn("already passed", run_check("check", "--", *command("test_a")))

    def test_config_cache_hits_invalidates_and_rejects_symlinks(self):
        import sys
        from unittest.mock import patch
        sys.path.insert(0, str(AGENT.parents[1] / "lib"))
        import reuse
        with patch.dict(os.environ, {"XDG_CACHE_HOME": self.env["XDG_CACHE_HOME"]}):
            first = reuse.config(self.root)
            self.assertEqual(first, self.config)
            # Second read at the same HEAD must hit the cache with zero git subprocesses.
            with patch.object(subprocess, "run", side_effect=AssertionError("unexpected subprocess.run")):
                self.assertEqual(reuse.config(self.root), self.config)
            # Advancing HEAD invalidates the cached config immediately.
            updated = {"checks": [{"run": command("test_b"), "only": ["src.py"]}]}
            self.write(".agent-checks.json", json.dumps(updated))
            self.commit()
            self.assertEqual(reuse.config(self.root), updated)
            # Symlinked config cache directory must be ignored without writing through it.
            victim = self.root.parent / "cfg-victim"
            victim.mkdir()
            sym_cache = self.root.parent / "sym-cache"
            (sym_cache / "agent-passes").mkdir(parents=True)
            (sym_cache / "agent-passes/configs").symlink_to(victim)
            with patch.dict(os.environ, {"XDG_CACHE_HOME": str(sym_cache)}):
                self.assertEqual(reuse.config(self.root), updated)
            self.assertEqual(list(victim.iterdir()), [])

    def test_concurrent_checkout_never_poisons_config_cache(self):
        import sys
        from unittest.mock import patch
        sys.path.insert(0, str(AGENT.parents[1] / "lib"))
        import reuse
        # Commit A watches both src.py and extra.py; commit B narrows config to src.py only.
        cfg_a = {"checks": [{"run": command("test_a"), "only": ["src.py", "extra.py"]}]}
        cfg_b = {"checks": [{"run": command("test_a"), "only": ["src.py"]}]}
        self.write("src.py", "x = 1\n")
        self.write("extra.py", "y = 1\n")
        self.write(".agent-checks.json", json.dumps(cfg_a))
        self.commit()
        sha_a = subprocess.check_output(["git", "-C", str(self.root), "rev-parse", "HEAD"], text=True).strip()
        self.git("checkout", "-b", "narrow")
        self.write(".agent-checks.json", json.dumps(cfg_b))
        self.commit()
        with tempfile.TemporaryDirectory() as cache, patch.dict(os.environ, {"XDG_CACHE_HOME": cache}):
            # Simulate concurrent checkout: HEAD is on B while reading config for commit A.
            self.assertEqual(reuse.config(self.root, head=sha_a), cfg_a)
            # Return to commit A and verify A's config was not poisoned by B.
            self.git("checkout", sha_a)
            self.assertEqual(reuse.config(self.root), cfg_a)
            key1 = reuse.fingerprint(command("test_a"), "bound", root=self.root)
            self.assertTrue(key1)
            self.write("extra.py", "y = 2\n")
            key2 = reuse.fingerprint(command("test_a"), "bound", root=self.root)
            self.assertNotEqual(key1, key2)


if __name__=="__main__":
    unittest.main()
