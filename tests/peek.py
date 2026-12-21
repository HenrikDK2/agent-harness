"""Exercise the installed consumer shim with an isolated cache and no remote."""
import os
import hashlib
import json
import shutil
from pathlib import Path
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]


class Inventory(unittest.TestCase):
    def test_pinned_names(self):
        for pages,expected in [
            (("code","analysis"),"538a8f226d751ef736990655479f9b800c3202f5f7da3cc1822dfa6f1d76b0cf"),
            (("documents","doc-analysis"),"bbf677b6cc0a176678c01f42319128c8ce5616827fea11864a70286f5ab14f66"),
        ]:
            names = []
            for page in pages:
                for row in (ROOT/f"docs/guides/peek/{page}.md").read_text().splitlines():
                    if row.startswith("| ") and not row.startswith("| Upstream"):
                        cells = row.split("|")[1:-1]
                        self.assertEqual(len(cells),4)
                        self.assertTrue(all(c.strip() for c in cells))
                        names.extend(w for w in cells[0].split() if "_" in w or w=="digest")
            self.assertEqual(hashlib.sha256("\n".join(sorted(names)).encode()).hexdigest(),expected)


class Consumer(unittest.TestCase):
    def call(self, *args, fail=False):
        run = subprocess.run(args, cwd=self.repo, capture_output=True, text=True, env=self.env)
        self.assertEqual(bool(run.returncode), fail, (args,run.stdout,run.stderr))
        self.assertNotIn("Traceback", run.stderr)
        return run.stdout+run.stderr

    def peek(self,*args,**kw):
        return self.call("bin/agent",*args,**kw)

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

    def test_agent(self):
        for args in [("read","lib.py","1-3"),("find","purr","lib.py"),("outline","README.md")]:
            self.assertEqual(self.call("bin/peek",*args),self.peek(*args))
        self.assertNotIn("Fake",self.peek("outline","README.md"))
        self.call("bin/peek","run",fail=True)
        (self.repo/"app.rs").write_text('use crate::abc;\nmod a {\n/// Feed a pet\npub fn feed() { eat(); }\n}\nmod b {\nfn feed() {}\n}\n')
        status = self.peek("index","refresh",".")
        self.assertIn("ambiguous",self.peek("symbol","feed",".","--source",fail=True))
        entries = self.peek("symbol","feed",".","--lang","rust")
        ids = [r.split()[0] for r in entries.splitlines() if "app.rs:" in r]
        self.assertEqual(len(ids),2)
        self.assertIn("eat()",self.peek("symbol",",".join(ids),"."))
        if "ts0.25" in status:
            self.assertIn("syntax",self.peek("callers","eat"))
            self.assertIn("eat()",self.peek("symbol","a.feed",".","--lang","rust","--source"))
        else:
            self.assertIn("incomplete",self.peek("symbol","a.feed",".","--source",fail=True))
        self.assertIn("ambiguous",self.peek("section","Cat","--source",fail=True))
        cats = self.peek("section","Cat")
        first = next(r.split()[0] for r in cats.splitlines() if "Pet > Cat" in r)
        self.assertIn("Pet",self.peek("section",first,"--neighbors"))
        self.assertIn("😺",self.peek("section",first))
        for cap in (32,100,500):
            output = self.peek("context","feed",".","--budget",str(cap),"--json")
            self.assertLessEqual(len(output.encode()),cap)
            self.assertIn("truncated",json.loads(output))
        self.assertIn("ambiguous",self.peek("context","feed",".","--budget","500"))
        self.peek("index","refresh","--file","app.rs")
        self.peek("index","status",".")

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
        self.assertLessEqual(len(self.peek("get","Cat","--budget","32","--oops","X"*200,fail=True).encode()),32)
        for cap in range(32,100,3):
            self.assertLessEqual(len(self.peek("get","Pet","--subtree","--budget",str(cap)).encode()),cap)
        (self.repo/"long.md").write_text("# Long\n"+"padding "*100+"needle answer\n")
        self.peek("refresh","long.md")
        self.assertIn("needle answer",self.peek("search","needle","--preview"))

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
        self.assertIn("purr",self.peek("callees","main","--depth","2"))
        self.assertIn("use.py",self.peek("importers","lib.py"))
        self.assertIn("lib.py",self.peek("hotspots"))
        self.assertIn("lib.py",self.peek("tree","--repo",str(self.repo)))
        self.assertIn("README.md",self.peek("docs"))
        self.assertIn("Pet",self.peek("toc","--nested"))
        self.assertIn("project",self.peek("list"))
        self.assertIn("lib.py:5",self.peek("text","happy animal"))
        self.assertIn("Cat.purr",self.peek("plan","purr","--lang","python","--limit","1"))
        self.assertIn("low-confidence",self.peek("search","purrx","--fuzzy"))
        self.assertIn("absent",self.peek("search","absentword"))
        packed = self.peek("bundle","Cat.purr","Cat.purr")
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

    def test_session(self):
        self.peek("index")
        def q(*args):
            return self.peek(*args,"--session","demo")
        self.assertIn("42",q("get","purr"))
        self.assertIn("unchanged",q("get","purr"))
        self.assertIn("calls=2 suppressed=1",q("stats"))
        self.assertIn("42",q("get","purr","--repeat"))
        self.assertIn("42",self.peek("get","purr","--session","other"))
        q("search","missed")
        q("note","--focus","pets","--fact","returns 42","--next","review","--edit","lib.py")
        snap = q("snapshot")
        for value in ("missed","pets","returns 42","review","lib.py","get purr"):
            self.assertIn(value,snap)
        self.assertIn("42",q("get","purr"))
        self.src.write_text(self.src.read_text().replace("42","43"))
        self.peek("refresh")
        self.assertIn("43",q("get","purr"))
        self.assertNotIn("returns 42",q("snapshot"))
        self.assertIn("project",self.peek("resolve"))

    @unittest.skipUnless(shutil.which("node"),"Node unavailable")
    def test_installed_guard(self):
        self.call("node","--test",".opencode/compact/shell-guard.test.ts")
        # Load the installed plugin entry point with only the host registration API stubbed.
        module = self.repo/"node_modules/@opencode/plugin"
        module.mkdir(parents=True)
        (module/"index.js").write_text("exports.Plugin = {define: x => x};\n")
        self.env["AGENT_HARNESS_NO_SYNC"] = "1"
        self.call("node","--input-type=module","-e","""
            import assert from "node:assert/strict"
            import plugin from "./.opencode/compact/index.ts"
            const hooks = {}
            const hook = (key,handler) => { hooks[key] = handler }
            const close = await plugin.setup({
              tool:{hook}, session:{hook}, event:{subscribe:()=>[]}
            })
            const check = (tool,command) => hooks["execute.before"]({tool,input:{command}})
            assert.throws(()=>check("shell","true && git grep word | wc"),/bin\\/peek find/)
            assert.throws(()=>check("grep","word"),/bin\\/peek find/)
            check("shell","bin/peek find word")
            check("shell","git diff 1234abcd..abcd1234")
            check("read","AGENTS.md")
            close()
        """)

    def test_formats(self):
        examples = {"rst":"Title\n=====\n", "adoc":"= Title\n", "org":"* Title\n",
                    "html":"<h1>Title</h1>", "json":'{\n"Title": true\n}',
                    "ipynb":'{"cells":[\n{"id":"Title","cell_type":"markdown","source":["hi"]}\n]}',
                    "yaml":"paths:\n  /Title:\n    get:\n      tags: [demo]\n"}
        for ext,source in examples.items():
            (self.repo/("doc."+ext)).write_text(source)
        (self.repo/"links.md").write_text("# Links\n[a](README.md#pet)\n[b](absent.md)\n[c](README.md#cat)")
        (self.repo/"AGENTS.md").write_text("duplicate rule "*400)
        (self.repo/"docs/agents").mkdir(parents=True)
        for name in ("a.md","b.md"):
            (self.repo/"docs/agents"/name).write_text("duplicate rule "*400)
        self.peek("index")
        for ext in examples:
            self.assertIn("Title",self.peek("toc","--path","doc."+ext))
        self.assertIn("paths > /Title > get",self.peek("toc","--path","doc.yaml"))
        self.assertIn("links.md:2",self.peek("backlinks","pet"))
        self.assertIn("ambiguous",self.peek("broken"))
        self.assertIn("absent.md",self.peek("broken"))
        self.assertIn("Cat",self.peek("orphans","--path","README.md"))
        self.assertIn("duplicate",self.peek("audit"))


if __name__ == "__main__":
    unittest.main()
