"""Guard the command-startup fast paths without relying on timing."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]


class Startup(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name).resolve()
        self.bin = self.tmp/"harness/bin"
        self.lib = self.tmp/"harness/lib"
        shutil.copytree(ROOT/"bin",self.bin,ignore=shutil.ignore_patterns("__pycache__"))
        shutil.copytree(ROOT/"lib",self.lib,ignore=shutil.ignore_patterns("__pycache__"))
        self.repo = self.tmp/"repo"
        self.repo.mkdir()
        self.cache = self.tmp/"cache"
        self.pyc = self.cache/"agent-peek/pyc"
        self.env = dict(os.environ,HOME=str(self.tmp),XDG_CACHE_HOME=str(self.cache),GIT_CONFIG_NOSYSTEM="1",
                        AGENT_AVAILABLE="opencode_models,compact_session")
        for name in ("OPENCODE_SESSION_ID","PYTHONDONTWRITEBYTECODE"):
            self.env.pop(name,None)
        (self.repo/"README.md").write_text("# Pet\n")
        self.call("git","init","-qb","main")
        self.call("git","add",".")
        self.call("git","-c","user.name=t","-c","user.email=t@example.com","commit","-qm","fixture")

    def call(self,*args,cwd=None,rc=0):
        run = subprocess.run(args,cwd=cwd or self.repo,env=self.env,capture_output=True,text=True)
        self.assertEqual(run.returncode,rc,(args,run.stdout,run.stderr))
        self.assertNotIn("Traceback",run.stderr)
        return run.stdout+run.stderr

    def compiled(self):
        return sorted(p.name.split(".")[0] for p in self.pyc.rglob("*.pyc"))

    def test_bytecode_is_private_and_outside_the_checkout(self):
        before = sorted([*self.bin.rglob("*"),*self.lib.rglob("*")])
        self.call(self.bin/"agent","tools","search","models")
        self.assertEqual(sorted([*self.bin.rglob("*"),*self.lib.rglob("*")]),before)
        # Harness modules only: the standard library keeps its own bytecode.
        self.assertEqual(self.compiled(),["cli","discovery"])
        self.assertEqual(self.pyc.stat().st_mode & 0o777,0o700)
        self.assertEqual(self.pyc.parent.stat().st_mode & 0o777,0o700)
        cached = next(self.pyc.rglob("cli.*.pyc"))
        stamp = cached.stat().st_mtime_ns
        self.call(self.bin/"agent","tools","search","models")
        self.assertEqual(cached.stat().st_mtime_ns,stamp)
        # An edited module is recompiled, never served from the old bytecode.
        source = self.lib/"discovery.py"
        source.write_text(source.read_text().replace('"suggestion: "','"edited suggestion: "'))
        self.assertIn("edited suggestion: opencode_models",self.call(self.bin/"agent","tools","search","model"))

    def test_unsafe_cache_is_never_used(self):
        def refused(message):
            self.assertIn("opencode_models",self.call(self.bin/"agent","tools","search","models"),message)
            self.assertEqual([p for p in self.tmp.rglob("*.pyc")],[],message)
        self.pyc.mkdir(parents=True)
        self.pyc.parent.chmod(0o700)
        self.pyc.chmod(0o770)
        refused("group writable")
        self.pyc.rmdir()
        (self.tmp/"elsewhere").mkdir()
        self.pyc.symlink_to(self.tmp/"elsewhere")
        refused("symlink")
        self.pyc.unlink()
        self.pyc.mkdir(mode=0o700)
        self.pyc.parent.chmod(0o777)
        refused("replaceable by others")
        shutil.rmtree(self.cache)
        self.cache.write_text("not a directory")
        refused("unwritable")
        # A relative cache would resolve inside the repository being read.
        self.env["XDG_CACHE_HOME"] = "cache"
        refused("relative")
        self.assertFalse((self.repo/"cache").exists())

    def test_plain_discovery_matches_the_option_parser(self):
        for args in (("search","models"),("search","model"),("search","absent"),("regex","^open"),("regex","("),
                     ("load","opencode_models"),("load","other"),("search",""),("search","two words")):
            seen = []
            for extra in ((),("--limit","30")):  # any option takes the full parser
                run = subprocess.run([self.bin/"agent","tools",*args,*extra],cwd=self.repo,env=self.env,capture_output=True)
                seen.append((run.returncode,run.stdout,run.stderr))
            self.assertEqual(*seen,args)

    def test_cache_subtrees_are_excluded_from_worktree_indexes(self):
        cache = self.repo/"scratch"
        cache.mkdir()
        alias = self.tmp/"cache-alias"
        alias.symlink_to(cache,target_is_directory=True)
        self.env["XDG_CACHE_HOME"] = str(alias)
        logs = cache/"agent-logs"
        logs.mkdir()
        (logs/"capture.log").write_text("captured\n")
        self.call("git","add","scratch/agent-logs/capture.log")
        self.call("git","-c","user.name=t","-c","user.email=t@example.com","commit","-qm","tracked log")
        (cache/"agent-peek-example.py").write_text("def example(): pass\n")
        self.call(self.bin/"agent","index","refresh",".")
        self.assertTrue((cache/"agent-peek/index.sqlite").exists())
        self.assertTrue(list((cache/"agent-peek/pyc").rglob("*.pyc")))
        out = self.call(self.bin/"agent","index","status",".")
        self.assertIn("files=2",out)
        self.assertIn("scratch/agent-peek-example.py",out)
        self.assertNotIn("scratch/agent-peek/",out)
        self.assertNotIn("scratch/agent-logs/",out)
        sha = self.call("git","rev-parse","HEAD").strip()
        self.call(self.bin/"agent","index","refresh",".","--sha",sha)
        self.assertIn("scratch/agent-logs/capture.log",
                      self.call(self.bin/"agent","index","status",".","--sha",sha))

    def test_commands_import_only_what_they_use(self):
        code = ("import sys; sys.path.insert(0,sys.argv.pop(1)); import cli\n"
                "try: cli.main()\nexcept SystemExit: pass\n"
                "print(sorted({'argparse','sqlite3','subprocess','json','shutil','difflib','uuid'} & set(sys.modules)))")
        def loaded(*args):
            return self.call("python3","-IB","-c",code,str(self.lib),*args).splitlines()[-1]
        self.assertEqual(loaded("tools","load","opencode_models"),"[]")
        self.assertEqual(loaded("tools","search","models"),"[]")
        for topic in ("query","symbol","section","context","text","refs","around","get","tools",
                      "read","find","outline","data","run","check","crates","graph","links","analyze",
                      "session","index","log","branch","harness"):
            help_text = self.call(self.bin/"agent","help",topic)
            self.assertIn(f"bin/agent {topic}",help_text)
            self.assertEqual(loaded("help",topic),"[]")
            if topic in ("query","symbol","section","context","text","refs","around","get","tools"):
                for flag in ("-h","--help"):
                    self.assertEqual(self.call(self.bin/"agent",topic,flag),help_text)
                    self.assertEqual(loaded(topic,flag),"[]")
        self.assertNotRegex(loaded("log","list"),"shutil|uuid|difflib")
        tcode = ("import sys; sys.path.insert(0,sys.argv.pop(1)); target = sys.argv.pop(1)\n"
                 "mod = __import__(target)\n"
                 "try: mod.main(sys.argv[1:])\nexcept SystemExit as e: _rc = e.code\n"
                 "print(sorted({'cli','argparse','sqlite3'} & set(sys.modules)))")
        def loaded_target(target,*args,cwd=None):
            run = subprocess.run(["python3","-IB","-c",tcode,str(self.lib),target,*args],
                                 cwd=cwd or self.repo,env=self.env,capture_output=True,text=True)
            self.assertEqual(run.returncode,0,(target,args,run.stdout,run.stderr))
            return run.stdout.splitlines()[-1]
        self.assertEqual(loaded_target("branch","list"),"[]")
        self.call(self.bin/"agent","branch","init","--items","5","--owner","t","--paths","x","claim","check")
        # resume.py currently imports store.py (sqlite3) at module level when a ledger exists.
        self.assertNotRegex(loaded_target("branch","status"),"cli|argparse")
        self.assertEqual(loaded_target("harness","sync","--json"),"[]")
        self.assertEqual(loaded_target("harness","doctor",cwd=ROOT),"[]")
        lazy = ("import sys; sys.path.insert(0,sys.argv[1]); import crates; crates.main(['--help'])\n"
                "print(sorted({'argparse','json','subprocess','tomllib'} & set(sys.modules)))")
        self.assertEqual(self.call("python3","-IB","-c",lazy,str(self.lib)).splitlines()[-1],"[]")
        tools = self.tmp/"cargo-stub"
        tools.mkdir()
        (tools/"cargo").write_text('#!/bin/sh\necho \'{"packages":[],"workspace_members":[],"workspace_root":"/"}\'\n')
        (tools/"cargo").chmod(0o755)
        self.env["PATH"] = str(tools)+":"+self.env["PATH"]
        self.assertEqual(loaded_target("crates"),"[]")
        self.assertEqual(self.call(self.bin/"agent","crates"),"no workspace crates\n")
        self.assertIn("crates",self.compiled())

    def test_query_alias(self):
        self.call(self.bin/"agent","index","refresh",".")
        for args in (("symbol","Pet"),("section","Pet"),("context","Pet","--budget","900"),
                     ("text","Pet"),("refs","Pet"),("around","Pet"),("get","Pet")):
            self.assertEqual(self.call(self.bin/"agent","query",*args),self.call(self.bin/"agent",*args))
        usage = self.call(self.bin/"agent","help","query")
        for args in ((),("unknown",)):
            run = subprocess.run([self.bin/"agent","query",*args],cwd=self.repo,env=self.env,
                                 capture_output=True,text=True)
            self.assertEqual((run.returncode,run.stdout),(2,""))
            self.assertTrue(run.stderr.endswith(usage),run.stderr)
            if args:
                self.assertIn("unknown query command: unknown",run.stderr)

    def test_resume_reads_the_ledger_branch_uses(self):
        code = "import sys; sys.path.insert(0,sys.argv[1]); from resume import current; print(current())"
        linked = self.tmp/"linked"
        self.call("git","worktree","add","-qb","feature/ü-x",linked)
        (linked/"sub").mkdir()
        for folder in (self.repo,linked,linked/"sub"):
            self.call(self.bin/"agent","branch","init","--force","--items","5","--owner","t","--paths","x","claim","check",cwd=folder)
            path = Path(self.call("python3","-IB","-c",code,str(self.lib),cwd=folder).strip())
            ledger = json.loads(self.call(self.bin/"agent","branch","status",cwd=folder))
            self.assertEqual(json.loads(path.read_text())["branch"],ledger["branch"])
            self.assertIn("goal: claim",self.call(self.bin/"agent","log","resume",cwd=folder))
        self.assertEqual(len(list((self.repo/"target/agent/branches").glob("*.json"))),2)
        path.write_text("{")
        self.assertIn("missing branch ledger",self.call(self.bin/"agent","log","resume",cwd=linked,rc=2))
        path.unlink()
        self.assertIn("missing branch ledger",self.call(self.bin/"agent","log","resume",cwd=linked,rc=2))

    def test_process_counts(self):
        tools = self.tmp/"tools"
        tools.mkdir()
        (tools/"python3").write_text('#!/bin/sh\necho x >> "$HOME/trace"\nPATH="$ORIGINAL_PATH" exec python3 "$@"\n')
        (tools/"python3").chmod(0o755)
        trace = self.tmp/"trace"
        empty = self.call(self.bin/"agent","branch","list")
        self.assertIn("no ledgers",empty)
        for name in "abc":
            self.call(self.bin/"agent","branch","--branch",name,"init","--items","5","--owner","t","--paths",name,"claim "+name,"check")
        (self.repo/"target/agent/branches/dir.json").mkdir()
        self.call(self.bin/"agent","branch","init","--items","5","--owner","t","--paths","x","claim","check")
        self.env.update(ORIGINAL_PATH=self.env["PATH"],PATH=str(tools)+":"+self.env["PATH"])
        for args,lines in ((("agent","branch","list"),4),(("agent","log","resume"),None),(("agent","branch","status"),1)):
            trace.write_text("")
            output = self.call(self.bin/args[0],*args[1:])
            self.assertEqual(trace.read_text().count("x"),1,args)
            if lines:
                self.assertEqual(len(output.splitlines()),lines,output)

    def test_outline_on_every_available_awk(self):
        text = ("# One\n   ## Indented is not a heading here\n###### Six\n####### Seven\n#NoSpace\n"
                "```\n# in backticks\n~~~\n```\n   ~~~~ py\n# in tildes\n~~~\n~~~~\n    ```\n#\tTab\n``\n## Last\n")
        expected = "1: # One\n3: ###### Six\n15: #\tTab\n17: ## Last\n"
        (self.repo/"a.md").write_text(text)
        (self.repo/"plain").write_text("###### Six\n####### Seven\n")
        found = 0
        for awk in ("mawk","gawk","original-awk"):
            path = shutil.which(awk)
            if not path:
                continue
            found += 1
            tools = self.tmp/awk
            tools.mkdir()
            (tools/"awk").symlink_to(path)
            env = dict(self.env,PATH=str(tools)+":"+self.env["PATH"])
            for file,want in (("a.md",expected),("plain","1: ###### Six\n")):
                run = subprocess.run([self.bin/"agent","outline",file],cwd=self.repo,env=env,capture_output=True,text=True)
                self.assertEqual((run.returncode,run.stdout,run.stderr),(0,want,""),awk)
        if not found:
            self.skipTest("no known awk")


if __name__ == "__main__":
    unittest.main()
