"""Step classes, storm alerts and prices, against the fixture the plugin also runs."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
FIXTURES = ROOT/".opencode/compact"
sys.path.insert(0,str(ROOT/"lib"))
import usage


class Storms(unittest.TestCase):
    def report(self,rows,*args,compactions=(),records=(),lookups=(),rc=0,binary=ROOT/"bin/agent"):
        with tempfile.TemporaryDirectory() as tmp:
            subprocess.run(["git","init","-q",tmp],check=True)
            folder = Path(tmp)/"target/agent-metrics"
            folder.mkdir(parents=True)
            for name,data in (("steps",rows),("compactions",compactions),("lookups",lookups)):
                (folder/(name+".jsonl")).write_text("".join(json.dumps(r)+"\n" for r in data))
            (folder.parent/"agent-records").mkdir()
            (folder.parent/"agent-records/a.jsonl").write_text("".join(json.dumps(r)+"\n" for r in records))
            run = subprocess.run([binary,"branch","metrics",*args],cwd=tmp,capture_output=True,text=True,
                                 env=dict(os.environ,XDG_CACHE_HOME=tmp+"/cache",HOME=tmp))
            self.assertEqual(run.returncode,rc,run.stderr)
            self.assertNotIn("Traceback",run.stderr)
            return run.stdout+run.stderr

    def test_shared_classes(self):
        for case in json.loads((FIXTURES/"steps.fixture.json").read_text()):
            with self.subTest(case["name"]):
                steps = list(usage.walk(case["rows"]))
                self.assertEqual([kind for _,kind,_ in steps],case["classes"])
                before = [0]+[streak for _,_,streak in steps]
                self.assertEqual([i for i,(_,_,streak) in enumerate(steps)
                                  if streak==usage.STORM_STEPS and before[i]<streak],case["alerts"])

    def test_bare_claude_model_lifetimes(self):
        for model in ("sonnet","opus","haiku","fable"):
            self.assertEqual(usage.lifetime({"model":model}),300,model)
            self.assertEqual(usage.lifetime({"model":model,"cacheTtl":3600}),3600,model)

    def test_reconstructed_trace(self):
        """Built from reported totals, not recorded: replace it with the real rows when available."""
        rows = [json.loads(line) for line in (FIXTURES/"storm-reconstruction.fixture.jsonl").read_text().splitlines()]
        self.assertTrue(all(r["reconstructed"] for r in rows))
        default,detail = self.report(rows),self.report(rows,"--sessions")
        self.assertIn("(71.1% hit)",default)
        self.assertEqual(default.count("write_storm="),1)
        self.assertIn("alert: write_storm=10 warm steps in a row resent their context in reconstructed-session",default)
        self.assertNotIn("by_session",default)
        self.assertIn("spikes=10\tlongest_storm=10\t2026-01-01T00:20:00.000Z..2026-01-01T00:38:00.000Z",detail)
        self.assertIn("    cold\tsteps=1\t",detail)
        self.assertIn("    warm\tsteps=35\t",detail)
        self.assertNotIn("reset",detail)
        # The healthy average of the same session without its storm raises nothing.
        self.assertNotIn("write_storm",self.report(rows[:10]+rows[20:]))

    def test_sessions_do_not_mix_and_compactions_are_not_misses(self):
        def row(minute,read,write,session,**extra):
            return dict(ts=f"2026-01-01T00:{minute:02d}:00Z",input=3,cacheRead=read,cacheWrite=write,output=5,
                        model="openai/gpt-6.3-astra",sessionID=session,**extra)
        # Three cold subagents in a row look like a storm only when sessions are merged.
        parallel = [row(i,0,90000,f"s{i}") for i in range(3)]+[row(3+i,90000,500,f"s{i}") for i in range(3)]
        self.assertNotIn("write_storm",self.report(parallel))
        rows = [row(0,0,90000,"a",run="x"),row(1,90000,500,"a",run="x"),row(5,0,30000,"a",run="y"),row(6,30000,500,"a",run="y")]
        ended = [dict(ts="2026-01-01T00:04:00Z",sessionID="a",event="session.compaction.ended"),
                 dict(ts="2026-01-01T00:04:00Z",sessionID="b",event="session.compaction.ended"),
                 dict(ts="2026-01-01T00:05:30Z",sessionID="a",event="session.compaction.failed")]
        detail = self.report(rows,"--sessions",compactions=ended)
        self.assertIn("    reset\tsteps=1\t",detail)
        self.assertIn("    warm\tsteps=2\t",detail)
        self.assertIn("restarts=1",detail)

    def test_prices(self):
        million = 1_000_000
        def price(model,fresh=0,out=0,read=0,write=0,context=1000):
            return round(usage.cost(usage.rates(model,context),fresh,out,read,write),4)
        self.assertEqual(price("openai/gpt-6.3-astra",write=million),10)
        self.assertEqual(price("openai/gpt-6.3-astra#medium",write=million,context=272_000),10)
        self.assertEqual(price("openai/gpt-6.3-astra",write=million,context=272_001),20)
        self.assertEqual(price("anthropic/claude-opus-5-6",write=million),5)
        # One-hour Claude writes cost twice the input rate; other providers ignore the setting.
        self.assertEqual(usage.rates("anthropic/claude-opus-5-6",1000,3600)[3],8)
        self.assertEqual(usage.rates("anthropic/claude-opus-5-6",1000,300)[3],5)
        self.assertEqual(usage.rates("openai/gpt-6.3-astra",1000,3600)[3],10)
        self.assertEqual(price("anthropic/claude-haiku-5-5",fresh=million,context=100_001),.5)
        for model in ("claude-agent/opus","google-ai-plan/gemini-3.5-flash-lite",None,123,"other/model"):
            self.assertIsNone(usage.rates(model,1000),model)
        row = dict(input=0,cacheRead=0,cacheWrite=million,output=0,context=1000,branch="b")
        text = self.report([dict(row,model="openai/gpt-6.3-astra",context=million)])
        self.assertIn("api_est=$20.0000 billing=unverified",text)
        self.assertIn("api_est=n/a billing",self.report([dict(row,model="claude-agent/opus")]))
        # Google lists no write price, so the total is marked as a lower bound.
        self.assertIn("api_est=$1.5000+ billing",self.report([dict(row,input=million,model="google/gemini-helium")]))

    def test_published_rates_match_the_provider_pages(self):
        pages = "".join((ROOT/"docs/agents/providers"/n).read_text() for n in ("openai.md","anthropic.md","google.md"))
        for key,_,(fresh,out,read,_),_ in usage.RATES:
            line = next(l for l in pages.splitlines() if key in l and "$" in l)
            for amount in (fresh,out):
                self.assertIn(f"${amount:.2f}",line,key)
            self.assertIn(f"${read:.2f}" if round(read,2)==read else f"${read:.3f}",line,key)

    def test_tool_use(self):
        def step(minute,context,**extra):
            old = max(0,context-1000)
            return dict(dict(ts=f"2026-01-01T{minute//60:02d}:{minute%60:02d}:00Z",input=0,cacheRead=old,cacheWrite=context-old,
                             output=5,context=context,model="claude-agent/opus",sessionID="a"),**extra)
        def call(minute,tool,output,args=None,**extra):
            return dict(dict(ts=f"2026-01-01T00:{minute:02d}:30Z",tool=tool,output=output,sessionID="a",failed=False,
                             capture="host",args=json.dumps(args or {},separators=(",",":"))),**extra)
        numbered = "Read file secret/name.py, lines 1-3\n1: private one\n2: two\n3: three"
        records = [call(0,"read",numbered),call(1,"read",numbered.replace("1-3\n1: private one\n","2-3\n"),{"offset":2}),
                   call(1,"shell","x"*4000,{"command":"FOO=1 bin/agent find secret-word src"}),
                   call(2,"shell","x"*4000,{"command":"FOO=1 bin/agent find secret-word src"}),
                   call(2,"shell","boom",{"command":"/usr/bin/git status"},failed=True),
                   call(4,"read",numbered),call(4,"shell",None,{"command":"$(odd) secret-word"}),
                   call(4,"shell","x",{"command":"cd 'secret dir' && A=\"x y\" sort list"}),
                   call(4,"shell","x",{"command":"d=$(secret); cd $d\nsort list"})]
        steps = [step(0,10_000),step(1,11_000),step(2,12_000),step(3,13_000),step(5,20_000),
                 step(30,160_000,cacheRead=0,cacheWrite=160_000)]
        ended = [dict(ts="2026-01-01T00:04:00Z",sessionID="a",event="session.compaction.ended")]
        out = self.report(steps,"--tools",compactions=ended,records=records)
        self.assertNotRegex(out,"secret|private|odd|FOO")
        line = next(l for l in out.splitlines() if "shell agent find" in l)
        # 1000 tokens: written at minute 2 ($5/M), read at minute 3 ($.20/M), dropped by the
        # compaction. The second copy is written at minute 3 only.
        self.assertIn("calls=2\tbytes=8000\tfailed=0\trepeats=1\tcarried_est=$0.0102",line)
        self.assertRegex(out,r"shell git status\tcalls=1\tbytes=4\tfailed=1")
        self.assertRegex(out,r"\n  shell\tcalls=1\tbytes=0\tfailed=0\trepeats=0\tcarried_est=\$0\.0000")
        # Entering a folder and setting variables are looked past.
        self.assertRegex(out,r"shell sort\tcalls=2\t")
        self.assertNotIn("shell cd",out)
        self.assertIn("reads already visible: 16 of ",out)
        self.assertIn("lookups: unknown (none counted)",out)
        counted = self.report(steps,"--tools",lookups=[dict(asked=1,rewritten=2,refused=0,left=0),dict(rewritten=1,refused=1,left="x")])
        self.assertIn("lookups: 5; through bin/agent: asked 1 (20.0%), rewritten by guard 3 (60.0%); "
                      "refused 1 (20.0%); left as written 0 (0.0%)",counted)
        # 160,000 tokens written again instead of read: 160,000 * ($5 - $.20)/M.
        self.assertIn("idle gaps that lost the cache: 1\textra_est=$0.7680",out)
        self.assertRegex(out,r"20000 tokens kept, recorded median")
        self.assertRegex(out,r"  150000\tcache_est=\$\d+\.\d{4}\tcompactions=1\n  200000\tcache_est=\$\d+\.\d{4}\tcompactions=0")
        bare = self.report([step(0,10_000,model="other/model")],"--tools",records=[call(0,"read","x")])
        self.assertIn("carried_est=unknown",bare)
        self.assertIn("no recorded native reads",bare)
        self.assertIn("150000\tcache_est=unknown\tcompactions=unknown",bare)
        self.assertIn("0 recorded calls",self.report([step(0,10_000)],"--tools"))
        self.assertIn("steps=0",self.report([],"--tools"))

    def test_arguments_and_fallback(self):
        self.assertIn("unexpected metrics argument",self.report([],"--bogus",rc=2))

    def test_metrics_and_usage_work_bounds(self):
        import io
        from unittest.mock import patch
        import metrics
        rows = [
            dict(ts=f"2026-01-01T00:{i//60:02d}:{i%60:02d}Z", sessionID=f"s{i%4}", branch="main",
                 model="anthropic/claude-sonnet-5-6", input=100, output=20, cacheRead=50_000,
                 cacheWrite=500, context=50_600, maskedChars=10)
            for i in range(40)
        ]
        # 1. usage.walk parses timestamps at most once per step and counters once per step.
        with patch.object(usage, "seconds", wraps=usage.seconds) as sec_fn, \
             patch.object(usage, "counters", wraps=usage.counters) as cnt_fn:
            sess_rows = [r for r in rows if r["sessionID"] == "s0"]
            out = list(usage.walk(sess_rows))
            self.assertEqual(len(out), len(sess_rows))
            self.assertLessEqual(sec_fn.call_count, len(sess_rows))
            self.assertEqual(cnt_fn.call_count, len(sess_rows))
        # 2. Default metrics extracts each step row once and skips full summarize(); --sessions calls summarize() once per session.
        with tempfile.TemporaryDirectory() as tmp:
            mdir = Path(tmp)/"metrics"
            bdir = Path(tmp)/"branches"
            mdir.mkdir(); bdir.mkdir()
            (mdir/"steps.jsonl").write_text("".join(json.dumps(r)+"\n" for r in rows))
            with patch.object(metrics, "_extract_row", wraps=metrics._extract_row) as ext_fn, \
                 patch.object(metrics, "summarize", wraps=metrics.summarize) as sum_fn, \
                 patch.object(sys, "argv", ["metrics", str(mdir), str(bdir)]), \
                 patch.object(sys, "stdout", io.StringIO()):
                metrics.main()
                self.assertEqual(ext_fn.call_count, len(rows))
                self.assertEqual(sum_fn.call_count, 0)
            with patch.object(metrics, "summarize", wraps=metrics.summarize) as sum_fn, \
                 patch.object(sys, "argv", ["metrics", str(mdir), str(bdir), "--sessions"]), \
                 patch.object(sys, "stdout", io.StringIO()):
                metrics.main()
                self.assertEqual(sum_fn.call_count, 4)
        # 3. Legacy zero values for compacted/stuck must not be counted as invalid fields.
        b = metrics.new_bucket()
        metrics.add_row(b, dict(
            model="anthropic/claude-sonnet-5-6", input=10, output=5, cacheRead=100,
            cacheWrite=0, context=110, maskedChars=0, compacted=0, stuck=0,
        ))
        self.assertEqual(b["bad_fields"], 0)
        self.assertEqual(b["comp"], 0)
        self.assertEqual(b["stuck"], 0)


if __name__=="__main__":
    unittest.main()
