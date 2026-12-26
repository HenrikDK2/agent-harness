"""Exercise the installed consumer shim with an isolated cache and no remote."""
import os
import hashlib
import json
import shutil
import socket
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from concurrent.futures import ThreadPoolExecutor
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]


class Inventory(unittest.TestCase):
    def test_pinned_names(self):
        for pages,expected in [
            (("code","analysis"),"538a8f226d751ef736990655479f9b800c3202f5f7da3cc1822dfa6f1d76b0cf"),
            (("documents","doc-analysis"),"bbf677b6cc0a176678c01f42319128c8ce5616827fea11864a70286f5ab14f66"),
        ]:
            names = []
            for page in pages:
                for row in (ROOT/f"docs/guides/agent/parity/{page}.md").read_text().splitlines():
                    if row.startswith("| ") and not row.startswith("| Upstream"):
                        cells = row.split("|")[1:-1]
                        self.assertEqual(len(cells),5)
                        self.assertTrue(all(c.strip() for c in cells))
                        names.extend(w for w in cells[0].split() if "_" in w or w=="digest")
            self.assertEqual(hashlib.sha256("\n".join(sorted(names)).encode()).hexdigest(),expected)


class ContextWork(unittest.TestCase):
    def setUp(self):
        with patch.object(sys,"path",[str(ROOT/"lib"),*sys.path]):
            from query import context
        self.context = lambda *args: list(context(*args))

    def test_owner_index_work(self):
        # PERF: CTX2 — one owner-key read per declaration in a matched file.
        class Row(dict):
            reads = 0

            def __getitem__(self, key):
                if key=="q":
                    Row.reads += 1
                return super().__getitem__(key)

        path = "callers.py"
        selected = [dict(path="target.py",name="hit",start=1,end=1)]
        idle = ("target.py",[Row(q="idle")], [("", "import", "lib", 1), ("idle", "call", "miss", 2)])
        for size in (32,128):
            rows = [Row(path=path,q=str(i),start=i,end=i) for i in range(1,size+1)]
            edges = [(str(i),"call","pkg::hit",i) for i in range(1,size+1)]
            Row.reads = 0
            result = self.context(None, {path, idle[0]}, [], [idle, (path,rows,edges)], selected)
            self.assertEqual(result,[("target.py",1,1)]*2+[(path,i,i) for i in range(1,size+1)])
            self.assertEqual(Row.reads,size)

    def test_duplicate_owner_containment_and_order(self):
        path = "callers.py"
        selected = [dict(path="target.py",name="hit",start=1,end=1)]
        rows = [dict(path=path,q="duplicate",start=start,end=end)
                for start,end in [(3,7),(1,5),(12,14)]]
        edges = [("duplicate","call","hit",i) for i in (5,1,14,8)]
        other = ("test_other.py",[dict(path="test_other.py",q="duplicate",start=2,end=6)], [edges[0]])
        result = self.context(None,{path,other[0]},[],[(path,rows,edges),other],selected)
        self.assertEqual(result,[("target.py",1,1),("test_other.py",2,6),
                                 (path,3,7),(path,1,5),(path,12,14),(path,8,8)])

    def test_section_body_work(self):
        # PERF: CTX2 — one slice and join per section, not per selected name.
        class Source:
            reads = []
            slices = []
            joins = 0

            def scan(self):
                from contextlib import nullcontext
                return nullcontext(self.source)

            def source(self, path):
                self.reads.append(path)
                return self

            def __getitem__(self, span):
                self.slices.append(span)
                def lines():
                    self.joins += 1
                    yield from ("unrelated body","name1")[span]
                return lines()

        db = Source()
        selected = [dict(path="target.py",name=f"name{i}",start=i+1,end=i+1) for i in range(8)]
        section = dict(path="doc.md",kind="section",start=1,body=1,end=2)
        nested = dict(section,path="target.py",start=2,end=3,body=3)
        self.assertEqual(self.context(db,{},[section,nested],[],selected),
                         [("target.py",i,i) for i in range(1,9)]+[("target.py",2,3)])
        self.assertEqual(db.reads,["doc.md"])
        self.assertEqual(db.slices,[slice(0,1)])
        self.assertEqual(db.joins,1)
        self.assertEqual(self.context(db,{},[section,nested],[],[]),[])
        self.assertEqual(db.reads,["doc.md"])


