"""Exercise the installed consumer shim with an isolated cache and no remote."""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]


class Consumer(unittest.TestCase):
    def call(self, *args, fail=False):
        run = subprocess.run(args, cwd=self.repo, capture_output=True, text=True, env=self.env)
        self.assertEqual(bool(run.returncode), fail, (args,run.stdout,run.stderr))
        self.assertNotIn("Traceback", run.stderr)
        return run.stdout+run.stderr

    def peek(self,*args,**kw):
        return self.call("bin/peek",*args,**kw)

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.repo = Path(tmp.name)/"project"
        self.repo.mkdir()
        self.env = dict(os.environ, XDG_CACHE_HOME=tmp.name, HOME=tmp.name, GIT_CONFIG_NOSYSTEM="1")
        self.call("git","init","-q")
        harness = self.repo/".agent-harness"
        harness.mkdir()
        for name in ("bin","AGENTS.md.template",".opencode"):
            (harness/name).symlink_to(ROOT/name)
        self.call("sh",ROOT/"install.sh","--opencode")
        (self.repo/".gitignore").write_text(".agent-harness\n.opencode\n.claude\n.agents\nCLAUDE.md\nAGENTS.md\n")
        self.src = self.repo/"lib.py"
        self.src.write_text("class Base: pass\nclass Cat(Base):\n    def purr(self):\n        '''happy animal'''\n        return 42\n")
        (self.repo/"README.md").write_text("# Pet\n## Cat\n😺\n````md\n```\n# Fake\n````\n## Cat\nmore\n")
        self.call("git","add",".")
        self.call("git","-c","user.name=test","-c","user.email=test@example.com","commit","-qm","fixture")
        self.sha = self.call("git","rev-parse","HEAD").strip()

    def test_structure(self):
        self.peek("index")
        toc = self.peek("toc")
        self.assertNotIn("Fake",toc)
        self.assertEqual(toc.count("Pet > Cat"),2)
        self.assertIn("ambiguous",self.peek("get","Cat","--kind","section",fail=True))
        self.assertIn("more",self.peek("get","Pet","--subtree"))
        self.assertNotIn("more",self.peek("get","Pet"))
        self.assertIn("return 42",self.peek("get","Cat.purr"))
        self.assertIn("next",self.peek("symbols","--limit","1"))
        self.assertIn("return 42",self.peek("range","lib.py","5-5"))
        self.peek("range","lib.py","5-5","--hash","wrong",fail=True)
        for span in ("0-1","1-999","bad"):
            self.peek("range","lib.py",span,fail=True)
        for cap in range(32,100,3):
            self.assertLessEqual(len(self.peek("get","Pet","--subtree","--budget",str(cap)).encode()),cap)

    def test_freshness(self):
        self.peek("index")
        self.peek("index","--sha",self.sha)
        self.peek("index","--sha","HEAD",fail=True)
        self.peek("get","Cat.purr","--sha","0"*40,fail=True)
        other = self.repo.parent/"second"
        self.call("git","worktree","add","--detach",other,self.sha)
        (other/".agent-harness").symlink_to(self.repo/".agent-harness")
        self.src.write_text("def dirty(): pass\n")
        self.assertIn("stale",self.peek("get","Cat.purr",fail=True))
        self.peek("refresh","lib.py")
        self.assertIn("42",self.peek("get","Cat.purr","--sha",self.sha))
        self.assertIn("dirty",self.peek("symbols"))
        self.src.rename(self.repo/"new.py")
        self.peek("symbols",fail=True)
        self.assertIn("parsed=0",self.peek("refresh"))
        self.assertIn("new.py",self.peek("symbols"))
        (self.repo/"new.py").unlink()
        self.peek("refresh")
        self.assertNotIn("dirty",self.peek("symbols"))
        self.repo = other
        self.peek("symbols",fail=True)
        self.assertIn("parsed=0",self.peek("index"))
        self.assertIn("purr",self.peek("symbols"))
        self.peek("invalidate")
        self.peek("symbols",fail=True)

    def test_scope(self):
        (self.repo/"bad.py").write_text("def !")
        (self.repo/"link.py").symlink_to(self.src)
        self.peek("index","lib.py")
        self.assertIn("purr",self.peek("symbols","--scope","lib.py"))
        self.peek("index","../",fail=True)
        self.peek("index")
        self.assertIn("parse-error",self.peek("status"))
        self.peek("range","link.py","1-1",fail=True)


if __name__ == "__main__":
    unittest.main()
