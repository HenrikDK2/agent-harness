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

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"lib"))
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

    def test_cargo_lock_serialization_and_safety(self):
        import fcntl, os, shutil, threading
        import capture
        base_env = {k: v for k, v in os.environ.items() if k not in ("HARNESS_CARGO_LOCK", "HARNESS_CLOUD", "CLAUDE_CODE_REMOTE")}
        # 1. Env matrix: off-cloud defaults ON, cloud skips, explicit overrides win, non-cargo skips
        cases = [
            (["cargo", "test"], {}, True),
            (["bin/run", "cargo", "check"], {}, True),
            (["node", "--test"], {}, False),
            (["cargo", "test"], {"CLAUDE_CODE_REMOTE": "true"}, False),
            (["cargo", "test"], {"HARNESS_CLOUD": "1"}, False),
            (["cargo", "test"], {"CLAUDE_CODE_REMOTE": "true", "HARNESS_CLOUD": "0"}, True),
            (["cargo", "test"], {"HARNESS_CLOUD": "1", "HARNESS_CARGO_LOCK": "1"}, True),
            (["cargo", "test"], {"HARNESS_CARGO_LOCK": "0"}, False),
        ]
        for argv, extra, want in cases:
            with patch.dict(os.environ, {**base_env, **extra}, clear=True):
                self.assertEqual(capture._wants_cargo_lock(argv), want, (argv, extra))

        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            # 2. Deterministic mutual exclusion via Event + LOCK_NB probe (no wall-clock sleep)
            ok_cache = root / "ok"
            with patch.dict(os.environ, {**base_env, "XDG_CACHE_HOME": str(ok_cache)}, clear=True):
                entered = threading.Event()
                release = threading.Event()
                holder2_done = threading.Event()
                def holder1():
                    with capture._cargo_lock(["cargo", "build"]):
                        entered.set()
                        release.wait(timeout=5)
                def holder2():
                    with capture._cargo_lock(["cargo", "test"]):
                        holder2_done.set()
                t1 = threading.Thread(target=holder1)
                t1.start()
                self.assertTrue(entered.wait(timeout=2))
                # While holder1 holds the lock, a non-blocking LOCK_NB probe on a separate fd must raise BlockingIOError.
                probe_fd = os.open(ok_cache / "agent-logs/cargo-build.lock", os.O_RDWR)
                try:
                    with self.assertRaises(BlockingIOError):
                        fcntl.flock(probe_fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
                finally:
                    os.close(probe_fd)
                t2 = threading.Thread(target=holder2)
                t2.start()
                release.set()
                t1.join(5); t2.join(5)
                self.assertTrue(holder2_done.is_set())

            # 3. Symlinked lock_dir and lock_path are refused without writing through symlink
            victim_dir = root / "victim_dir"
            victim_dir.mkdir()
            sym_cache = root / "sym_dir"
            sym_cache.mkdir()
            (sym_cache / "agent-logs").symlink_to(victim_dir)
            with patch.dict(os.environ, {**base_env, "XDG_CACHE_HOME": str(sym_cache)}, clear=True):
                with capture._cargo_lock(["cargo", "check"]):
                    pass
            self.assertEqual(list(victim_dir.iterdir()), [])

            victim_file = root / "victim.txt"
            victim_file.write_text("orig")
            sym_file = root / "sym_file"
            (sym_file / "agent-logs").mkdir(parents=True)
            (sym_file / "agent-logs/cargo-build.lock").symlink_to(victim_file)
            with patch.dict(os.environ, {**base_env, "XDG_CACHE_HOME": str(sym_file)}, clear=True):
                with capture._cargo_lock(["cargo", "check"]):
                    pass
            self.assertEqual(victim_file.read_text(), "orig")

            # 4. FIFO at lock_path is rejected via S_ISREG without calling flock or blocking
            fifo_cache = root / "fifo_cache"
            (fifo_cache / "agent-logs").mkdir(parents=True)
            os.mkfifo(fifo_cache / "agent-logs/cargo-build.lock")
            with patch.dict(os.environ, {**base_env, "XDG_CACHE_HOME": str(fifo_cache)}, clear=True), \
                 patch.object(fcntl, "flock") as mock_flock:
                with capture._cargo_lock(["cargo", "check"]):
                    pass
                mock_flock.assert_not_called()

            # 5. BaseException during flock closes fd without leaking
            exc_cache = root / "exc_cache"
            closed = []
            real_close = os.close
            def track_close(fd):
                closed.append(fd)
                return real_close(fd)
            with patch.dict(os.environ, {**base_env, "XDG_CACHE_HOME": str(exc_cache)}, clear=True), \
                 patch.object(fcntl, "flock", side_effect=SystemExit(143)), \
                 patch.object(os, "close", side_effect=track_close):
                with self.assertRaises(SystemExit):
                    with capture._cargo_lock(["cargo", "check"]):
                        pass
            self.assertEqual(len(closed), 1)

            # 6. Auto sccache + CARGO_INCREMENTAL=0 + disk-scaled SCCACHE_CACHE_SIZE (2G..50G)
            clean_env = {k: v for k, v in base_env.items() if k not in ("SCCACHE_CACHE_SIZE", "RUSTC_WRAPPER", "CARGO_BUILD_RUSTC_WRAPPER", "CARGO_INCREMENTAL")}
            for free_gib, expected in ((65, "32G"), (200, "50G"), (6, "3G"), (1, "2G")):
                with patch.dict(os.environ, {**clean_env, "XDG_CACHE_HOME": str(root)}, clear=True), \
                     patch.object(shutil, "which", return_value="/usr/bin/sccache"), \
                     patch.object(shutil, "disk_usage", return_value=shutil._ntuple_diskusage(100*(1024**3), 0, free_gib*(1024**3))):
                    env = capture._child_env(["cargo", "test"])
                    self.assertEqual(env["RUSTC_WRAPPER"], "/usr/bin/sccache")
                    self.assertEqual(env["CARGO_INCREMENTAL"], "0")
                    self.assertEqual(env["SCCACHE_CACHE_SIZE"], expected)
            # Explicit RUSTC_WRAPPER="" opts out (even if CARGO_BUILD_RUSTC_WRAPPER is set); explicit overrides preserved
            with patch.dict(os.environ, {**clean_env, "RUSTC_WRAPPER": "", "CARGO_BUILD_RUSTC_WRAPPER": "sccache"}, clear=True), \
                 patch.object(shutil, "which", return_value="/usr/bin/sccache"):
                self.assertIsNone(capture._child_env(["cargo", "test"]))
            with patch.dict(os.environ, {**clean_env, "RUSTC_WRAPPER": "sccache", "SCCACHE_CACHE_SIZE": "25G", "CARGO_INCREMENTAL": "1"}, clear=True):
                self.assertIsNone(capture._child_env(["cargo", "test"]))
            with patch.dict(os.environ, clean_env, clear=True), \
                 patch.object(shutil, "which", return_value=None):
                self.assertIsNone(capture._child_env(["cargo", "test"]))
                self.assertIsNone(capture._child_env(["node", "--test"]))

    def test_cargo_lock_two_slots_and_exclusive_drain(self):
        import fcntl, threading
        import capture, cargo_lock
        for argv, want in (
            (["cargo", "check", "-p", "a"], False),
            (["cargo", "test", "-p", "a", "--lib"], False),
            (["cargo", "nextest", "run", "-p", "a"], False),
            (["cargo", "clippy", "-pa", "--tests"], False),
            (["cargo", "fmt", "--check"], False),
            (["cargo", "metadata", "--no-deps"], False),
            (["bin/run", "cargo", "check", "--package=a"], False),
            (["cargo", "+nightly", "--offline", "check", "-p", "a"], False),
            (["cargo", "test", "-p", "a", "--", "--workspace"], False),
            (["cargo", "test", "--workspace"], True),
            (["cargo", "test", "--all"], True),
            (["cargo", "bench", "-p", "a"], True),
            (["cargo", "test", "-p", "a", "--bench", "b"], True),
            (["cargo", "test", "-p", "a", "--bench=b"], True),
            (["cargo", "test", "-p", "a", "--benches"], True),
            (["cargo", "build"], True),
            (["cargo", "check"], True),
            (["cargo", "test"], True),
            (["cargo", "nextest", "run", "--workspace"], True),
            (["node", "--test"], True),
        ):
            self.assertEqual(cargo_lock.is_exclusive_cargo(argv), want, argv)

        base_env = {k: v for k, v in os.environ.items() if k not in ("HARNESS_CARGO_LOCK", "HARNESS_CARGO_LOCK_FILE", "HARNESS_CLOUD", "CLAUDE_CODE_REMOTE", "HARNESS_CARGO_SLOTS")}
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            cache = root / "cache"
            lock_path = cache / "agent-logs/cargo-build.lock"
            with patch.dict(os.environ, {**base_env, "XDG_CACHE_HOME": str(cache), "HARNESS_CARGO_SLOTS": "2"}, clear=True):
                both_entered = threading.Barrier(3, timeout=5)
                release = threading.Event()
                errors = []
                def light_worker(argv):
                    try:
                        with capture._cargo_lock(argv):
                            both_entered.wait()
                            release.wait(timeout=5)
                    except BaseException as err:
                        errors.append(err)
                t1 = threading.Thread(target=light_worker, args=(["cargo", "check", "-p", "a"],))
                t2 = threading.Thread(target=light_worker, args=(["cargo", "test", "-p", "b"],))
                t1.start(); t2.start()
                both_entered.wait()
                release_checked = False
                if not errors:
                    gate_fd = os.open(lock_path, os.O_RDWR)
                    try:
                        with self.assertRaises(BlockingIOError):
                            fcntl.flock(gate_fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
                        fcntl.flock(gate_fd, fcntl.LOCK_SH | fcntl.LOCK_NB)
                        fcntl.flock(gate_fd, fcntl.LOCK_UN)
                    finally:
                        os.close(gate_fd)
                    for idx in (1, 2):
                        sfd = os.open(cache / f"agent-logs/cargo-build.lock.{idx}", os.O_RDWR)
                        try:
                            with self.assertRaises(BlockingIOError):
                                fcntl.flock(sfd, fcntl.LOCK_EX | fcntl.LOCK_NB)
                        finally:
                            os.close(sfd)
                    release_checked = True
                release.set()
                t1.join(5); t2.join(5)
                self.assertEqual(errors, [])
                self.assertTrue(release_checked)

                for excl_cmd in (["cargo", "test", "--workspace"], ["cargo", "bench", "-p", "a"], ["cargo", "build"]):
                    with capture._cargo_lock(excl_cmd):
                        gate_fd = os.open(lock_path, os.O_RDWR)
                        try:
                            with self.assertRaises(BlockingIOError):
                                fcntl.flock(gate_fd, fcntl.LOCK_SH | fcntl.LOCK_NB)
                            with self.assertRaises(BlockingIOError):
                                fcntl.flock(gate_fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
                        finally:
                            os.close(gate_fd)

            # Symlinked slot files are refused without modifying targets.
            for slot_name in ("cargo-build.lock.1", "cargo-build.lock.2"):
                sym_cache = root / f"sym_{slot_name}"
                (sym_cache / "agent-logs").mkdir(parents=True)
                victim = root / f"victim_{slot_name}"
                victim.write_text("orig")
                (sym_cache / "agent-logs" / slot_name).symlink_to(victim)
                with patch.dict(os.environ, {**base_env, "XDG_CACHE_HOME": str(sym_cache), "HARNESS_CARGO_SLOTS": "2"}, clear=True):
                    with capture._cargo_lock(["cargo", "check", "-p", "a"]):
                        pass_marker = True
                self.assertTrue(pass_marker)
                self.assertEqual(victim.read_text(), "orig")

            # FIFO slot file is rejected without calling flock on it.
            fifo_cache = root / "fifo_slot"
            (fifo_cache / "agent-logs").mkdir(parents=True)
            os.mkfifo(fifo_cache / "agent-logs/cargo-build.lock.1")
            os.mkfifo(fifo_cache / "agent-logs/cargo-build.lock.2")
            with patch.dict(os.environ, {**base_env, "XDG_CACHE_HOME": str(fifo_cache), "HARNESS_CARGO_SLOTS": "2"}, clear=True):
                with capture._cargo_lock(["cargo", "check", "-p", "a"]):
                    self.assertTrue(True)

            # BaseException during the second flock (slot) closes both slot_fd and gate_fd.
            exc_cache = root / "exc_slot"
            opened_fds = []
            closed_fds = []
            real_open = os.open
            real_close = os.close
            real_flock = fcntl.flock
            calls = []
            def track_open(path, flags, mode=0o777):
                fd = real_open(path, flags, mode)
                if "cargo-build.lock" in str(path):
                    opened_fds.append(fd)
                return fd
            def track_close(fd):
                if fd in opened_fds:
                    closed_fds.append(fd)
                return real_close(fd)
            def fail_second_flock(fd, op):
                calls.append(op)
                if len(calls) == 2:
                    raise SystemExit(143)
                return real_flock(fd, op)
            with patch.dict(os.environ, {**base_env, "XDG_CACHE_HOME": str(exc_cache), "HARNESS_CARGO_SLOTS": "2"}, clear=True), \
                 patch.object(os, "open", side_effect=track_open), \
                 patch.object(os, "close", side_effect=track_close), \
                 patch.object(fcntl, "flock", side_effect=fail_second_flock):
                with self.assertRaises(SystemExit):
                    with capture._cargo_lock(["cargo", "check", "-p", "a"]):
                        self.fail("must not enter lock body")
            self.assertEqual(len(opened_fds), 2)
            self.assertEqual(sorted(closed_fds), sorted(opened_fds))

    def test_cargo_lock_cli_concurrency_and_signals(self):
        import fcntl, selectors, signal, subprocess
        agent_bin = str(Path(__file__).resolve().parents[1] / "bin/agent")
        with TemporaryDirectory() as tmp:
            lock = str(Path(tmp) / "cargo.lock")
            env = dict(os.environ, HARNESS_CARGO_LOCK_FILE=lock, HARNESS_CARGO_SLOTS="2")
            jobs = []

            def start(*flags, code="print('ready', flush=True); input()"):
                child = subprocess.Popen(
                    [agent_bin, "cargo-lock", *flags, sys.executable, "-c", code],
                    env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                )
                jobs.append(child)
                return child

            def ready(child, message=b"ready\n"):
                with selectors.DefaultSelector() as selector:
                    selector.register(child.stdout, selectors.EVENT_READ)
                    if not selector.select(5):
                        err_out = child.stderr.read() if child.poll() is not None else b""
                        self.fail(f"cargo-lock child did not send {message!r} (poll={child.poll()} stderr={err_out!r})")
                self.assertEqual(child.stdout.readline(), message)

            def finish(child, status=0):
                child.stdin.write(b"\n")
                child.stdin.close()
                self.assertEqual(child.wait(timeout=5), status)

            def expect_held(mode):
                with open(lock, "a") as gate:
                    with self.assertRaises(BlockingIOError):
                        fcntl.flock(gate, mode | fcntl.LOCK_NB)

            try:
                first, second = start(), start()
                ready(first)
                ready(second)
                exclusive = start("--exclusive")
                expect_held(fcntl.LOCK_EX)
                finish(first)
                expect_held(fcntl.LOCK_EX)
                finish(second)
                ready(exclusive)
                third = start()
                expect_held(fcntl.LOCK_SH)
                finish(exclusive)
                ready(third)
                finish(third)

                for flags in ([], ["--exclusive"]):
                    self.assertEqual(
                        subprocess.call([agent_bin, "cargo-lock", *flags, "sh", "-c", "exit 75"], env=env),
                        75,
                    )

                waiting = start(code="""
import os, signal, sys
lock = os.environ["HARNESS_CARGO_LOCK_FILE"]
for fd in os.listdir("/proc/self/fd"):
    try:
        path = os.readlink(f"/proc/self/fd/{fd}")
    except OSError:
        continue
    assert path != lock and not path.startswith(lock + "."), path
def received(signum, _frame):
    os.write(1, f"{signum}\\n".encode())
signal.signal(signal.SIGTERM, received)
signal.signal(signal.SIGINT, received)
os.write(1, b"ready\\n")
sys.stdin.readline()
raise SystemExit(23)
""")
                ready(waiting)
                for signum in (signal.SIGTERM, signal.SIGINT):
                    waiting.send_signal(signum)
                    ready(waiting, f"{signum.value}\n".encode())
                    expect_held(fcntl.LOCK_EX)
                finish(waiting, status=23)

                for bad_args in (
                    ["--slots", "0", "true"],
                    ["--slots", "-1", "true"],
                    ["--slots", "abc", "true"],
                    ["--slots"],
                    ["--bogus", "true"],
                    [],
                ):
                    proc = subprocess.run([agent_bin, "cargo-lock", *bad_args], env=env, capture_output=True, text=True)
                    self.assertEqual(proc.returncode, 2, (bad_args, proc.stderr))

                victim = Path(tmp) / "victim"
                victim.write_text("orig")
                sym_lock = Path(tmp) / "sym.lock"
                sym_lock.symlink_to(victim)
                sym_res = subprocess.run(
                    [agent_bin, "cargo-lock", "true"],
                    env=dict(env, HARNESS_CARGO_LOCK_FILE=str(sym_lock)),
                    capture_output=True, text=True,
                )
                self.assertEqual(sym_res.returncode, 1, sym_res.stderr)
                self.assertEqual(victim.read_text(), "orig")
            finally:
                for child in jobs:
                    if child.poll() is None:
                        child.stdin.close()
                        child.wait(timeout=5)
                    child.stdout.close()
                    child.stderr.close()

    def test_cargo_auto_env_cross_worktree_sccache(self):
        import shutil, subprocess
        import capture
        orig_cwd = os.getcwd()
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            repo = root / "work tree"
            repo.mkdir()
            other = root / "other-wt"
            other.mkdir()
            empty_cargo_home = root / "cargo-home"
            empty_cargo_home.mkdir()
            subprocess.run(["git", "init", "-q", "-b", "main", str(repo)], check=True)
            sc021 = root / "sccache-021"
            sc021.write_text("#!/bin/sh\necho 'sccache 0.21.0'\n")
            sc021.chmod(0o755)
            sc019 = root / "sccache-019"
            sc019.write_text("#!/bin/sh\necho 'sccache 0.19.0'\n")
            sc019.chmod(0o755)
            base_env = {
                "PATH": os.environ.get("PATH", ""),
                "HOME": str(root),
                "XDG_CACHE_HOME": str(root / "cache"),
                "CARGO_HOME": str(empty_cargo_home),
                "CARGO_MANIFEST_DIR": str(repo / "crates/a"),
                "CARGO_BIN_EXE_tool": str(repo / "target/debug/tool"),
            }
            fake_du = shutil._ntuple_diskusage(100 * (1024**3), 0, 20 * (1024**3))
            real_repo = str(repo.resolve())
            remap = f"--remap-path-prefix={real_repo}=/workspace"
            try:
                capture._SCCACHE_BASEDIRS_CACHE.clear()
                os.chdir(repo)

                # sccache 0.21.0 sets basedirs, verbatim env deps, and remap via CARGO_ENCODED_RUSTFLAGS.
                with patch.dict(os.environ, {**base_env, "RUSTC_WRAPPER": str(sc021)}, clear=True), \
                     patch.object(shutil, "disk_usage", return_value=fake_du):
                    env = capture._child_env(["cargo", "build"])
                self.assertEqual(env["SCCACHE_BASEDIRS"], real_repo)
                self.assertEqual(env["CARGO_ENCODED_RUSTFLAGS"], remap)
                self.assertEqual(env["CARGO_INCREMENTAL"], "0")
                verbatim = set(env["SCCACHE_BASEDIRS_VERBATIM_ENV_DEPS"].split(","))
                for key in ("CARGO_MANIFEST_DIR", "CARGO_MANIFEST_PATH", "OUT_DIR", "CARGO_TARGET_TMPDIR", "CARGO_BIN_EXE_tool"):
                    self.assertIn(key, verbatim)

                # Idempotency: re-running with the produced env returns None.
                with patch.dict(os.environ, env, clear=True), \
                     patch.object(shutil, "disk_usage", return_value=fake_du):
                    self.assertIsNone(capture._child_env(["cargo", "build"]))

                # disk_usage failure skips SCCACHE_CACHE_SIZE without skipping basedirs/remap.
                with patch.dict(os.environ, {**base_env, "RUSTC_WRAPPER": str(sc021)}, clear=True), \
                     patch.object(shutil, "disk_usage", side_effect=OSError("no statvfs")):
                    env_no_du = capture._child_env(["cargo", "build"])
                self.assertNotIn("SCCACHE_CACHE_SIZE", env_no_du)
                self.assertEqual(env_no_du["SCCACHE_BASEDIRS"], real_repo)
                self.assertEqual(env_no_du["CARGO_ENCODED_RUSTFLAGS"], remap)

                # Inherited SCCACHE_BASEDIRS outside worktree is replaced on 0.21 and stripped on 0.19.
                for stale_dir in (str(other), str(root)):
                    with patch.dict(os.environ, {**base_env, "RUSTC_WRAPPER": str(sc021), "SCCACHE_BASEDIRS": stale_dir}, clear=True), \
                         patch.object(shutil, "disk_usage", return_value=fake_du):
                        env_fix = capture._child_env(["cargo", "build"])
                    self.assertEqual(env_fix["SCCACHE_BASEDIRS"], real_repo)
                    with patch.dict(os.environ, {**base_env, "RUSTC_WRAPPER": str(sc019), "SCCACHE_BASEDIRS": stale_dir}, clear=True), \
                         patch.object(shutil, "disk_usage", return_value=fake_du):
                        env_old = capture._child_env(["cargo", "build"])
                    self.assertNotIn("SCCACHE_BASEDIRS", env_old)
                    self.assertNotIn("SCCACHE_BASEDIRS_VERBATIM_ENV_DEPS", env_old)
                    self.assertNotIn("CARGO_ENCODED_RUSTFLAGS", env_old)

                # Existing RUSTFLAGS promotes cleanly into CARGO_ENCODED_RUSTFLAGS and is dropped; duplicate skipped.
                with patch.dict(os.environ, {**base_env, "RUSTC_WRAPPER": str(sc021), "RUSTFLAGS": "-C opt-level=1"}, clear=True), \
                     patch.object(shutil, "disk_usage", return_value=fake_du):
                    env_rf = capture._child_env(["cargo", "build"])
                self.assertNotIn("RUSTFLAGS", env_rf)
                self.assertEqual(env_rf["CARGO_ENCODED_RUSTFLAGS"], f"-C\x1fopt-level=1\x1f{remap}")

                # Duplicate RUSTFLAGS leaves RUSTFLAGS intact in a worktree path without spaces.
                plain_repo = root / "worktree"
                plain_repo.mkdir()
                subprocess.run(["git", "init", "-q", "-b", "main", str(plain_repo)], check=True)
                plain_real = str(plain_repo.resolve())
                plain_remap = f"--remap-path-prefix={plain_real}=/workspace"
                os.chdir(plain_repo)
                with patch.dict(os.environ, {**base_env, "RUSTC_WRAPPER": str(sc021), "RUSTFLAGS": plain_remap}, clear=True), \
                     patch.object(shutil, "disk_usage", return_value=fake_du):
                    env_rf_dup = capture._child_env(["cargo", "build"])
                self.assertEqual(env_rf_dup["RUSTFLAGS"], plain_remap)
                self.assertNotIn("CARGO_ENCODED_RUSTFLAGS", env_rf_dup)
                os.chdir(repo)

                # Existing CARGO_ENCODED_RUSTFLAGS appends remap once (and skips duplicate with spaces).
                existing_enc = "-C\x1flink-arg=-fuse-ld=mold"
                with patch.dict(os.environ, {**base_env, "RUSTC_WRAPPER": str(sc021), "CARGO_ENCODED_RUSTFLAGS": existing_enc}, clear=True), \
                     patch.object(shutil, "disk_usage", return_value=fake_du):
                    env_enc = capture._child_env(["cargo", "build"])
                self.assertEqual(env_enc["CARGO_ENCODED_RUSTFLAGS"], f"{existing_enc}\x1f{remap}")
                with patch.dict(os.environ, {**base_env, "RUSTC_WRAPPER": str(sc021), "CARGO_ENCODED_RUSTFLAGS": f"{existing_enc}\x1f{remap}"}, clear=True), \
                     patch.object(shutil, "disk_usage", return_value=fake_du):
                    env_enc_dup = capture._child_env(["cargo", "build"])
                self.assertEqual(env_enc_dup["CARGO_ENCODED_RUSTFLAGS"], f"{existing_enc}\x1f{remap}")

                # .cargo/config.toml with target or build rustflags prevents clobbering via CARGO_ENCODED_RUSTFLAGS.
                cfg = repo / ".cargo/config.toml"
                cfg.parent.mkdir()
                for body in (
                    '[target.x86_64-unknown-linux-gnu]\nrustflags = ["-Clink-arg=-fuse-ld=mold"]\n',
                    '[build]\nrustflags = ["-Dwarnings"]\n',
                ):
                    cfg.write_text(body)
                    with patch.dict(os.environ, {**base_env, "RUSTC_WRAPPER": str(sc021)}, clear=True), \
                         patch.object(shutil, "disk_usage", return_value=fake_du):
                        env_cfg = capture._child_env(["cargo", "build"])
                    self.assertNotIn("CARGO_ENCODED_RUSTFLAGS", env_cfg, body)
                    self.assertEqual(env_cfg["SCCACHE_BASEDIRS"], real_repo)
                cfg.unlink()

                # Outside any git worktree, inherited SCCACHE_BASEDIRS is still dropped.
                os.chdir(other)
                with patch.dict(os.environ, {**base_env, "RUSTC_WRAPPER": str(sc021), "SCCACHE_BASEDIRS": real_repo}, clear=True), \
                     patch.object(shutil, "disk_usage", return_value=fake_du):
                    env_out = capture._child_env(["cargo", "build"])
                self.assertNotIn("SCCACHE_BASEDIRS", env_out)
                self.assertNotIn("CARGO_ENCODED_RUSTFLAGS", env_out)
            finally:
                os.chdir(orig_cwd)
                capture._SCCACHE_BASEDIRS_CACHE.clear()

    def test_checks_and_digest_work_bounds_and_parity(self):
        import checks, digest
        with TemporaryDirectory() as tmp:
            t = Path(tmp)
            # 1. Passing 10k-line TAP and unittest logs must not invoke _FAIL_LINE per line.
            tap = t / "tap.raw"
            tap.write_bytes(b"ok 1 - pass\n" * 10_000 + b"# tests 10000\n# pass 10000\n# fail 0\n# cancelled 0\n# skipped 0\n# todo 0\n")
            with patch.object(checks, "_FAIL_LINE", wraps=checks._FAIL_LINE) as fail_re:
                meta = {"timeout": False, "exit": 0}
                self.assertEqual(checks.summary(tap, "tap", meta), [])
                self.assertEqual((meta["status"], meta["passed"], meta["failed"]), ("PASS", 10000, 0))
                # Only the single `# fail 0` line may be tested by _FAIL_LINE.
                self.assertLessEqual(fail_re.search.call_count, 1)

            ut = t / "ut.raw"
            ut.write_bytes(b"test_ok (m.T) ... ok\n" * 10_000 + b"Ran 10000 tests in 0.1s\n\nOK\n")
            with patch.object(checks, "_FAIL_LINE", wraps=checks._FAIL_LINE) as fail_re:
                meta = {"timeout": False, "exit": 0}
                self.assertEqual(checks.summary(ut, "unittest", meta), [])
                self.assertEqual((meta["status"], meta["passed"], meta["failed"]), ("PASS", 10000, 0))
                self.assertEqual(fail_re.search.call_count, 0)

            # 2. Pytest section indexing runs once per summary, not once per failure headline, and preserves closing-header parity.
            py = t / "pytest.raw"
            body = b"a.py::test_ok PASSED\n" * 2000
            sec = b"_____ test_a _____\na.py:10: AssertionError\nE   assert 1 == 2\n"
            closed = body + sec + b"=== short test summary info ===\n" + b"FAILED a.py::test_a - assert 1 == 2\n" * 5 + b"=== 5 failed, 2000 passed in 0.5s ===\n"
            py.write_bytes(closed)
            with patch.object(checks, "_pytest_sections", wraps=checks._pytest_sections) as idx_fn:
                meta = {"timeout": False, "exit": 1}
                out = checks.summary(py, "pytest", meta)
                self.assertEqual(idx_fn.call_count, 1)
                self.assertTrue(any("a.py:10: AssertionError" in row for row in out), out)
            unclosed = b"=== test session starts ===\n" + sec + b"FAILED a.py::test_a - assert 1 == 2\n=== 1 failed in 0.1s ===\n"
            py.write_bytes(unclosed)
            meta_u = {"timeout": False, "exit": 1}
            out_u = checks.summary(py, "pytest", meta_u)
            self.assertEqual(out_u, ["5: FAILED a.py::test_a - assert 1 == 2"])

            # 3. Unicode case-folding failures (FAİLURE / FAıLURE) must never falsely PASS,
            #    and Unicode line separators (\u2028/\u2029) between TAP totals must stay UNKNOWN.
            for word in ("FA\u0130LURE", "FA\u0131LURE"):
                uf = t / "unicode_fail.raw"
                uf.write_text(f"{word}: boom\nRan 1 test in 0.01s\n\nOK\n", encoding="utf-8")
                meta_uf = {"timeout": False, "exit": 0}
                out_uf = checks.summary(uf, "unittest", meta_uf)
                self.assertEqual(meta_uf["status"], "FAILED", (word, meta_uf))
                self.assertTrue(any(word in row for row in out_uf), out_uf)
            for sep in ("\u2028", "\u2029"):
                utap = t / "unicode_tap.raw"
                utap.write_text(
                    sep.join(("# tests 1", "# pass 1", "# fail 0", "# cancelled 0", "# skipped 0", "# todo 0")) + "\n",
                    encoding="utf-8",
                )
                meta_utap = {"timeout": False, "exit": 0}
                checks.summary(utap, "tap", meta_utap)
                self.assertEqual(meta_utap["status"], "UNKNOWN", (sep, meta_utap))

            # 4. Digest fast-prefix skip preserves `failures:` suppression, ANSI-split sections,
            #    per-line OSC stripping, Unicode-indented Nextest lines, and bounds NOISE.match.
            dlog = (
                "---- my_test stdout ----\n"
                "thread 'my_test' panicked at src/lib.rs:9:1:\nboom\n"
                "failures:\n    Checking_test\n    my_test\n"
                "test my_test ... FAILED\n"
                "test result: FAILED. 0 passed; 1 failed; 0 ignored;\n"
            )
            rep = digest.report(dlog, ["cargo", "test"], 101, "a" * 32)
            self.assertFalse(any("Checking_test" in r for r in rep), rep)
            self.assertTrue(any("boom" in r for r in rep), rep)
            ansi_split = (
                "test foo ... FAILED\n"
                "--\x1b[0m-- foo stdout ----\n"
                "thread 'foo' panicked at src/lib.rs:1:1:\nerr\n"
                "test result: FAILED. 0 passed; 1 failed; 0 ignored;\n"
            )
            rep_ansi = digest.report(ansi_split, ["cargo", "test"], 101, "a" * 32)
            self.assertFalse(any("test foo ... FAILED" in r for r in rep_ansi), rep_ansi)
            self.assertTrue(any("---- foo stdout ----" in r for r in rep_ansi), rep_ansi)
            # Unclosed OSC on line 1 with BEL (\x07) on a later line must NOT swallow line 2's diagnostic (fails on 6e8d0b7).
            unclosed_osc = "\x1b]0;unclosed title\nerror[E0308]: mismatched types\n  --> src/lib.rs:1:1\n\x07\n"
            rep_osc = digest.report(unclosed_osc, ["cargo", "check"], 101, "a" * 32)
            self.assertTrue(any("error[E0308]: mismatched types" in r for r in rep_osc), rep_osc)
            uni_nextest = "\u00a0FAIL [0.1s] crate::t\n    boom\n\u2000Summary [0.1s] 1 test run: 0 passed, 1 failed\n"
            rep_nxt = digest.report(uni_nextest, ["cargo", "nextest", "run"], 100, "a" * 32)
            self.assertIn("passed=0 failed=1", rep_nxt[0], rep_nxt)
            self.assertTrue(any("FAIL [0.1s] crate::t" in r for r in rep_nxt), rep_nxt)
            noisy = "   Compiling crate_x v0.1.0\n" * 2500 + "test t_ok ... ok\n" * 2500 + "test result: ok. 2500 passed; 0 failed; 0 ignored;\n"
            with patch.object(digest, "NOISE", wraps=digest.NOISE) as noise_re:
                rep_n = digest.report(noisy, ["cargo", "test"], 0, "a" * 32)
                self.assertEqual(rep_n[0], f"PASS exit=0 passed=2500 failed=0 log={'a'*32}")
                self.assertLessEqual(noise_re.match.call_count, 5)

    def test_fast_git_discovery_and_batch_directory_work(self):
        import io, subprocess
        import branch, harness, resume
        # 1. Pure-Python git discovery avoids spawning git for branch list, harness doctor (in-repo), and artifacts.directory.
        with patch.object(subprocess, "run", side_effect=AssertionError("unexpected subprocess.run")):
            self.assertIsNotNone(artifacts.fast_git_info())
            self.assertIsNotNone(artifacts.directory("session"))
            self.assertIsNotNone(resume.current())
            buf = io.StringIO()
            with patch.object(sys, "stdout", buf):
                self.assertEqual(branch.main(["list"]), 0)
            buf = io.StringIO()
            with patch.object(sys, "stdout", buf):
                self.assertEqual(harness.main(["doctor"]), 0)
            self.assertIn("bin_agent: canonical", buf.getvalue())
        # 2. GIT_DIR override forces fallback (returns None from fast_git_info).
        with patch.dict(os.environ, {"GIT_DIR": "/tmp/custom.git"}):
            self.assertIsNone(artifacts.fast_git_info())
            self.assertIsNone(branch._fast_git_info())
            self.assertIsNone(harness._fast_git_roots())
        # 3. artifacts batch resolves directory() once across multiple IDs.
        with TemporaryDirectory() as tmp, patch.dict(os.environ, XDG_CACHE_HOME=tmp), \
                patch.object(artifacts, "directory", wraps=artifacts.directory) as dir_fn:
            list(artifacts.rows(SimpleNamespace(args=["batch", "a"*32, "b"*32, "c"*32], handoff="s", kind="")))
            self.assertEqual(dir_fn.call_count, 1)

    def test_git_discovery_edge_cases_and_non_repo_batch(self):
        import io, subprocess
        import branch
        orig_cwd = os.getcwd()
        with TemporaryDirectory() as tmp:
            t = Path(tmp)
            try:
                # 1. Malformed and bare repositories must be rejected identically to git rev-parse.
                malformed = t / "malformed"
                (malformed / ".git").mkdir(parents=True)
                (malformed / ".git/HEAD").write_text("ref: refs/heads/main\n")
                os.chdir(malformed)
                self.assertIsNone(artifacts.fast_git_info())
                self.assertIsNone(branch._fast_git_info())
                with self.assertRaises(ValueError):
                    list(artifacts.rows(SimpleNamespace(args=["list"], handoff="", kind="", sha="", path="", scope="")))
                with patch.object(sys, "stderr", io.StringIO()):
                    self.assertEqual(branch.main(["status"]), 2)

                bare = t / "bare.git"
                subprocess.run(["git", "init", "--bare", "-q", str(bare)], check=True)
                os.chdir(bare)
                self.assertIsNone(artifacts.fast_git_info())
                self.assertIsNone(branch._fast_git_info())
                with self.assertRaises(ValueError):
                    list(artifacts.rows(SimpleNamespace(args=["list"], handoff="", kind="", sha="", path="", scope="")))

                # Bare repo inside a normal repo must NOT walk past the bare repo into the parent.
                parent_repo = t / "parent_repo"
                subprocess.run(["git", "init", "-q", "-b", "main", str(parent_repo)], check=True)
                nested_bare = parent_repo / "nested.git"
                subprocess.run(["git", "init", "--bare", "-q", str(nested_bare)], check=True)
                os.chdir(nested_bare)
                self.assertIsNone(artifacts.fast_git_info())
                self.assertIsNone(branch._fast_git_info())

                # 2. Separate Git metadata (--separate-git-dir) and core.worktree fall back to git cleanly.
                sep_work = t / "sep_work"
                sep_meta = t / "sep_meta"
                subprocess.run(["git", "init", "-q", "-b", "main", "--separate-git-dir", str(sep_meta), str(sep_work)], check=True)
                os.chdir(sep_work)
                self.assertIsNone(artifacts.fast_git_info())
                self.assertIsNone(branch._fast_git_info())
                self.assertEqual(artifacts.directory("s").parent.name, artifacts.digest(os.fsencode(str(sep_work.resolve()))))

                wt_repo = t / "wt_cfg"
                subprocess.run(["git", "init", "-q", "-b", "main", str(wt_repo)], check=True)
                with (wt_repo / ".git/config").open("a") as fh:
                    fh.write("\tworktree = .\n")
                os.chdir(wt_repo)
                self.assertIsNone(artifacts.fast_git_info())
                self.assertIsNone(branch._fast_git_info())

                # 3. Branch/tag ambiguity must match `git rev-parse --abbrev-ref HEAD` (`heads/<name>`).
                amb = t / "ambiguous"
                subprocess.run(["git", "init", "-q", "-b", "feat", str(amb)], check=True)
                subprocess.run(["git", "-C", str(amb), "config", "user.email", "t@example.org"], check=True)
                subprocess.run(["git", "-C", str(amb), "config", "user.name", "T"], check=True)
                (amb / "f.txt").write_text("hi\n")
                subprocess.run(["git", "-C", str(amb), "add", "f.txt"], check=True)
                subprocess.run(["git", "-C", str(amb), "commit", "-qm", "init"], check=True)
                subprocess.run(["git", "-C", str(amb), "tag", "feat"], check=True)
                os.chdir(amb)
                info = artifacts.fast_git_info()
                self.assertIsNotNone(info)
                self.assertIsNone(info[2])
                self.assertIsNone(branch._fast_branch_bytes(str(amb / ".git"), str(amb / ".git")))
                bname, _ = branch._setup_ledger(str(amb), str(amb / "target/agent/branches"), "", (str(amb / ".git"), str(amb / ".git")))
                self.assertEqual(bname, "heads/feat")

                # 4. Invalid UTF-8 branch name and invalid UTF-8 worktree path must not raise UnicodeDecodeError.
                bad_dir = os.fsdecode(os.fsencode(str(t)) + b"/bad-\xff-repo")
                subprocess.run(["git", "init", "-q", "-b", "main", bad_dir], check=True)
                subprocess.run(["git", "-C", bad_dir, "config", "user.email", "t@example.org"], check=True)
                subprocess.run(["git", "-C", bad_dir, "config", "user.name", "T"], check=True)
                with open(os.path.join(bad_dir, "f.txt"), "w") as fh:
                    fh.write("x\n")
                subprocess.run(["git", "-C", bad_dir, "add", "f.txt"], check=True)
                subprocess.run(["git", "-C", bad_dir, "commit", "-qm", "init"], check=True)
                subprocess.run(["git", "-C", bad_dir, "checkout", "-q", "-b", os.fsdecode(b"br-\xff-name")], check=True)
                os.chdir(bad_dir)
                err_buf = io.StringIO()
                with patch.object(sys, "stderr", err_buf):
                    rc = branch.main(["status"])
                self.assertEqual(rc, 1)
                self.assertIn("no ledger", err_buf.getvalue())

                # 5. Non-repo `log batch` yields per-ID errors with exit 0 instead of raising before iterating IDs.
                non_repo = t / "outside"
                non_repo.mkdir()
                os.chdir(non_repo)
                batch_out = list(artifacts.rows(SimpleNamespace(args=["batch", "a"*32, "b"*32], handoff="", kind="")))
                self.assertEqual(batch_out[0], "@ " + "a"*32)
                self.assertTrue(batch_out[1].startswith("error: "), batch_out)
                self.assertEqual(batch_out[2], "@ " + "b"*32)
                self.assertTrue(batch_out[3].startswith("error: "), batch_out)

                # 6. Loose symbolic branch ref overriding an older packed-refs entry must NOT read stale packed SHA.
                import harness
                symref = t / "symref_repo"
                subprocess.run(["git", "init", "-q", "-b", "main", str(symref)], check=True)
                subprocess.run(["git", "-C", str(symref), "config", "user.email", "t@example.org"], check=True)
                subprocess.run(["git", "-C", str(symref), "config", "user.name", "T"], check=True)
                (symref / "a.txt").write_text("v1\n")
                subprocess.run(["git", "-C", str(symref), "add", "a.txt"], check=True)
                subprocess.run(["git", "-C", str(symref), "commit", "-qm", "c1"], check=True)
                sha1 = subprocess.check_output(["git", "-C", str(symref), "rev-parse", "HEAD"], text=True).strip()
                subprocess.run(["git", "-C", str(symref), "pack-refs", "--all"], check=True)
                subprocess.run(["git", "-C", str(symref), "checkout", "-q", "-b", "target"], check=True)
                (symref / "a.txt").write_text("v2\n")
                subprocess.run(["git", "-C", str(symref), "commit", "-qam", "c2"], check=True)
                sha2 = subprocess.check_output(["git", "-C", str(symref), "rev-parse", "HEAD"], text=True).strip()
                self.assertNotEqual(sha1, sha2)
                subprocess.run(["git", "-C", str(symref), "symbolic-ref", "refs/heads/main", "refs/heads/target"], check=True)
                subprocess.run(["git", "-C", str(symref), "symbolic-ref", "HEAD", "refs/heads/main"], check=True)
                os.chdir(symref)
                sinfo = artifacts.fast_git_info()
                self.assertIsNotNone(sinfo)
                self.assertIsNone(sinfo[3])  # must NOT return stale packed sha1
                self.assertIsNone(branch._fast_branch_bytes(str(symref / ".git"), str(symref / ".git")))
                self.assertIsNone(harness._fast_head_sha(str(symref)))
                self.assertEqual(harness._git_head_fallback(str(symref)), sha2)

                # 7. Malformed `.git` pointers (missing space or extra leading/trailing whitespace) must be rejected like Git.
                target_git = symref / ".git"
                for idx, raw_ptr in enumerate((
                    f"gitdir:{target_git}\n",
                    f"gitdir:  {target_git}\n",
                    f"gitdir: \t{target_git}\n",
                    f"gitdir: {target_git} \n",
                    f"gitdir: {target_git}\t\n",
                )):
                    bad_ptr_dir = t / f"gitdir_bad_{idx}"
                    bad_ptr_dir.mkdir()
                    (bad_ptr_dir / ".git").write_text(raw_ptr)
                    os.chdir(bad_ptr_dir)
                    self.assertIsNone(artifacts.fast_git_info(), raw_ptr)
                    self.assertIsNone(branch._fast_git_info(), raw_ptr)
                    self.assertIsNone(harness._fast_git_roots(), raw_ptr)
                    with patch.object(sys, "stderr", io.StringIO()):
                        self.assertEqual(branch.main(["status"]), 2, raw_ptr)
            finally:
                os.chdir(orig_cwd)


if __name__=="__main__":
    unittest.main()