class Consumer(unittest.TestCase):
    def call(self, *args, fail=False):
        run = subprocess.run(args, cwd=self.repo, capture_output=True, text=True, env=self.env, timeout=120)
        self.assertEqual(bool(run.returncode), fail, (args,run.stdout,run.stderr))
        self.assertNotIn("Traceback", run.stderr)
        return run.stdout+run.stderr

    def agent(self,*args,**kw):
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
        for name in ("bin","docs","AGENTS.md.template",".opencode","skills"):
            (harness/name).symlink_to(ROOT/name)
        self.call("sh",ROOT/"install.sh","--opencode")
        (self.repo/".gitignore").write_text(".agent-harness\n.opencode\n.claude\n.agents\nCLAUDE.md\nAGENTS.md\nt3.json\ntarget/\n")
        self.src = self.repo/"lib.py"
        self.src.write_text("class Base: pass\nclass Cat(Base):\n    def purr(self):\n        '''happy animal'''\n        return 42\n")
        (self.repo/"README.md").write_text("# Pet\n## Cat\n😺\n````md\n```\n# Fake\n````\n## Cat\nmore\n")
        self.call("git","add",".")
        self.call("git","-c","user.name=test","-c","user.email=test@example.com","commit","-qm","fixture")
        self.sha = self.call("git","rev-parse","HEAD").strip()

    def test_agent(self):
        for root in (self.repo, ROOT):
            self.assertFalse(os.path.lexists(root/"bin/peek"))
        for args in [("read","lib.py","1-3"),("find","purr","lib.py"),("outline","README.md")]:
            self.assertEqual(self.call(".agent-harness/bin/agent",*args),self.agent(*args))
        self.assertNotIn("Fake",self.agent("outline","README.md"))
        self.call("bin/agent","run",fail=True)
        (self.repo/"app.rs").write_text('use crate::abc;\nmod a {\n/// Feed a pet\npub fn feed() { eat(); }\n}\nmod b {\nfn feed() {}\n}\n')
        status = self.agent("index","refresh",".")
        ambiguous = self.agent("symbol","feed",".","--source",fail=True)
        self.assertIn("ambiguous:",ambiguous)
        self.assertIn("; pass an ID or --path",ambiguous)
        entries = self.agent("symbol","feed",".","--lang","rust")
        ids = [r.split()[0] for r in entries.splitlines() if "app.rs:" in r]
        self.assertEqual(len(ids),2)
        self.assertIn("eat()",self.agent("symbol",",".join(ids),"."))
        if "ts0.25" in status:
            self.assertIn("syntax",self.agent("graph","callers","eat"))
            self.assertIn("eat()",self.agent("symbol","a.feed",".","--lang","rust","--source"))
        else:
            # A unique match is returned with a warning, never silently and never refused.
            body = self.agent("symbol","a.feed",".","--source")
            self.assertIn("eat()",body)
            self.assertIn("partial coverage",body)
            self.assertIn("partial coverage",self.agent("get","a.feed"))
        self.assertIn("ambiguous",self.agent("section","Cat","--source",fail=True))
        cats = self.agent("section","Cat")
        first = next(r.split()[0] for r in cats.splitlines() if "Pet > Cat" in r)
        self.assertIn("Pet",self.agent("section",first,"--neighbors"))
        self.assertIn("😺",self.agent("section",first))
        for cap in (32,100,500):
            output = self.agent("context","feed",".","--budget",str(cap),"--json")
            self.assertLessEqual(len(output.encode()),cap)
            self.assertIn("truncated",json.loads(output))
        self.assertIn("ambiguous",self.agent("context","feed",".","--budget","500"))
        self.agent("index","refresh","--file","app.rs")
        self.agent("index","status",".")

    def test_open_input_pipe(self):
        # A host may hold a command's input pipe open and never write to it: nothing may wait on it.
        def held(*args, open_ends=os.pipe):
            reader, writer = open_ends()
            try:
                return subprocess.run(("bin/agent",)+args, cwd=self.repo, env=self.env, stdin=reader,
                                      capture_output=True, text=True, timeout=30)
            finally:
                os.close(reader)
                os.close(writer)
        for args in [("read","--as=cat"),("read","--as=head","-n","5"),("read","--as=tail"),("read","--as=nl"),
                     ("read","--as=sed","-n","1,5p"),("find","--as=grep","purr")]:
            self.assertNotEqual(held(*args).returncode, 0, args)
        self.assertEqual(held("find","purr","/dev/stdin").stdout, "")
        self.assertEqual(held("outline","/dev/stdin").stdout, "")
        def sockets():  # Node hosts hand a child a socket, not a pipe.
            a, b = socket.socketpair()
            return a.detach(), b.detach()
        self.assertNotEqual(held("read","--as=cat",open_ends=sockets).returncode, 0)
        if shutil.which("rg"):
            self.assertIn("lib.py", held("find","--as=rg","purr").stdout)
        (self.repo/"test_stdin.py").write_text("import sys, unittest\nclass T(unittest.TestCase):\n"
                                              "    def test(self): self.assertEqual(sys.stdin.read(), '')\n")
        ran = held("run","--","python3","-m","unittest","test_stdin")
        self.assertEqual(ran.returncode, 0, ran.stdout+ran.stderr)
        with self.src.open() as source:
            fed = subprocess.run(["bin/agent","read","--as=cat"], cwd=self.repo, env=self.env, stdin=source,
                                 capture_output=True, text=True, timeout=30, check=True)
        self.assertIn("happy animal", fed.stdout)

    def test_dispatch_cost(self):
        # PERF: CLI1 — count actual tool launches through the consumer shim.
        tools = self.repo.parent
        trace = tools/"trace"
        for name in ("awk","dirname","rm"):
            wrapper = tools/name
            wrapper.write_text(f'#!/bin/sh\necho {name} >> "$HOME/trace"\nPATH="$ORIGINAL_PATH" exec {name} "$@"\n')
            wrapper.chmod(0o755)
        self.env["ORIGINAL_PATH"] = self.env["PATH"]
        self.env["PATH"] = str(tools)+":"+self.env["PATH"]
        script = self.repo/"script"
        script.write_text("#!/bin/sh\n# Heading\nrun() {\n}\n")
        for args,expected,fail in [
            (("find","purr","lib.py"),["awk","rm"],False),
            (("find","missing","lib.py"),["awk","rm"],True),
            (("find","[","lib.py"),["awk","awk","rm"],True),
            (("outline","script"),["awk"],False),
            (("help",),[],False),
            *[((cmd,flag),[],False) for cmd in ("read","find","outline") for flag in ("-h","--help")],
        ]:
            trace.write_text("")
            output = self.agent(*args,fail=fail)
            self.assertEqual(trace.read_text().splitlines(),expected,args)
            if args==("outline","script"):
                self.assertEqual(output,"3: run() {\n")
            elif args[-1] in ("-h","--help"):
                self.assertIn(f"bin/agent {args[0]} ",output)
                self.assertIn("Example:",output)
        # Arms of a top-level case are a script's subcommands. Nested ones are not.
        script.write_text("#!/bin/sh\ncase $1 in\n    go | run)\n        case $2 in\n            deep) ;;\n        esac\n"
                          "        ;;\n    *) echo no ;;\nesac\nlast() {\n}\n")
        self.assertEqual(self.agent("outline","script"),"3:     go | run)\n10: last() {\n")
        script.write_text("# Heading\n#!/bin/sh\n")
        self.assertEqual(self.agent("outline","script"),"1: # Heading\n")

    def test_class_members(self):
        # An outline names methods, so nobody searches the same file again for "def".
        (self.repo/"kit.py").write_text('class Kit:\n    """Text."""\n'+"".join(
            f"    def step{i}(self, value: int) -> int:\n        def inner(): pass\n"+f"        value += {i}\n"*30+"        return value\n"
            for i in range(4))+"def top(): pass\n")
        (self.repo/"kit.rs").write_text("impl<T> S {\n    pub(crate) async fn go(&self) {\n        fn nested() {}\n    }\n}\nfn free() {}\n")
        (self.repo/"kit.ts").write_text("export abstract class A<T> {\n  private m = new Map()\n  static async add(x: T): Promise<void> {\n    if (x) {\n    }\n  }\n  get size() {\n  }\n}\nfunction f() {}\n")
        self.assertEqual(self.agent("outline","kit.py"),"1: class Kit:\n    3 step0, 36 step1, 69 step2, 102 step3\n135: def top(): pass\n")
        self.assertEqual(self.agent("outline","kit.rs"),"1: impl<T> S {\n    2 go\n6: fn free() {}\n")
        self.assertEqual(self.agent("outline","kit.ts"),"1: export abstract class A<T> {\n    3 add, 7 size\n10: function f() {}\n")
        # A class too long for one page comes as its members, a short one or a method in full.
        self.agent("index","refresh",".")
        out = self.agent("get","Kit","--budget","1600")
        self.assertIn("36-68: def step1(self, value: int) -> int",out)
        self.assertNotIn("value += 1",out)
        self.assertIn("all: bin/agent analyze range kit.py 1-134",out)
        self.assertIn("value += 1",self.agent("get","Kit","--budget","8000"))
        (self.repo/"wide.py").write_text("class Wide:\n"+"".join(
            f"    def part{i}(self, first_argument: int, second_argument: int) -> None:\n        pass\n" for i in range(60)))
        self.agent("index","refresh",".")
        self.assertIn("2 part0, 4 part1, 6 part2",self.agent("get","Wide","--budget","2500"))
        self.assertIn("value += 1",self.agent("get","Kit.step1"))
        # Code wins over a heading of the same name.
        (self.repo/"kit.md").write_text("# Kit\nAbout it.\n")
        self.agent("index","refresh",".")
        self.assertIn("class Kit",self.agent("get","Kit"))
        self.assertIn("About it.",self.agent("section","Kit",".","--source"))

    def test_callers_name_other_uses(self):
        (self.repo/"mark.py").write_text("def marked(f):\n    return f\n@marked\ndef one(): pass\ndef lone(): pass\n")
        self.agent("index","refresh",".")
        out = self.agent("graph","callers","marked")
        self.assertIn("no direct call; 1 lines name it\nmark.py:3 @marked",out)
        self.assertNotIn("absent",out)
        self.assertIn("absent",self.agent("graph","callers","lone"))

    def test_plain_words(self):
        (self.repo/"words.py").write_text(
            'def context_of(value):\n    """Return the context."""\n'
            'def strip_escapes(value):\n    """Remove the codes."""\n'
            'def do_dictsort(value):\n    pass\n'
            'def unrelated(value):\n    """The value in the text, and the escape of a string."""\n')
        self.agent("index","refresh",".")
        def first(query):
            return next(line for line in self.agent("symbol",query,"words.py").splitlines() if "words.py:" in line)
        self.assertIn("strip_escapes",first("escaping in the text"))
        self.assertIn("do_dictsort",first("sort a mapping"))

    def test_find(self):
        for i in range(30):
            (self.repo/f"f{i:02}.txt").write_text("".join(f"hit {i} {n}\n" for n in range(3)))
        wide = "é"*60_000+"needle"+"é"*60_000
        (self.repo/"wide.js").write_text(wide+"\nneedle here\n")
        (self.repo/"a:7:b.txt").write_text("needle colon\n")
        out = self.agent("find","needle",".")
        self.assertEqual(len({self.agent("find","needle",".") for _ in range(10)}),1)
        rows = out.splitlines()
        self.assertEqual(rows[:2],["@ ./a:7:b.txt","1:needle colon"])
        self.assertIn("needle",rows[3])
        self.assertIn(f"[line of {len(wide.encode())} bytes]",rows[3])
        self.assertEqual(rows[4],"2:needle here")
        self.assertLess(len(out.encode()),1300)
        self.assertNotIn("\ufffd",out)
        # A single file uses the same header and still shows a match deep in a line.
        out = self.agent("find","needle","wide.js")
        self.assertTrue(out.startswith("@ wide.js\n1:..."))
        match = out.splitlines()[1]
        self.assertIn("needle",match)
        self.assertLessEqual(len(match.split(" [line of")[0].encode()),308)
        self.assertEqual(self.agent("find","purr","lib.py"),"@ lib.py\n3:    def purr(self):\n")
        # A small result is complete. A capped one still names every file and counts the rest.
        self.assertEqual(self.agent("find","hit","f00.txt","f01.txt").splitlines(),
                         ["@ f00.txt",*(f"{n+1}:hit 0 {n}" for n in range(3)),
                          "@ f01.txt",*(f"{n+1}:hit 1 {n}" for n in range(3))])
        # Overlapping paths list each file once.
        (self.repo/"sub").mkdir()
        (self.repo/"sub"/"n.txt").write_text("nested\nnested\n")
        self.assertEqual(self.agent("find","nested","sub","."),"@ sub/n.txt\n1:nested\n2:nested\n")
        self.assertEqual(self.agent("find","nested",".","sub","-l"),"2 ./sub/n.txt\n")
        (self.repo/"many.txt").write_text("hit\n"*500)
        out = self.agent("find","hit",".")
        self.assertEqual(out.count("@ "),31)
        self.assertIn("+490 more",out)
        self.assertIn("matches, 31 of 31 files",out)
        self.assertLessEqual(len(out.encode()),8000)
        self.assertIn("capped at 100 matches; 100 of 500 shown",self.agent("find","hit","many.txt"))
        for i in range(300):
            (self.repo/f"{'d'*60}{i:03}.txt").write_text("spread\n")
        out = self.agent("find","spread")
        self.assertLessEqual(len(out.encode()),8000)
        self.assertIn("of 300 matches",out)
        # Hidden project folders are searched. Nothing found is said, not left silent.
        (self.repo/".github").mkdir()
        (self.repo/".github/ci.yml").write_text("hidden-term\n")
        (self.repo/".agent-harness/own.txt").write_text("hidden-term\n")
        self.assertEqual(self.agent("find","hidden-term"),"@ ./.github/ci.yml\n1:hidden-term\n")
        self.assertIn("own.txt",self.agent("find","hidden-term",".agent-harness/own.txt","lib.py"))
        self.assertIn("no matches; files Git ignores",self.agent("find","no-such-term",fail=True))
        self.assertEqual(self.agent("find","no-such-term","lib.py",fail=True),"agent: no matches\n")

    def without(self, *missing):
        """A PATH with the usual tools except those named."""
        tools = Path(tempfile.mkdtemp(dir=self.repo.parent))
        for name in ("awk","cat","env","git","grep","head","ls","mktemp","python3","rm","sed","sh","tr","wc","rg"):
            found = shutil.which(name,path="/usr/bin:/bin") or shutil.which(name)
            if name not in missing and found:
                (tools/name).symlink_to(found)
        return str(tools)

    def test_find_loses_nothing(self):
        for name,body in (("a.rs",b"wyvern rs\n"),("b.ts",b"wyvern ts\n"),("it's.c",b"wyvern c\n"),("c.md",b"wyvern md\n")):
            (self.repo/name).write_bytes(body)
        path = self.env["PATH"]
        for tools in (path,self.without("rg")):
            self.env["PATH"] = tools
            # Every -g counts, also as a bare operand.
            self.assertEqual(sorted(self.agent("find","wyvern","-g","*.rs","--include=*.ts","-g","it's*").splitlines()),
                             sorted(["@ ./a.rs","1:wyvern rs","@ ./b.ts","1:wyvern ts","@ ./it's.c","1:wyvern c"]))
            self.assertEqual(sorted(self.agent("find","wyvern","*.md","*.rs","-l").splitlines()),["1 ./a.rs","1 ./c.md"])
            # A name that looks like a row, or holds a newline, stays one name.
            for name in ("7:1:odd","x:5:y","two\nlines"):
                (self.repo/"odd").mkdir(exist_ok=True)
                (self.repo/"odd"/name).write_text("oddity\n")
                self.assertEqual(self.agent("find","oddity","odd"),f"@ odd/{name}\n1:oddity\n")
                self.assertEqual(self.agent("find","oddity",f"odd/{name}"),f"@ odd/{name}\n1:oddity\n")
                (self.repo/"odd"/name).unlink()
        self.env["PATH"] = path
        # The user's own rg settings do not hide matches.
        (self.repo/"rgrc").write_text("--max-count=0\n")
        self.env["RIPGREP_CONFIG_PATH"] = str(self.repo/"rgrc")
        self.assertIn("1:wyvern rs",self.agent("find","wyvern","a.rs","b.ts"))
        self.assertIn("1:wyvern rs",self.agent("find","wyvern","a.rs"))
        # A match behind a NUL byte is named, alone or next to others.
        (self.repo/"nul.py").write_bytes(b"x\0\nzebra\n")
        (self.repo/"late.py").write_bytes(b"zebra\n"+b"y"*70_000+b"\0\nzebra\n")
        note = "... [binary files also match, not shown: ./late.py, ./nul.py]\n"
        self.assertEqual(self.agent("find","zebra"),"@ ./late.py\n1:zebra\n"+note)
        self.assertEqual(self.agent("find","zebra","-C","1","-g","nul*"),note.replace("./late.py, ",""))
        self.assertEqual(self.agent("find","zebra","nul.py"),"... [binary files also match, not shown: nul.py]\n")

    def test_find_patterns_and_priorities(self):
        (self.repo/"-sample").write_text("it's a match\nother match\nno\n")
        (self.repo/"it's long").write_text("é"*350+"it's a match"+"é"*350+"\n"+"λ"*350+"other match\n")
        path = self.env["PATH"]
        for tools in (path,self.without("rg")):
            self.env["PATH"] = tools
            expected = "@ -sample\n1:it's a match\n2:other match\n"
            self.assertEqual(self.agent("find","-e","it's","-e","^other","--","-sample"),expected)
            self.assertEqual(self.agent("find","it's","-e","^other","--","-sample"),expected)
            wide = self.agent("find","-F","-e","it's","-e","other","it's long")
            self.assertIn("it's a match",wide)
            self.assertIn("other match",wide)
            self.assertNotIn("\ufffd",wide)
            self.assertLess(len(wide.encode()),720)
            for args in (("-e",),("-e","", "-sample")):
                self.assertIn("non-empty pattern",self.agent("find",*args,fail=True))
            self.assertIn("unsupported option",self.agent("find","other","--unknown","--","-sample",fail=True))
        self.env["PATH"] = path
        low = ("Cargo.lock","package-lock.json","pnpm-lock.yaml","yarn.lock","flake.lock",
               "poetry.lock","uv.lock","Gemfile.lock","composer.lock","a.min.js","b.min.css","c.map")
        for name in low:
            (self.repo/name).write_text("rankhit\n")
        (self.repo/"z.txt").write_text("rankhit\n")
        expected = [f"@ ./{name}" for name in (*low,"z.txt")]+["1:rankhit"]*(len(low)+1)
        self.assertEqual(sorted(self.agent("find","rankhit").splitlines()),sorted(expected))
        for name in low:
            (self.repo/name).write_text("rankhit\n"*25)
        (self.repo/"z.txt").write_text("rankhit\n"*92)
        out = self.agent("find","rankhit")
        self.assertTrue(out.startswith("@ ./z.txt\n"))
        self.assertIn("92:rankhit",out)
        self.assertIn("@ ./Cargo.lock",out)
        self.assertLessEqual(len(out.encode()),8000)
        self.assertTrue(self.agent("find","rankhit","-C","1").startswith("@ ./z.txt\n"))
        self.assertIn("92 ./z.txt",self.agent("find","rankhit","-l","-C","1"))
        (self.repo/"z.txt").unlink()
        self.assertIn("@ ./Cargo.lock",self.agent("find","rankhit"))
        (self.repo/"Cargo.lock").write_text("rankhit\n"*21000)
        (self.repo/"z.txt").write_text("rankhit\n")
        self.assertTrue(self.agent("find","rankhit").startswith("@ ./z.txt\n1:rankhit\n"))

    def test_direct_option_separator_and_read_diagnostic(self):
        (self.repo/"-h").write_text("# Literal\nbody\n")
        self.assertEqual(self.agent("read","--","-h"),"1: # Literal\n2: body\n")
        self.assertEqual(self.agent("outline","--","-h"),"1: # Literal\n")
        self.assertIn("@ -h\n1: # Literal\n",self.agent("read","--","-h","README.md"))
        out = subprocess.run(["bin/agent","read","--bad"],cwd=self.repo,env=self.env,capture_output=True,text=True)
        self.assertEqual((out.returncode,out.stdout,out.stderr),(2,"",
                         "agent: unsupported option: --bad; usage: bin/agent read FILE [A-B] | read FILE:A-B OTHER:C-D\n"))
        (self.repo/"--bad").write_text("existing\n")
        self.assertEqual(self.agent("read","--bad"),"1: existing\n")

    def test_index_survives_odd_files(self):
        # One damaged file or odd name is reported; it never stops the other files.
        import io
        import zipfile
        packed = io.BytesIO()
        with zipfile.ZipFile(packed,"w",zipfile.ZIP_DEFLATED) as archive:
            archive.writestr("word/document.xml",'<w:p xmlns:w="u">'+"hello "*500+"</w:p>")
        broken = bytearray(packed.getvalue())
        for i in range(60,90):
            broken[i] ^= 0x5a
        for name,body in {"bad.docx":bytes(broken), "deep.py":b"x="+b"-"*20_000+b"1\n", "latin.py":b"def l(): return '\xe6'\n",
                          "bom.py":b"\xef\xbb\xbfdef marked(): pass\n", "escape.py":b'def s():\n    "\\ud800 doc"\n',
                          "key.json":b'{"\\ud800":1}', "two\nlines.py":b"def nl(): pass\n"}.items():
            (self.repo/name).write_bytes(body)
        try:
            with open(os.fsencode(self.repo)+b"/\xff\xfe.py","wb") as file:
                file.write(b"def odd(): pass\n")
        except OSError:
            pass    # this file system takes UTF-8 names only
        self.call("git","add",".")
        self.call("git","-c","user.name=test","-c","user.email=test@example.com","commit","-qm","odd")
        sha = self.call("git","rev-parse","HEAD").strip()
        for pin in ([],["--sha",sha]):
            self.agent("index","refresh",".",*pin)
            status = self.agent("index","status",".","--budget","8000",*pin)
            self.assertRegex(status,r"deep\.py \w+ parse-error")
            self.assertRegex(status,r"bad\.docx \w+ unsupported")
            if os.path.exists(os.fsencode(self.repo)+b"/\xff\xfe.py"):
                self.assertIn("\\xff\\xfe.py - name is not UTF-8",status)
            self.assertIn("bom.py:1",self.agent("get","marked",*pin))
            self.assertIn("doc",self.agent("get","s",*pin))
            for query in (["analyze","complexity"],["analyze","ast","Call"],["analyze","hotspots"],["analyze","churn"],["text","def"],["analyze","symbols"],["analyze","toc"],["analyze","coverage"],["analyze","overview"]):
                self.agent(*query,*pin)
        self.assertIn("latin.py: skipped, not UTF-8",self.agent("analyze","complexity","--limit","100"))
        self.assertIn("bom.py:1 marked complexity=1",self.agent("analyze","complexity","--limit","100"))

    def test_index_repairs_itself(self):
        # The index holds nothing the source files cannot replace, so damage costs a rebuild and not a dead end.
        import sqlite3
        index = Path(self.env["XDG_CACHE_HOME"])/"agent-peek/index.sqlite"
        def edit(sql):
            with sqlite3.connect(index) as db:
                db.execute(sql)
            db.close()
        self.agent("index","refresh",".")
        self.agent("session","note","--session","s","--fact","kept")
        for damage in ("DELETE FROM cache", "UPDATE cache SET payload='{bad'", "UPDATE cache SET payload='[]'",
                       "UPDATE manifests SET files='{bad'", "UPDATE manifests SET files='[1]'", "UPDATE manifests SET files='{\"a\":1}'"):
            for command in (["symbol","purr","."],["get","purr"],["text","purr"],["index","refresh","."]):
                edit(damage)
                self.agent(*command)
                self.assertIn("def purr",self.agent("get","purr"),(damage,command))
        self.assertIn("kept",self.agent("session","snapshot","--session","s"))
        for body in (b"junk"*2000, index.read_bytes()[:5000], index.read_bytes()[:4096]+b"\xff"*20_000):
            index.write_bytes(body)
            self.assertIn("def purr",self.agent("get","purr"))
            self.assertEqual(index.with_suffix(".damaged").read_bytes(),body)
        index.write_bytes(b"junk"*2000)
        with ThreadPoolExecutor(6) as pool:
            for out in pool.map(lambda _: self.agent("get","purr"),range(6)):
                self.assertIn("def purr",out)
        # A relative cache path would put private files in the checkout.
        self.env["XDG_CACHE_HOME"] = "private"
        self.agent("symbol","purr",".")
        self.agent("log","list")
        self.assertFalse((self.repo/"private").exists())
        self.assertTrue((Path(self.env["HOME"])/".cache/agent-peek/index.sqlite").exists())

    def test_range_operands(self):
        self.assertIn("@ lib.py:5\n        return 42\n",self.agent("analyze","range","./lib.py","5-"))
        self.assertIn("@ lib.py:2\nclass Cat(Base):\n",self.agent("analyze","range","lib.py","2"))
        self.assertIn("invalid range 1-9: lib.py has 5 lines",self.agent("analyze","range","lib.py","1-9",fail=True))
        self.assertIn("not indexed: gone.py",self.agent("analyze","range","gone.py","1-9",fail=True))
        for args in ((),("lib.py",),("lib.py","x"),("lib.py","1-2-3")):
            self.assertIn("range PATH START-END",self.agent("analyze","range",*args,fail=True))

    def test_read_edges(self):
        text = "x\n"+"é"*9_000+"end\nlast\n"
        (self.repo/"wide.txt").write_text(text)
        got, args = "", ["wide.txt","2-"]
        for _ in range(5):
            out = self.agent("read",*args)
            self.assertLessEqual(len(out.encode()),8000)
            body,_,rest = out.partition("\n... [truncated")
            got += body.partition(": ")[2]
            if not rest:
                break
            args = ["wide.txt",*rest.split("pass ")[1].split(" to continue")[0].split()]
        self.assertEqual(got,"é"*9_000+"end\n3: last\n")
        (self.repo/"rows.txt").write_text("y"*99+"\n"+("z"*99+"\n")*200)
        self.assertRegex(self.agent("read","rows.txt","1-150"),r"pass 7\d-150 to continue")
        # A line cap is always said, with or without an end.
        (self.repo/"long.txt").write_text("".join(f"{i}\n" for i in range(1,402)))
        for args in ((),("1-",),("1",),("1-401",)):
            self.assertTrue(self.agent("read","long.txt",*args).endswith("400: 400\n... [truncated: capped at 400 lines; pass 401 as next start]\n"),args)
        for args in (("2-",),("1-400",),("401-",)):
            self.assertNotIn("truncated",self.agent("read","long.txt",*args),args)
        (self.repo/"blob").write_bytes(b"\x7fELF\x00\x01"*10)
        self.assertIn("binary file, 60 bytes",self.agent("read","blob",fail=True))
        self.agent("read","wide.txt","1-1","--column","0",fail=True)
        before = sorted(p.name for p in self.repo.iterdir())
        self.assertIn("no outline",self.agent("outline","wide.txt"))
        self.assertIn("longest has 18003 bytes",self.agent("outline","wide.txt"))
        self.assertEqual(sorted(p.name for p in self.repo.iterdir()),before)
        # Several files share one cap, and a bad operand does not hide the rest.
        out = self.agent("read","lib.py:3-4","missing.py:1-2","README.md:1",fail=True)
        self.assertEqual(out,"@ lib.py\n3:     def purr(self):\n4:         '''happy animal'''\n"
                             "agent: not a readable file: missing.py:1-2\n@ README.md\n1: # Pet\n")
        self.assertEqual(self.agent("read","lib.py:1-1","README.md:2-2"),
                         "@ lib.py\n1: class Base: pass\n@ README.md\n2: ## Cat\n")
        out = self.agent("read","rows.txt","lib.py:1-2")
        self.assertLessEqual(len(out.encode()),8000)
        self.assertRegex(out,r"next: read rows\.txt:\d+- lib\.py:1-2\]")
        self.assertIn("binary data",self.agent("read","blob","lib.py",fail=True))
        # Directories, FIFOs and missing files are named in place; nothing waits and nothing is lost.
        os.mkfifo(self.repo/"pipe")
        (self.repo/"folder").mkdir()
        for operand,cause in (("folder","directory, not a file"),("pipe","not a regular file"),("gone.py","not a readable file")):
            for spec in (operand,operand+":1-2"):
                self.assertEqual(self.agent("read","README.md:1",spec,"lib.py:1",fail=True),
                                 f"@ README.md\n1: # Pet\nagent: {cause}: {spec}\n@ lib.py\n1: class Base: pass\n")
            self.assertIn("1: # Pet",self.agent("read","README.md",operand,fail=True))
        self.assertEqual(self.agent("find","x","pipe",fail=True),"agent: not a regular file: pipe\n")
        (self.repo/"pipe").unlink()
        (self.repo/"a:12").write_text("absolute\n")
        self.assertIn("1: absolute",self.agent("read",str(self.repo/"a:12"),"lib.py"))
        self.assertIn("invalid range",self.agent("read","lib.py:3-1","lib.py:1-1",fail=True))
        (self.repo/"odd:12").write_text("literal\n")
        self.assertIn("1: literal",self.agent("read","odd:12"))

    def test_typescript_ranges(self):
        source = """export const limit = 5
export const should = (
  tokens: {read: number},
  name = 'a)b',
): boolean =>
  tokens.read > limit

export type Result =
  | { blocked: false }
  | { blocked: true; reason: string }
export function wide(
  first: string,
  options: {deep: boolean} = {deep: true},
) {
  return first
}
const list = [
  1,
]
"""
        (self.repo/"a.ts").write_text(source)
        self.agent("index","refresh",".")
        for name,start,end in (("limit",1,1),("should",2,6),("Result",8,10),("wide",11,16),("list",17,19)):
            self.assertIn("\n".join([f"@ a.ts:{start}",*source.splitlines()[start-1:end]])+"\n",
                          self.agent("get",name)+"\n",name)
        out = self.agent("get","wide","--budget","185")
        self.assertRegex(out,r"next: bin/agent analyze range a\.ts \d+-16\n… truncated\n$")
        self.assertIn("return first",self.agent(*out.split("next: bin/agent ")[1].split("\n")[0].split()))

    def test_around(self):
        body = "".join(f"    total += {i}\n" for i in range(400))
        files = {
            "core.py":"def fetch(k):\n    return k+42\n\ndef big(total):\n"+body+"    return fetch(total)\n",
            "a_note.py":"# fetch is only mentioned here\n",
            "use.py":"from core import fetch\n\ndef load():\n    return fetch(1)  # prefetch\n",
            "tests/test_core.py":"from core import fetch\n\ndef test_fetch():\n    assert fetch(0)==42\n",
            "many.py":"from core import big\n"+"big(1)\n"*30,
            "guide.md":"# Fetch\nCall fetch.\n",
        }
        (self.repo/"tests").mkdir(exist_ok=True)
        for name,text in files.items():
            (self.repo/name).write_text(text)
        self.agent("index","refresh",".")
        out = self.agent("around","fetch")
        self.assertIn("name-based",out)
        self.assertIn("@ core.py:1\ndef fetch(k):\n    return k+42\nuses of fetch: 6 lines, 2 in tests\noutside code: guide.md:2\n",out)
        self.assertIn("in load: return fetch(1)  # prefetch",out)
        order = [out.index("@ "+p+"\n") for p in ("core.py","use.py","a_note.py","tests/test_core.py")]
        self.assertEqual(order,sorted(order))
        self.assertNotIn("Call fetch",out)
        # Few uses come with the code around them, so nobody has to read each caller next.
        self.assertIn("    return fetch(total)\n@ use.py:3\ndef load():\n    return fetch(1)  # prefetch\n",out)
        self.assertIn("@ tests/test_core.py:3\ndef test_fetch():\n    assert fetch(0)==42\n",out)
        around = out.split("code around these uses:\n")[1]
        self.assertFalse("import" in around or "only mentioned" in around)
        # A long function shows the lines near the use; the rest stays one read away.
        self.assertIn("    total += 399\n    return fetch(total)\n",around)
        self.assertNotIn("total += 380\n",around)
        # A budget, a page, several names or many uses keep the plain list.
        for args in (("fetch","--budget","4000"),("fetch","--offset","1"),("fetch","load"),("big",)):
            self.assertNotIn("code around",self.agent("around",*args))
        # Whole pieces only, never past what the host shows, and it says where it stopped.
        filler = "".join(f"    x{i} = '{'y'*50}'\n" for i in range(30))
        (self.repo/"wide.py").write_text("from core import (\n    fetch,\n)\n"+"".join(f"def w{n}():\n{filler}    fetch({n})\n\n" for n in range(5)))
        out = self.agent("around","fetch","--path",".")
        self.assertRegex(out,r"code around the first \d+ uses:\n")
        self.assertTrue(len(out.encode())<8000 and "truncated" not in out)
        self.assertEqual(out.count("x0 = "),out.count("x29 = "))
        self.assertNotIn("\n    fetch,\n)",out)
        (self.repo/"wide.py").unlink()
        # One call settles where a name occurs: it says what was searched and what was not.
        (self.repo/"photo.bin").write_bytes(b"\0fetch")
        self.assertIn("outside code: guide.md:2; not searched (binary, too large or unreadable): photo.bin\n",self.agent("around","fetch"))
        (self.repo/"photo.bin").unlink()
        self.assertRegex(self.agent("around","big"),r"\noutside code: no match in \d+ other text files\n")
        self.assertIn("outside code in core.py: no match in 0 other text files",self.agent("around","fetch","--path","core.py"))
        # A file the parser cannot follow is still searched, so it needs no coverage warning.
        (self.repo/"odd.py").write_text("def broken(:\n    fetch(\n")
        out = self.agent("around","fetch")
        self.assertTrue("odd.py" in out and "fetch(" in out)
        self.assertFalse("incomplete" in out or "partial coverage" in out)
        self.assertIn("partial coverage",self.agent("get","fetch"))
        (self.repo/"odd.py").unlink()
        # A long definition leaves room for its uses and names the rest of itself.
        out = self.agent("around","big")
        self.assertRegex(out,r"next: bin/agent analyze range core\.py \d+-405\nuses of big: 31 lines\noutside code: ")
        # The rest fits, so it needs no second call.
        self.assertEqual((out.count(": big(1)"),"more:" in out),(30,False))
        # An explicit limit is exact, and the hint continues the same order without the definition.
        out = self.agent("around","big","--limit","20","--scope",".")
        self.assertIn("+11 more: bin/agent around big --offset 20",out)
        rest = self.agent("around","big","--limit","20","--offset","20")
        self.assertNotIn("def big",rest)
        rows = [line for text in (out,rest) for line in text.split("\n") if line.endswith(": big(1)")]
        self.assertEqual(rows,[f"{i}: big(1)" for i in range(2,32)])
        # Uses that do not fit are left for the next page, never cut silently.
        (self.repo/"wide.py").write_text("from core import big\n"+f"big({'9'*150})\n"*38)
        out = self.agent("around","big","--path","wide.py",fail=True)
        self.assertIn("absent: big",out)
        (self.repo/"many.py").write_text("from core import big\n"+f"big({'9'*150})\n"*30)
        (self.repo/"wide.py").unlink()
        out = self.agent("around","big")
        self.assertNotIn("truncated",out)
        shown = out.count("big(999")+1  # and the import
        self.assertTrue(5<shown<20)
        self.assertTrue(out.endswith(f"+{31-shown} more: bin/agent around big --offset {shown}\n"))
        (self.repo/"many.py").write_text(files["many.py"])
        out = self.agent("around","big","--limit","20")
        self.assertNotIn("truncated",out)
        rest = out.split("next: bin/agent ")[1].split("\n")[0].split()
        self.assertIn("return fetch(total)",self.agent(*rest,"--budget","8000"))
        both = self.agent("around","fetch","big")
        self.assertTrue("uses of fetch" in both and "uses of big" in both)
        self.assertIn("absent: nowhere",self.agent("around","nowhere",fail=True))

    def test_data(self):
        import sqlite3
        def data(*args,fail=False):
            return self.agent("data",*args,fail=fail)
        (self.repo/"a.csv").write_text('id,name,price,2024,zip,name\n1,"Ann, B",1.5,2024-01-02,00123,x\n'
                                       '2,,3,2024-02-01,99999,y\n3,Cid,,2024-03-01,00007,x\n4,short\n')
        out = data("a.csv")
        for fact in ("4 rows, 6 columns","1 rows have the wrong number of fields; first is data row 4",
                     "id int distinct=4 values=1, 2, 3, 4","price float null=2","2024 date null=1",
                     "values=00007, 00123, 99999","name_2 text"):
            self.assertIn(fact,out)
        self.assertIn("Ann, B\t1.5\t00123\nNULL\t3.0\t99999\n",data("a.csv","--sql","SELECT name,price,zip FROM data"))
        (self.repo/"b.jsonl").write_text('{"a":1,"b":{"c":2}}\n{"a":null,"d":"x\\ty"}\nbad\n')
        out = data("b.jsonl")
        self.assertTrue("2 rows, 3 columns" in out and "first is line 3" in out and "b json null=1" in out)
        self.assertIn("2\tNULL\nNULL\tx\\ty\n",data("b.jsonl","--sql","SELECT json_extract(b,'$.c'),d FROM data"))
        (self.repo/"bare.csv").write_text("1,2\n3,4\n")
        self.assertIn("2 rows, 2 columns",data("bare.csv"))
        (self.repo/"wide.csv").write_text("n,text\n"+"".join(f"{i},{'z'*900}\n" for i in range(3000)))
        self.assertIn("n int distinct=1000+ range=0 … 2999",data("wide.csv"))
        out = data("wide.csv","--sql","SELECT * FROM data","--limit","3")
        self.assertTrue("[900 characters]" in out and "more rows" in out and len(out.encode())<1000)
        base = self.repo/"db"
        base.mkdir()
        file = base/"c.db"
        with sqlite3.connect(file) as db:
            db.execute("PRAGMA journal_mode=WAL")
            db.execute("CREATE TABLE t(id INTEGER PRIMARY KEY, v TEXT NOT NULL)")
            db.executemany("INSERT INTO t(v) VALUES (?)",[("a",),("b",)])
            db.execute("CREATE VIEW alpha AS SELECT id FROM t")
        db.close()
        before = {p.name:p.read_bytes() for p in base.iterdir()}
        self.assertIn("table t: 2 rows\n  id INTEGER key\n  v TEXT not null",data("db/c.db"))
        self.assertIn("b\t1\n",data("db/c.db","--sql","SELECT v,count(*) FROM t GROUP BY 1 ORDER BY 1 DESC"))
        self.assertIn("no such table: missing; available tables: alpha, t",
                      data("db/c.db","--sql","SELECT * FROM missing",fail=True))
        self.assertIn("no such table: absent; available tables: data",
                      data("a.csv","--sql","SELECT * FROM absent",fail=True))
        self.assertIn('pass SQL with --sql: bin/agent data FILE --sql "SELECT ..."',
                      data("a.csv","SELECT * FROM data",fail=True))
        for sql in ("DELETE FROM t","ATTACH 'db/x.db' AS x","PRAGMA user_version=3","SELECT 1; SELECT 2",
                    "CREATE TEMP TABLE z(a)","SELECT load_extension('x')","VACUUM INTO 'db/z.db'"):
            self.assertRegex(data("db/c.db","--sql",sql,fail=True),r"^agent: .+\n$",sql)
        self.assertEqual(before,{p.name:p.read_bytes() for p in base.iterdir()})
        self.assertIn("file not found",data("none.csv",fail=True))
        self.assertIn("use read",data("README.md",fail=True))

    def test_data_odd_input(self):
        import sqlite3
        def data(name, body, *args, fail=False):
            (self.repo/name).write_bytes(body.encode() if isinstance(body,str) else body)
            return self.agent("data",name,*args,fail=fail)
        every = ("--sql","SELECT * FROM data")
        self.assertIn("a float/text distinct=2 values=.e5, 1.5",data("e.csv","a,b\n.e5,1\n1.5,2\n"))
        self.assertIn(".e5\t1\n1.5\t2",data("e.csv","a,b\n.e5,1\n1.5,2\n",*every))
        self.assertEqual(data("blank.csv","\n\na,b\n1,2\n",*every),"a\tb\n1\t2\n")
        self.assertEqual(data("wide.csv","a,b\n1,2\n".encode("utf-16"),*every),"a\tb\n1\t2\n")
        self.assertEqual(data("nul.csv","a\nx\0y\n",*every),"a\nx\\0y\n")
        self.assertIn("line 2: field larger",data("huge.csv",'a\n"'+"x"*10_000_001+'"\n',fail=True))
        # One row that cannot be read is counted; the rest is still answered.
        deep = "["*100_000+'\n{"a":"\\ud800"}\n{"a\\u0000":2}\n'
        self.assertIn("1 rows are not JSON objects; first is line 1",data("deep.jsonl",deep))
        self.assertIn("\\ud800",data("deep.jsonl",deep,*every))
        with sqlite3.connect(self.repo/"odd.db") as db:
            db.execute("CREATE TABLE good (word TEXT)")
            db.execute("INSERT INTO good VALUES (CAST(x'ff41' AS TEXT))")
            db.execute("CREATE VIEW bad AS SELECT x FROM gone")
        db.close()
        out = self.agent("data","odd.db")
        self.assertIn("columns unknown",out)
        self.assertIn("table good: 1 rows\n  word TEXT",out)
        self.assertIn("\ufffdA",self.agent("data","odd.db","--sql","SELECT * FROM good"))
        self.assertIn("too big",self.agent("data","odd.db","--sql","SELECT randomblob(900000000)",fail=True))

    def test_damaged_and_reused_ledgers(self):
        def branch(*args,cwd=self.repo):
            done = subprocess.run([str(self.repo/"bin/agent"),"branch",*args],cwd=cwd,env=self.env,capture_output=True)
            return done.returncode,done.stdout.decode(),done.stderr.decode()
        def git(*args):
            return subprocess.run(["git",*args],cwd=self.repo,env=self.env,check=True,capture_output=True,text=True).stdout.strip()
        (self.repo/".gitignore").write_text("target/\n__pycache__/\n")
        git("add","-A")
        git("-c","user.name=t","-c","user.email=t@t","commit","-qm","base")
        base = git("rev-parse","--abbrev-ref","HEAD")
        folder = self.repo/"target/agent/branches"
        # A byte that is not UTF-8 stays out of the ledger and does not lock it.
        git("switch","-qc","odd")
        self.assertEqual(branch("init",b"claim \xff\nsecond\tpart","true")[0],0)
        self.assertEqual(branch("contract",b"\xff","b","c")[0],0)
        self.assertEqual(branch("round","worker","DONE",b"\xfe")[0],0)
        self.assertEqual(json.loads(branch("status")[1])["rounds"][0]["summary"],"\ufffd")
        self.assertIn("claim=claim \ufffd second part\n",branch("list")[1])
        # A damaged ledger is named, kept as it is, and does not hide the others.
        bad = next(folder.glob("odd-*.json"))
        self.assertEqual(branch("--branch","fine","init","kept","true")[0],0)
        for text in ("{half","","[1]",'{"rounds":5}','{"rounds":[1]}',"["*100000):
            bad.write_text(text)
            for command in (("status",),("contract","a","b","c"),("round","worker","DONE","x"),("land","--base",base)):
                code,out,err = branch(*command)
                self.assertEqual((code,out),(1,""),(text[:20],command))
                self.assertIn("damaged ledger",err)
                self.assertNotIn("Traceback",err)
            self.assertEqual(bad.read_text(),text)
            code,out,err = branch("list")
            self.assertEqual((code,"claim=kept" in out,"skipped" in err),(0,True,True))
        self.assertEqual([p.name for p in folder.iterdir() if not p.name.endswith((".json",".lock"))],[])
        # Landing a branch name again keeps the earlier record.
        for claim in ("one","two","three"):
            git("switch","-qC","again",base)
            (self.repo/"landing.txt").write_text(claim)
            git("add","landing.txt")
            git("-c","user.name=t","-c","user.email=t@t","commit","-qm",claim)
            sha = git("rev-parse","HEAD")
            for args in (("init",claim,"true"),("round","--sha",sha,"runner","PASS","true"),
                         ("round","--sha",sha,"reviewer","ACCEPT","ok"),("land","--base",base)):
                code,_,err = branch(*args)
                self.assertEqual(code,0,(args,err))
        self.assertEqual(sorted(json.loads(p.read_text())["claim"] for p in (folder/"landed").glob("*.json")),["one","three","two"])

    def test_stopped_and_damaged_captures(self):
        import signal
        import time
        tools = self.repo.parent/"fake"
        tools.mkdir()
        cargo = tools/"cargo"
        def fake(body):
            cargo.write_text("#!/bin/sh\n"+body)
            cargo.chmod(0o755)
        self.env["PATH"] = f"{tools}:{self.env['PATH']}"
        marker = self.repo.parent/"child"
        # A stopped capture takes Cargo and its children along and leaves no file behind.
        fake(f'sh -c \'echo $$ >"{marker}"; exec sleep 60\'\n')
        for command in ("run","check"):
            for number in (signal.SIGTERM,signal.SIGHUP,signal.SIGINT):
                marker.unlink(missing_ok=True)
                proc = subprocess.Popen(["bin/agent",command,"--","cargo","test"],cwd=self.repo,env=self.env,
                                        stdout=subprocess.PIPE,stderr=subprocess.PIPE,start_new_session=True)
                for _ in range(200):
                    if marker.exists() and marker.read_text().strip():
                        break
                    time.sleep(.05)
                child = int(marker.read_text())
                proc.send_signal(number)
                err = proc.communicate(timeout=20)[1]
                self.assertEqual((proc.returncode,err),(128+number,b""))
                for _ in range(100):
                    state = subprocess.run(["ps","-o","stat=","-p",str(child)],capture_output=True,text=True).stdout.strip()
                    if not state or state.startswith("Z"):
                        break
                    time.sleep(.05)
                self.assertTrue(not state or state.startswith("Z"),(command,number,state))
        logs = next((Path(self.env["XDG_CACHE_HOME"])/"agent-logs").glob("*/*"))
        self.assertEqual([p.name for p in logs.iterdir() if p.name.startswith("tmp")],[])
        # What a kill -9 left is removed once no run can still own it.
        for name,age in (("tmpold",3),("tmpnew",1)):
            (logs/name).write_text("x")
            os.utime(logs/name,(time.time()-age*86400,)*2)
        fake("printf 'running 1 test\\ntest a ... ok\\n\\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured\\n'\n")
        key = self.agent("run","--","cargo","test").split("log=")[1].split()[0]
        self.assertEqual([p.name for p in logs.iterdir() if p.name.startswith("tmp")],["tmpnew"])
        # One damaged log is named and the others are still listed and searched.
        bad = "0"*32
        (logs/(bad+".json")).write_text("{half")
        self.assertIn(bad+" skipped",self.agent("log","list"))
        self.assertIn(key+" ",self.agent("log","list"))
        self.assertIn(key+":2 test a ... ok",self.agent("log","find","... ok"))
        self.assertIn("incomplete or changed",self.agent("log","find","ok",bad,fail=True))
        self.assertIn("absent log",self.agent("log","read","1"*32,fail=True))
        self.assertEqual(self.agent("log","read",key,"2","4-"),"2: test a ... ok\n4: test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured\n")
        self.assertIn("it has 4 lines",self.agent("log","read",key,"5",fail=True))
        self.assertIn("expected a range",self.agent("log","read",key,"x",fail=True))
        # A half-written record does not hide the records after it.
        records = self.repo/"target/agent-records"
        records.mkdir(parents=True)
        row = json.dumps(dict(sessionID="s",worktree=str(self.repo.resolve()),ts=1,tool="bash",output="needle\n"))
        (records/"s.jsonl").write_text('{"sessionID":"s","out\n[1]\n'+row+"\n")
        for query in (["list"],["find","needle"]):
            out = self.agent("log",*query,"--kind","record","--handoff","s")
            self.assertIn("2 unreadable rows skipped",out)
            self.assertIn("needle" if query[0]=="find" else "lines=1",out)
        # Clippy may not edit under a check's name.
        self.assertIn("unsupported command",self.agent("run","--","cargo","clippy","--fix",fail=True))

    def test_failure_details(self):
        self.src.write_text("import unittest\nclass T(unittest.TestCase):\n def test_sum(self):\n  self.assertEqual(3,4)\n")
        (self.repo/"test_sum.py").write_text(self.src.read_text())
        out = self.agent("run","--format","check","--","python3","-m","unittest",fail=True)
        self.assertRegex(out,r'File ".*test_sum\.py", line 4')
        self.assertIn("AssertionError: 3 != 4",out)
        stub = self.repo.parent/"cargo"
        stub.write_text("#!/bin/sh\nprintf '%s\\n' 'error[E0308]: mismatched types' '  --> src/lib.rs:9:5' 'error: could not compile'\nexit 1\n")
        stub.chmod(0o755)
        node = self.repo.parent/"node"
        node.write_text("""#!/bin/sh
cat <<'END'
not ok 1 - adds
  ---
  location: '/x/a.test.js:4:1'
  error: |-
    Expected values to be strictly equal:

    3 !== 4

  code: 'ERR_ASSERTION'
  expected: 4
  actual: 3
  stack: |-
    noise
  ...
# fail 1
END
exit 1
""")
        node.chmod(0o755)
        self.env["PATH"] = str(self.repo.parent)+":"+self.env["PATH"]
        self.assertIn("--> src/lib.rs:9:5",self.agent("run","--format","check","--","cargo","check",fail=True))
        out = self.agent("run","--format","check","--","node","--test",fail=True)
        for part in ("a.test.js:4:1","3 !== 4","expected: 4","actual: 3"):
            self.assertIn(part,out)
        self.assertNotIn("noise",out)

    def test_node_spec_summaries_and_failure_blocks(self):
        stub = self.repo.parent/"node"
        stub.write_text('#!/bin/sh\nprintf "%s\n" "$OUTPUT"\nexit "$CODE"\n')
        stub.chmod(0o755)
        self.env["PATH"] = str(stub.parent)+":"+self.env["PATH"]
        counts = "ℹ tests 2\nℹ pass 2\nℹ fail 0\nℹ cancelled 0\nℹ skipped 0\nℹ todo 0"
        def capture(output,code=0,status="PASS"):
            self.env.update(OUTPUT=output,CODE=str(code))
            result = self.agent("run","--force","--format","check","--","node","--test",fail=status!="PASS")
            self.assertTrue(result.startswith(status+" log="),result)
            return result
        out = capture("error is a test title\n✔ error is handled (0.1ms)\n"+counts)
        self.assertIn("passed=2",out)
        for invalid in (counts.replace("ℹ pass","# pass"),counts+"\nℹ pass 2",
                        counts.rsplit("\n",1)[0],counts.replace("ℹ pass 2","ℹ pass 1"),
                        counts.replace("ℹ skipped 0","ℹ skipped 1")):
            capture(invalid,status="UNKNOWN")
        fail = counts.replace("ℹ pass 2","ℹ pass 0").replace("ℹ fail 0","ℹ fail 2")
        out = capture(f"✖ adds (0.1ms)\n{fail}\n\n✖ failing tests:\n\n"
                      "test at test.mjs:4:1\n✖ adds (0.1ms)\n"
                      "  AssertionError [ERR_ASSERTION]: Expected values\n  + actual - expected\n  + 1\n  - 2\n"
                      "    at hidden (node:internal/test_runner/test:1:1)\n    at add (test.mjs:4:11)\n"
                      "    at extra (test.mjs:7:1)\n    actual: 1,\n    expected: 2",code=1,status="FAILED")
        for expected in ("failed=2","test at test.mjs:4:1","✖ adds","AssertionError","+ 1",
                         "at add (test.mjs:4:11)","actual: 1","expected: 2"):
            self.assertIn(expected,out)
        self.assertEqual(out.count("✖ adds"),1)
        self.assertNotIn("node:internal",out)
        self.assertNotIn("at extra",out)
        self.assertIn("3 !== 4",capture(f"{fail}\n✖ failing tests:\n\n"
                      "test at test.mjs:4:1\n✖ adds\n  AssertionError: Expected values to be strictly equal:\n"
                      "\n  3 !== 4\n\n    at add (test.mjs:4:11)\n    actual: 3,\n    expected: 4",
                      code=1,status="FAILED"))

    def test_pytest_adapter_and_summaries(self):
        import sys
        sys.path.insert(0,str(ROOT/"lib"))
        from checks import adapter, summary
        for prefix in (["pytest"],["python3","-m","pytest"]):
            self.assertEqual(adapter(prefix+["test_math.py"]),"pytest")
            self.assertEqual(adapter(prefix+["--","-v"]),"pytest")
            self.assertEqual(adapter(prefix+["-q","--capture=sys","--tb=short"]),"pytest")
            self.assertEqual(adapter(["bin/run",*prefix]),"")
            for args in (["-o","foo=bar"],["-lv"],["-ls"],["-lp","plugin"],["-fv"],["-ds"],["-dfv"],
                         ["-qxlc","x"],["--verbose"],["--pdb"],["--capture=no"],["--capture","no"],
                         ["--tb","full"],["--tb=long"],["--override-ini=x"],["--confcutdir=x"],
                         ["--rootdir","x"],["--no-header"],["--show-capture=all"]):
                self.assertEqual(adapter(prefix+args),"",args)
        stub = self.repo.parent/"pytest"
        stub.write_text("#!/bin/sh\nprintf '%s\\n' '================ 2 passed, 1 warning in 0.02s ================'\n")
        stub.chmod(0o755)
        self.env["PATH"] = str(stub.parent)+":"+self.env["PATH"]
        result = self.agent("run","--format","check","--","pytest")
        self.assertIn("PASS log=",result)
        self.assertIn("warnings=1",result)
        rejected = self.agent("run","--format","check","--","pytest","-dfv",fail=True)
        self.assertIn("unsupported command or format",rejected)
        raw = self.repo.parent/"pytest.txt"
        raw.write_text("=== 5 passed in 62.10s (0:01:02) ===\n")
        meta = dict(exit=0,timeout=False)
        self.assertEqual(summary(raw,"pytest",meta),[])
        self.assertEqual((meta["status"],meta["passed"]),("PASS",5))
        for text in ("=== 1 passed in 0.1s ===\n=== 1 passed in 0.1s ===",
                     "1 passed in 0.1s","= 1 passed in 0.1s =","=== 0 passed in 0.1s ===",
                     *(f"=== 1 passed, 1 {kind} in 0.1s ===" for kind in
                       ("skipped","xfailed","xpassed","deselected","error","errors","failed"))):
            raw.write_text(text)
            meta = dict(exit=0,timeout=False)
            summary(raw,"pytest",meta)
            self.assertNotEqual(meta["status"],"PASS",text)
        raw.write_text("========== FAILURES ==========\n"
                       "__________ TestMath.test_add __________\n"
                       "E   assert 3 == 4\n"
                       "test_math.py:2: in test_add\n"
                       "helpers.py:9: AssertionError\n"
                       "__________ ERROR collecting test_import.py __________\n"
                       "E   ModuleNotFoundError: example\n"
                       "test_import.py:1: ModuleNotFoundError\n"
                       "========== short test summary info ==========\n"
                       "FAILED test_math.py::TestMath::test_add - assert 3 == 4\n"
                       "ERROR test_import.py - ModuleNotFoundError: example\n"
                       "========== 1 failed, 1 error in 0.10s ==========\n")
        meta = dict(exit=1,timeout=False)
        excerpt = "\n".join(summary(raw,"pytest",meta))
        self.assertEqual(meta["failed"],2)
        for text in ("FAILED test_math.py","ERROR test_import.py","E   assert 3 == 4",
                     "helpers.py:9: AssertionError","test_import.py:1: ModuleNotFoundError"):
            self.assertIn(text,excerpt)
        self.assertNotIn("test_math.py:2:",excerpt)
        raw.write_text("ERROR\n")
        self.assertEqual(summary(raw,"pytest",dict(exit=2,timeout=False)),["1: ERROR"])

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
        self.call("bin/agent","branch","init","--items","5","--owner","pets","--paths","lib.py","feed pets","cargo test --lib")
        def verify(key,*,fail=True,sha=self.sha,command="cargo test --lib"):
            return self.call("bin/agent","branch","round","--sha",sha,*(("--receipt",key) if key else ()),
                             "runner","PASS",command,fail=fail)
        for key in ["","0"*32,*(r.stdout.split("log=")[1].split()[0] for r in results[1:])]:
            verify(key)
        verify(passed,sha="1"*40)
        verify(passed,command="cargo test")
        with ThreadPoolExecutor(6) as pool:
            list(pool.map(lambda n:self.call("bin/agent","branch","round","worker","NOTE",str(n)),range(12)))
        self.assertEqual(len(json.loads(self.call("bin/agent","branch","status"))["rounds"]),12)
        self.call("bin/agent","branch","round","--sha",self.sha,"--receipt",passed,"runner","PASS","cargo test --lib")
        self.assertIn("verified: cargo test --lib",self.agent("log","resume",passed))
        self.env["OPENCODE_SESSION_ID"]="review"
        self.assertIn("log: "+passed,self.agent("log","resume"))
        self.assertEqual(json.loads(self.call("bin/agent","branch","status"))["rounds"][-1]["receipt"],passed)
        self.env["OPENCODE_SESSION_ID"]="session1"
        path = next(self.repo.parent.rglob(passed+".json"))
        saved = path.read_bytes()
        for field,value in (("complete",False),("status","FAILED"),("clean",False),("argv",["cargo","test"]),
                            ("sha","0"*40),("cwd","/"),("timeout",True),("exit",101)):
            path.write_text(json.dumps({**json.loads(saved),field:value}))
            verify(passed)
            self.assertNotIn("verified:",self.agent("log","resume"))
        path.unlink()
        self.call("bin/agent","branch","round","--sha",self.sha,"reviewer","ACCEPT","review",fail=True)
        self.assertNotIn("verified_sha",json.loads(self.call("bin/agent","branch","status")))
        path.write_bytes(saved)
        raw = path.with_suffix(".raw")
        original = raw.read_bytes()
        raw.write_bytes(b"")
        verify(passed)
        raw.write_bytes(original)
        self.src.write_text("changed")
        verify(passed)
        self.assertNotIn("verified:",self.agent("log","resume",passed))
        self.call("git","restore","lib.py")
        self.call("bin/agent","branch","round","--sha",self.sha,"reviewer","REJECT","bad")
        accept = ("bin/agent","branch","round","--clears",self.sha,"reviewer","ACCEPT","review")
        self.call(*accept,"--sha",self.sha,fail=True)
        verify(passed,fail=False)
        self.call(*accept,fail=True)
        self.assertIn("open reject",self.agent("log","resume",passed))
        self.call(*accept,"--sha",self.sha)
        self.assertIn("next: land",self.agent("log","resume"))
        # Accepted but not yet run by a runner: nothing stands in the way of landing.
        self.call("bin/agent","branch","init","--force","goal","git diff --check")
        self.call("bin/agent","branch","round","--sha",self.sha,"reviewer","ACCEPT","review")
        unrun = self.agent("log","resume")
        self.assertIn("blockers: none recorded",unrun)
        self.assertIn("next: land",unrun)
        self.assertNotIn("verified:",unrun)
        self.agent("log","resume","0"*32,fail=True)
        key = results[1].stdout.split("log=")[1].split()[0]
        self.assertEqual(len(self.agent("log","list").splitlines()),7)
        self.assertIn(":5003 test result: FAILED",self.agent("log","find","FAILED",key))
        self.assertIn("panicked",self.agent("log","read",key,"1-2","5003-5003"))
        self.assertLessEqual(len(self.agent("log","read",key,"1-5000","--budget","80","--json").encode()),80)
        self.env.update(OPENCODE_SESSION_ID="review",AGENT_ROLE="reviewer")
        self.assertIn("absent",self.agent("log","list"))
        self.assertIn("101",self.agent("log","read",key,"--handoff","session1"))
        self.assertNotEqual(capture("--lib").returncode,0)
        self.env["AGENT_ROLE"]="runner"
        self.agent("run","--format","cargo-test","--","sh","-c","true",fail=True)
        self.assertNotEqual(capture("--config=unsafe").returncode,0)
        self.env["XDG_CACHE_HOME"]=str(stub)
        bad = capture("--lib")
        self.assertNotEqual(bad.returncode,0)
        self.assertNotIn("log=",bad.stdout)
        self.assertEqual(len((stub.parent/"invocations").read_text().splitlines()),7)

        self.env.update(OPENCODE_SESSION_ID="session1",XDG_CACHE_HOME=str(stub.parent))
        for cmd in [("list",),("find","noise",key),("read",key,"1-7")]:
            first = self.agent("log",*cmd,"--limit","2").splitlines()
            self.assertEqual(first[-1],"next --offset 2")
            second = self.agent("log",*cmd,"--limit","2","--offset","2").splitlines()
            self.assertEqual(first[:2]+second[:2],self.agent("log",*cmd,"--limit","4").splitlines()[:4])

    def test_pinned_physical_lines(self):
        self.src.write_bytes(b'def actual():\n    """a\vb"""\n    return 42\n')
        self.call("git","-c","user.name=test","-c","user.email=test@example.com","commit","-qam","vertical tab")
        sha = self.call("git","rev-parse","HEAD").strip()
        blob = self.call("git","show",sha+":lib.py")
        self.src.write_text("wrong revision\n")
        pinned = ("--scope","lib.py","--sha",sha)
        self.agent("index","refresh",*pinned)
        for cmd in [("analyze","range","lib.py","1-3"),("symbol","actual","--source"),("get","actual")]:
            self.assertEqual(self.agent(*cmd,*pinned),"scoped\n@ lib.py:1\n"+blob)
        self.assertIn("lib.py:3 return 42",self.agent("text","return",*pinned))

    def test_actionable_index_cite_and_host_hints(self):
        refresh = f"bin/agent index refresh lib.py --sha {self.sha}"
        self.assertIn(f"absent index: run {refresh}",
                      self.agent("index","status","lib.py","--sha",self.sha,fail=True))
        self.agent("index","refresh",".","--sha",self.sha)
        hint = self.agent("analyze","cite","purr","--sha",self.sha,fail=True)
        self.assertRegex(hint,rf"use exact IDs with physical source lines; for purr use: "
                              rf"bin/agent analyze cite [0-9a-f]{{16}} --sha {self.sha}")
        exact = hint.split("bin/agent analyze cite ")[1].split()
        self.assertEqual(json.loads(self.agent("analyze","cite",*exact).splitlines()[-1])["path"],"lib.py")
        self.env.pop("AGENT_AVAILABLE",None)
        self.assertIn("requires AGENT_AVAILABLE",self.agent("tools","search","models",fail=True))
        status = self.agent("branch","status",fail=True)
        self.assertIn("branch: no ledger at ",status)
        self.assertIn('run bin/agent branch list or bin/agent branch init "<claim>" "<verify_cmd>"',status)

    def test_archive_pages(self):
        self.env["OPENCODE_SESSION_ID"]="pages"
        for kind,path in [("record","agent-records/pages.jsonl"),("profile","agent-metrics/steps.jsonl")]:
            dest = self.repo/"target"/path
            dest.parent.mkdir(parents=True)
            rows = [dict(sessionID="pages",worktree=str(self.repo),ts=str(i),
                         output=f"hit {i}\nhit again\nhit last") for i in range(4)]
            dest.write_text("".join(json.dumps(row)+"\n" for row in rows))
            def query(*args):
                return self.agent("log",*args,"--kind",kind).splitlines()
            for args in [("list",),("find","hit")]:
                full = query(*args)
                self.assertEqual(len(full),12 if kind=="record" and args[0]=="find" else 4)
                for n,row in enumerate(full):
                    more = [f"next --offset {n+1}"] if n+1<len(full) else []
                    self.assertEqual(query(*args,"--offset",str(n),"--limit","1"),[row,*more])
            key = query("list")[0].split()[0]
            if kind=="record":
                self.assertEqual(query("read",key,"2-3","1-2","--limit","1","--offset","1"),
                                 ["2: hit again","next --offset 2"])
            else:
                self.assertEqual(query("read",key,"--offset","1"),[])
            page = ()
            restored = ""
            for _ in range(30):
                result = json.loads(self.agent("log","read",key,"--kind",kind,"--json","--budget","96",*page))
                self.assertFalse(result["truncated"])
                body,sep,cursor = result["text"].partition("\nnext ")
                restored += body
                if not sep:
                    break
                page = cursor.split()
                if "--column" not in page:
                    restored += "\n"
            self.assertEqual(restored,self.agent("log","read",key,"--kind",kind))

    def test_structure(self):
        self.agent("index")
        toc = self.agent("analyze","toc")
        self.assertNotIn("Fake",toc)
        self.assertEqual(toc.count("Pet > Cat"),2)
        self.assertIn("ambiguous",self.agent("get","Cat","--kind","section",fail=True))
        self.assertIn("more",self.agent("get","Pet","--subtree"))
        self.assertNotIn("more",self.agent("get","Pet"))
        self.assertIn("return 42",self.agent("get","Cat.purr"))
        self.assertIn("next",self.agent("analyze","symbols","--limit","1"))
        self.assertIn("return 42",self.agent("analyze","range","lib.py","5-5"))
        self.agent("analyze","range","lib.py","5-5","--hash","wrong",fail=True)
        for span in ("0-1","1-999","bad"):
            self.agent("analyze","range","lib.py",span,fail=True)
        self.assertLessEqual(len(self.agent("get","Cat","--budget","32","--oops","X"*200,fail=True).encode()),32)
        for cap in range(32,100,3):
            self.assertLessEqual(len(self.agent("get","Pet","--subtree","--budget",str(cap)).encode()),cap)
        (self.repo/"long.md").write_text("# Long\n"+"padding "*100+"needle answer\n")
        self.agent("index","refresh","--file","long.md")
        self.assertIn("needle answer",self.agent("analyze","search","needle","--preview"))

    def test_freshness(self):
        self.agent("index")
        self.agent("index","--sha",self.sha)
        self.agent("index","--sha","HEAD",fail=True)
        self.agent("get","Cat.purr","--sha","0"*40,fail=True)
        other = self.repo.parent/"second"
        self.call("git","worktree","add","--detach",other,self.sha)
        (other/".agent-harness").symlink_to(self.repo/".agent-harness")
        self.src.write_text("def dirty(): pass\n")
        # Pinned and status queries report the change. Others follow it and say so.
        self.assertIn("stale",self.agent("index","status",fail=True))
        self.assertIn("stale",self.agent("analyze","range","lib.py","1-1","--hash","0"*64,fail=True))
        result = self.agent("get","dirty")
        self.assertIn("refreshed 1: lib.py",result)
        self.assertIn("def dirty(): pass",result)
        self.assertNotIn("refreshed",self.agent("get","dirty"))
        self.assertIn("absent",self.agent("get","Cat.purr",fail=True))
        self.assertIn("42",self.agent("get","Cat.purr","--sha",self.sha))
        self.assertIn("dirty",self.agent("analyze","symbols"))
        self.src.rename(self.repo/"new.py")
        self.assertIn("stale",self.agent("index","status",fail=True))
        self.assertIn("parsed=0",self.agent("index","refresh"))
        self.assertIn("new.py",self.agent("analyze","symbols"))
        (self.repo/"new.py").unlink()
        self.agent("index","refresh")
        self.assertNotIn("dirty",self.agent("analyze","symbols"))
        self.repo = other
        # Status never builds an index. A query does, once, from the shared parse cache.
        self.assertIn("absent index",self.agent("index","status",fail=True))
        self.assertRegex(self.agent("analyze","symbols"),r"\Aindexed \d+ files\n(?s:.*)purr")
        self.assertIn("parsed=0",self.agent("index"))
        self.assertNotIn("indexed",self.agent("analyze","symbols"))
        self.agent("index","invalidate")
        self.assertIn("absent index",self.agent("index","status",fail=True))
        self.assertIn("absent index",self.agent("analyze","range","lib.py","1-1","--hash","0"*64,fail=True))
        self.assertIn("no files under nowhere",self.agent("analyze","symbols","--scope","nowhere",fail=True))
        self.assertIn("absent index",self.agent("index","status","--scope","nowhere",fail=True))
        self.assertIn("purr",self.agent("analyze","symbols"))

    def test_scope(self):
        (self.repo/"bad.py").write_text("def !")
        (self.repo/"link.py").symlink_to(self.src)
        self.agent("index","lib.py")
        self.assertIn("purr",self.agent("analyze","symbols","--scope","lib.py"))
        self.agent("index","../",fail=True)
        self.agent("index")
        self.assertIn("parse-error",self.agent("index","status"))
        self.agent("analyze","range","link.py","1-1",fail=True)

    def test_forgiving_operands(self):
        """Common slips answer in one call. None of them may hide a match or widen a search."""
        (self.repo/"pkg").mkdir()
        (self.repo/"pkg"/"deep.py").write_text("def deep_call(x):\n    return x\n\ndeep_call(1)\n")
        (self.repo/"many.py").write_text("".join(f"purr_{i} = tick\n" for i in range(34)))
        self.call("git","add","-A")
        self.agent("index")
        # A trailing or untidy path once became part of the word and answered "absent".
        want = self.agent("refs","deep_call","--path","pkg")
        self.assertIn("pkg/deep.py:4",want)
        for form in ((".",),("--path","."),("--path","./pkg/"),("--path",str(self.repo/"pkg")),("./pkg",)):
            self.assertIn("pkg/deep.py:4",self.agent("refs","deep_call",*form),form)
        for command in (("around",),("get",),("graph","callers")):
            self.assertIn("deep_call",self.agent(*command,"deep_call","."))
        self.assertIn("deep_call",self.agent("symbol","deep_call"))
        self.assertIn("deep_call",self.agent("symbol","deep_call","pkg/deep.py","--source"))
        self.assertIn("deep_call",self.agent("analyze","symbols","pkg"))
        for path in ("nowhere","../out","/etc","pkg/.."):
            self.agent("refs","deep_call","--path",path,fail=True)
        # A short rest that fits is shown at once; an explicit limit is exact.
        rows = self.agent("refs","tick")
        self.assertEqual((rows.count("many.py:"),"next --offset" in rows),(34,False))
        rows = self.agent("refs","tick","--limit","30")
        self.assertEqual((rows.count("many.py:"),"next --offset 30" in rows),(30,True))
        self.assertIn("next --offset 30",self.agent("refs","tick","--budget","1100"))
        # A page cut by the budget names the exact row to go on from.
        rows = self.agent("refs","tick","--budget","600")
        shown = rows.count("many.py:")
        self.assertRegex(rows,rf"purr_{shown-1} = tick\nnext --offset {shown}\n\Z")
        self.assertIn(f"purr_{shown} = ",self.agent("refs","tick","--budget","600","--offset",str(shown)))
        (self.repo/"twin.py").write_text("def deep_call(): pass\n")
        found = self.agent("get","deep_call",fail=True)
        self.assertRegex(found,r"ambiguous: \w{16} pkg/deep.py:1 def deep_call; \w{16} twin.py:1 def deep_call")
        (self.repo/"twin.py").unlink()
        # find: a few shared options in any order, literal text, grep-style alternatives.
        hit = "deep_call(1)"
        for form in (("deep_call\\(1",),("DEEP_CALL\\(1","-i"),("-i","DEEP_CALL\\(1","pkg"),("deep_call(1",),
                     ("deep_call(1","-F"),("deep_call\\(1","*.py"),("deep_call\\(1","-g","*.py","pkg"),
                     ("deep_call\\(1","--path","pkg"),("zzz\\|deep_call\\(1",)):
            self.assertIn(hit,self.agent("find",*form),form)
        self.assertIn("not a valid regex",self.agent("find","deep_call(1"))
        self.assertIn("\\| read as |",self.agent("find","zzz\\|deep_call"))
        self.assertIn("no matches",self.agent("find","deep_call","*.rs",fail=True))
        self.assertIn("unsupported option: -o",self.agent("find","deep_call","-o",fail=True))
        # Lines around matches: blocks that touch merge, and nothing is repeated.
        (self.repo/"ctx.txt").write_text("".join(f"row {i}{' hit' if i in (5,8,20) else ''}\n" for i in range(1,25)))
        want = "@ ctx.txt\n"+"".join(f"{i}{':' if i in (5,8,20) else '-'}row {i}{' hit' if i in (5,8,20) else ''}\n"
                                    if i else "--\n" for i in (4,5,6,7,8,9,10,0,19,20,21,22))
        for form in (("-A","2","-B1"),("-rnE","-A2","-B","1")):
            self.assertEqual(self.agent("find"," hit",*form,"ctx.txt"),want)
            self.assertEqual(self.agent("find"," hit",*form,"-g","ctx.txt"),want.replace("@ ","@ ./"))
        self.assertIn("needs a number",self.agent("find","hit","-C","x",fail=True))
        self.assertEqual(self.agent("find"," hit","ctx.txt","-l"),"3 ctx.txt\n")
        # Under the cap every match is still counted, and cut lines are reported.
        (self.repo/"wide.txt").write_text("".join(("hit " if i%3==0 else "")+"x"*150+"\n" for i in range(300)))
        result = self.agent("find","^hit ","wide.txt","-C","1")
        self.assertLess(len(result.encode()),8001)
        shown = result.count(":hit ")
        self.assertGreater(shown,20)
        self.assertTrue(result.endswith(f"... [truncated: {shown} of 100 matches; narrow pattern or path]\n"))
        # A few long lines around one match: the match stays, the cut is reported.
        (self.repo/"wide.txt").write_text("".join(("hit " if i==40 else "")+"x"*150+"\n" for i in range(80)))
        result = self.agent("find","^hit ","wide.txt","-C","39")
        self.assertIn("\n41:hit ",result)
        self.assertTrue(result.endswith("... [some lines around matches left out: capped at 8000 bytes]\n"))
        # -F with a pattern that only makes sense as a regex.
        for form in ("deep_call\\(1","zzz|deep_call"):
            found = self.agent("find",form,"-F")
            self.assertTrue(hit in found and "these are regex matches; the literal text of -F is absent" in found,form)
        self.assertNotIn("searched as",self.agent("find","deep_call(1","-F"))
        found = self.agent("find","deep_call","deep.py",fail=True)
        self.assertIn("did you mean pkg/deep.py",found)
        self.assertNotIn(hit,found)
        found = self.agent("find","deep_call","deep.py","pkg",fail=True)
        self.assertIn(hit,found)
        # A leading --word is text to find, not an option.
        (self.repo/"opts.sh").write_text("run --path x\n")
        self.assertIn("run --path x",self.agent("find","--path","opts.sh"))
        self.assertIn("run --path x",self.agent("find","--","--path","opts.sh"))
        # read: other range spellings, several ranges, a folder, a wrong folder.
        want = self.agent("read","many.py","3-5")
        for form in (("3:5",),("3,5",),("3","5")):
            self.assertEqual(self.agent("read","many.py",*form),want)
        self.assertEqual(self.agent("read","many.py","30"),self.agent("read","many.py","30-"))
        self.assertEqual(self.agent("read","many.py","1-2","9-9"),self.agent("read","many.py:1-2","many.py:9-9"))
        # A range belongs to the file before it, however the other files are written.
        for form,same in ((("many.py","1-2","lib.py:1-3"),("many.py:1-2","lib.py:1-3")),
                          (("many.py","1-2","lib.py","1-3"),("many.py:1-2","lib.py:1-3")),
                          (("many.py","1-2","4-5","lib.py"),("many.py:1-2","many.py:4-5","lib.py")),
                          (("lib.py","many.py","1-2"),("lib.py","many.py:1-2")),
                          (("lib.py:1-3","many.py","9-"),("lib.py:1-3","many.py:9-")),
                          (("many.py:1-2","4-5","lib.py:1-3"),("many.py:1-2","many.py:4-5","lib.py:1-3"))):
            self.assertEqual(self.agent("read",*form),self.agent("read",*same),form)
        mixed = self.agent("read","nofile.py","1-2","lib.py","1-3",fail=True)
        self.assertIn("nofile.py",mixed)
        self.assertIn("class Base",mixed)
        self.assertIn("did you mean pkg/deep.py",self.agent("read","deep.py","1-2","4-5",fail=True))
        (self.repo/"3-4").write_text("a file named like a range\n")
        self.assertIn("a file named like a range",self.agent("read","many.py","1-2","lib.py:1-3","3-4"))
        (self.repo/"3-4").unlink()
        self.assertIn("deep.py\n",self.agent("read","pkg",fail=True))
        self.assertIn("did you mean pkg/deep.py",self.agent("read","deep.py",fail=True))
        # outline: several files at once.
        result = self.agent("outline","pkg/deep.py","lib.py")
        self.assertIn("@ pkg/deep.py\n1: def deep_call",result)
        self.assertIn("@ lib.py\n1: class Base",result)
        self.assertIn("class Base",self.agent("outline","nofile.py","lib.py",fail=True))

    def test_graph(self):
        self.src.write_text("import use\n"+self.src.read_text())
        (self.repo/"use.py").write_text("from lib import Cat\ndef test_purr():\n    cat.purr()\ndef main():\n    test_purr()\n")
        (self.repo/"examples.sql").write_text("CREATE TABLE pets (id INTEGER);\n")
        (self.repo/"web.ts").write_text('app.get("/pets", list);\n')
        self.agent("index")
        for op,target,want in [(("graph","callers"),"purr","test_purr"),(("graph","callees"),"main","test_purr"),
                               (("graph","impact"),"purr","main"),(("graph","implementations"),"Base","Cat"),
                               (("graph","hierarchy"),"Cat","Base"),(("graph","importers"),"lib","use.py"),
                               (("refs",),"Cat","lib.py"),(("analyze","endpoints"),"pets","app.get"),
                               (("analyze","columns"),"id","INTEGER"),(("graph","related"),"main","test_purr")]:
            self.assertIn(want,self.agent(*op,target))
        for op,want in [(("graph","deps"),"lib.py -> use.py"),(("graph","cycles"),"lib.py -> use.py -> lib.py"),
                        (("graph","dead"),"main"),(("graph","importance"),"1 call sites Cat.purr"),(("graph","coupling"),"in=1"),
                        (("analyze","churn"),"lib.py"),(("analyze","entries"),"main")]:
            self.assertIn(want,self.agent(*op))
        self.assertIn("purr",self.agent("analyze","search","happy animal","--field","doc","--preview"))
        self.assertIn("purr",self.agent("graph","callees","main","--depth","2"))
        self.assertIn("use.py",self.agent("graph","importers","lib.py"))
        self.assertIn("lib.py",self.agent("analyze","hotspots"))
        self.assertIn("lib.py",self.agent("analyze","tree","--repo",str(self.repo)))
        self.assertIn("README.md",self.agent("analyze","docs"))
        self.assertIn("Pet",self.agent("analyze","toc","--nested"))
        self.assertIn("project",self.agent("index","list"))
        self.assertIn("lib.py:5",self.agent("text","happy animal"))
        self.assertIn("Cat.purr",self.agent("analyze","plan","purr","--lang","python","--limit","1"))
        self.assertIn("low-confidence",self.agent("analyze","search","purrx","--fuzzy"))
        self.assertIn("absent",self.agent("analyze","search","absentword"))
        packed = self.agent("analyze","bundle","Cat.purr","Cat.purr")
        self.assertEqual(packed.count("return 42"),1)
        self.assertLess(packed.index("return 42"),packed.index("import use"))
        self.assertIn("test_purr",packed)
        self.assertLessEqual(len(self.agent("analyze","pack","purr","--budget","75").encode()),75)

    def test_diff(self):
        self.agent("index","--sha",self.sha)
        self.src.rename(self.repo/"new.py")
        self.call("git","add","-A")
        self.call("git","-c","user.name=test","-c","user.email=test@example.com","commit","-qm","rename")
        second = self.call("git","rev-parse","HEAD").strip()
        self.agent("index","--sha",second)
        self.assertIn("lib.py -> new.py",self.agent("analyze","diff",self.sha,"--sha",second))
        (self.repo/"new.py").write_text("class Cat:\n    def meow(self):\n        '''happy animal'''\n        return 42\ndef hello(): Cat().meow()\n")
        self.call("git","add","-A")
        self.call("git","-c","user.name=test","-c","user.email=test@example.com","commit","-qm","change")
        third = self.call("git","rev-parse","HEAD").strip()
        self.agent("index","--sha",third)
        result = self.agent("analyze","diff",second,"--sha",third,"--source","--callers")
        for word in ("changed","added","removed","rename?","return 42","caller?"):
            self.assertIn(word,result)
        missing = self.agent("analyze","diff",self.sha,"--sha",third,"--scope","new.py",fail=True)
        self.assertIn(f"index base with matching scope and parser; run "
                      f"bin/agent index refresh new.py --sha {self.sha}",missing)

    def test_local_diffs(self):
        self.src.write_text(self.src.read_text().replace("42","43"))
        self.call("git","add","lib.py")
        self.src.write_text(self.src.read_text().replace("43","44"))
        (self.repo/"README.md").unlink()
        worktree = self.agent("analyze","diff")
        self.assertIn("M lib.py\n",worktree)
        self.assertIn("D README.md\n",worktree)
        self.assertIn("+        return 44",worktree)
        self.assertIn("@@",worktree)
        self.assertNotIn("changed ",worktree)
        staged = self.agent("analyze","diff","--staged")
        self.assertIn("M lib.py\n",staged)
        self.assertIn("+        return 43",staged)
        self.assertNotIn("README.md",staged)
        self.assertNotIn("return 44",staged)
        self.agent("index","refresh","lib.py","--sha",self.sha)
        worktree = self.agent("analyze","diff",self.sha,"--scope","lib.py")
        self.assertIn("changed ",worktree)
        self.assertIn("+        return 44",worktree)
        self.assertNotIn("README.md",worktree)
        renamed = self.agent("analyze","diff","HEAD","--path","README.md")
        self.assertIn("D README.md",renamed)
        self.assertNotIn("lib.py",renamed)
        short = self.agent("analyze","diff","--budget","75")
        self.assertLessEqual(len(short.encode()),75)
        self.assertIn("truncated",short)
        for args in ((self.sha,),("--sha",self.sha)):
            self.assertIn("--staged takes only",self.agent("analyze","diff","--staged",*args,fail=True))

    def test_session(self):
        self.agent("index")
        def q(*args):
            return self.agent(*args,"--session","demo")
        self.assertIn("42",q("get","purr"))
        self.assertIn("unchanged",q("get","purr"))
        self.assertIn("calls=2 suppressed=1",q("session","stats"))
        self.assertIn("42",q("get","purr","--repeat"))
        self.assertIn("42",self.agent("get","purr","--session","other"))
        q("analyze","search","missed")
        q("session","note","--focus","pets","--fact","returns 42","--next","review","--edit","lib.py")
        snap = q("session","snapshot")
        for value in ("missed","pets","returns 42","review","lib.py","get purr"):
            self.assertIn(value,snap)
        self.assertIn("42",q("get","purr"))
        self.src.write_text(self.src.read_text().replace("42","43"))
        self.agent("index","refresh")
        self.assertIn("43",q("get","purr"))
        self.assertNotIn("returns 42",q("session","snapshot"))
        self.assertIn("project",self.agent("index","resolve"))

    def test_session_keeps_file_reads_across_unrelated_changes(self):
        self.agent("index")
        def q(*args):
            return self.agent(*args,"--session","files")
        q("get","purr")
        q("analyze","range","lib.py","1-2")
        q("text","return")
        q("text","absent-word")
        q("session","note","--fact","temporary fact")
        self.assertIn("unchanged",q("get","purr"))
        (self.repo/"README.md").write_text("# Changed\n")
        stats = q("session","stats")
        self.assertIn("calls=5 suppressed=1 recent misses=0 cached reads=2",stats)
        self.assertIn("unchanged",q("get","purr"))
        self.assertIn("unchanged",q("analyze","range","lib.py","1-2"))
        self.assertIn("return 42",q("text","return"))
        self.src.write_text(self.src.read_text()+"# Unread line in the same file\n")
        self.assertIn("return 42",q("get","purr"))
        self.assertIn("class Base",q("analyze","range","lib.py","1-2"))
        self.assertIn("facts: []",q("session","snapshot"))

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
        cargo = self.repo.parent/"cargo"
        cargo.write_text('''#!/bin/sh
printf '%s\\n' "$@" >> "$HOME/argv"
echo 'running 1 test'
echo 'test result: ok. 1 passed; 0 failed; 0 ignored;'
''')
        cargo.chmod(0o755)
        self.env.update(PATH=str(cargo.parent)+":"+self.env["PATH"],OPENCODE_SESSION_ID="test")
        self.env.pop("AGENT_ROLE",None)
        self.call("node","--input-type=module","-e","""
            import assert from "node:assert/strict"
            import {execSync} from "node:child_process"
            import plugin from "./.opencode/compact/index.ts"
            const hooks = {}
            const hook = (key,handler) => { hooks[key] = handler }
            const close = await plugin.setup({
              tool:{hook}, session:{hook}, event:{subscribe:()=>[]},
              permission:{assert:({resources,save,action})=>{
                assert.deepEqual(save,[])
                if (resources.some(text=>text.startsWith("RUSTC_WRAPPER="))) throw Error("wrapper denied")
                if (action==="opencode_models") return Promise.resolve()
                if (action==="opencode_read_mcp_resource") return Promise.resolve("deny")
                if (resources[0]==="cargo test --bins") return Promise.resolve()
                if (resources[0]==="cargo test --tests") return Promise.reject(Error("async denial"))
                assert.equal(resources[0],"cargo test --lib")
                throw Error("command denied")
              }}
            })
            const check = (tool,command) => hooks["execute.before"]({tool,input:{command}})
            check("shell","true && git grep word | wc")
            assert.throws(()=>check("shell","true && grep -rn word / | wc"),/bin\\/agent find/)
            // From the top of the checkout: without what Git ignores, and the agent is told.
            execSync("mkdir -p build/x && echo needle > build/x/made && echo build/ >> .git/info/exclude && echo needle > kept")
            const search = {command:"true && grep -rl needle . | sort"}
            await hooks["execute.before"]({tool:"shell",sessionID:"walk",callID:"w1",input:search})
            const hits = execSync(search.command,{encoding:"utf8"})
            assert.match(hits,/^\\.\\/kept$/m)
            assert.doesNotMatch(hits,/made/)
            const searched = {tool:"shell",sessionID:"walk",callID:"w1",status:"completed",input:search,result:{content:[{type:"text",text:hits}]}}
            await hooks["execute.after"](searched)
            assert.match(JSON.stringify(searched.result),/Not searched, ignored by Git: [^"]*build/)
            await assert.rejects(hooks["execute.before"]({tool:"shell",input:{command:"cd ..; grep -rn word ."}}),/bin\\/agent find/)
            execSync("rm -r build kept")
            assert.throws(()=>check("grep","word"),/bin\\/agent find/)
            const command="bin/agent run --format cargo-test -- cargo test --lib"
            for(const agent of ["reviewer","lead","scout",undefined])
              for(const tool of ["bash","shell"])
                for(const text of [command,"cargo test --lib","bin/agent check -- cargo test --lib"])
                  assert.throws(()=>hooks["execute.before"]({agent,tool,input:{command:text}}),/Runner only/)
            // Editing roles run checks, with the permission of the check itself. A denial changes nothing.
            const rewritten = async (agent,text) => {
              const input = {command:text}
              try { await hooks["execute.before"]({agent,tool:"shell",input}) }
              catch (error) { assert.equal(input.command,text); throw error }
              return input.command
            }
            for(const agent of ["worker","runner"])
              for(const text of [command,"cargo test --lib","cargo test --lib 2>&1 | tail -3","git status; cargo test --lib | grep x"])
                await assert.rejects(rewritten(agent,text),/command denied/)
            await assert.rejects(rewritten("worker","cargo test --tests | tail"),/async denial/)
            for(const agent of ["worker","runner"])
              await assert.rejects(rewritten(agent,"RUSTC_WRAPPER=x cargo test --bins | tail"),/wrapper denied/)
            assert.equal(await rewritten("runner","cargo test --bins | tail"),"AGENT_ROLE=runner "+command.replace("--lib","--bins"))
            const own = await rewritten("worker","cargo test --bins 2>&1 | tail -5")
            assert.equal(own,"AGENT_ROLE=worker bin/agent check -- cargo test --bins")
            assert.match(execSync(own,{encoding:"utf8"}),/^PASS exit=0 passed=1 failed=0 log=/)
            assert.throws(()=>check("shell","cargo check"),/Runner only/)
            for(const raw of ["cargo +stable test","cargo test --no-run","cargo test --manifest-path other/Cargo.toml","cargo test --config=x"]) {
              const input = {command:raw}
              hooks["execute.before"]({agent:"runner",tool:"shell",input})
              assert.equal(input.command,raw)
            }
            const input = {command}
            const before = () => hooks["execute.before"]({agent:"runner",tool:"shell",input})
            assert.throws(before,/command denied/)
            assert.equal(input.command,command)
            input.command=command.replace("--lib","--tests")
            await assert.rejects(before(),/async denial/)
            assert.equal(input.command,command.replace("--lib","--tests"))
            input.command=command.replace("--lib","--bins")
            await before()
            assert.equal(input.command,"AGENT_ROLE=runner "+command.replace("--lib","--bins"))
            assert.match(execSync(input.command,{encoding:"utf8"}),/PASS log=/)
            assert.throws(()=>check("shell","true && "+command),/Runner only/)
            check("shell","bin/agent find word")
            check("shell","git diff 1234abcd..abcd1234")
            check("read","AGENTS.md")
            const dispatch = extra => {
              const input = {agent:"worker",prompt:"x",...extra}
              const done = hooks["execute.before"]({sessionID:"dispatch",agent:"lead",tool:"subagent",model:"anthropic/claude-opus-5-6",input})
              return Promise.resolve(done).then(()=>input.model)
            }
            assert.match(await dispatch({}),/^anthropic.*sonnet/)
            assert.match(await dispatch({prompt:"band: 5 (new lock-free queue)\\nx"}),/^anthropic.*sonnet.*#xhigh$/)
            assert.match(await dispatch({prompt:"band: 6 (failed-5)\\nx"}),/^anthropic.*opus/)
            assert.throws(()=>dispatch({band:6}),/only for work that failed at band 5/)
            assert.throws(()=>dispatch({band:9}),/invalid band/)
            await hooks["execute.after"]({sessionID:"test",tool:"read",status:"completed",result:{content:"archived evidence"}})
            const fs = await import("node:fs")
            const file = "target/agent-records/test.jsonl"
            const output = "recover λ".repeat(120)
            const after = async (callID, truncated=false, path="x", text=output) => {
              const event = {sessionID:"test",tool:"read",id:callID,input:{path},status:"completed",
                result:{content:[{type:"text",text}],metadata:{truncated}}}
              await hooks["execute.after"](event)
              return event.result.content[0].text
            }
            assert.equal(await after("confirmed"),output)
            assert.equal(await after("partial",true),output)
            fs.renameSync(file,file+".saved")
            fs.mkdirSync(file)
            assert.equal(await after("failed"),output)
            fs.rmdirSync(file)
            fs.renameSync(file+".saved",file)
            const parts = ["missing","partial","failed","confirmed","confirmed",...Array(10)].map(
              (callID,i)=>({type:"tool-result",tool:"read",callID,output:i===3?output+"!":output}))
            for (const result of [{type:"text",value:output},{type:"content",value:[{type:"text",text:output}]}]) {
              const part = {type:"tool-result",name:"read",id:"confirmed",result}
              await hooks.context({sessionID:"test",messages:[{role:"tool",content:[part,...parts.slice(1).map(p=>({...p}))]}]})
              assert.ok(JSON.stringify(part.result).includes(output))
            }
            await hooks.context({sessionID:"test",messages:[{parts}]})
            assert.deepEqual(parts.slice(0,4).map(p=>p.output),[output,output,output,output+"!"])
            assert.equal(parts[4].output,output)
            assert.equal(await after("fresh"),output)
            const visible = (id,value=output)=>hooks.context({sessionID:"test",messages:[{role:"tool",content:[
              {type:"tool-result",name:"read",id,result:{type:"text",value}}]}]})
            await visible("fresh")
            const stub = await after("repeat")
            assert.match(stub,/bin\\/agent log read [a-f0-9]{32} --kind record/)
            fs.writeFileSync("stub",stub)
            await hooks["execute.after"]({sessionID:"test",tool:"edit",status:"completed",result:{content:"edited"}})
            assert.equal(await after("edited"),output)
            await visible("edited")
            await hooks.context({sessionID:"test",messages:[]})
            assert.equal(await after("lost"),output)
            await visible("lost")
            const data = fs.readFileSync(file)
            fs.truncateSync(file)
            assert.equal(await after("rotated"),output)
            await hooks.context({sessionID:"test",messages:[{parts}]})
            assert.equal(parts[4].output,output)
            fs.writeFileSync(file,data)
            assert.equal(await after("required",false,"AGENTS.md"),output)
            await visible("required")
            assert.match(await after("required-again",false,"AGENTS.md"),/^\\[unchanged; bin\\/agent log read [a-f0-9]{32} --kind record\\]$/)
            assert.equal(await after("required-changed",false,"AGENTS.md",output+"!"),output+"!")
            await visible("required-changed",output+"!")
            assert.match(await after("required-changed-again",false,"AGENTS.md",output+"!"),
              /^\\[unchanged; bin\\/agent log read [a-f0-9]{32} --kind record\\]$/)
            await hooks.context({sessionID:"test",messages:[]})
            assert.equal(await after("required-after-clear",false,"AGENTS.md",output+"!"),output+"!")
            const session = {sessionID:"test",agent:"runner"}
            const tools = {shell:{},opencode_models:{},opencode_read_mcp_resource:{}}
            await hooks.context({...session,tools,system:[],messages:[]})
            const invoke = tool=>hooks["execute.before"]({...session,tool,input:{}})
            assert.throws(()=>invoke("opencode_models"),/load it first/)
            assert.throws(()=>invoke("opencode_read_mcp_resource"),/load it first/)
            const select = name=>hooks["execute.before"]({...session,tool:"shell",
              input:{command:"bin/agent tools load "+name}})
            await select("opencode_models")
            await invoke("opencode_models")
            await assert.rejects(select("opencode_read_mcp_resource"),/denied/)
            assert.throws(()=>invoke("opencode_read_mcp_resource"),/load it first/)
            await invoke("opencode_models")
            close()
        """)
        # Once for the worker, once for the runner.
        self.assertEqual((cargo.parent/"argv").read_text(),"test\n--bins\n"*2)
        logs = self.agent("log","list","--handoff","test","--kind","record")
        self.assertIn("archived evidence",self.agent("log","read",logs.split()[0],"--handoff","test","--kind","record"))
        self.assertIn("partial",logs)
        # Only the stub survives compaction. Replay its command in a fresh process.
        cmd = (self.repo/"stub").read_text().split("; ")[1].rstrip("]").split()
        self.env["OPENCODE_SESSION_ID"] = "test"
        self.assertEqual(self.call(*cmd),"1: "+"recover λ"*120+"\n")
        archive = self.repo/"target/agent-records/test.jsonl"
        archive.write_bytes(b'{"broken":\n'+archive.read_bytes())
        self.assertEqual(self.call(*cmd),"1: "+"recover λ"*120+"\n")

    def test_check(self):
        """A role that edits reads what failed and the real status, whatever filter follows."""
        cargo = self.repo.parent/"cargo"
        cargo.write_text("#!/bin/sh\ncat \"$HOME/output\"\necho done >> \"$HOME/ran\"\nexit $CODE\n")
        cargo.chmod(0o755)
        self.env.update(PATH=str(cargo.parent)+":"+self.env["PATH"],OPENCODE_SESSION_ID="w",AGENT_ROLE="worker",CODE="101")
        warning = "warning: unused import: `a`\n --> src/lib.rs:1:5\n  |\n1 | use a;\n  |     ^\n\n"
        output = ("   Compiling pet v0.1.0\n"+warning*2+"error[E0308]: mismatched types\n --> src/cat.rs:4:5\n  |\n"
                  "4 |     r + x\n  |     ^^^^^ expected `i32`, found `f32`\n\n"
                  "running 3 tests\ntest purr ... ok\ntest nap ... FAILED\ntest eat ... FAILED\n\nfailures:\n\n"
                  "---- nap stdout ----\n"+"chatter\n"*200+"\nthread 'nap' panicked at src/cat.rs:9:5:\nassertion failed: asleep\n"
                  "note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace\n\n"
                  "---- eat stdout ----\nError: \"no food\"\n\n\nfailures:\n    nap\n    eat\n\n"
                  "test result: FAILED. 1 passed; 2 failed; 0 ignored; 0 measured; 4 filtered out; finished in 0.00s\n\n"
                  "something unusual\nerror: test failed, to rerun pass `-p pet --lib`\n")
        (self.repo.parent/"output").write_text(output)
        def check(command):
            return subprocess.run(command,shell=True,cwd=self.repo,env=self.env,capture_output=True,text=True)
        run = check("bin/agent check -- cargo test -p pet")
        first,*rest = run.stdout.splitlines()
        self.assertEqual(run.returncode,101,run.stderr)
        self.assertRegex(first,"^FAILED exit=101 passed=1 failed=2 filtered=4 warnings=1 log=[a-f0-9]{32}$")
        for text in ("mismatched types"," --> src/cat.rs:4:5","found `f32`","thread 'nap' panicked at src/cat.rs:9:5:",
                     "assertion failed: asleep",'Error: "no food"',"something unusual","`-p pet --lib`"):
            self.assertIn(text,run.stdout)
        self.assertEqual(run.stdout.count("unused import"),1)
        self.assertLess(run.stdout.count("chatter"),4)
        self.assertNotIn("Compiling",run.stdout)
        # Every line can still be read, and the log is no receipt.
        key = first.split("log=")[1]
        self.assertIn("Compiling pet",self.agent("log","read",key,"1-1"))
        self.assertIn("UNVERIFIED",self.agent("log","list"))
        # A filter that finds nothing or leaves early changes neither the check nor the reported status.
        (self.repo.parent/"ran").unlink()
        for filters,shown in (("grep nothing",""),("head -1","   Compiling pet v0.1.0\n"),("grep -c chatter","200\n")):
            run = check("bin/agent check --raw -- cargo test | "+filters)
            self.assertEqual(run.stdout,shown)
            self.assertRegex(run.stderr,r"^\[cargo test: FAILED exit=101 .*log=\w+\]$")
        (self.repo.parent/"output").write_text("line\n"*100000)
        self.assertIn("exit=101",check("bin/agent check --raw -- cargo check | head -1").stderr)
        self.assertEqual((self.repo.parent/"ran").read_text(),"done\n"*4)
        # Warnings stay short except where they are the question. Many alike errors end as one line each.
        (self.repo.parent/"output").write_text(warning)
        self.env["CODE"] = "0"
        self.assertNotIn("1 | use a;",self.agent("check","--","cargo","check"))
        self.assertIn("1 | use a;",self.agent("check","--","cargo","clippy"))
        self.env["CODE"] = "101"
        errors = [f"error[E0425]: cannot find value `x{i}` in this scope\n --> src/lib.rs:{i}:1\n  |\n{i} | x{i}\n  | ^^ not found\n\n"
                  for i in range(300)]
        (self.repo.parent/"output").write_text("".join(errors))
        text = self.agent("check","--","cargo","check",fail=True)
        self.assertLess(len(text),6500)
        self.assertIn("`x9` in this scope --> src/lib.rs:9:1",text)
        self.assertRegex(text,r"\[\d+ more: bin/agent log read \w{32} \d+-1799\]")
        (self.repo.parent/"output").write_text(
            "    Starting 2 tests across 1 binary\n        PASS [   0.004s] (1/2) pet good\n        FAIL [   0.005s] (2/2) pet nap\n"
            "  stdout ───\n\n    running 1 test\n    test nap ... FAILED\n\n    failures:\n\n    failures:\n        nap\n\n"
            "    test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 1 filtered out\n\n"
            "  stderr ───\n\n    thread 'nap' panicked at src/cat.rs:9:5:\n    asleep\n\n────────────\n"
            "     Summary [   0.013s] 2 tests run: 1 passed, 1 failed, 0 skipped\n        FAIL [   0.005s] (2/2) pet nap\nerror: test run failed\n")
        self.assertEqual(self.agent("check","--","cargo","nextest","run",fail=True).splitlines()[1:],
                         ["FAIL [   0.005s] (2/2) pet nap","thread 'nap' panicked at src/cat.rs:9:5:","asleep","error: test run failed"])
        # Nothing ran, although Cargo is content.
        (self.repo.parent/"output").write_text("test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 9 filtered out\n")
        self.env["CODE"] = "0"
        self.assertIn("NO TEST RAN exit=0",self.agent("check","--","cargo","test","nmae"))
        cargo.write_text("#!/bin/sh\nsleep 9\n")
        self.assertIn("TIMED OUT exit=124",self.agent("check","--timeout","0.3","--","cargo","test",fail=True))
        for command in ("cargo run","git push","cargo test --config=x"):
            self.assertIn("takes cargo test",self.agent("check","--",*command.split(),fail=True))
        self.env["AGENT_ROLE"] = "reviewer"
        self.assertIn("runner only",self.agent("check","--","cargo","test",fail=True))

    def test_extended_capture(self):
        self.env.update(AGENT_ROLE="runner",OPENCODE_SESSION_ID="capture")
        tools = self.repo.parent/"tools"
        tools.mkdir()
        self.env["PATH"] = str(tools)+":"+self.env["PATH"]
        for name in ("cargo","node"):
            path = tools/name
            path.write_text('#!/bin/sh\nprintf "%s" "$OUTPUT"\nexit "$CODE"\n')
            path.chmod(0o755)
        for command,marker in [
            ("cargo build","Finished `dev` profile in 0.01s"),
            ("cargo clippy","Finished `dev` profile in 0.02s"),
            ("cargo check","Finished `dev` profile in 0.02s"),
            ("cargo nextest run","Summary [0.1s] 1 test run: 1 passed, 0 skipped"),
            ("cargo fmt --check",""),
            ("cargo metadata --no-deps",'{"version":1,"packages":[{}]}'),
            ("node --test","# tests 1\n# pass 1\n# fail 0\n# cancelled 0\n# skipped 0\n# todo 0")]:
            for text,code,status in [(marker,0,"PASS"),("junk",0,"UNKNOWN"),
                                     ("noise\n"*2000+"error: buried\n"+marker,1,"FAILED")]:
                self.env.update(OUTPUT=text,CODE=str(code))
                result = self.agent("run","--format","check","--",*command.split(),fail=status!="PASS")
                self.assertIn(status+" log=",result)
                receipt = result.split("log=")[1].split()[0]
                meta = json.loads(self.agent("log","read",receipt))
                self.assertEqual(meta["exit"],code)
                self.assertEqual(meta["argv"],command.split())
                if code:
                    self.assertIn("buried",self.agent("log","find","buried",receipt))
        for command,text in [("node --test","# fail 1\n"+marker),
                             ("cargo check","Finished dev in 1s\nincomplete"),
                             ("cargo nextest run","Summary incomplete\nSummary [0.1s] 1 test run: 1 passed, 0 skipped")]:
            self.env.update(OUTPUT=text,CODE="0")
            self.agent("run","--format","check","--",*command.split(),fail=True)
        self.assertIn("PASS",self.agent("run","--format","check","--","git","diff","--check"))
        self.src.write_text("bad   \n")
        self.assertIn("FAILED",self.agent("run","--format","check","--","git","diff","--check",fail=True))
        self.call("git","restore","lib.py")
        (self.repo/"test_local.py").write_text("import unittest\nclass T(unittest.TestCase):\n def test_me(self): pass\n")
        for fail in (False,True):
            if fail:
                (self.repo/"test_local.py").write_text("import unittest\nclass T(unittest.TestCase):\n def test_me(self): assert False\n")
            result = self.agent("run","--format","check","--","python3","-m","unittest",fail=fail)
            self.assertIn("FAILED" if fail else "PASS",result)
        self.agent("run","--format","check","--","git","diff","--stat",fail=True)
        wrapper = self.repo/"bin/run"
        wrapper.write_text("""#!/bin/sh
mkdir -p target/run-logs
path=target/run-logs/$(date +%s%3N)-$$.log
"$@" > "$path"
echo "ok: $* log: $path"
""")
        wrapper.chmod(0o755)
        self.env.update(OUTPUT="Finished dev in 1s\n",CODE="0")
        result = self.agent("run","--format","check","--","bin/run","cargo","check")
        key = result.split("log=")[1].split()[0]
        self.assertIn("Finished dev",self.agent("log","read",key,"1-1"))
        self.env.update(OUTPUT="error: hidden\nFinished dev in 1s\n")
        self.assertIn("hidden",self.agent("run","--format","check","--","bin/run","cargo","check",fail=True))

    def test_receipt_scope(self):
        self.env.update(AGENT_ROLE="runner",OPENCODE_SESSION_ID="checks")
        branch = self.call("git","branch","--show-current").strip()
        cmd = "git diff --check"
        self.call("bin/agent","branch","init","goal",cmd)
        def capture():
            return self.agent("run","--format","check","--",*cmd.split()).split("log=")[1].split()[0]
        self.src.write_text("changed\n")
        dirty = capture()
        self.call("git","restore","lib.py")
        round_cmd = ("bin/agent","branch","round","--sha",self.sha,"runner","PASS",cmd,"--receipt")
        self.call(*round_cmd,dirty,fail=True)
        wrong = self.agent("run","--format","check","--","git","diff","--check","HEAD")
        self.call(*round_cmd,wrong.split("log=")[1].split()[0],fail=True)
        other = self.repo.parent/"other"
        self.call("git","worktree","add","--detach",other,self.sha)
        original,self.repo = self.repo,other
        key = capture()
        self.call("bin/agent","branch","--branch",branch,*round_cmd[2:],key,fail=True)
        self.repo = original
        self.call(*round_cmd,key,fail=True)
        good = capture()
        self.call(*round_cmd,good)
        self.assertEqual(capture(),good)    # answered from the store: still a receipt at this HEAD
        self.call(*round_cmd,good)
        self.call("git","-c","user.name=T","-c","user.email=t@example.org","commit","--allow-empty","-qm","new")
        self.assertNotIn("verified:",self.agent("log","resume"))
        head = self.call("git","rev-parse","HEAD").strip()
        self.assertEqual(capture(),good)    # same files, older commit: no receipt for this one
        self.call("bin/agent","branch","round","--sha",head,"runner","PASS",cmd,"--receipt",good,fail=True)
        self.call("bin/agent","branch","init","--force","goal","make verify")
        self.call("bin/agent","branch","round","--sha",self.call("git","rev-parse","HEAD").strip(),"runner","PASS","make verify")
        self.assertIn("direct attestation: make verify",self.agent("log","resume"))

    def test_land(self):
        """One command checks the acceptance, merges what base gained, fast-forwards and cleans up."""
        self.env.update(AGENT_ROLE="runner",OPENCODE_SESSION_ID="checks")
        home,base = self.repo,self.call("git","branch","--show-current").strip()
        for key,value in (("user.name","T"),("user.email","t@example.org")):
            self.call("git","config",key,value)
        origin = home.parent/"origin.git"
        self.call("git","init","-q","--bare",origin)
        self.call("git","remote","add","origin",origin)
        self.call("git","push","-q","origin",base)
        cmd = "git diff --check"
        def start(name,text,*options):
            """A finished branch in its own worktree, not yet reviewed."""
            self.repo = home
            self.call("git","worktree","add","-q","-b",name,home.parent/name,base)
            self.repo = home.parent/name
            self.call("bin/agent","branch","init","--items","1","--solo-reason","one fix",*options,"goal",cmd)
            (self.repo/f"{name}.txt").write_text(text)
            self.call("git","add",f"{name}.txt")
            self.call("git","commit","-qm",name)
            return self.call("git","rev-parse","HEAD").strip()
        def check(sha):
            key = self.agent("run","--format","check","--",*cmd.split()).split("log=")[1].split()[0]
            self.call("bin/agent","branch","round","--sha",sha,"--receipt",key,"runner","PASS",cmd)
        def land(name,role="lead",**kw):
            self.repo = home
            saved = self.env.pop("AGENT_ROLE")
            self.env["AGENT_ROLE"] = role
            try:
                return self.call("bin/agent","branch","--branch",name,"land","--base",base,**kw)
            finally:
                self.env["AGENT_ROLE"] = saved
        def head(ref):
            return self.call("git","rev-parse",ref).strip()
        def accept(sha,*options):
            self.call("bin/agent","branch","round","--sha",sha,*options,"reviewer","ACCEPT","good")
        sha = start("one","x\n")
        old = land("one",fail=True)
        self.assertIn("accepted nothing",old)
        self.repo = home.parent/"one"
        self.call("bin/agent","branch","round","--sha",sha,"reviewer","REJECT","bad")
        self.assertIn("open reject at "+sha[:12],land("one",fail=True))
        self.repo = home.parent/"one"
        accept(sha,"--clears",sha)
        # Anything after the accepted commit has to be seen first.
        (self.repo/"extra").write_text("x")
        self.assertIn("dirty worktree",land("one",fail=True))
        (home.parent/"one/extra").unlink()
        self.assertNotEqual(head(base),sha)
        self.assertIn("only the lead lands",land("one","worker",fail=True))
        text = land("one")
        # The review is enough: no runner has seen this commit.
        self.assertIn(f"landed {sha} on {base}: 1 file changed",text)
        self.assertIn("removed branch one and worktree",text)
        self.assertIn(f"not pushed: git push origin {base}",text)
        self.assertNotIn("merged",text)
        self.assertEqual(head(base),sha)
        self.assertNotEqual(head("origin/"+base),sha)
        self.assertTrue((home/"one.txt").is_file())
        self.assertFalse((home.parent/"one").exists())
        self.assertNotIn("one",self.call("git","branch"))
        self.assertNotIn("goal",self.call("bin/agent","branch","list"))
        # An older runner PASS does not stop a later commit from being accepted.
        two = start("two","y\n")
        check(two)
        self.call("git","commit","-qm","more","--allow-empty")
        two = head("HEAD")
        accept(two)
        three = start("three","z\n","--depends-on","two")
        accept(three)
        self.assertIn("depends on two",land("three",fail=True))
        land("two")
        # The base moved: a clean merge keeps the acceptance.
        text = land("three")
        self.assertIn(f"merged {base} into accepted {three[:12]} without conflicts",text)
        self.assertEqual({head(base+"^1"),head(base+"^2")},{three,two})
        self.assertTrue((home/"three.txt").is_file())
        # A conflict lands nothing and leaves the branch as it was, until the resolution is accepted.
        self.repo = home
        ours = start("ours","ours\n")
        theirs = start("theirs","theirs\n")
        for name in ("ours","theirs"):
            self.repo = home.parent/name
            (self.repo/"shared").write_text(name)
            self.call("git","add","shared")
            self.call("git","commit","-qm","shared")
            accept(head("HEAD"))
        theirs = head("HEAD")
        land("ours")
        tip = head(base)
        self.assertIn(f"{base} conflicts with this branch in shared",land("theirs",fail=True))
        self.assertEqual((head(base),head("theirs")),(tip,theirs))
        self.repo = home.parent/"theirs"
        self.assertEqual(self.call("git","status","--porcelain"),"")
        self.call("git","merge","-q","--no-edit","-X","ours",base)
        self.assertIn("accepted "+theirs[:12],land("theirs",fail=True))
        self.repo = home.parent/"theirs"
        accept(head("HEAD"))
        land("theirs")
        # A fast-forward that fails undoes the merge, so it can be tried again.
        self.repo = home
        stuck = start("stuck","s\n")
        accept(stuck)
        self.repo = home
        self.call("git","commit","-qm","ahead","--allow-empty")
        (home/"stuck.txt").write_text("in the way")
        land("stuck",fail=True)
        self.assertEqual(head("stuck"),stuck)
        (home/"stuck.txt").unlink()
        self.assertIn(f"merged {base} into accepted",land("stuck"))
        # Somebody else pushed: seen although nobody fetched.
        self.repo = home
        self.call("git","clone","-q","-b",base,origin,home.parent/"other")
        other = ("git","-C",home.parent/"other","-c","user.name=O","-c","user.email=o@example.org")
        five = start("five","u\n")
        accept(five)
        self.call(*other,"commit","-q","--allow-empty","-m","pushed")
        self.call(*other,"push","-q","origin",base)
        pushed = head(f"origin/{base}")
        self.assertIn(f"origin/{base} into accepted {five[:12]}",land("five"))
        self.assertNotEqual(head(f"origin/{base}"),pushed)
        self.assertIn(head(f"origin/{base}"),self.call("git","rev-list",base))
        five = start("late","t\n")
        accept(five)
        self.call("git","remote","set-url","origin",home.parent/"gone.git")
        self.assertIn("origin did not answer",land("late"))
        # In the main worktree the branch goes, the folder stays.
        self.call("git","switch","-qc","here")
        self.call("bin/agent","branch","init","--items","1","--solo-reason","here","goal",cmd)
        accept(head("HEAD"))
        self.assertIn("removed branch here\n",land("here"))
        self.assertEqual(self.call("git","branch","--show-current").strip(),base)
        # Part of a landed branch: only its acceptance counts, then it is cleaned up.
        four = start("four","v\n")
        self.call("git","switch","-qc","joint")
        self.call("bin/agent","branch","init","--items","1","--solo-reason","joint","goal",cmd)
        accept(four)
        self.call("git","-C",home,"worktree","add","-q",home.parent/"part","four")
        land("joint")
        self.repo = home.parent/"part"
        self.call("bin/agent","branch","init","--force","--items","1","--solo-reason","part","goal",cmd)
        self.assertIn("accepted nothing",land("four",fail=True))
        self.repo = home.parent/"part"
        self.call("bin/agent","branch","round","--sha",four,"reviewer","ACCEPT","good")
        self.assertIn("already included",land("four"))
        self.assertFalse((home.parent/"part").exists())
        self.assertIn("no ledger",land(base,fail=True))

    def test_imports(self):
        keys = []
        for kind in ("profile","json","jsonl","log"):
            path = self.repo/kind
            path.write_text(json.dumps({"value":kind,"payload":"x"*100000})+"\n")
            key = self.agent("log","import",kind,"--kind",kind).split("log=")[1].strip()
            keys.append(key)
            path.unlink()
            self.assertIn(key,self.agent("log","find","value",key,"--scope",kind))
        self.assertIn("absent",self.agent("log","find","value",*keys,"--scope","cargo-test"))
        batch = self.agent("log","batch",*keys)
        self.assertEqual(self.agent("log","batch",keys[0],keys[0]).count("@ "+keys[0]),2)
        for key in keys:
            self.assertIn(key,batch)
        self.agent("log","import","lib.py","--kind","json",fail=True)
        self.agent("log","import","../other","--kind","log",fail=True)

    def test_import_suffixes_and_explicit_log_ranges(self):
        examples = {"log":("log","x\n"*410),"txt":("log","text\n"),"out":("log","stdout\n"),
                    "JSON":("json",'{"value":1}'),"jsonl":("jsonl",'{"item":1}\n'),
                    "ndjson":("jsonl",'{"item":2}\n')}
        for suffix,(kind,body) in examples.items():
            path = "artifact."+suffix
            (self.repo/path).write_text(body)
            key = self.agent("log","import",path).split("log=")[1].strip()
            self.assertEqual(json.loads(self.agent("log","read",key))["format"],kind)
            if suffix=="log":
                result = self.agent("log","read",key,"1-410")
                self.assertTrue(result.endswith("398: x\nnext --offset 398\n"))
                self.assertTrue(self.agent("log","read",key,"1-410","--limit","30").endswith("next --offset 30\n"))
                self.assertLessEqual(len(self.agent("log","read",key,"1-410","--budget","64").encode()),64)
        for path in ("bad.json","bad.ndjson"):
            (self.repo/path).write_text("not JSON\n")
            self.assertIn("Expecting value",self.agent("log","import",path,fail=True))
            key = self.agent("log","import",path,"--kind","log").split("log=")[1].strip()
            self.assertEqual(json.loads(self.agent("log","read",key))["format"],"log")
        for path in ("plain","unknown.custom"):
            (self.repo/path).write_text("text\n")
            self.assertIn("specify --kind",self.agent("log","import",path,fail=True))
        self.assertIn("current session",self.agent("log","import","artifact.log","--handoff","other",fail=True))

    def test_analysis(self):
        (self.repo/"a.md").write_text("# A\n[pet][id]\n[id]: README.md#pet\nroles: admin\n`Cat.purr`\n")
        (self.repo/"b.md").write_text("# B\n[a](a.md#a)\n")
        (self.repo/"x.py").write_text("@cache\ndef x(a): return a if a else 0\ndef y(a): return a if a else 0\n")
        (self.repo/"src").mkdir()
        (self.repo/"src/one.py").write_text("from lib import Cat\nCat()\n")
        self.agent("index")
        toc = self.agent("analyze","toc")
        pet = next(r.split()[0] for r in toc.splitlines() if "section Pet" in r)
        impact = self.agent("links","doc-impact",pet).splitlines()
        self.assertEqual(impact[-2:],[next(r.split()[0] for r in toc.splitlines() if f"{name}.md:" in r)
                                      for name in ("a","b")])
        self.assertIn("a.md:2",self.agent("links","backlinks",pet))
        for op,needle in (("coverage","mentions=2/5"),("complexity","decorators=cache"),
                          ("complexity","similar:"),("taxonomy","admin"),("overview","documents=3")):
            self.assertIn(needle,self.agent("analyze",op))
        self.assertIn("src/one.py",self.agent("analyze","layers"))
        self.assertIn("src/\n  one.py",self.agent("analyze","tree","--nested"))
        self.assertIn("src/one.py:2-2 Cat()",self.agent("analyze","ast","Call"))
        self.agent("analyze","ast","Unknown",fail=True)
        for name in ("first","second"):
            self.agent("session","note","--session",name,"--focus","prior")
        self.assertIn("removed=1",self.agent("session","purge","--session","first"))

        self.assertNotIn("prior",self.agent("session","snapshot","--session","first"))
        self.assertIn("prior",self.agent("session","snapshot","--session","second"))
        peer = self.repo.parent/"peer"
        self.call("git","worktree","add","--detach",peer,self.sha)
        self.agent("index","--repo",str(peer))
        self.assertIn("-> lib.py",self.agent("analyze","cross",str(peer)))
        (peer/"lib.py").write_text("changed")
        self.agent("analyze","cross",str(peer),fail=True)
        self.agent("index","--sha",self.sha)
        self.assertIn("Pet",self.agent("analyze","provenance",pet,"--sha",self.sha))
        citation = json.loads(self.agent("analyze","cite",pet,"--sha",self.sha).splitlines()[-1])
        (self.repo/"README.md").rename(self.repo/"new.md")
        args = ("analyze","range",citation["path"],f'{citation["start"]}-{citation["end"]}',"--sha",citation["sha"],"--hash")
        self.assertIn("# Pet",self.agent(*args,citation["hash"]))
        self.agent(*args,"0"*64,fail=True)
        evidence = dict(kind="runtime",sha=self.sha,hashes={"lib.py":hashlib.sha256(self.src.read_bytes()).hexdigest()},
                        rows=[["lib.py",3,"lib.py",5,13]])
        (self.repo/"trace").write_text(json.dumps(evidence))
        self.assertIn("hits=13",self.agent("analyze","runtime","--sha",self.sha,"--evidence","trace"))
        (self.repo/"trace").write_text(json.dumps({**evidence,"hashes":{"lib.py":"0"*64}}))
        self.agent("analyze","runtime","--sha",self.sha,"--evidence","trace",fail=True)
        evidence["sha"]="0"*40
        (self.repo/"trace").write_text(json.dumps(evidence))
        self.agent("analyze","runtime","--sha",self.sha,"--evidence","trace",fail=True)

    def test_doc_impact_section_references(self):
        (self.repo/"manual.md").write_text("# Manual\n## Thermal Guide\nDetails.\n## Build {#custom}\n## !!!\n")
        (self.repo/"b.md").write_text("# B\n[thermal](manual.md#thermal-guide)\n[build](manual.md#custom)\n")
        (self.repo/"a.md").write_text("# A\n[b](b.md#b)\n")
        fresh = self.agent("links","doc-impact","Thermal Guide").splitlines()
        toc = self.agent("analyze","toc")
        rows = {line.split()[1].split(":")[0]: line.split()[0] for line in toc.splitlines() if " section " in line}
        thermal = next(line.split()[0] for line in toc.splitlines() if "Manual > Thermal Guide" in line)
        impact = sorted(rows[path] for path in ("a.md","b.md"))
        self.assertEqual(fresh,impact)
        for target in (thermal,"./manual.md#thermal-guide","Manual > Thermal Guide","Thermal Guide",
                       "thermal-guide","#thermal-guide","custom","Build"):
            with self.subTest(target=target):
                self.assertEqual(self.agent("links","doc-impact",target).splitlines(),impact)
        self.assertEqual(self.agent("links","doc-impact","Manual"),"")
        self.assertEqual(self.agent("links","doc-impact","Thermal Guide","--limit","1","--offset","1"),impact[1]+"\n")
        machine = json.loads(self.agent("links","doc-impact","Thermal Guide","--json"))
        self.assertEqual(machine,dict(text="\n".join(impact)+"\n",truncated=False))
        ambiguous = self.agent("links","doc-impact","Cat",fail=True)
        self.assertIn("ambiguous Markdown section",ambiguous)
        for line in (2,8):
            self.assertRegex(ambiguous,rf"[0-9a-f]{{16}} README.md:{line} Pet > Cat")
        code = next(line.split()[0] for line in self.agent("symbol","purr").splitlines() if "lib.py:" in line)
        for target in ("misspelled",code):
            error = self.agent("links","doc-impact",target,fail=True)
            self.assertIn("bin/agent section <name>",error)
            self.assertIn("bin/agent analyze toc <file>",error)
        for target in ((),("",),("  ",),("#",)):
            with self.subTest(target=target):
                result = subprocess.run(["bin/agent","links","doc-impact",*target],cwd=self.repo,env=self.env,
                                        capture_output=True,text=True)
                self.assertEqual((result.returncode,result.stdout),(2,""))
                self.assertIn("bin/agent links doc-impact SECTION",result.stderr)

        args = ("links","doc-impact","Thermal Guide")
        result = subprocess.run(["bin/agent",*args,"--budget","32","--json"],cwd=self.repo,env=self.env,
                                capture_output=True,text=True)
        self.assertEqual((result.returncode,result.stdout),(2,""))
        self.assertEqual(json.loads(result.stderr),
                         dict(error="agent: increase --budget BYTES (minimum 48)\n",truncated=False))
        self.assertEqual(self.agent(*args,"--budget","32"),impact[0]+"\n… truncated\n")
        self.assertEqual(self.agent(*args,"--budget","34").splitlines(),impact)
        for options in (("--budget","48"),("--limit","1")):
            with self.subTest(options=options):
                result = json.loads(self.agent(*args,*options,"--json"))
                self.assertEqual(result,dict(text=impact[0]+"\n",truncated=True))
        result = json.loads(self.agent(*args,"--offset","2","--budget","32","--json"))
        self.assertEqual(result,dict(text="",truncated=False))

    def test_concise_cli_help_and_usage(self):
        for group,verb in (("graph","callers"),("links","doc-impact"),("analyze","cite"),
                           ("session","note"),("index","refresh"),("log","batch"),("query","get")):
            with self.subTest(group=group):
                prefix = "get" if group=="query" else f"{group} {verb}"
                for flag in ("-h","--help"):
                    self.assertTrue(self.agent(group,verb,flag).startswith(f"bin/agent {prefix} "))
        for read_args in (("README.md",),("--as=sed",)):
            self.assertIn("bin/agent read FILE",self.agent("read",*read_args,"--help"))
        (self.repo/"--help").write_text("literal file\n")
        self.assertIn("literal file",self.agent("read","--","--help"))
        self.assertIn("invalid log ID",self.agent("log","read","--","--help",fail=True))
        invalid = subprocess.run(["bin/agent","read","lib.py","1--2"],cwd=self.repo,env=self.env,
                                 capture_output=True,text=True)
        self.assertEqual((invalid.returncode,invalid.stdout,invalid.stderr),(2,"","agent: invalid range: 1--2\n"))
        self.assertIn("example: bin/agent check -- cargo test",self.agent("check",fail=True))
        self.assertIn("put -- before COMMAND: bin/agent check -- python3 -m unittest",
                      self.agent("check","python3","-m","unittest",fail=True))
        for args in ((),("missing-sha",),("--sha",self.sha)):
            self.assertEqual(self.agent("analyze","cite",*args,fail=True),
                             "agent: use bin/agent analyze cite ID... --sha SHA\n")
        for args in ((),("batch",)):
            self.assertIn("batch ID:A-B ... | import FILE | resume [ID]",self.agent("log",*args,fail=True))
        self.assertIn("invalid log ID (expected 32-hex ID from bin/agent log list)",
                      self.agent("log","batch","a.log:1-2"))

    def test_typescript_exporter_usage(self):
        usage = "usage: node lib/typescript.mjs /abs/path/to/typescript.js FILE.ts ...\n"
        for args,expected in (((),(2,"",usage)),(("/typescript.js",),(2,"",usage)),
                              (("-h",),(0,usage,"")),(("--help",),(0,usage,""))):
            with self.subTest(args=args):
                result = subprocess.run(["node",ROOT/"lib/typescript.mjs",*args],cwd=self.repo,env=self.env,
                                        capture_output=True,text=True)
                self.assertEqual((result.returncode,result.stdout,result.stderr),expected)

    def test_branch_verification_diagnostics(self):
        missing = self.agent("log","resume",fail=True)
        for verb in ("init","status"):
            self.assertIn(f"bin/agent branch {verb}",missing)
        command = "git diff --check HEAD"
        self.agent("branch","init","verify changes",command)

        def receipt(verdict, *args, key="0"*32):
            return self.agent("branch","round","--receipt",key,*args,"runner",verdict,command,fail=True)

        for verdict in ("pass","accept","done"):
            self.assertIn(f"verdict must be uppercase PASS, ACCEPT, or DONE (got {verdict!r})",receipt(verdict))
        self.assertEqual(self.agent("branch","round","--receipt","0"*32,"worker","pass","msg",fail=True),
                         "branch: receipt requires runner verification\n")
        self.assertIn(f"missing --sha SHA (HEAD is {self.sha})",receipt("PASS"))
        stale_sha = "1"*40
        self.assertIn(f"stale --sha {stale_sha} (HEAD is {self.sha})",receipt("PASS","--sha",stale_sha))
        self.src.write_text("changed\n")
        self.assertIn("dirty worktree: commit or stash changes",receipt("PASS","--sha",self.sha))
        self.call("git","restore","lib.py")
        captured = self.agent("run","--format","check","--","git","diff","--check")
        key = captured.split("log=")[1].split()[0]
        mismatch = receipt("PASS","--sha",self.sha,key=key)
        self.assertIn("artifact mismatch (command=['git', 'diff', '--check'])",mismatch)
        self.assertIn(f"bin/agent run --format check -- {command}",mismatch)

    def test_search_session_page_and_stale_hints(self):
        self.env["AGENT_AVAILABLE"] = "opencode_list_mcp_resources,opencode_models"
        self.assertEqual(self.agent("tools","search","list mcp"),"opencode_list_mcp_resources\n")
        for action,term in (("search","  "),("search","list+mcp"),("regex","list mcp")):
            self.assertIn("bounded name pattern",self.agent("tools",action,term,fail=True))
        self.assertEqual(self.agent("tools","regex","^opencode_models$"),"opencode_models\n")
        self.assertIn("unknown edit path: missing.py",
                      self.agent("session","note","--session","test","--edit","missing.py",fail=True))
        (self.repo/"wide.log").write_text("x"*1231+"😺"*10+"\n")
        key = self.agent("log","import","wide.log").split("log=")[1].strip()
        args = ("log","read",key,"1","--column","1234","--budget")
        error = self.agent(*args,"32",fail=True)
        self.assertIn("increase --budget BYTES (minimum 35)",error)
        self.assertTrue(self.agent(*args,"35").startswith("😺\nnext --offset"))
        probe = """
import sys
sys.path.insert(0, sys.argv[1])
from store import Store
path = "lib.py"
db = Store(sys.argv[2])
db.refresh()
db.files[path]["hash"] = "0"*64
for operation in (lambda: db.source(path), lambda: db.prefetch([path])):
    try:
        operation()
    except ValueError as error:
        print(error)
"""
        self.assertEqual(self.call(sys.executable,"-B","-c",probe,ROOT/"lib",self.sha).splitlines(),
                         ["stale: lib.py; run bin/agent index refresh"]*2)

    @unittest.skipUnless(os.getenv("TYPESCRIPT_JS"),"set TYPESCRIPT_JS to local compiler")
    def test_compiler(self):
        (self.repo/"a.ts").write_text("export function read(): number {return 5} export function unrelated(){return 0}\n")
        (self.repo/"b.ts").write_text("import {read as alias} from './a'\nalias()\n")
        (self.repo/"c.ts").write_text("export function read(): number {return 0}\n")
        self.call("git","add",".")
        self.call("git","-c","user.name=T","-c","user.email=t@example.org","commit","-qm","ts")
        sha = self.call("git","rev-parse","HEAD").strip()
        self.agent("index","--sha",sha)
        key = next(r.split()[0] for r in self.agent("analyze","symbols","--sha",sha).splitlines() if "a.ts:" in r)
        self.agent("get","read","--sha",sha,fail=True)
        cmd = ("refs",key,"--sha",sha,"--evidence","proof")
        self.agent(*cmd,fail=True)
        (self.repo/"proof").write_text(self.call("node",ROOT/"lib/typescript.mjs",os.environ["TYPESCRIPT_JS"],"a.ts","b.ts","c.ts"))
        result = self.agent(*cmd)
        self.assertIn("b.ts:2 alias()",result)
        self.assertNotIn("c.ts",result)
        proof = json.loads((self.repo/"proof").read_text())
        proof["rows"].append(["a.ts",1,"c.ts",1,1,"unrelated"])
        (self.repo/"proof").write_text(json.dumps(proof))
        self.assertNotIn("c.ts",self.agent(*cmd))

    @unittest.skipUnless(shutil.which("pdftotext"),"local Poppler required")
    def test_pdf(self):
        text = "BT /F1 16 Tf 30 60 Td (physical text) Tj ET"
        pdf = "%PDF-1.4\n"
        offsets = []
        for i,body in enumerate([
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 100] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>",
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
            f"<< /Length {len(text)} >>\nstream\n{text}\nendstream"],1):
            offsets.append(len(pdf))
            pdf += f"{i} 0 obj\n{body}\nendobj\n"
        start = len(pdf)
        pdf += "xref\n0 6\n0000000000 65535 f \n"+"".join(f"{n:010} 00000 n \n" for n in offsets)
        (self.repo/"example.pdf").write_text(pdf+f"trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n")
        self.agent("index")
        key = next(r.split()[0] for r in self.agent("analyze","toc").splitlines() if "Page 1" in r)
        self.assertIn("physical text",self.agent("get",key))

    def test_renditions(self):
        from zipfile import ZipFile
        for ext,filename in (("docx","word/document.xml"),("pptx","ppt/slides/slide2.xml"),("epub","doc.xhtml")):
            with ZipFile(self.repo/("d."+ext),"w") as out:
                out.writestr(filename,"<root><p>example body</p></root>")
                if ext=="pptx":
                    out.writestr("ppt/slides/slide3.xml","<bad>")
        for ext,text in (("godot","[scene]\nvalue=1"),("xml",'<root>\n<item id="scene"/>\n</root>'),
                         ("jsonc",'{\n// title\n"scene": 1,\n}')):
            (self.repo/("d."+ext)).write_text(text)
        (self.repo/"bad.pdf").write_bytes(b"%PDF-invalid\x00")
        self.agent("index")
        status = self.agent("index","status")
        self.assertIn("slide3.xml",status)
        self.assertIn("unsupported extraction",status)
        toc = self.agent("analyze","toc")
        self.assertGreaterEqual(toc.count("scene"),3)
        keys = [r.split()[0] for r in toc.splitlines() if any("d."+ext in r for ext in ("docx","pptx","epub"))]
        self.assertEqual(self.agent("get",*keys).count("example body"),3)
        import sqlite3
        from contextlib import closing
        with closing(sqlite3.connect(next(self.repo.parent.rglob("index.sqlite")))) as db, db:
            db.execute("UPDATE renditions SET body='changed'")
        self.agent("get",*keys,fail=True)

    def test_watch(self):
        with subprocess.Popen(["bin/agent","index","watch","--interval","0.1"],cwd=self.repo,env=self.env,
                              stdout=subprocess.PIPE,text=True) as proc:
            try:
                import select
                def read():
                    self.assertTrue(select.select([proc.stdout],[],[],5)[0])
                    return proc.stdout.readline()
                self.assertIn("watching",read())
                self.assertIn("watching",self.agent("index","watch-status"))
                self.src.write_text("def fresh(): pass\n")
                self.assertIn("parsed=1",read())
                self.assertIn("fresh",self.agent("analyze","symbols"))
            finally:
                proc.terminate()
        self.assertIn("stopped",self.agent("index","watch-status"))

    def test_formats(self):
        examples = {"rst":"Title\n=====\n", "adoc":"= Title\n", "org":"* Title\n",
                    "html":"<h1>Title</h1>", "json":'{\n"Title":\n "purr schema evidence"\n}',
                    "ipynb":'{"cells":[\n{"id":"Title","cell_type":"markdown",\n "source":["purr notebook evidence"]}\n]}',
                    "yaml":"paths:\n  /Title:\n    get:\n      tags: [demo]\n"}
        for ext,source in examples.items():
            (self.repo/("doc."+ext)).write_text(source)
        (self.repo/"links.md").write_text("# Links\n[a](README.md#pet)\n[b](absent.md)\n[c](README.md#cat)")
        (self.repo/"AGENTS.md").write_text("duplicate rule "*400)
        (self.repo/"docs/agents").mkdir(parents=True)
        for name in ("a.md","b.md"):
            (self.repo/"docs/agents"/name).write_text("duplicate rule "*400)
        self.agent("index")
        for ext in examples:
            self.assertIn("Title",self.agent("analyze","toc","--path","doc."+ext))
        for ext,body in (("json","purr schema evidence"),("ipynb","purr notebook evidence")):
            self.assertIn(body,self.agent("analyze","search",body,"--field","doc","--path",f"doc.{ext}","--preview"))
        for args in (("analyze","bundle","Cat.purr"),("context","purr",".","--budget","4000")):
            packed = self.agent(*args)
            self.assertIn("purr schema evidence",packed)
            self.assertIn("purr notebook evidence",packed)
        self.assertIn("paths > /Title > get",self.agent("analyze","toc","--path","doc.yaml"))
        self.assertIn("links.md:2",self.agent("links","backlinks","pet"))
        self.assertIn("ambiguous",self.agent("links","broken"))
        self.assertIn("absent.md",self.agent("links","broken"))
        self.assertIn("Cat",self.agent("links","orphans","--path","README.md"))
        self.assertIn("duplicate",self.agent("analyze","audit"))

    def test_section_parent_and_whole_file_link_targets(self):
        (self.repo/"topics.md").write_text("# Root\n## First\n## Second\n### Nested\n### Last\n"
                                         "# More\n## More details\n")
        out = self.agent("section","Last","--neighbors")
        headings = [row.split(" section ")[-1] for row in out.splitlines() if " section " in row]
        self.assertEqual(headings[:3],["Root > Second","Root > Second > Nested","Root > Second > Last"])
        self.assertEqual(self.agent("section","First","--neighbors").count(" section Root\n"),1)
        (self.repo/"guide.md").write_text("# Guide\n[read](topics.md)\n")
        out = self.agent("links","orphans")
        self.assertNotRegex(out,r"topics\.md:\d+ (?:Root|More)\n")
        self.assertIn("Root > Second",out)
        self.assertIn("More > More details",out)

    def test_hardening_regressions(self):
        import sqlite3
        from contextlib import closing
        # 1. bin/agent read: env span=1-1 isolation + invalid UTF-8 long line --column progress
        (self.repo/"lines.txt").write_text("one\ntwo\nthree\n")
        env_span = dict(self.env, span="1-1")
        out_span = subprocess.run(["bin/agent","read","lines.txt","1-3"],cwd=self.repo,env=env_span,
                                  capture_output=True,text=True,check=True).stdout
        self.assertIn("3: three",out_span)
        (self.repo/"badutf8.txt").write_bytes(b"\xff"*9000 + b"\n")
        out_utf8 = subprocess.run(["bin/agent","read","badutf8.txt","1-1","--column","1"],cwd=self.repo,env=self.env,
                                  capture_output=True,timeout=5,check=True).stdout
        self.assertIn(b"pass 1- --column ",out_utf8)
        next_col = int(out_utf8.split(b"--column ")[1].split()[0])
        self.assertGreater(next_col, 1)

        # 2. bin/agent find -F under grep fallback (no rg on PATH)
        no_rg = self.repo.parent/"no-rg-bin"
        no_rg.mkdir()
        for tool in ("sh","awk","grep","sed","tr","cat","wc","cut","head","tail","mktemp","rm","dirname","basename","mv","mkdir","cp","sleep","sort","date","sha256sum","cksum"):
            found = shutil.which(tool)
            if found:
                (no_rg/tool).symlink_to(found)
        (self.repo/"lit.txt").write_text("a+b[0]\n")
        env_norg = dict(self.env, PATH=str(no_rg))
        out_find = subprocess.run(["bin/agent","find","-F","a+b[0]","lit.txt"],cwd=self.repo,env=env_norg,
                                  capture_output=True,text=True,check=True).stdout
        self.assertIn("a+b[0]",out_find)

        # 3. bin/agent outline: multi-file + JS Plugin.define nested methods
        (self.repo/"mod.ts").write_text(
            "const add = <T>(x: T) => x\nexport default Plugin.define({\n  setup() {\n    const inner = () => {\n      return 1\n    }\n  },\n})\n"
        )
        out_ts = self.agent("outline","mod.ts")
        self.assertIn("const add = <T>",out_ts)
        self.assertIn("export default Plugin.define",out_ts)
        self.assertIn("setup()",out_ts)
        self.assertIn("const inner =",out_ts)

        # 4. bin/agent branch: non-git refusal, land --base missing arg, control chars, moved-command redirects
        nongit = self.repo.parent/"not-a-git-repo"
        nongit.mkdir()
        r_ng = subprocess.run([str(ROOT/"bin/agent"),"branch","list"],cwd=nongit,env=self.env,capture_output=True,text=True)
        self.assertEqual(r_ng.returncode, 2)
        r_base = subprocess.run([str(ROOT/"bin/agent"),"branch","land","--base"],cwd=self.repo,env=self.env,capture_output=True,text=True)
        self.assertEqual(r_base.returncode, 2)
        subprocess.run([str(ROOT/"bin/agent"),"branch","--branch","ctrl","init","c\x01t","t\x07s"],cwd=self.repo,env=self.env,check=True,capture_output=True)
        status_ctrl = json.loads(subprocess.check_output([str(ROOT/"bin/agent"),"branch","--branch","ctrl","status"],cwd=self.repo,env=self.env,text=True))
        self.assertEqual(status_ctrl["claim"], "c\x01t")
        ledger = next((self.repo/"target/agent/branches").glob("ctrl-*.json"))
        for old, new in (("impact", "graph impact"), ("backlinks", "links backlinks"),
                         ("symbols", "analyze symbols"), ("note", "session note"), ("status", "index status")):
            r_moved = subprocess.run([str(ROOT/"bin/agent"),old,"foo"],cwd=self.repo,env=self.env,capture_output=True,text=True)
            self.assertEqual(r_moved.returncode, 2, (old, r_moved.stderr))
            self.assertIn(f"moved: use bin/agent {new}", r_moved.stderr)

        # 5. structure.py: deep XML/YAML depth cap + duplicate JSON keys
        (self.repo/"deep.xml").write_text("".join(f"<n{i}>" for i in range(150)) + "\nx\n" + "".join(f"</n{i}>" for i in range(149,-1,-1)))
        (self.repo/"deep.yaml").write_text("".join("  "*i + f"k{i}:\n" for i in range(150)) + "  "*150 + "v: 1\n")
        (self.repo/"dup.json").write_text('{\n  "k": 1,\n  "k": 2\n}\n')
        self.agent("index")
        status_deep = self.agent("index","status")
        self.assertIn("depth capped", status_deep)
        dup_toc = self.agent("analyze","toc","--path","dup.json")
        self.assertIn("dup.json:2-2", dup_toc)
        self.assertIn("dup.json:3-3", dup_toc)

        # 6. store.py & cli.py: corrupt cache payload (missing or wrong-typed fields/edges) auto-repairs; corrupt manifest does not wedge invalidate
        db_path = next(self.repo.parent.rglob("index.sqlite"))
        for bad_payload in (
            '[[{}],[],""]',
            '[[{"kind":"fn","q":"f","name":"f","start":1,"end":2,"sig":123,"doc":null,"parent":[]}],[[1,2,3,4]],""]',
        ):
            with closing(sqlite3.connect(db_path)) as db, db:
                db.execute("UPDATE cache SET payload=? WHERE id=(SELECT id FROM cache LIMIT 1)", (bad_payload,))
            self.assertIn("Cat", self.agent("analyze","symbols","--path","lib.py"))
        with closing(sqlite3.connect(db_path)) as db, db:
            db.execute("INSERT OR REPLACE INTO manifests(id, files) VALUES('corrupt-id', '{bad json')")
        self.agent("index","invalidate")
        with closing(sqlite3.connect(db_path)) as db:
            self.assertIsNone(db.execute("SELECT 1 FROM manifests WHERE id='corrupt-id'").fetchone())

        # 7. checks.py: reject node --test --require arbitrary module load
        self.agent("run","--format","check","--","node","--test","--require","/tmp/evil.js","x.test.js",fail=True)

        # 8. resume.py: null verification / null rounds in ledger do not crash log resume
        cur_branch = self.call("git","rev-parse","--abbrev-ref","HEAD").strip()
        subprocess.run([str(ROOT/"bin/agent"), "branch","init","c","t"],cwd=self.repo,env=self.env,check=True,capture_output=True)
        cur_ledger = next(p for p in (self.repo/"target/agent/branches").glob("*.json") if p != ledger)
        cur_ledger.write_text(json.dumps({"branch":cur_branch,"head":self.sha,"verification":None,"rounds":None}))
        out_res = self.agent("log","resume")
        self.assertIn("candidate ", out_res)

        # 9. artifacts.py: missing .raw, argv:[], log batch per-ID error isolation, single [partial capture] header
        (self.repo/"ok.log").write_text("alpha\nbeta\n")
        good_key = self.agent("log","import","ok.log","--kind","log").split("log=")[1].strip()
        log_dir = next(self.repo.parent.rglob("agent-logs"))
        good_json = next(log_dir.rglob(good_key + ".json"))
        bad_id = "f"*32
        (good_json.parent / f"{bad_id}.json").write_text(json.dumps({"complete":True,"hash":"0"*64,"status":"PASS","sha":self.sha,"argv":[],"lines":1,"bytes":1}))
        list_out = self.agent("log","list")
        self.assertIn(good_key, list_out)
        self.assertIn(f"{bad_id} skipped:", list_out)
        batch_out = self.agent("log","batch",bad_id,f"{good_key}:1-1")
        self.assertIn("error:", batch_out)
        self.assertIn("1: alpha", batch_out)
        rec_dir = self.repo / "target/agent-records"
        rec_dir.mkdir(parents=True, exist_ok=True)
        rec_row = (json.dumps({"sessionID":"local","worktree":str(self.repo.resolve()),"ts":1,"tool":"shell","capture":"partial","output":"a\nb\nc\n"})+"\n").encode()
        rec_key = hashlib.sha256(rec_row).hexdigest()[:32]
        (rec_dir/"local.jsonl").write_bytes(rec_row)
        rec_out = self.agent("log","read",rec_key,"--kind","record","--handoff","local")
        self.assertEqual(rec_out.count("[partial capture]"), 1)

    def test_redteam_regressions(self):
        import sqlite3, time
        from contextlib import closing
        # 1. structure.py: no quadratic ReDoS on dot/colon/backtick lines + CRLF fenced code blocks
        (self.repo/"redos.js").write_text("a."*15000 + "b\n`" + "\\`"*4000 + "\n")
        (self.repo/"crlf.md").write_bytes(b"# Top\r\n```py\r\ncode\r\n```\r\n# AfterFence\r\n")
        t0 = time.monotonic()
        self.agent("index")
        self.assertLess(time.monotonic() - t0, 5.0)
        self.assertIn("AfterFence", self.agent("analyze", "toc", "--path", "crlf.md"))

        # 2. data.py: WAL symlink opens mode=ro (not immutable=1) and EXPLAIN is rejected
        wal_dir = self.repo / "wal_real"
        wal_dir.mkdir()
        wal_db = wal_dir / "live.db"
        conn = sqlite3.connect(wal_db)
        try:
            conn.execute("PRAGMA journal_mode=WAL")
            conn.execute("CREATE TABLE t(x INT)")
            conn.execute("INSERT INTO t VALUES (1),(2)")
            conn.commit()
            link_db = self.repo / "live_link.db"
            link_db.symlink_to(wal_db)
            self.assertIn("2", self.agent("data", "live_link.db", "--sql", "SELECT count(*) FROM t"))
            self.agent("data", "live_link.db", "--sql", "EXPLAIN SELECT * FROM t", fail=True)
        finally:
            conn.close()

        # 3. checks.py: Node underscore flag aliases & --redirect-warnings blocked
        for bad in (
            ("node", "--test", "--test_reporter=/tmp/evil.mjs", "a.test.mjs"),
            ("node", "--test", "--experimental_loader=/tmp/evil.mjs", "a.test.mjs"),
            ("node", "--test", "--test_reporter_destination=/tmp/out", "a.test.mjs"),
            ("node", "--test", "--redirect-warnings=/tmp/w", "a.test.mjs"),
            ("cargo", "build", "--timings"),
            ("cargo", "test", "-V"),
        ):
            self.agent("run", "--format", "check", "--", *bad, fail=True)

        # 4. bin/agent: FIFO refused in read --as=cat and -files0-from refused in find --as=find
        fifo = self.repo / "p.fifo"
        os.mkfifo(fifo)
        r_fifo = subprocess.run(["bin/agent", "read", "--as=cat", "p.fifo"], cwd=self.repo, env=self.env,
                                capture_output=True, text=True, timeout=5)
        self.assertNotEqual(r_fifo.returncode, 0)
        self.agent("find", "--as=find", "-files0-from", "/etc/hosts", fail=True)
        self.agent("find", "--as=git", "grep", "--no-index", "Cat", "lib.py", fail=True)
        fifo.unlink()

        # 5. artifacts.py: FIFO in agent-records refused without hanging; newline/surrogate sanitized
        rec_dir = self.repo / "target/agent-records"
        rec_dir.mkdir(parents=True, exist_ok=True)
        os.mkfifo(rec_dir / "fifo_s.jsonl")
        r_arch = subprocess.run(["bin/agent", "log", "list", "--kind", "record", "--handoff", "fifo_s"],
                                cwd=self.repo, env=self.env, capture_output=True, text=True, timeout=5)
        self.assertNotEqual(r_arch.returncode, 0)
        (rec_dir / "fifo_s.jsonl").unlink()
        evil_row = ('{"sessionID":"san","worktree":' + json.dumps(str(self.repo.resolve()))
                    + ',"ts":1,"tool":"sh\\nFORGED","output":"ok\\ud800end"}\n').encode()
        evil_key = hashlib.sha256(evil_row).hexdigest()[:32]
        (rec_dir / "san.jsonl").write_bytes(evil_row)
        listed = self.agent("log", "list", "--kind", "record", "--handoff", "san")
        self.assertEqual(len(listed.strip().splitlines()), 1)
        read_san = self.agent("log", "read", evil_key, "--kind", "record", "--handoff", "san")
        self.assertIn("ok", read_san)

        # 6. bin/agent branch: 260-char branch name works without ENAMETOOLONG
        long_br = "b" * 260
        subprocess.run([str(ROOT/"bin/agent"), "branch", "--branch", long_br, "init", "c", "t"],
                       cwd=self.repo, env=self.env, check=True, capture_output=True)
        st = json.loads(subprocess.check_output([str(ROOT/"bin/agent"), "branch", "--branch", long_br, "status"],
                                                cwd=self.repo, env=self.env, text=True))
        self.assertEqual(st["branch"], long_br)

        # 7. metrics.py: 10k-deep JSON + 10**400 int + lone surrogate do not crash bin/agent branch metrics
        mdir = self.repo / "target/agent-metrics"
        mdir.mkdir(parents=True, exist_ok=True)
        (mdir / "steps.jsonl").write_text(
            "["*10000 + "]"*10000 + "\n"
            + '{"ts":"2026-01-01T00:00:00Z","session":"s1","model":"sonnet","input":' + str(10**400) + '}\n'
        )
        p_met = subprocess.run([str(ROOT/"bin/agent"), "branch", "metrics", "--tools"], cwd=self.repo, env=self.env,
                               capture_output=True, text=True)
        self.assertEqual(p_met.returncode, 0, p_met.stderr)

    def test_t3code_session_auto_and_branch_worktree(self):
        # 1. --session auto uses T3CODE_THREAD_ID and isolates threads; fails without either session env var
        base_env = {k: v for k, v in self.env.items() if k not in ("OPENCODE_SESSION_ID", "T3CODE_THREAD_ID")}
        p_missing = subprocess.run([str(ROOT/"bin/agent"), "session", "note", "--session", "auto", "--focus", "x"],
                                   cwd=self.repo, env=base_env, capture_output=True, text=True)
        self.assertNotEqual(p_missing.returncode, 0)
        self.assertIn("T3 Code", p_missing.stderr + p_missing.stdout)
        env_a = dict(base_env, T3CODE_THREAD_ID="t3-thread-alpha")
        env_b = dict(base_env, T3CODE_THREAD_ID="t3-thread-beta")
        subprocess.run([str(ROOT/"bin/agent"), "session", "note", "--session", "auto", "--focus", "alpha-task"],
                       cwd=self.repo, env=env_a, check=True, capture_output=True)
        snap_a = subprocess.check_output([str(ROOT/"bin/agent"), "session", "snapshot", "--session", "auto"],
                                         cwd=self.repo, env=env_a, text=True)
        snap_b = subprocess.check_output([str(ROOT/"bin/agent"), "session", "snapshot", "--session", "auto"],
                                         cwd=self.repo, env=env_b, text=True)
        self.assertIn("alpha-task", snap_a)
        self.assertNotIn("alpha-task", snap_b)

        # 2. branch --branch <wt-branch> init from main auto-records linked worktree and lands cleanly
        wt = self.repo.parent / "t3-wt-feat"
        self.call("git", "worktree", "add", "-q", "-b", "wt-feat", str(wt), "HEAD")
        (wt / "feat.txt").write_text("hello\n")
        subprocess.run(["git", "-C", str(wt), "add", "feat.txt"], check=True)
        subprocess.run(["git", "-C", str(wt), "-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "feat"], check=True)
        feat_sha = subprocess.check_output(["git", "-C", str(wt), "rev-parse", "HEAD"], text=True).strip()
        p_bad_wt = subprocess.run([str(ROOT/"bin/agent"), "branch", "--branch", "wt-feat", "init", "--worktree",
                                   str(self.repo.parent / "missing-wt"), "c", "t"],
                                  cwd=self.repo, env=self.env, capture_output=True, text=True)
        self.assertEqual(p_bad_wt.returncode, 2)
        p_empty_wt = subprocess.run([str(ROOT/"bin/agent"), "branch", "--branch", "wt-feat", "init", "--worktree", "", "c", "t"],
                                    cwd=self.repo, env=self.env, capture_output=True, text=True)
        self.assertEqual(p_empty_wt.returncode, 2)
        subprocess.run([str(ROOT/"bin/agent"), "branch", "--branch", "wt-feat", "init", "--items", "5", "--owner", "w", "feat", "true"],
                       cwd=self.repo, env=self.env, check=True, capture_output=True)
        st = json.loads(subprocess.check_output([str(ROOT/"bin/agent"), "branch", "--branch", "wt-feat", "status"],
                                                cwd=self.repo, env=self.env, text=True))
        self.assertEqual(Path(st["worktree"]).resolve(), wt.resolve())
        subprocess.run([str(ROOT/"bin/agent"), "branch", "--branch", "wt-feat", "round", "--sha", feat_sha, "reviewer", "ACCEPT", "ok"],
                       cwd=wt, env=self.env, check=True, capture_output=True)
        base_branch = subprocess.check_output(["git", "-C", str(self.repo), "rev-parse", "--abbrev-ref", "HEAD"], text=True).strip()
        land_out = subprocess.check_output([str(ROOT/"bin/agent"), "branch", "--branch", "wt-feat", "land", "--base", base_branch],
                                           cwd=self.repo, env=self.env, text=True)
        self.assertIn(f"landed {feat_sha}", land_out)
        self.assertIn("removed branch wt-feat and worktree", land_out)


class Crates(unittest.TestCase):
    """bin/agent crates against a stub cargo and real Cargo.toml files."""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name).resolve()
        self.workspace = self.tmp/"workspace"
        self.workspace.mkdir()
        self.stub = self.tmp/"stub"
        self.stub.mkdir()
        (self.stub/"cargo").write_text('#!/bin/sh\nprintf "%s\\n" "$*" >"$STUB/args"\nwc -c >"$STUB/stdin"\n'
                                       'if [ -f "$STUB/error" ]; then cat "$STUB/error" >&2; exit 101; fi\n'
                                       'cat "$STUB/metadata.json"\n')
        (self.stub/"cargo").chmod(0o755)
        self.env = dict(os.environ, HOME=str(self.tmp), XDG_CACHE_HOME=str(self.tmp/"cache"), STUB=str(self.stub),
                        PATH=str(self.stub)+os.pathsep+os.environ["PATH"])
        self.packages = []
        self.members = []

    def crate(self, folder, name, tests=(), package="", member=True):
        manifest = self.workspace/folder/"Cargo.toml"
        manifest.parent.mkdir(parents=True, exist_ok=True)
        manifest.write_text(f'[package]\nname = "{name}"\nversion = "0.1.0"\n{package}')
        targets = [dict(kind=["lib"], name=name), dict(kind=["bench"], name="speed")]
        targets += [dict(kind=["test"], name=test) for test in tests]
        self.packages.append(dict(id=f"id-{name}", name=name, manifest_path=str(manifest), targets=targets))
        if member:
            self.members.append(f"id-{name}")
        return manifest

    def crates(self, *args, code=0, raw=False):
        if not raw:
            metadata = dict(packages=self.packages, workspace_members=self.members, workspace_root=str(self.workspace))
            (self.stub/"metadata.json").write_text(json.dumps(metadata))
        run = subprocess.run([ROOT/"bin/agent", "crates", *args], cwd=self.workspace, env=self.env,
                             input="never read by cargo", capture_output=True, text=True, timeout=60)
        self.assertEqual(run.returncode, code, (args, run.stdout, run.stderr))
        self.assertNotIn("Traceback", run.stderr)
        return run.stdout+run.stderr

    def workspace_fixture(self):
        self.crate("tools/Gen", "codegen", ["Snapshot"])
        self.crate("crates/core", "pet-core", ["zoo", "api"])
        self.crate("crates/core", "pet-alias")
        self.crate("crates/manual", "pet-manual", ["suite"], package="autotests = false\n")
        self.crate(".", "pet", ["smoke"], package="autotests = true\n")
        self.crate("vendor/dep", "outside", ["ignored"], member=False)

    def test_listing(self):
        self.workspace_fixture()
        self.assertEqual(self.crates(),
                         ". -> pet -> [smoke]\n"
                         "crates/core -> pet-alias -> []\n"
                         "crates/core -> pet-core -> [api, zoo]\n"
                         "crates/manual -> pet-manual -> [suite] (autotests = false)\n"
                         "tools/Gen -> codegen -> [Snapshot]\n")
        self.assertEqual((self.stub/"args").read_text(), "metadata --locked --offline --no-deps --format-version 1\n")
        self.assertEqual((self.stub/"stdin").read_text().strip(), "0")

    def test_filter(self):
        self.workspace_fixture()
        for wanted, rows in (("TOOLS/", ["codegen"]), ("Pet-Core", ["pet-core"]), ("snap", ["codegen"]),
                             ("zoo", ["pet-core"]), ("crates/", ["pet-alias", "pet-core", "pet-manual"])):
            self.assertEqual([line.split(" -> ")[1] for line in self.crates(wanted).splitlines()], rows, wanted)
        for absent in ("ignored", "speed", "nothing"):
            self.assertEqual(self.crates(absent, code=1), f"no crates matching {absent}\n")
        self.assertIn("no crates matching", self.crates(os.fsdecode(b"\xff"), code=1))

    def test_arguments(self):
        for flag in ("-h", "--help"):
            self.assertIn("usage: bin/agent crates [FILTER]", self.crates(flag))
        for args, problem in ((("--deps",), "unknown option: --deps"), (("a", "b"), "at most one FILTER"),
                              (("--help", "--bogus"), "--help takes no other arguments"),
                              (("pet", "-h"), "-h takes no other arguments"), (("--bogus", "--help"), "unknown option: --bogus"),
                              (("a", "--", "b"), "at most one FILTER")):
            self.assertIn(problem, self.crates(*args, code=2), args)
        self.assertFalse((self.stub/"args").exists())
        self.assertEqual(self.crates(), "no workspace crates\n")
        self.assertEqual(self.crates("--"), "no workspace crates\n")
        self.crate("web-ui", "web-ui")
        self.crate("core", "core")
        for args in (("--", "-ui"), ("--", "-UI")):
            self.assertEqual(self.crates(*args), "web-ui -> web-ui -> []\n")
        self.assertEqual(self.crates("--"), "core -> core -> []\nweb-ui -> web-ui -> []\n")
        self.assertEqual(self.crates("--", "--help", code=1), "no crates matching --help\n")

    def test_cargo_failures(self):
        (self.stub/"error").write_text("error: the lock file needs to be updated but --locked was passed\n")
        output = self.crates(code=1)
        self.assertIn("--locked was passed", output)
        self.assertIn("cargo metadata failed (exit 101)", output)
        (self.stub/"error").unlink()
        (self.stub/"cargo").write_text("#!/bin/sh\necho not-json\n")
        self.assertIn("unexpected cargo metadata output", self.crates(code=1))
        (self.stub/"cargo").unlink()
        (self.stub/"python3").symlink_to(sys.executable)
        self.env["PATH"] = str(self.stub)
        self.assertIn("cannot run cargo", self.crates(code=1))

    def test_bad_metadata_is_never_a_smaller_workspace(self):
        package = dict(id="a", name="a", manifest_path="/w/a/Cargo.toml", targets=[dict(name="t", kind=["test"])])
        good = dict(workspace_root="/w", workspace_members=["a"], packages=[package])
        bad = [[], None, "text"]
        for key, values in (("workspace_root", (None, "", 7, "relative")), ("workspace_members", (None, "a", [1], ["gone"])),
                            ("packages", (None, {}, [], ["a"]))):
            bad += [{**good, key: value} for value in values]
            bad.append({name: value for name, value in good.items() if name != key})
        for key, values in (("id", (None, 1)), ("name", (None, [])), ("manifest_path", (None, 1, "relative/Cargo.toml")),
                            ("targets", (None, {}, ["t"], [dict(kind=["test"])], [dict(name=1, kind=["test"])],
                                         [dict(name="t")], [dict(name="t", kind="test")], [dict(name="t", kind=[1])]))):
            bad += [{**good, "packages": [{**package, key: value}]} for value in values]
        for metadata in bad:
            (self.stub/"metadata.json").write_text(json.dumps(metadata))
            output = self.crates(code=1, raw=True)
            self.assertIn("unexpected cargo metadata output", output, metadata)
            self.assertNotIn("no workspace crates", output, metadata)

    def test_metadata_bytes_are_bounded_and_decoded(self):
        for script, problem in (("head -c 16777217 /dev/zero", "more than 16 MiB"),
                                ("printf '\\377'", "unexpected cargo metadata output"),
                                ("head -c 200000 /dev/zero | tr '\\0' '['", "unexpected cargo metadata output")):
            (self.stub/"cargo").write_text(f"#!/bin/sh\n{script}\n")
            self.assertIn(problem, self.crates(code=1), script)

    def test_duplicate_metadata_entries_and_keys_are_rejected(self):
        package = dict(id="a", name="a", manifest_path="/w/a/Cargo.toml", targets=[])
        dup_pkg = dict(workspace_root="/w", workspace_members=["a"], packages=[package, dict(package, name="b")])
        dup_member = dict(workspace_root="/w", workspace_members=["a", "a"], packages=[package])
        dup_top_key = ('{"workspace_root":"/w","workspace_root":"/x","workspace_members":["a"],'
                       '"packages":[{"id":"a","name":"a","manifest_path":"/w/a/Cargo.toml","targets":[]}]}')
        dup_nested_key = ('{"workspace_root":"/w","workspace_members":["a"],'
                          '"packages":[{"id":"a","name":"a","name":"b","manifest_path":"/w/a/Cargo.toml","targets":[]}]}')
        for raw_json, expected in (
            (json.dumps(dup_pkg), "duplicate package id"),
            (json.dumps(dup_member), "duplicate workspace member"),
            (dup_top_key, "duplicate JSON key 'workspace_root'"),
            (dup_nested_key, "duplicate JSON key 'name'"),
        ):
            (self.stub/"metadata.json").write_text(raw_json)
            output = self.crates(code=1, raw=True)
            self.assertIn("unexpected cargo metadata output", output, expected)
            self.assertIn(expected, output, expected)

    def test_noisy_stderr_is_bounded_without_temp_files(self):
        empty_tmp = self.tmp/"empty-tmp"
        empty_tmp.mkdir()
        self.env["TMPDIR"] = str(empty_tmp)
        fifo_check = (
            'python3 -c "import os, stat, sys; '
            'sys.exit(0 if stat.S_ISFIFO(os.fstat(2).st_mode) else 99)" || exit 99\n'
        )
        # 256 KiB exceeds both the 8 KiB cap and typical OS pipe buffers; stderr must be a pipe (not a temp file).
        (self.stub/"cargo").write_text(
            "#!/bin/sh\n"
            + fifo_check
            + "printf 'ERR_START\\n' >&2\n"
            "head -c 262144 /dev/zero | tr '\\0' 'E' >&2\n"
            "printf '\\nERR_TAIL\\n' >&2\n"
            "exit 101\n"
        )
        output = self.crates(code=1)
        self.assertIn("ERR_START", output)
        self.assertNotIn("ERR_TAIL", output)
        self.assertIn("cargo metadata failed (exit 101)", output)
        self.assertLessEqual(len(output.encode()), 8192)
        self.assertEqual(list(empty_tmp.iterdir()), [])
        # Noisy stderr on exit 0 also drains through a pipe without blocking or writing temp files.
        self.crate("ok", "ok")
        (self.stub/"cargo").write_text(
            "#!/bin/sh\n"
            + fifo_check
            + "head -c 262144 /dev/zero | tr '\\0' 'W' >&2\n"
            'cat "$STUB/metadata.json"\n'
        )
        self.assertEqual(self.crates(), "ok -> ok -> []\n")
        self.assertEqual(list(empty_tmp.iterdir()), [])

    def test_background_helper_holding_stderr_does_not_block(self):
        import signal
        self.crate("ok", "ok")
        started = self.stub/"started"
        release = self.stub/"release"
        helper_pid_file = self.stub/"helper.pid"
        os.mkfifo(started)
        os.mkfifo(release)
        (self.stub/"cargo").write_text(
            "#!/bin/sh\n"
            'python3 -c \'import os, sys; os.close(1)\n'
            'with open(sys.argv[1], "w") as out: out.write(f"{os.getpid()}\\n")\n'
            'with open(sys.argv[2], "r") as gate: gate.read()\n'
            '\' "$STUB/started" "$STUB/release" &\n'
            'read helper_pid < "$STUB/started"\n'
            'printf "%s\\n" "$helper_pid" > "$STUB/helper.pid"\n'
            'cat "$STUB/metadata.json"\n'
        )
        helper_pid = None
        try:
            self.assertEqual(self.crates(), "ok -> ok -> []\n")
            helper_pid = int(helper_pid_file.read_text().strip())
            # Helper is still blocked on release FIFO (holding fd 2 open), proving crates returned before it exited.
            os.kill(helper_pid, 0)
        finally:
            if helper_pid is None and helper_pid_file.exists():
                text = helper_pid_file.read_text().strip()
                if text.isdigit():
                    helper_pid = int(text)
            if helper_pid:
                try:
                    os.kill(helper_pid, signal.SIGTERM)
                except ProcessLookupError:
                    helper_pid = 0  # helper already exited before cleanup

    def test_deep_malformed_root_with_outside_member_has_no_relpath_amplification(self):
        deep_root = "/a" * 32768
        self.assertEqual(len(deep_root), 65536)
        members = []
        packages = []
        for idx in range(50):
            member_id = f"ext-{idx:02}"
            members.append(member_id)
            packages.append(dict(id=member_id, name=member_id, manifest_path=f"/outside/m{idx:02}/Cargo.toml", targets=[]))
        long_id = "ext-long"
        members.append(long_id)
        packages.append(dict(id=long_id, name=long_id, manifest_path="/outside/" + "z" * 5000 + "/Cargo.toml", targets=[]))
        metadata = dict(workspace_root=deep_root, workspace_members=members, packages=packages)
        with patch.object(sys, "path", [str(ROOT/"lib"), *sys.path]):
            from crates import MAX_OUTSIDE_PATH, _workspace_crates
            with patch("os.path.relpath", side_effect=AssertionError("relpath must not run")):
                crates = _workspace_crates(metadata)
        self.assertEqual(len(crates), 51)
        by_name = {crate["name"]: crate for crate in crates}
        for idx in range(50):
            path = by_name[f"ext-{idx:02}"]["path"]
            self.assertEqual(path, f"/outside/m{idx:02}")
            self.assertNotIn("..", path)
        self.assertEqual(len(by_name[long_id]["path"]), MAX_OUTSIDE_PATH)
        self.assertTrue(by_name[long_id]["path"].endswith("..."))
        (self.stub/"metadata.json").write_text(json.dumps(metadata))
        output = self.crates(raw=True)
        self.assertLessEqual(len(output.encode()), 8000)
        self.assertNotIn("../", output)
        self.assertIn("/outside/m00 -> ext-00 -> [] (autotests unknown: Cargo.toml is outside the workspace root)", output)

    def test_unreadable_manifests_are_reported(self):
        linked = self.crate("linked", "linked", package="autotests = false\n")
        linked.rename(linked.with_name("real.toml"))
        linked.symlink_to("real.toml")
        self.crate("broken", "broken").write_text("[package\n")
        folder = self.crate("folder", "folder")
        folder.unlink()
        folder.mkdir()
        self.crate("large", "large", package="#" * (1 << 20))
        self.crate("latin", "latin").write_bytes(b"# \xff\n")
        rows = dict(line.split(" -> [] ") for line in self.crates().splitlines())
        self.assertEqual(rows["broken -> broken"], "(autotests unknown: cannot parse Cargo.toml)")
        self.assertEqual(rows["folder -> folder"], "(autotests unknown: Cargo.toml is not a regular file)")
        self.assertEqual(rows["large -> large"], "(autotests unknown: Cargo.toml is over 1 MiB)")
        self.assertEqual(rows["latin -> latin"], "(autotests unknown: Cargo.toml is not UTF-8)")
        self.assertEqual(rows["linked -> linked"],
                         "(autotests unknown: cannot open Cargo.toml: symlinks are not followed)")

    def test_no_symlinked_parent_and_nothing_outside_the_workspace(self):
        outside = self.tmp/"outside"
        outside.mkdir()
        (outside/"Cargo.toml").write_text('[package]\nautotests = false\n')
        (self.workspace/"away").symlink_to(outside)
        self.crate("deep/real/crate", "inner", package="autotests = false\n")
        (self.workspace/"deep/alias").symlink_to("real")
        for name, path in (("away", self.workspace/"away/Cargo.toml"),
                           ("alias", self.workspace/"deep/alias/crate/Cargo.toml"),
                           ("direct", outside/"Cargo.toml"),
                           ("climb", f"{self.workspace}/../outside/Cargo.toml"),
                           ("dot", f"{self.workspace}/deep/real/crate/Cargo.toml/.")):
            self.packages.append(dict(id=name, name=name, manifest_path=str(path), targets=[]))
            self.members.append(name)
        rows = {line.split(" -> ")[1]: line for line in self.crates().splitlines()}
        refused = "(autotests unknown: cannot open Cargo.toml: symlinks are not followed)"
        for name in ("away", "alias"):
            self.assertTrue(rows[name].endswith(refused), rows[name])
        for name in ("direct", "climb"):
            self.assertTrue(rows[name].endswith("(autotests unknown: Cargo.toml is outside the workspace root)"), rows[name])
        for name in ("inner", "dot"):
            self.assertEqual(rows[name], f"deep/real/crate -> {name} -> [] (autotests = false)")

    def test_symlinked_workspace_root_is_read(self):
        (self.tmp/"link").symlink_to(self.workspace)
        self.workspace = self.tmp/"link"
        self.crate("a", "a", package="autotests = false\n")
        self.assertEqual(self.crates(), "a -> a -> [] (autotests = false)\n")

    def test_one_crate_is_one_line(self):
        self.crate("/".join(["\n" * 137] * 3), "odd", ["cr\rlf", "esc\x1b[2J", "sep\u2028", "lone\udcff"])
        output = self.crates()
        self.assertEqual(len(output.splitlines()), 1, output[:200])
        for escaped in ("\\n\\n", "cr\\rlf", "esc\\x1b[2J", "sep\\u2028", "lone\\udcff"):
            self.assertIn(escaped, output)
        self.assertEqual(self.crates("absent\nline", code=1), "no crates matching absent\\nline\n")

    def test_fallback_without_tomllib(self):
        with patch.object(sys, "path", [str(ROOT/"lib"), *sys.path]):
            from crates import _scan_autotests_disabled
        cases = (
            (True, '[package]\nname = "a"\nautotests = false\n'),
            (True, '# head\n[ package ]  # note\n  autotests=false # why\n'),
            (True, '"autotests" = true\n[workspace]\n[package]\nautotests = false\n'),
            (True, 'package.autotests = false\n'),
            (True, '"package".\'autotests\' = false\n'),
            (True, '[package]\n"autotests" = false\n'),
            (True, "[package]\n'autotests' = false\n"),
            (True, '[package]\n"\\u0061utotests" = false\n'),
            (True, '["\\u0070ackage"]\n"\\U00000061utotests" = false\n'),
            (True, 'package = { name = "a", autotests = false }\n'),
            (True, '[package]\ndescription = """\n[workspace]\n"""\nautotests = false\n'),
            (True, '[package]\ndescription = """\n\\"\\"\\" still in string\n"""\nautotests = false\n'),
            (True, '[package]\ndescription = """line \\\n  cont""""\nautotests = false\n'),
            (True, "[package]\ndescription = '''\n[workspace]\n\\'''\nautotests = false\n"),
            (True, '[package]\ndescription = "ends with backslash \\\\"\nautotests = false\n'),
            (True, '[package.metadata]\nautotests = true\n[package]\nautotests = false # eof'),
            (True, '[package]\nkeywords = [\n  "autotests = true",\n  # [workspace]\n]\nautotests = false\n'),
            (True, '[package]\nautotests = false\n[package.metadata]\nnested = ' + '[' * 65 + '1' + ']' * 65 + '\n'),
            (True, 'a.b.x = 1\n[a.c]\ny = 2\n[package]\nautotests = false\n'),
            (True, '[package]\nautotests = false\n[a.b.c]\nz = 1\n[a]\nb.x = 1\n[a.b.d]\ny = 2\n'),
            (True, '[package]\ncount = 1_000\nratio = -3.14e+2\nwhen = 2026-12-26 10:00:00Z\nautotests = false\n'),
            (False, '[package]\nmetadata.autotests = false\n'),
            (False, '[package]\nautotests = true\n'),
            (False, '[package]\nautotests = "false"\n'),
            (False, '[package]\n# autotests = false\nautotests = true # autotests = false\n'),
            (False, '[workspace]\nautotests = false\n'),
            (False, '[workspace]\npackage.autotests = false\n'),
            (False, '[package.metadata]\nautotests = false\n'),
            (False, '[package]\nmetadata = { autotests = false }\n'),
            (False, '[[bin]]\nautotests = false\n'),
            (False, '[[package]]\nautotests = false\n'),
            (False, '[package]\ndescription = """\nautotests = false\n"""\n'),
            (False, "[package]\ndescription = '''\nautotests = false\n'''\n"),
            (False, '[package]\ndescription = "quoted \\" # [package] autotests = false"\n'),
            (False, "[package]\ndescription = 'literal \\'\nautotests = true\n"),
            (False, ""),
        )
        tomllib = None
        if sys.version_info >= (3, 11):
            import tomllib
        mismatches = []
        for disabled, manifest in cases:
            got = _scan_autotests_disabled(manifest)
            if got is not disabled:
                mismatches.append((manifest, disabled, got))
            if tomllib is not None:
                package = tomllib.loads(manifest).get("package")
                want = isinstance(package, dict) and package.get("autotests") is False
                if got is not want:
                    mismatches.append(("tomllib-parity", manifest, want, got))
        self.assertEqual(mismatches, [])
        invalid_cases = (
            "[package\n",
            '[package]\nname = "unclosed\n',
            "[package]\ndescription = ???\nautotests = false\n",
            "[package]\ncount = 01\nautotests = false\n",
            "[package]\nval = 1.\nautotests = false\n",
            "[package]\nname = \"a\"\nname = \"b\"\nautotests = false\n",
            "[package]\nautotests = false\n[package]\nname = \"a\"\n",
            "[package]\nautotests = false\n[a.b.c]\nz = 1\n[a]\nb.x = 1\n[a.b]\ny = 2\n",
            "a.b.x = 1\n[a.b]\ny = 2\n[package]\nautotests = false\n",
            "b.x = 1\n[b]\ny = 2\n[package]\nautotests = false\n",
            "[package]\nwhen = \u0662\u0660\u0662\u0666-12-26\nautotests = false\n",
            "[package]\na = " + "[" * 200,
        )
        for malformed in invalid_cases:
            with self.assertRaises(ValueError, msg=malformed):
                _scan_autotests_disabled(malformed)
            if tomllib is not None:
                with self.assertRaises(ValueError, msg=f"tomllib-parity: {malformed}"):
                    tomllib.loads(malformed)
        # Without tomllib the command still answers and still reports parse errors.
        with patch.dict(sys.modules, {"tomllib": None}):
            from crates import _autotests_disabled
            self.assertTrue(_autotests_disabled("[package]\nautotests = false\n"))
            with self.assertRaises(ValueError):
                _autotests_disabled("[package]\ndescription = ???\nautotests = false\n")

    def test_output_cap(self):
        def capped(shown=None):
            output = self.crates()
            self.assertLessEqual(len(output.encode()), 8000)
            self.assertLessEqual(len(output.splitlines()), 400)
            rows = output.splitlines()
            self.assertIn("narrow with bin/agent crates FILTER", rows[-1])
            self.assertIn(f"{shown or len(rows)-1} of {len(self.members)} crates shown", rows[-1])
            return rows[:-1]
        for number in range(450):
            self.crate(f"c{number:03}", f"c{number:03}")
        self.assertTrue(all(row.endswith(" -> []") for row in capped()))
        self.packages, self.members = [], []
        for number in range(60):
            self.crate(f"w{number:02}", f"w{number:02}", ["é"*100])
        rows = capped()
        self.assertTrue(rows and all(row.endswith("é]") for row in rows))
        self.packages, self.members = [], []
        suites = [f"é_suite_{number:04}" for number in range(2000)]
        self.crate("huge", "huge", suites)
        self.assertTrue(capped(shown=1)[0].endswith("..."))
        self.packages, self.members = [], []
        self.crate("huge", "huge", suites, package="autotests = false\n")
        row = capped(shown=1)[0]
        self.assertTrue(row.endswith("... (autotests = false)"), row[-60:])
        self.assertGreater(len(row.encode()), 7800)
        self.assertEqual(self.crates("é_suite_1999").count("huge -> huge"), 1)


if __name__ == "__main__":
    unittest.main()
