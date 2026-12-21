"""Exercise the installed consumer shim with an isolated cache and no remote."""
import os
from pathlib import Path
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

    def test_graph(self):
        self.src.write_text("import use\n"+self.src.read_text())
        (self.repo/"use.py").write_text("from lib import Cat\ndef test_purr():\n    cat.purr()\ndef main():\n    test_purr()\n")
        (self.repo/"examples.sql").write_text("CREATE TABLE pets (id INTEGER);\n")
        (self.repo/"web.ts").write_text('app.get("/pets", list);\n')
        self.peek("index")
        for op,target,want in [("callers","purr","test_purr"),("callees","main","test_purr"),
                               ("impact","purr","main"),("implementations","Base","Cat"),
                               ("hierarchy","Cat","Base"),("importers","lib","use.py"),
                               ("refs","Cat","lib.py"),("endpoints","pets","app.get"),
                               ("columns","id","INTEGER"),("related","main","test_purr")]:
            self.assertIn(want,self.peek(op,target))
        for op,want in [("deps","lib.py -> use.py"),("cycles","lib.py -> use.py -> lib.py"),
                        ("dead","main"),("importance","1 call sites Cat.purr"),("coupling","in=1"),
                        ("churn","lib.py"),("entries","main")]:
            self.assertIn(want,self.peek(op))
        self.assertIn("purr",self.peek("search","happy animal","--field","doc","--preview"))
        self.assertIn("Cat.purr",self.peek("plan","purr","--lang","python","--limit","1"))
        self.assertIn("low-confidence",self.peek("search","purrx","--fuzzy"))
        self.assertIn("absent",self.peek("search","absentword"))
        packed = self.peek("context","Cat.purr","Cat.purr")
        self.assertEqual(packed.count("return 42"),1)
        self.assertLess(packed.index("return 42"),packed.index("import use"))
        self.assertIn("test_purr",packed)
        self.assertLessEqual(len(self.peek("pack","purr","--budget","75").encode()),75)

    def test_diff(self):
        self.peek("index","--sha",self.sha)
        self.src.rename(self.repo/"new.py")
        self.call("git","add","-A")
        self.call("git","-c","user.name=test","-c","user.email=test@example.com","commit","-qm","rename")
        second = self.call("git","rev-parse","HEAD").strip()
        self.peek("index","--sha",second)
        self.assertIn("lib.py -> new.py",self.peek("diff",self.sha,"--sha",second))
        (self.repo/"new.py").write_text("class Cat:\n    def meow(self):\n        '''happy animal'''\n        return 42\ndef hello(): Cat().meow()\n")
        self.call("git","add","-A")
        self.call("git","-c","user.name=test","-c","user.email=test@example.com","commit","-qm","change")
        third = self.call("git","rev-parse","HEAD").strip()
        self.peek("index","--sha",third)
        result = self.peek("diff",second,"--sha",third,"--source","--callers")
        for word in ("changed","added","removed","rename?","return 42","caller?"):
            self.assertIn(word,result)


if __name__ == "__main__":
    unittest.main()
