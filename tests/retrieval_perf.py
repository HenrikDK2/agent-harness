"""PERF: RET1 deterministic query work and manifest write guards."""
import os
from pathlib import Path
import re
import runpy
import sys
import tempfile
import unittest
from unittest.mock import patch
import weakref

BIN = Path(__file__).resolve().parents[1]/"bin"
entry = re.search(r"retrieval/[\w]+\.py", (BIN/"agent").read_text())
cli = runpy.run_path(str(BIN/entry[0]))
from store import Store, git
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

    def open_store(self):
        db = Store()
        self.addCleanup(db.db.close)
        return db

    def query(self, command, loads):
        statements = []
        self.db.db.set_trace_callback(statements.append)
        with patch.object(sys,"argv",["agent",*command.split()]):
            rows = list(cli["retrieve"](self.db,cli["arguments"]()))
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
            def splitlines(self):
                lines = Lines(super().splitlines())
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

            def splitlines(self):
                self.splits += 1
                return super().splitlines()

        for lang,text in (("yaml","key: value"),("json",'{"key":1}'),("markdown","# key"),("go","func key() {}")):
            source = Text(text)
            self.assertEqual(parse(source,lang)[0][0]["name"],"key")
            self.assertEqual(source.splits,1)


if __name__=="__main__":
    unittest.main()
