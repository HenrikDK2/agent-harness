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

BIN = Path(__file__).resolve().parents[1]/"bin"
sys.path.insert(0,str(BIN/"retrieval"))
cli = runpy.run_path(str(BIN/"retrieval/cli.py"))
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
        for cmd in ("refs hit","columns","endpoints","churn","hotspots"):
            self.query(cmd,0)
        symbols = ["e03d96b141ea8abf a.py:1-1 def hit def hit()",
                   "3b889f1f65e34235 a.py:2-2 def hit def hit()"]
        for cmd in ("symbols","symbol hit .","search hit --lang python","search hit --kind def"):
            self.assertEqual(self.query(cmd,1),symbols)
        self.assertEqual(self.query("section hit --source",2),["@ b.md:1","# hit","body"])
        self.assertEqual(self.query("search hit --kind section",2),self.query("section hit --lang markdown",1))
        self.db.db.execute("DELETE FROM cache WHERE id=?", (self.db.files["c.txt"]["key"],))
        for cmd in ("text hit","churn","symbols","search hit --lang python"):
            with self.assertRaisesRegex(ValueError,"incomplete cache"):
                self.query(cmd,0)
        self.assertEqual(self.query("symbols --path a.py",1),symbols)

    def test_invalid_skipped_payload(self):
        Path("a.py").write_text("def hit(): pass\n")
        Path("b.md").write_text("# hit\n")
        self.db.refresh()
        key = self.db.files["b.md"]["key"]
        for payload in (None, "{", '[[],[],""]\0junk', "null", "{}", "[]", '[[],[],"",0]',
                        '[{},[],""]', '[[],null,""]', '[[],[],false]', '[[],[],"",]'):
            with self.subTest(payload=payload):
                self.db.db.execute("UPDATE cache SET payload=? WHERE id=?", (payload,key))
                for cmd in ("text hit","symbol hit .","search hit --lang python"):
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
            ("python","def",["get "+" ".join(names), "bundle "+" ".join(names),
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
                    if command.startswith("bundle"):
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
        with patch.object(sys,"argv",["agent","tree"]), patch("sys.stdout"):
            gc.enable()
            cli["main"]()
        self.assertFalse(gc.isenabled())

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
            for op in ("get","bundle"):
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
            self.assertEqual(self.query("range b.py 2-2",0),["@ b.py:2","    return 'b'"])
            with self.assertRaisesRegex(ValueError,"invalid range"):
                self.query("range b.py 1-3",0)
            with self.assertRaisesRegex(ValueError,"hash mismatch"):
                self.query("range b.py 1-1 --hash wrong",0)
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
                            self.query("range a.py 1-1",0)
                        self.assertNotIn("a.py",self.db.data)
                    else:
                        self.assertEqual(self.query("range a.py 1-1",0),["@ a.py:1","def fn_a():"])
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

        call("index")
        read = "range a.txt 1-1"
        self.assertTrue(json.loads(call(read+" --json --budget 80"))["truncated"])
        self.assertIn(body,call(read+" --budget 80"))
        call("snapshot")
        self.assertIn("truncated",call(read+" --budget 48"))
        self.assertIn("truncated",call(read+" --budget 68"))
        self.assertIn("truncated",call(read+" --budget 68"))
        self.assertIn("calls=5 suppressed=0 recent misses=0 cached reads=0",call("stats"))
        self.assertIn(body,call(read))
        self.assertIn("unchanged",call(read+" --json"))
        self.assertIn("reads: "+read,call("snapshot"))
        self.assertIn(body,call(read+" --json"))
        self.assertIn("unchanged",call(read))
        self.assertIn("calls=9 suppressed=2",call("stats"))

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
