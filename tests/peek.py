"""Exercise the installed consumer shim with an isolated cache and no remote."""
import os
import hashlib
import json
import shutil
from pathlib import Path
import subprocess
import tempfile
import unittest
from concurrent.futures import ThreadPoolExecutor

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
                        self.assertEqual(len(cells),5)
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
        for name in ("bin","docs","AGENTS.md.template",".opencode"):
            (harness/name).symlink_to(ROOT/name)
        self.call("sh",ROOT/"install.sh","--opencode")
        (self.repo/".gitignore").write_text(".agent-harness\n.opencode\n.claude\n.agents\nCLAUDE.md\nAGENTS.md\ntarget/\n")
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

    def test_capture(self):
        stub = self.repo.parent/"cargo"
        stub.write_text("""#!/bin/sh
echo "$@" >> "$HOME/invocations"
echo 'running 1 test'
case "$2" in
 slow) sleep 5 ;;
 signal) kill -TERM $$ ;;
 zero) echo 'test result: ok. 0 passed; 0 failed; 0 ignored;' ;;
 skip) echo 'test result: ok. 1 passed; 0 failed; 1 ignored;' ;;
 weird) echo 'done?' ;;
 fail) echo 'thread x panicked at src/lib.rs:22' >&2
       awk 'BEGIN{for(i=0;i<5000;i++) print "noise"}'
       echo 'test result: FAILED. 0 passed; 1 failed; 0 ignored;'
       exit 101 ;;
 *) echo 'warning: example' >&2
    echo 'test result: ok. 1 passed; 0 failed; 0 ignored;' ;;
esac
""")
        stub.chmod(0o755)
        self.env.update(PATH=str(stub.parent)+":"+self.env["PATH"],OPENCODE_SESSION_ID="session1",AGENT_ROLE="runner")
        def capture(name):
            return subprocess.run(["bin/agent","run","--format","cargo-test","--timeout","0.3" if name=="slow" else "5",
                                   "--","cargo","test",name],cwd=self.repo,env=self.env,text=True,capture_output=True)
        with ThreadPoolExecutor(4) as pool:
            results = list(pool.map(capture,["--lib","fail","zero","skip","weird","slow","signal"]))
        self.assertEqual([r.returncode for r in results],[0,101,3,3,3,124,143],results)
        self.assertIn("warnings=1",results[0].stdout)
        self.assertIn("src/lib.rs:22",results[1].stdout)
        self.assertIn("UNKNOWN",results[4].stdout)
        self.assertIn("TIMEOUT",results[5].stdout)
        passed = results[0].stdout.split("log=")[1].split()[0]
        self.call("bin/branch","init","--items","5","--owner","pets","--paths","lib.py","feed pets","cargo test --lib")
        self.call("bin/branch","round","--sha",self.sha,"runner","PASS","cargo test --lib")
        self.assertIn("verified: cargo test --lib",self.peek("log","resume",passed))
        self.src.write_text("changed")
        self.assertNotIn("verified:",self.peek("log","resume",passed))
        self.call("git","restore","lib.py")
        self.call("bin/branch","round","--sha",self.sha,"reviewer","REJECT","bad")
        self.assertIn("open reject",self.peek("log","resume",passed))
        self.peek("log","resume","0"*32,fail=True)
        key = results[1].stdout.split("log=")[1].split()[0]
        self.assertEqual(len(self.peek("log","list").splitlines()),7)
        self.assertIn(":5003 test result: FAILED",self.peek("log","find","FAILED",key))
        self.assertIn("panicked",self.peek("log","read",key,"1-2","5003-5003"))
        self.assertLessEqual(len(self.peek("log","read",key,"1-5000","--budget","80","--json").encode()),80)
        self.env.update(OPENCODE_SESSION_ID="review",AGENT_ROLE="reviewer")
        self.assertIn("absent",self.peek("log","list"))
        self.assertIn("101",self.peek("log","read",key,"--handoff","session1"))
        self.assertNotEqual(capture("--lib").returncode,0)
        self.env["AGENT_ROLE"]="runner"
        self.peek("run","--format","cargo-test","--","sh","-c","true",fail=True)
        self.assertNotEqual(capture("--config=unsafe").returncode,0)
        self.env["XDG_CACHE_HOME"]=str(stub)
        bad = capture("--lib")
        self.assertNotEqual(bad.returncode,0)
        self.assertNotIn("log=",bad.stdout)
        self.assertEqual(len((stub.parent/"invocations").read_text().splitlines()),7)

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
        import re
        cfg = self.repo/".opencode/opencode.jsonc"
        agents = json.loads(re.sub(r"(?m)^\s*//.*","",cfg.read_text()))["agents"]
        for spec in agents.values():
            for name in re.findall(r"\{file:([^}]+)\}",spec["system"]):
                self.assertTrue((cfg.parent/name).is_file(),name)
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
              tool:{hook}, session:{hook}, event:{subscribe:()=>[]},
              permission:{assert:({resources})=>{
                assert.equal(resources[0],"cargo test --lib")
                throw Error("command denied")
              }}
            })
            const check = (tool,command) => hooks["execute.before"]({tool,input:{command}})
            assert.throws(()=>check("shell","true && git grep word | wc"),/bin\\/agent find/)
            assert.throws(()=>check("grep","word"),/bin\\/agent find/)
            const command="bin/agent run --format cargo-test -- cargo test --lib"
            for(const agent of ["reviewer","lead","worker","scout",undefined])
              assert.throws(()=>hooks["execute.before"]({agent,tool:"shell",input:{command}}),/Runner only/)
            assert.throws(()=>hooks["execute.before"]({agent:"runner",tool:"shell",input:{command}}),/command denied/)
            assert.throws(()=>check("shell","true && "+command),/Runner only/)
            check("shell","bin/peek find word")
            check("shell","git diff 1234abcd..abcd1234")
            check("read","AGENTS.md")
            await hooks["execute.after"]({sessionID:"test",tool:"read",status:"completed",result:{content:"archived evidence"}})
            close()
        """)
        logs = self.peek("log","list","--handoff","test","--kind","record")
        self.assertIn("archived evidence",self.peek("log","read",logs.split()[0],"--handoff","test","--kind","record"))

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
