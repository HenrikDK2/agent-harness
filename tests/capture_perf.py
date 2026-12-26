"""CAP1/CAP2: deterministic work bounds and output parity for capture and log lookup."""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import call, patch

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"bin/retrieval"))
import artifacts
import cargo


START = b"running 1 test\n"
PASS = b"test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured\n"
FAIL = b"test result: FAILED. 0 passed; 1 failed; 0 ignored;\n"


class Needle(str):
    folds = 0

    def casefold(self):
        self.folds += 1
        return super().casefold()


def lookup(*args,kind="",limit=400,offset=0):
    return artifacts.lookup(SimpleNamespace(args=args,handoff="session",kind=kind,limit=limit,offset=offset))


def summarize(path,raw,*,code=0,timeout=False,flags=()):
    path.write_bytes(raw)
    meta = dict(timeout=timeout,exit=code,argv=["cargo","test",*flags])
    evidence = cargo.summarize(path,meta)
    summary = tuple(meta[key] for key in ("status","passed","failed","ignored","warnings","suites"))
    return summary,evidence


class CapturePerf(unittest.TestCase):
    def test_noisy_failure(self):
        noise = b"warning: noisy\n  --> other.rs:99:2\n"*100
        signals = [b"test broken ... FAILED",b"thread 'broken' panicked at src/lib.rs:22:4:",
                   b"expected 17 overlays",b"error[E0308]: wrong type",b"  --> src/main.rs:11:3"]
        with TemporaryDirectory() as tmp:
            raw = START+noise+b"\n".join(signals)+b"\n"+noise+FAIL
            status,lines = summarize(Path(tmp)/"log",raw,code=101)
            self.assertEqual(status,("FAILED",0,1,0,200,1))
            self.assertLessEqual(len(lines),10)
            for signal in signals:
                self.assertIn(signal.decode(),"\n".join(lines))

    def test_debug_regex_budget(self):
        with TemporaryDirectory() as tmp, patch.object(cargo,"START",wraps=cargo.START) as start, \
                patch.object(cargo,"RESULT",wraps=cargo.RESULT) as result, \
                patch.object(cargo,"EVIDENCE",wraps=cargo.EVIDENCE) as evidence:
            debug = (b"DEBUG module: "+b"x"*80+b"\n")*100000
            self.assertEqual(summarize(Path(tmp)/"log",START+debug+PASS),(("PASS",1,0,0,0,1),[]))
            self.assertEqual(start.mock_calls,[call.match("running 1 test")])
            self.assertEqual(result.mock_calls,[call.match(PASS.decode().rstrip())])
            self.assertEqual(evidence.mock_calls,[])

    def test_suite_order_and_counts(self):
        two = b"running 2 tests\n"
        double = PASS.replace(b"1 passed",b"2 passed")
        with TemporaryDirectory() as tmp:
            path = Path(tmp)/"log"
            for raw in (START+double+two+PASS, START+two+PASS+double, PASS+START+two+double):
                with self.subTest(raw=raw):
                    self.assertEqual(summarize(path,raw)[0],("BLOCKED",3,0,0,0,2))
                    self.assertEqual(summarize(path,raw,code=1)[0],("FAILED",3,0,0,0,2))
            ignored = double.replace(b"0 ignored",b"1 ignored")
            self.assertEqual(summarize(path,START+ignored+two+PASS)[0],("BLOCKED",3,0,1,0,2))
            self.assertEqual(summarize(path,START+PASS+two+double),(("PASS",3,0,0,0,2),[]))

    def test_unicode_diagnostics(self):
        lines = ["erroré","error!","\u2003left: λ","x right:","  right:", "failures:",
                 "x --> y","x FAILED","thread panicked at x","context"]
        with TemporaryDirectory() as tmp:
            raw = "running １ test\n"+"\n".join(lines)+"\n"
            expected = [f"{i}: {line}" for i,line in enumerate(lines,2) if i not in (2,5)]
            self.assertEqual(summarize(Path(tmp)/"log",raw.encode()+PASS),(("PASS",1,0,0,0,1),expected))

    def test_summary_work(self):
        with TemporaryDirectory() as tmp, patch.object(cargo,"re",wraps=cargo.re) as dispatch, \
                patch.object(cargo,"ANSI",wraps=cargo.ANSI) as ansi, \
                patch.object(cargo,"_label",wraps=cargo._label) as label:
            path = Path(tmp)/"capture"
            prefix = START+b"plain output from a test\n"*100000
            colored = b"\x1b[32m"+PASS.rstrip()+b"\x1b[0m\n"
            self.assertEqual(summarize(path,prefix+colored),(("PASS",1,0,0,0,1),[]))
            self.assertEqual(len(dispatch.mock_calls),0)
            self.assertEqual(ansi.sub.call_count,1)
            self.assertEqual(label.call_count,0)

            tail = b"head\n \n"+b"z"*300+b"\n\x1b[0m\nbad\xff  "
            status,lines = summarize(path,prefix+tail,code=9)
            self.assertEqual(status,("FAILED",0,0,0,0,0))
            self.assertEqual(lines,["excerpt:","100002: head","100004: "+"z"*240,"100006: bad\ufffd"])
            self.assertEqual(label.call_count,3)

            label.reset_mock()
            payload = b"panicked at fixture\n\n" + b"assertion mismatch\n"*12 + FAIL
            status,lines = summarize(path,prefix+payload)
            self.assertEqual(status,("FAILED",0,1,0,0,1))
            self.assertEqual(lines,["100002: panicked at fixture","100003: "]+
                             [f"{i}: assertion mismatch" for i in range(100004,100012)])
            self.assertEqual(label.call_count,10)

    def test_summary_parity(self):
        zero_fail = FAIL.replace(b"1 failed",b"0 failed")
        cases = [
            (b"",{},("UNKNOWN",0,0,0,0,0),["excerpt:"]),
            (PASS,{},("UNKNOWN",1,0,0,0,1),["excerpt:","1: "+PASS.decode().rstrip()]),
            (START*2+PASS,{},("UNKNOWN",1,0,0,0,1),
             ["excerpt:","1: running 1 test","2: running 1 test","3: "+PASS.decode().rstrip()]),
            (START+FAIL,{"code":-9,"timeout":True},("TIMEOUT",0,1,0,0,1),["2: "+FAIL.decode().rstrip()]),
            (START+zero_fail,{},("FAILED",0,0,0,0,1),["2: "+zero_fail.decode().rstrip()]),
            (START+b"test k ... FAILED\n"+PASS,{},("FAILED",1,0,0,0,1),["2: test k ... FAILED"]),
            (b"\x1b[1;31merror:\x1b[0m aborted   \r\n",{},("FAILED",0,0,0,0,0),["1: error: aborted"]),
            (START+b"warning: first\nwarning[code]: second\n"+PASS+START+PASS,{},("PASS",2,0,0,2,2),[]),
        ]
        blocked = [
            (b"running 0 tests\n"+PASS.replace(b"1 passed",b"0 passed"),{},0,0),
            (START+PASS.replace(b"0 ignored",b"1 ignored"),{},1,1),
            (b"running 2 tests\n"+PASS,{},1,0),
        ]
        blocked.extend((START+PASS,{"flags":[flag]},1,0) for flag in ("--no-run","--list","--skip=k"))
        for raw,options,passed,ignored in blocked:
            cases.append((raw,options,("BLOCKED",passed,0,ignored,0,1),
                          ["excerpt:",*(f"{i}: {line}" for i,line in enumerate(raw.decode().splitlines(),1))]))
        with TemporaryDirectory() as tmp:
            for raw,options,status,evidence in cases:
                with self.subTest(raw=raw,options=options):
                    self.assertEqual(summarize(Path(tmp)/"capture",raw,**options),(status,evidence))

    def test_run_lookup_work_and_verification(self):
        payload = "start\nStraße\nline three\nstrasse\nline five\n".encode()+b"padding\n"*64+b"bad\xff"
        with TemporaryDirectory() as tmp, patch.dict(os.environ,XDG_CACHE_HOME=tmp), \
                patch.object(artifacts,"git",return_value=b"/linked/worktree\n"):
            folder = artifacts.directory("session")
            folder.mkdir(parents=True)
            pending = folder/"staged"
            pending.write_bytes(payload)
            key = artifacts.publish(pending,dict(complete=True,hash=artifacts.checksum(pending),lines=70))
            raw = folder/(key+".raw")
            scan = []
            verified = []
            open_path = Path.open

            class TrackedRaw:
                def __init__(self,stream):
                    self.stream = stream

                def read(self,size):
                    chunk = self.stream.read(size)
                    verified.append(len(chunk))
                    return chunk

                def __iter__(self):
                    for line in self.stream:
                        scan.append(line)
                        yield line

            @contextmanager
            def tracked(stream):
                with stream:
                    yield TrackedRaw(stream)

            def opened(path,*args,**kwargs):
                stream = open_path(path,*args,**kwargs)
                return tracked(stream) if path==raw else stream

            with patch.object(Path,"open",opened):
                lines = list(lookup("read",key,"4-5","1-2","2-3"))
            self.assertEqual(lines,["1: start","2: Straße","3: line three","4: strasse","5: line five"])
            self.assertEqual(scan,payload.splitlines(keepends=True)[:5])
            self.assertEqual(sum(verified),len(payload))
            self.assertEqual(list(lookup("read",key,"70-70")),["70: bad\ufffd"])
            with self.assertRaisesRegex(ValueError,"range outside log"):
                next(lookup("read",key,"1-1","71-71"))

            needle = Needle("STRASSE")
            self.assertEqual(list(lookup("find",needle,key,limit=1)),[f"{key}:2 Straße","next --offset 1"])
            self.assertEqual(needle.folds,1)
            self.assertEqual(list(lookup("find",needle,key,limit=1,offset=1)),[f"{key}:4 strasse"])
            self.assertEqual(needle.folds,2)

            raw.write_bytes(payload[:-1]+b"x")
            with self.assertRaisesRegex(ValueError,"incomplete or changed artifact"):
                next(lookup("read",key,"1-1"))
            with self.assertRaisesRegex(ValueError,"incomplete or changed artifact"):
                next(lookup("find",needle,key,limit=1))

    def test_archived_lookup_work_and_scope(self):
        with TemporaryDirectory() as tmp:
            repo = Path(tmp)/"primary"
            root = Path(tmp)/"linked"
            rev_parse = {"--show-toplevel":f"{root}\n".encode(),"--git-common-dir":f"{repo}/.git\n".encode()}
            for kind,rel in (("record","agent-records/session.jsonl"),("profile","agent-metrics/steps.jsonl")):
                with self.subTest(kind=kind):
                    path = repo/"target"/rel
                    path.parent.mkdir(parents=True,exist_ok=True)
                    row = dict(sessionID="session",worktree=str(root),output="first\nStraße\nstrasse")
                    other = [dict(row,sessionID="other"),dict(row,worktree=str(repo))]
                    data = [(json.dumps(r,ensure_ascii=False)+"\n").encode() for r in [*other,row]]
                    path.write_bytes(b"".join(data))
                    key = artifacts.digest(data[-1])[:32]
                    needle = Needle("STRASSE")
                    with patch.object(artifacts,"git",side_effect=lambda _,option: rev_parse[option]) as git:
                        lines = list(lookup("find",needle,kind=kind))
                    self.assertEqual(git.call_args_list,[
                        call("rev-parse","--show-toplevel"),call("rev-parse","--git-common-dir")])
                    self.assertEqual(needle.folds,1)
                    expected = [f"{key}:1 {data[-1].decode().strip()}"] if kind=="profile" else [
                        f"{key}:2 Straße",f"{key}:3 strasse"]
                    self.assertEqual(lines,expected)

    def test_retrieval_edge_cases(self):
        import io, zipfile
        import checks, digest, extract, links
        # Bare --> without location text must not raise TypeError in digest.
        rendered = digest.report("error[E0308]: mismatch\n  --> \n", ["cargo", "check"], 1, "a" * 32)
        self.assertIn("error[E0308]: mismatch", rendered)
        # ANSI-colored TAP output must still parse counts cleanly.
        with TemporaryDirectory() as tmp:
            log = Path(tmp)/"tap.raw"
            log.write_text("\x1b[32m# tests 3\n# pass 3\n# fail 0\n# cancelled 0\n# skipped 0\n# todo 0\x1b[0m\n", encoding="utf-8")
            meta = {"exit": 0, "timeout": False, "id": "a" * 32, "lines": 6, "bytes": 80}
            checks.summary(log, "tap", meta)
        self.assertEqual((meta["status"], meta["passed"], meta["failed"]), ("PASS", 3, 0))
        # Markdown links inside fenced code blocks must be ignored; query strings stripped.
        class StubDB:
            def __init__(self, sources):
                self._sources = sources
                self.files = set(sources)
            def prefetch(self, _paths):
                pass
            def source(self, path):
                return self._sources[path]
        md_lines = ["# Title", "```", "[fake](missing.md)", "```", "[real](docs/guide.md?v=1#sec)"]
        items = [
            {"id": "1" * 16, "lang": "markdown", "path": "README.md", "name": "Title", "start": 1, "body": len(md_lines)},
            {"id": "2" * 16, "lang": "markdown", "path": "docs/guide.md", "name": "Sec", "start": 1, "body": 1},
        ]
        found = list(links.links(StubDB({"README.md": md_lines, "docs/guide.md": ["# Sec"]}), items, "links", "README.md"))
        self.assertTrue(any("docs/guide.md#sec" in row for row in found), found)
        self.assertFalse(any("missing.md" in row for row in found), found)
        with self.assertRaises(ValueError):
            list(links.links(StubDB({}), [], "backlinks", ""))
        # Zip-bomb DOCX member exceeding extract.MAX must stop at the expanded size limit.
        with self.assertRaisesRegex(ValueError, "expanded size limit"):
            extract._read_bounded(io.BytesIO(b"A" * 100), 50)
        buf = io.BytesIO()
        with zipfile.ZipFile(buf, "w", compression=zipfile.ZIP_DEFLATED) as zf:
            zf.writestr("word/document.xml", "A" * (extract.MAX + 1024))
        text, issue = extract.extract(buf.getvalue(), "docx")
        self.assertEqual(text, "")
        self.assertIn("expanded size limit", issue)


if __name__=="__main__":
    unittest.main()
