"""PERF: RET1/BATCH2 deterministic retrieval work and manifest write guards."""
import os
from pathlib import Path
import re
import runpy
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch
import weakref

LIB = Path(__file__).resolve().parents[1]/"lib"
sys.path.insert(0,str(LIB))
cli = runpy.run_path(str(LIB/"cli.py"))
from store import Store, blobs, git
from structure import parse


class Retrieval(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        env = patch.dict(os.environ, XDG_CACHE_HOME=tmp.name, HOME=tmp.name, GIT_CONFIG_NOSYSTEM="1")
        env.start()
        self.addCleanup(env.stop)
        self.addCleanup(os.chdir, Path.cwd())
        repo = Path(tmp.name)/"repo"
        repo.mkdir()
        os.chdir(repo)
        git("init","-q")
        self.db = self.open_store()

    def open_store(self, sha=""):
        db = Store(sha)
        self.addCleanup(db.db.close)
        return db

    def rows(self, command):
        with patch.object(sys,"argv",["agent",*command.split()]):
            args = cli["arguments"]()
        return cli["retrieve"](self.db,args)

    def query(self, command, loads):
        statements = []
        self.db.db.set_trace_callback(statements.append)
        rows = list(self.rows(command))
        self.assertEqual(sum("SELECT payload FROM cache" in s for s in statements),loads,command)
        return rows

    def test_queries(self):
        Path("a.py").write_text("def hit(): pass\ndef hit(): pass\n")
        Path("b.md").write_text("# hit\nbody\n")
        Path("c.txt").write_text("plain\n")
        git("add",".")
        git("-c","user.name=test","-c","user.email=test@example.com","commit","-qm","fixture")
        self.db.refresh()
        self.assertEqual(self.query("text hit --limit 1",0),["a.py:1 def hit(): pass","next --offset 1"])
        for cmd in ("refs hit","analyze columns","analyze endpoints","analyze churn","analyze hotspots"):
            self.query(cmd,0)
        symbols = ["e03d96b141ea8abf a.py:1-1 def hit def hit()",
                   "3b889f1f65e34235 a.py:2-2 def hit def hit()"]
        for cmd in ("analyze symbols","symbol hit .","analyze search hit --lang python","analyze search hit --kind def"):
            self.assertEqual(self.query(cmd,1),symbols)
        self.assertEqual(self.query("section hit --source",2),["@ b.md:1","# hit","body"])
        self.assertEqual(self.query("analyze search hit --kind section",2),self.query("section hit --lang markdown",1))
        self.db.db.execute("DELETE FROM cache WHERE id=?", (self.db.files["c.txt"]["key"],))
        for cmd in ("text hit","analyze churn","analyze symbols","analyze search hit --lang python"):
            with self.assertRaisesRegex(ValueError,"incomplete cache"):
                self.query(cmd,0)
        self.assertEqual(self.query("analyze symbols --path a.py",1),symbols)

    def test_invalid_skipped_payload(self):
        Path("a.py").write_text("def hit(): pass\n")
        Path("b.md").write_text("# hit\n")
        self.db.refresh()
        key = self.db.files["b.md"]["key"]
        for payload in (None, "{", '[[],[],""]\0junk', "null", "{}", "[]", '[[],[],"",0]',
                        '[{},[],""]', '[[],null,""]', '[[],[],false]', '[[],[],"",]'):
            with self.subTest(payload=payload):
                self.db.db.execute("UPDATE cache SET payload=? WHERE id=?", (payload,key))
                for cmd in ("text hit","symbol hit .","analyze search hit --lang python"):
                    with self.assertRaisesRegex(ValueError,"incomplete cache"):
                        self.query(cmd,0)

    def test_exact_work(self):
        class Row(dict):
            reads = 0

            def __getitem__(self, key):
                if key in ("id","q"):
                    Row.reads += 1
                return super().__getitem__(key)

        size, batch = 256, 64
        names = [f"n{i}" for i in range(batch)]
        for lang,kind,commands in (
            ("python","def",["get "+" ".join(names), "analyze bundle "+" ".join(names),
                             "symbol "+",".join(names)+" . --source"]),
            ("markdown","section",["section "+",".join(names)+" --source"]),
        ):
            path = "a.py" if lang=="python" else "a.md"
            self.db.files = {path: dict(lang=lang, issue="")}
            self.db.data = {path: [f"line {i}" for i in range(size)]}
            records = [Row(id=f"id{i}", q=f"q{i}", name=f"n{i}", path=path, lang=lang,
                           kind=kind, start=i+1, end=i+1) for i in range(size)]
            with patch.object(self.db,"records",return_value=[(path,records,[])]):
                for command in commands:
                    Row.reads = 0
                    result = self.query(command,0)
                    if command.startswith("analyze bundle"):
                        self.assertEqual(result.pop(0),"heuristic context")
                    self.assertEqual(result,[line for i in range(batch)
                                             for line in (f"@ {path}:{i+1}",f"line {i}")])
                    self.assertEqual(Row.reads,2*size,command)

    def test_ranking_work(self):
        # PERF: RANK1 — rows without a stem of the query are not split into words.
        # PERF: ID1 — an ID is hashed only for a row that is shown.
        # PERF: GC1 — a query does not pay for garbage collection.
        import gc
        import query
        import store
        Path("a.py").write_text("".join(f"def idle{i}(): pass\n" for i in range(200))+"def parse_header(): pass\ndef parser(): pass\n")
        self.db.refresh()
        split, hashed = [], []
        with patch("query.terms",side_effect=lambda text,real=query.terms: split.append(text) or real(text)):
            with patch("store.digest",side_effect=lambda value,real=store.digest: hashed.append(value) or real(value)):
                rows = list(self.rows("symbol parsing ."))
        self.assertEqual([row.split()[1].partition(":")[0]+" "+row.split()[3] for row in rows],["a.py parse_header","a.py parser"])
        self.assertLessEqual(len(split),10)
        self.assertEqual(len([value for value in hashed if isinstance(value,str)]),2)
        by_id = rows[0].split()[0]
        self.assertEqual(list(self.rows("get "+by_id))[-1],"def parse_header(): pass")
        # The shortcut and a full split agree on every kind of word.
        words = ["Escaping","tokeniters","ΣΑΣ","straßen","HTTPServer","x1y22","classes","runned","ies"]
        for text in words+["_".join(words),"".join(words)]:
            for stem in query.terms(text):
                self.assertIn(stem,text.casefold())
        self.addCleanup(gc.enable)
        with patch.object(sys,"argv",["agent","analyze","tree"]), patch("sys.stdout"):
            gc.enable()
            cli["main"]()
        self.assertFalse(gc.isenabled())

    def test_parse_work(self):
        # PERF: PARSE1 — names and constants of Python are never visited; Rust visits only declarations, imports and calls.
        import rust
        import structure
        text = "x = [1, 2, 3, a, b, c]\n"*300+"def f():\n    g.h(1)\n"
        looked = []
        with patch.object(structure,"getattr",lambda *a: looked.append(a[1]) or getattr(*a),create=True):
            rows,edges,_ = structure.python(text)
        self.assertEqual((len(rows),edges),(1,[("f","call","g.h",302)]))
        self.assertLess(len(looked),300*6)
        if rust.parser:
            seen = []
            def item(*args):
                seen.append(args)
                return args
            rust.extract("const A: u8 = 1 + 2 * 3;\n"*100,item)
            self.assertEqual(len(seen),100)
            nested = "mod a { impl T for S { fn f() { g(h::<u8>()); struct X; } } fn t() { x.y() } }\nfn z() {}\n"
            rows,edges,issue = rust.extract(nested,structure.item)
            self.assertEqual([r["q"] for r in rows],["a","a.S","a.S.f","a.S.f.X","a.t","z"])
            self.assertEqual(edges,[("a.S","base","T",1),("a.S.f","call","g",1),("a.S.f","call","h",1),("a.t","call","x.y",1)])

    def test_index_shares_the_database(self):
        # The write lock is taken per batch, never while files are parsed, and parsed files survive a stop.
        import sqlite3
        import structure
        for i in range(40):
            Path(f"f{i}.py").write_text(f"def f{i}(): pass\n")
        path = self.db.db.execute("PRAGMA database_list").fetchone()[2]
        real, calls = structure.parse, []
        def parse(text, lang):
            calls.append(1)
            with sqlite3.connect(path,timeout=0) as other:
                other.execute("INSERT OR REPLACE INTO sessions VALUES ('other','{}')")
            other.close()
            if len(calls)==30:
                raise KeyboardInterrupt
            return real(text,lang)
        with patch("structure.parse",side_effect=parse), patch("store.time.monotonic",side_effect=range(0,10_000,3)):
            with self.assertRaises(KeyboardInterrupt):
                self.db.refresh()
        self.assertGreaterEqual(self.db.db.execute("SELECT count(*) FROM cache").fetchone()[0],28)

    def test_parallel_parse(self):
        # PERF: PARSE2 — every core parses, with the result of one, also when workers die.
        import store
        jobs = [(f"k{i}",(f"def f{i}(): g({i})\n"*(i+1)).encode(),"python") for i in range(60)]
        jobs += [("bad",b"\xff","python"),("doc",b"PK","docx")]
        want = sorted(store.parse_one(*job) for job in jobs)
        parsed = []
        with patch("store.parse_one",side_effect=lambda *job,real=store.parse_one: parsed.append(job[0]) or real(*job)), \
                patch("os.sched_getaffinity",return_value={0,1,2}):
            self.assertEqual(sorted(store.parse_all(jobs,store.PARALLEL)),want)
            self.assertEqual(parsed,[""] if sys.platform=="linux" else [job[0] for job in jobs])
            parsed.clear()
            self.assertEqual(sorted(store.parse_all(jobs,store.PARALLEL-1)),want)
            self.assertEqual(len(parsed),len(jobs))
        parent = os.getpid()
        def dies(key,raw,lang,real=store.parse_one):
            if key=="k30" and os.getpid()!=parent:
                os._exit(9)
            return real(key,raw,lang)
        with patch("store.parse_one",side_effect=dies), patch("os.sched_getaffinity",return_value={0,1}):
            self.assertEqual(sorted(store.parse_all(jobs,store.PARALLEL)),want)
        with patch("os.fork",side_effect=OSError("no room")):
            self.assertEqual(sorted(store.parse_all(jobs,store.PARALLEL)),want)
        with self.assertRaises(ChildProcessError):
            os.waitpid(-1,os.WNOHANG)

    def test_exact_priorities(self):
        path = "a.py"
        self.db.files = {path: dict(lang="python", issue="")}
        fields = [("solo-id","solo","solo"),("priority-id","actual","actual"),
                  ("other","priority-id","priority-id"),("dup","foo","foo"),("dup","bar","bar")]
        fields += [(f"hit{i}","many" if i%2 else "other","many") for i in range(12)]
        items = [dict(id=key, q=q, name=name, path=path, lang="python", kind="def", start=i, end=i)
                 for i,(key,q,name) in enumerate(fields,1)]
        self.db.data = {path: [f"line {i}" for i in range(1,len(items)+1)]}
        with patch.object(self.db,"records",return_value=[(path,items,[])]):
            self.assertEqual(self.query("get priority-id solo solo-id",0),["@ a.py:2","line 2","@ a.py:1","line 1"])
            with self.assertRaisesRegex(ValueError,"^ambiguous: "+"; ".join(
                    f"hit{i} a.py:{i+6} def {'many' if i%2 else 'other'}" for i in range(10))+"$"):
                self.query("get many",0)
            self.db.files["other.md"] = dict(lang="markdown", issue="heuristic")
            self.assertEqual(self.query("symbol solo . --source",0),["@ a.py:1","line 1"])
            partial = "partial coverage; another definition may exist"
            self.db.files["opaque"] = dict(issue="unreadable")
            for op in ("get","analyze bundle"):
                for args,error in (("dup missing","absent: missing"),("solo missing","absent: missing"),
                                   ("dup","ambiguous: dup a.py:4 def foo; dup a.py:5 def bar$")):
                    with self.assertRaisesRegex(ValueError,error):
                        self.query(f"{op} {args}",0)
            self.assertEqual(self.query("get solo-id",0),["@ a.py:1","line 1"])
            for command in ("get solo","symbol solo . --source"):
                self.assertEqual(self.query(command,0),[partial,"@ a.py:1","line 1"])
            for args,error in (("solo,missing","absent: missing"),("dup,missing","ambiguous: dup a.py:4 def foo; dup a.py:5 def bar$")):
                with self.assertRaisesRegex(ValueError,error):
                    self.query(f"symbol {args} . --source",0)

    def test_pinned_ranges(self):
        for name in "abc":
            Path(f"{name}.py").write_text(f"def fn_{name}():\n    return '{name}'\n")
        git("add",".")
        git("-c","user.name=test","-c","user.email=test@example.com","commit","-qm","fixture")
        self.db = self.open_store(git("rev-parse","HEAD").decode().strip())
        self.db.refresh()
        size = Path("a.py").stat().st_size
        Path("b.py").write_text("wrong revision\n")
        sent, processes = [], []
        popen = subprocess.Popen

        def spawn(*args, **kwargs):
            proc = popen(*args,**kwargs)
            processes.append(proc)
            return proc

        def traced(entries):
            def track():
                for entry in entries:
                    sent.append(entry[0])
                    yield entry
            yield from blobs(track())

        with patch("store.blobs",traced), patch("store.subprocess.Popen",side_effect=spawn):
            self.db.files["c.py"]["hash"] = "wrong"
            self.assertTrue(cli["render"](self.rows("get fn_a fn_b fn_c"),32).endswith("… truncated\n"))
            self.assertEqual(sent,["a.py"])
            self.assertEqual(len(processes),1)
            self.assertEqual(processes[0].poll(),0)
            self.assertTrue(processes[0].stdin.closed and processes[0].stdout.closed)

            self.db.data.clear()
            self.assertEqual(self.query("get fn_b fn_a fn_b",3),[
                "@ b.py:1","def fn_b():","    return 'b'", "@ a.py:1","def fn_a():","    return 'a'"])
            self.assertEqual(sent,["a.py","b.py","a.py"])
            self.assertEqual(len(processes),2)
            self.assertEqual(self.query("analyze range b.py 2-2",0),["@ b.py:2","    return 'b'"])
            with self.assertRaisesRegex(ValueError,"invalid range"):
                self.query("analyze range b.py 1-3",0)
            with self.assertRaisesRegex(ValueError,"hash mismatch"):
                self.query("analyze range b.py 1-1 --hash wrong",0)
            self.assertEqual(len(processes),2)
            with self.assertRaisesRegex(ValueError,"stale: c.py"):
                self.query("get fn_c",3)
            self.assertNotIn("c.py",self.db.data)
            self.assertEqual(len(processes),3)

            # Cap + 1 must fail without reading the oversized body or caching it.
            self.db.data.clear()
            for limit in (size-1,size):
                with patch("store.LIMIT",limit):
                    if limit<size:
                        with self.assertRaisesRegex(ValueError,"unavailable blob"):
                            self.query("analyze range a.py 1-1",0)
                        self.assertNotIn("a.py",self.db.data)
                    else:
                        self.assertEqual(self.query("analyze range a.py 1-1",0),["@ a.py:1","def fn_a():"])
            self.assertEqual(len(processes),5)
            for proc in processes:
                self.assertIsNotNone(proc.poll())
                self.assertTrue(proc.stdin.closed and proc.stdout.closed)

    def test_manifest_commands_skip_parser(self):
        self.db.refresh()
        with patch.dict(sys.modules,structure=None), patch("store.Store",return_value=self.db):
            for command,expected in (("list",self.db.key),("invalidate","invalidated"),("list","absent")):
                with patch.object(sys,"argv",["agent","index",command]):
                    rows = list(cli["run"](cli["arguments"]()))
                self.assertEqual(rows,[expected])

    def test_manifest(self):
        db = self.db
        db.refresh()
        self.assertTrue(self.open_store().exists)
        Path("a.py").write_text("pass\n")
        Path("b.md").write_text("# Title\n")
        db.refresh()
        before = db.db.total_changes
        db.refresh()
        self.assertEqual(db.db.total_changes,before)
        other = self.open_store()
        db.refresh(single="a.py")
        self.assertEqual(list(self.open_store().files),["b.md","a.py"])
        other.refresh()
        self.assertEqual(list(self.open_store().files),["a.py","b.md"])
        before = other.db.total_changes
        other.refresh(single="b.md")
        self.assertEqual(other.db.total_changes,before)
        Path("a.py").write_text("exit\n")
        self.assertEqual(other.refresh(check=True),["a.py"])
        with self.assertRaisesRegex(ValueError,"stale"):
            other.source("a.py")

    def test_native_parse_releases_lines(self):
        class Lines(list):
            pass

        class Text(str):
            def split(self, sep):
                assert sep == "\n"
                lines = Lines(super().split(sep))
                self.lines = weakref.ref(lines)
                return lines

        def backend(text, *args):
            self.assertIsNone(text.lines())
            return [], [], ""

        with patch("structure.python",backend), patch("rust.parser",True), patch("rust.extract",backend):
            for lang in ("python","rust"):
                self.assertEqual(parse(Text("\n"*100),lang),([], [], ""))

    def test_split_once(self):
        class Text(str):
            splits = 0

            def split(self, sep):
                assert sep == "\n"
                self.splits += 1
                return super().split(sep)

        for lang,text in (("yaml","key: value"),("json",'{"key":1}'),("markdown","# key"),("go","func key() {}")):
            source = Text(text)
            self.assertEqual(parse(source,lang)[0][0]["name"],"key")
            self.assertEqual(source.splits,1)

    def test_lazy_pinned_discovery(self):
        Path("a.md").write_text("# early\nhit here\nhit here\n")
        Path("z.md").write_text("# hit\nlate exact\n")
        git("add",".")
        git("-c","user.name=test","-c","user.email=test@example.com","commit","-qm","fixture")
        self.db = self.open_store(git("rev-parse","HEAD").decode().strip())
        self.db.refresh()
        sent = []
        def traced(entries):
            for path,raw in blobs(entries):
                sent.append(path)
                yield path,raw
        with patch("store.blobs",traced):
            for op in ("text","refs"):
                sent.clear()
                self.assertEqual(self.query(f"{op} hit --limit 1",0)[-2:],
                                 ["a.md:2 hit here","next --offset 1"])
                self.assertEqual(sent,["a.md"])
                self.assertFalse(self.db.data)
            sent.clear()
            ranked = self.query("section hit --limit 1",2)
            self.assertIn("z.md:",ranked[0])
            self.assertEqual(ranked[1],"next --offset 1")
            self.assertEqual(sent,["a.md"])
            self.assertIn("omitted=1",self.query("context hit . --limit 1 --budget 500",2)[0])
            self.assertIn("z.md:",self.query("text hit --offset 2",0)[0])

    def test_session_delivery(self):
        from contextlib import ExitStack
        import json
        body = "x"*50+"tail"
        Path("a.txt").write_text(body+"\n")

        def call(command):
            with patch.object(sys,"argv",["agent",*command.split(),"--scope","a.txt","--session","test"]):
                a = cli["arguments"]()
            def open_store(*args):
                db = Store(*args)
                stack.callback(db.db.close)
                return db
            with ExitStack() as stack, patch("store.Store",open_store):
                return cli["present"](cli["run"](a),a.budget,a.json)

        call("index refresh")
        read = "analyze range a.txt 1-1"
        self.assertTrue(json.loads(call(read+" --json --budget 80"))["truncated"])
        self.assertIn(body,call(read+" --budget 80"))
        call("session snapshot")
        self.assertIn("truncated",call(read+" --budget 48"))
        self.assertIn("truncated",call(read+" --budget 68"))
        self.assertIn("truncated",call(read+" --budget 68"))
        self.assertIn("calls=5 suppressed=0 recent misses=0 cached reads=0",call("session stats"))
        self.assertIn(body,call(read))
        self.assertIn("unchanged",call(read+" --json"))
        self.assertIn("reads: range a.txt 1-1",call("session snapshot"))
        self.assertIn(body,call(read+" --json"))
        self.assertIn("unchanged",call(read))
        self.assertIn("calls=9 suppressed=2",call("session stats"))

    def test_warm_manifest_work(self):
        import store
        path = Path("one.py")
        path.write_text("def hello(): pass\n")
        self.db.refresh()
        statements = []
        connect = store.sqlite3.connect

        def traced_connect(*args, **kwargs):
            db = connect(*args, **kwargs)
            db.set_trace_callback(statements.append)
            return db

        with patch("store.sqlite3.connect",traced_connect):
            db = self.open_store()
            self.assertTrue(db.exists)
            with patch.object(db,"settle",wraps=db.settle) as settle, \
                    patch("store.workfile",wraps=store.workfile) as workfile:
                self.assertEqual(db.refresh(),[])
                self.assertEqual(db.refresh(check=True),[])
                self.assertEqual(workfile.call_count,2)
                settle.assert_not_called()
            self.assertFalse([s for s in statements if s.startswith(("CREATE","INSERT","UPDATE","DELETE"))])
            self.assertEqual(db.db.total_changes,0)
            path.write_text("def newer(): pass\n")
            self.assertEqual(db.refresh(check=True),[str(path)])
            self.assertEqual(db.db.total_changes,0)
            db.db.execute("DROP TABLE sessions")
            statements.clear()
            reopened = self.open_store()
            self.assertEqual(reopened.files,db.files)
            self.assertTrue(any("CREATE TABLE IF NOT EXISTS sessions" in s for s in statements))

    def test_page_only_formats_visible_candidates(self):
        import store
        path = Path("many.py")
        path.write_text("".join(f"def name{i}(): pass\n" for i in range(600)))
        self.db.refresh()
        with patch("store.digest",wraps=store.digest) as hashing:
            page = list(self.rows("analyze symbols --offset 400 --limit 2"))
        self.assertIn("name400",page[0])
        self.assertIn("name401",page[1])
        self.assertEqual(page[2],"next --offset 402")
        self.assertEqual(hashing.call_count,3)
        self.assertIn("name599",list(self.rows("analyze symbols --offset 599"))[0])
        self.assertEqual(list(self.rows("analyze symbols --offset 600")),["absent"])

    def test_ranking_reads_each_field_once(self):
        from query import ranked

        class Row(dict):
            reads = []

            def __getitem__(self,key):
                if key in ("name","q","doc","sig"):
                    self.reads.append(key)
                return super().__getitem__(key)

        row = Row(name="CacheReader",q="CacheReader",sig="CacheReader()",doc="",kind="section",
                  path="a.md",start=1,end=2)
        for field in ("all","name","qualified","signature"):
            row.reads.clear()
            self.assertEqual(ranked(lambda _: ["CacheReader","words"],[row],"caches",False,field),[(60,row)])
            self.assertCountEqual(row.reads,["name","q","doc","sig"])
        self.assertEqual(ranked(lambda _: ["ordinary","words"],[row],"caches",False,"doc"),[])

    def test_markdown_parser_regex_work(self):
        import structure
        fixture = ["# First","\r","````py\r","# inside"," ```\r"," ````\r","Second","------"]
        compile_pattern = re._compile
        for count in (0,1,1000,4000):
            with patch("structure.re._compile",wraps=compile_pattern) as dispatch:
                rows,edges,issue = structure.sections(fixture + ["ordinary"]*count,"markdown")
            self.assertEqual([(r["q"],r["start"],r["body"],r["end"]) for r in rows],
                             [("First",1,6,8+count),("First > Second",7,8+count,8+count)])
            self.assertEqual((edges,issue),([],""))
            self.assertLessEqual(dispatch.call_count,5)
        with patch("structure.re._compile",wraps=compile_pattern) as dispatch:
            rows,_,issue = structure.sections(["# First","x"*(2_000_000-8)],"markdown")
        self.assertEqual([(r["name"],r["body"]) for r in rows],[("First",2)])
        self.assertEqual(issue,"")
        self.assertLessEqual(dispatch.call_count,4)

    def test_markdown_link_regex_work(self):
        import links
        self.db.files = {"a.md": {}, "target file.md": {}}
        for count in (0,1,1000,4000):
            lines = (["# Source"] + ["ordinary prose"]*count +
                     ["[inline](target%20file.md#here)", "[label][ref]", "[ref]: #source",
                      "[bad](a.md#%FF)", "```\r", "[fenced](missing.md)", "```\r"])
            self.db.data = {"a.md": lines}
            sections = [dict(path="a.md",lang="markdown",name="Source",start=1,body=len(lines),q="Source",id="id")]
            with patch("links.REF_DEF",wraps=links.REF_DEF) as definitions, \
                    patch("links.INLINE_LINK",wraps=links.INLINE_LINK) as inline, \
                    patch("links.REF_LINK",wraps=links.REF_LINK) as references:
                rows = list(links.links(self.db,sections,"links",""))
            self.assertEqual(rows[1:],[
                f"missing anchor a.md:{count+2} -> target file.md#here",
                f"linked a.md:{count+3} -> a.md#source",
                f"missing anchor a.md:{count+5} -> a.md#�",
            ])
            self.assertEqual((definitions.match.call_count,inline.findall.call_count,references.findall.call_count),(1,2,1))

    def test_diff_matches_duplicate_names_in_order_with_linear_work(self):
        from changes import compare

        class Row(dict):
            reads = 0

            def __getitem__(self,key):
                if key=="q":
                    Row.reads += 1
                return super().__getitem__(key)

        def row(name,index,path="a.py"):
            return Row(name=name,q=name,kind="def",path=path,start=index,end=index)

        old = self.db
        new = self.open_store()
        old.data["a.py"] = ["same","old","def old_name(): return 1","def removed(): return 2"]
        new.data["b.py"] = ["same","new","def new_name(): return 1","def added(): return 3"]
        before = [row("duplicate",1),row("duplicate",2),row("old_name",3),row("removed",4)]
        after = [row("duplicate",1,"b.py"),row("new_name",3,"b.py"),
                 row("added",4,"b.py"),row("duplicate",2,"b.py")]
        self.assertEqual(list(compare(old,new,before,after)),[
            ("moved",before[0],after[0]),("changed",before[1],after[3]),("rename?",before[2],after[1]),
            ("removed",before[3],None),("added",None,after[2]),
        ])
        for count in (1,64,2048):
            before = [row(str(i),1) for i in range(count)]
            Row.reads = 0
            self.assertEqual(list(compare(old,old,before,reversed(before))),[])
            self.assertEqual(Row.reads,2*count)

    def test_data_duplicate_headers_keep_linear_suffix_work(self):
        from data import names

        class Header(str):
            formats = 0

            def strip(self):
                return Header(super().strip())

            def replace(self,*args):
                return Header(super().replace(*args))

            def __format__(self, spec):
                Header.formats += 1
                return super().__format__(spec)

        self.assertEqual(names([" Straße ", "STRASSE_2", "STRASSE", "Straße",
                                "strasse_3", "", "column6", "name\0"]),
                         ["Straße","STRASSE_2","STRASSE_3","Straße_4","strasse_3_2","column6","column6_2","name\\0"])
        for count in (1,64,8192):
            Header.formats = 0
            self.assertEqual(names([Header("One")]*count), ["One",*(f"One_{i}" for i in range(2,count+1))])
            self.assertEqual(Header.formats,count-1)

    def test_graph_counts_do_not_copy_edges(self):
        import tracemalloc
        from query import graph_query

        row = dict(name="target",q="target",kind="def",path="a.py",start=1)
        for count in (0,1,16_000):
            records = [("a.py",[row],[("", "call", "pkg::target", 2)]*count)]
            tracemalloc.start()
            try:
                result = list(graph_query("importance",records,[row],"",1))
                _, peak = tracemalloc.get_traced_memory()
            finally:
                tracemalloc.stop()
            self.assertEqual(result[-1],f"{count} call sites target a.py:1")
            self.assertLess(peak,64_000)

    def test_crate_manifest_work_stops_at_the_byte_cap(self):
        import crates
        note = " (autotests = false)"
        crate = dict(path="pkg/Cargo.toml",name="café",tests=["x"],root="/",steps=["pkg","Cargo.toml"])
        with patch("crates._autotests_note",return_value=note) as opened:
            self.assertEqual(crates._capped([crate]),["pkg/Cargo.toml -> café -> [x]"+note])
            self.assertEqual(opened.call_count,1)
            for count in (2,crates.MAX_LINES,crates.MAX_LINES+1):
                opened.reset_mock()
                long = dict(crate,tests=["é"*crates.MAX_BYTES])
                rows = crates._capped([long]+[crate]*(count-1))
                self.assertEqual(len(rows),2)
                self.assertTrue(rows[0].startswith("pkg/Cargo.toml -> café -> [é"))
                self.assertTrue(rows[0].endswith("..."+note))
                self.assertEqual(rows[1],crates.CUT.format(lines=crates.MAX_LINES,bytes=crates.MAX_BYTES,shown=1,total=count))
                self.assertEqual(opened.call_count,1)

    def test_resume_requires_planned_command(self):
        import resume
        ledger = dict(verified_sha="tip",verified_cmd="cargo test --lib")
        with patch.object(resume,"git",return_value=b"tip"), patch.object(resume,"clean",return_value=True), \
                patch.object(resume,"current"), patch.object(resume,"status") as status:
            for planned in (None,"cargo test --bins",ledger["verified_cmd"]):
                status.return_value = dict(ledger,verify=planned)
                packet = list(resume.packet(None,None))
                self.assertEqual("verified: cargo test --lib" in packet,planned==ledger["verified_cmd"])
                if planned!=ledger["verified_cmd"]:
                    self.assertIn("blockers: no matching verification",packet)


if __name__=="__main__":
    unittest.main()
