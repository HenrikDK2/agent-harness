"""Probe installed OpenCode through a loopback-only scripted provider; no inference.

Tasks count compact JSON request objects and response deltas, not SSE framing or
reported usage. Pass --o200k-cache an already cached rank file to also count tokens.

--cache [boundary warm reads nudge tools guard compact threshold dirty later ranges late resume]
uses the installed OpenAI Responses adapter and synthetic usage. The first item
after a full prefix is an append. A schema hash marked * is new or changed.
Settings include cache and continuation controls; per-session keys are compared
within each run and left to the host. No request bodies or headers are logged.
--cache reopen [reopen-clean reopen-compact reopen-fork compact-warm compact-auto compact-fail]
continues one session in new processes against ab9769e and compares tools and
input, including the summary request. Run one or more by name; "reopen" is one case.
--cache storm reports a cache-write storm and checks the alarm stays out of the prompt.
--cache background checks our compaction request while the host prepares a summary early.
--cache keepwarm turns on the host's keep-warm ping and compares it with the last request.
--cache syntax checks that an edit which breaks a file says so in its own result.
--cache hidden checks the notes on a cut result and on a search result.
--cache writes checks shell edits against the edit permission, and their syntax.
--cache host-limit isolates max_output_tokens with plugins and auto-compaction off.
--cache --paired --batch pins Phase 4, checks unchanged calls and compares planned reads.

Separate provider protocol (approval required; no live mode here): one fresh
session per arm, PRE_CACHE plugin vs working plugin, same host, runner, startup
files, permissions, fixture inventory and openai/gpt-6.3-astra#medium. Request
the boundary script in order, one tool per turn, then ask for the middle path
and failing exit status. Allow one receipt lookup in either arm. Check all
15 actions, evidence and permission decisions; flag divergent actions. Cap each
arm at 18 requests including retries, 5 minutes and $2, stopping the pair on
any cap. Compare ordinary input, cache reads/writes, output, actual cost, elapsed
time and retries per request and in total. Report incomplete runs separately.
"""
import argparse
from collections import Counter
from contextlib import nullcontext
from collections.abc import Callable
from dataclasses import dataclass
import hashlib
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time
import threading
import tarfile
import io
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
BASE = "34a16f73a9a71d95f500768188f277b90a1597f4"
PRE_CACHE = "528af47a1b09a1a77032dbf393df804b313af3bc"
WARM_BASE = "0029f266db81c41c7358ff80f8841d104586bd5f"
PHASE4 = "65ba5a1792571638ab58fb9f6806c2c0e6121008"
PHASE5 = "ab9769e2522de907f5573c66125a9ba2781fa0c1"
INSTALL = ("bin","docs","AGENTS.md.template",".opencode","skills","install.sh")
ASTRA = "gpt-6.3-astra"
SUMMARY = """## Objective
- Check fetch

## Requirements
- (none)

## Decisions
- (none)

## Work State
### Completed
- Read file

### Active
- Verify

### Blocked
- (none)

## Next Move
1. Check ledger

## Relevant Files
- `src/x.py`: fetch

## Important Context
- (none)"""


GROWTH = (100000,150000,225000,255000,30000)


@dataclass(frozen=True)
class Task:
    name: str
    steps: tuple[tuple[str, tuple[str, ...]], ...]
    cargo_call: str = ""


REFRESH = ("index refresh src", ("scoped", "files=2 parsed=2"))
LOOKUP = Task("lookup", (
    REFRESH,
    ("symbol fetch src --source", ("k+42",)),
    ("section Fetch src --source", ("Adds 42",)),
))
BATCH = Task("lookup-batch", (
    REFRESH,
    ("get fetch Fetch --scope src", ("k+42", "Adds 42")),
))
TASKS = (
    LOOKUP,
    Task("pass", (("run --format cargo-test -- cargo test --bins", ("PASS log=",)),), "test --bins\n"),
    Task("fail", (("run --format cargo-test -- cargo test fail", ("exit=101", "src/lib.rs:22")),), "test fail\n"),
    Task("resume", (("log resume", ("goal: fetch key", "blockers: none recorded", "verified: cargo test --bins")),)),
    Task("compact", (("read src/x.py 1-1",("fetch",)),)),
    Task("compact-dirty", (("read src/x.py 1-1",("fetch",)),)),
    Task("discovery", (("tools search models",("opencode_models",)),
                       ("tools search modles",("suggestion: opencode_models",)),
                       ("tools regex models$",("opencode_models",)),
                       ("tools load unknown",("unavailable",)),
                       ("tools load opencode_read_mcp_resource",("denied",)),
                       ("tools load opencode_models",("selected opencode_models",)))),
)


def check_surface(role: str, names: list[str]) -> None:
    required = {"read", "webfetch", "websearch"} if role == "scout" else {"read", "shell"}
    if role == "lead":
        required.add("subagent")
    if role in {"worker", "runner"}:
        required.update(("edit", "write"))
    removed = {"grep", "glob"}
    if role != "lead":
        removed.add("classify")
        removed.update(name for name in names if name.startswith(
            ("automation_", "generate_", "opencode_session_", "opencode_worktree_")))
    assert required.issubset(names), (role, required.difference(names))
    assert removed.isdisjoint(names), (role, removed.intersection(names))


def compact_json(value: object) -> str:
    return json.dumps(value,ensure_ascii=False,separators=(",",":"))


def local_counter(cache: Path | None) -> Callable[[str], int] | None:
    if cache is None:
        return None
    try:
        from tiktoken import Encoding
        from tiktoken_ext.openai_public import o200k_base
    except ImportError:
        print("o200k_base unavailable: optional tiktoken not usable by this Python",file=sys.stderr)
        return None

    def read_ranks(_source: str, expected_hash: str | None = None) -> bytes:
        ranks = cache.read_bytes()
        if hashlib.sha256(ranks).hexdigest() != expected_hash:
            raise ValueError(f"not the expected o200k_base rank file: {cache}")
        return ranks

    # Replace the cache reader itself: no URL is opened, even on a miss or bad hash.
    with patch("tiktoken.load.read_file_cached",read_ranks):
        encoding = Encoding(**o200k_base())
    return lambda text: len(encoding.encode_ordinary(text))


def report_task(task: Task, wire: list[tuple[str, str]], schema: int, system: int,
                counter: Callable[[str], int] | None) -> None:
    sizes = [sum(len(text.encode()) for text in side) for side in zip(*wire)]
    tokens = [sum(map(counter,side)) for side in zip(*wire)] if counter else ["n/a","n/a"]
    print(f"{task.name} PASS requests={len(wire)} schema_bytes={schema} system_bytes={system} "
          f"serialized_input_bytes={sizes[0]} serialized_output_bytes={sizes[1]} "
          f"o200k_base_input_tokens={tokens[0]} o200k_base_output_tokens={tokens[1]}",flush=True)


class Fixture(BaseHTTPRequestHandler):
    def log_message(self,*args):
        pass

    def do_POST(self):
        raw = self.rfile.read(int(self.headers["Content-Length"]))
        data = json.loads(raw)
        if getattr(self.server,"replay",None):
            return self.respond(data,raw)
        tools = data.get("tools",[])
        messages = data.get("messages",[])
        delta = {"content":"ok"}
        reason = "stop"
        if tools:
            names = [t["function"]["name"] for t in tools]
            results = [m["content"] for m in messages if m["role"]=="tool"]
            n = len(results)
            if not n and self.server.schema is None:
                self.server.schema = (names,len(compact_json(tools).encode()))
                self.server.described = {t["function"]["name"]:len(t["function"]["description"].encode()) for t in tools}
                self.server.policy = sum(len(m["content"].encode()) for m in messages if m["role"]=="system" and isinstance(m["content"],str))
            else:
                self.server.results = results
            if self.server.compact and self.server.sent:
                delta = {"content":"fixture summary"}
            elif "shell" in names and n<len(self.server.commands):
                fn = {"name":"shell","arguments":json.dumps({"command":self.server.commands[n]})}
                delta = {"tool_calls":[dict(index=0,id=f"call_{n}",type="function",function=fn)]}
                reason = "tool_calls"
                self.server.sent = True
        if self.server.wire is not None:
            self.server.wire.append((compact_json(data),compact_json(delta)))
        if self.server.compact and any("<template>" in str(m.get("content")) for m in messages):
            delta = {"content":SUMMARY}
            self.server.wire[-1] = (compact_json(data),compact_json(delta))
        self.send_response(200)
        self.send_header("Content-Type","text/event-stream")
        self.end_headers()
        for part,end in [(delta,None),({},reason)]:
            frame = dict(id="fixture",model="probe",object="chat.completion.chunk",created=1,
                          choices=[dict(index=0,delta=part,finish_reason=end)])
            if self.server.compact and end=="tool_calls":
                frame["usage"] = dict(prompt_tokens=64000,completion_tokens=5,total_tokens=64005)
            self.wfile.write(("data: "+json.dumps(frame)+"\n\n").encode())
        self.wfile.write(b"data: [DONE]\n\n")

    def respond(self,data,raw):
        s = self.server
        normal = any(t.get("name")=="shell" for t in data.get("tools",[]))
        summary = "<template>" in str(data["input"])
        s.captures.append((data,raw,summary,s.trace.read_text().splitlines()))
        n = len(s.captures)
        call = normal and not summary and bool(s.queue)
        output = []
        width = 2 if s.arm=="together" and n==2 else 1
        for i in range(width if call else 0):
            name,args = s.queue.pop(0)
            if s.case=="excerpts" and "$RECEIPT" in args["command"]:
                # Only the completed check supplies the ID. No extra discovery call.
                key, = re.findall(r"FAILED log=([a-f0-9]{32})",compact_json(data["input"]))
                args = dict(command=args["command"].replace("$RECEIPT",key))
            s.calls += 1
            output.append(dict(type="function_call",id=f"fc_{n+i}",call_id=f"call_{n+i}",name=name,
                               arguments=compact_json(args),status="completed"))
        if not call:
            text = ("unusable" if s.bad_summary else SUMMARY) if summary else "ok"
            output.append(dict(type="message",id=f"msg_{n}",role="assistant",status="completed",
                               content=[dict(type="output_text",text=text,annotations=[])]))
        tokens = 250001 if s.large and (summary or n in s.large) else 100
        response = dict(id=f"resp_{n}",object="response",model=ASTRA,created_at=1,
                         status="completed",output=output,usage=dict(input_tokens=tokens,
                        output_tokens=5,total_tokens=tokens+5))
        if s.case=="background":
            # Give a background summary time to start before the next step ends.
            time.sleep(.4)
            tokens = 20000 if summary else GROWTH[min(sum(not c[2] for c in s.captures),len(GROWTH))-1]
            response["usage"].update(input_tokens=tokens,total_tokens=tokens+5)
        if s.case=="storm":
            # Synthetic: 150k context that reuses 8k from the second request on.
            response["usage"].update(input_tokens=150000,total_tokens=150005,
                                     input_tokens_details=dict(cached_tokens=8000 if n>1 else 0))
        self.send_response(200)
        self.send_header("Content-Type","text/event-stream")
        self.end_headers()
        def emit(kind,**kw):
            frame = dict(type="response."+kind,**kw)
            self.wfile.write(f"event: response.{kind}\ndata: {compact_json(frame)}\n\n".encode())
        emit("created",response=dict(response,status="in_progress",output=[]))
        start = dict(arguments="") if call else dict(content=[])
        for i,item in enumerate(output):
            emit("output_item.added",output_index=i,item=dict(item,status="in_progress",**start))
            if call:
                emit("function_call_arguments.delta",output_index=i,item_id=item["id"],delta=item["arguments"])
            else:
                emit("output_text.delta",output_index=i,item_id=item["id"],content_index=0,delta=text)
            emit("output_item.done",output_index=i,item=item)
        emit("completed",response=response)


def probe(role,server,baseline,task: Task | None = None,
          counter: Callable[[str], int] | None = None,max_system_bytes: int | None = None) -> None:
    # Reuse the same absolute path in independent, fresh installs for cache A/B.
    with (nullcontext(server.work) if hasattr(server,"work") else tempfile.TemporaryDirectory()) as work:
        repo = Path(work)/"consumer"
        repo.mkdir()
        env = dict(PATH=work+":"+os.environ["PATH"],HOME=work,PROBE_KEY="fixture",AGENT_HARNESS_NO_SYNC="1",
                   OPENCODE_DISABLE_MODELS_FETCH="1",OPENCODE_DISABLE_AUTOUPDATE="1",
                   XDG_CONFIG_HOME=work+"/config",XDG_DATA_HOME=work+"/data",
                   XDG_CACHE_HOME=work+"/cache",XDG_STATE_HOME=work+"/state",GIT_CONFIG_NOSYSTEM="1")
        if task is None:
            env["AGENT_MEASURE_SCHEMAS"] = "1"
        else:
            env.update(GIT_AUTHOR_DATE="2000-01-01T00:00:00Z",GIT_COMMITTER_DATE="2000-01-01T00:00:00Z")
        def call(*args):
            return subprocess.run(args,cwd=repo,env=env,capture_output=True,text=True,timeout=35,check=True)
        call("git","init","-q")
        harness = repo/".agent-harness"
        harness.mkdir()
        if getattr(server,"replay",None):
            pinned = server.arm in ("base","together")
            for name in (() if pinned else (*INSTALL, "lib")):
                src = ROOT/name
                if src.is_dir():
                    shutil.copytree(src,harness/name)
                else:
                    shutil.copy(src,harness/name)
            if baseline:
                ref = server.base if pinned else PRE_CACHE
                paths = INSTALL if pinned else (".opencode/compact",)
                archive_paths = subprocess.check_output(
                    ["git","ls-tree","--name-only",ref,"--",*paths],cwd=ROOT,text=True).splitlines()
                if not archive_paths:
                    raise RuntimeError(f"No install paths {paths} in {ref}")
                data = subprocess.check_output(["git","archive",ref,*archive_paths],cwd=ROOT)
                with tarfile.open(fileobj=io.BytesIO(data)) as tar:
                    tar.extractall(harness,filter="data")
            server.trace = Path(work)/"trace"
            server.trace.touch()
            if server.case!="host-limit":
                instrument(harness/".opencode/compact/index.ts","base" if pinned else server.arm)
        elif baseline:
            data = subprocess.check_output(["git","archive",BASE],cwd=ROOT)
            with tarfile.open(fileobj=io.BytesIO(data)) as tar:
                tar.extractall(harness,filter="data")
        else:
            for name in (*INSTALL, "lib"):
                (harness/name).symlink_to(ROOT/name)
        call("sh",harness/"install.sh","--opencode")
        if getattr(server,"replay",None):
            server.project = (repo/"AGENTS.md").read_text().strip()
        cargo_script = "#!/bin/sh\necho \"$*\" >> \"$HOME/calls\"\necho 'running 1 test'\n"
        if task:
            cargo_script += """awk 'BEGIN{for(i=0;i<5000;i++) print "noise"}'
if [ "$2" = fail ]; then
    echo 'thread x panicked at src/lib.rs:22'
    echo 'test result: FAILED. 0 passed; 1 failed; 0 ignored;'
    exit 101
fi
"""
            (repo/"src").mkdir()
            (repo/"src/x.py").write_text("def fetch(k):\n    return k+42\n")
            (repo/"src/x.md").write_text("# Fetch\nAdds 42 to the supplied key.\n")
            if getattr(server,"replay",None):
                (repo/"src/data").write_text("start\n"+"fixture data\n"*200+"end\n")
                for i in range(180):
                    (repo/f"src/inventory-record-{i:03d}.md").touch()
            (repo/".gitignore").write_text("*\n!bin/\n!bin/*\n!src/\n!src/*\n")
        cargo = Path(work)/"cargo"
        cargo.write_text(cargo_script+"echo 'test result: ok. 1 passed; 0 failed; 0 ignored;'\n")
        cargo.chmod(0o755)
        call("git","add","bin",*(("src",) if task else ()))
        call("git","-c","user.email=test@example.com","-c","user.name=test","commit","-qm","fixture")
        resume_head = None
        server.compact = task is not None and task.name.startswith("compact")
        server.sent = False
        if task and (task.name == "resume" or server.compact):
            resume_head = call("git","rev-parse","HEAD").stdout.strip()
            branch_cmd = ("bin/branch",) if (repo/"bin/branch").is_file() else ("bin/agent","branch")
            call(*branch_cmd,"init","--items","5","--owner","sample","--paths","src","fetch key","cargo test --bins")
            receipt = call("bin/agent","run","--format","cargo-test","--","cargo","test","--bins").stdout.split("log=")[1].split()[0]
            call(*branch_cmd,"round","--sha",resume_head,"--receipt",receipt,"runner","PASS","cargo test --bins")
            assert (Path(work)/"calls").read_text()=="test --bins\n"
            (Path(work)/"calls").unlink()
            if task.name=="compact-dirty":
                (repo/"src/x.py").write_text("def fetch(k): return k+43\n")
        cfg = repo/".opencode/opencode.jsonc"
        config = json.loads(re.sub(r"(?m)^\s*//.*","",cfg.read_text()))
        # The plugin shortens known tool text for Claude by model name. This is still the loopback.
        model = "claude-sonnet-5-6" if task is None and not baseline else "probe"
        config["agents"][role].update(mode="primary",model="fixture/"+model)
        config["default_agent"] = role
        if getattr(server,"replay",None):
            server.prompt = re.sub(r"\{file:([^}]+)\}",lambda m: (cfg.parent/m[1]).read_text().strip(),
                                   config["agents"][role]["system"])
        config["providers"] = {"fixture":dict(name="loopback",env=["PROBE_KEY"],
            package="@opencode/ai/providers/openai-compatible",
            settings=dict(baseURL=f"http://127.0.0.1:{server.server_port}/v1"),models={model:{"name":model}})}
        config["agents"][role]["permissions"].append(dict(action="shell",resource="cargo test --lib",effect="deny"))
        if task is not None and getattr(server,"case",None) not in ("syntax","background","hidden","writes"):
            # Any configured server, even a disabled one, keeps the MCP tools these cases use.
            config["mcp"] = {"servers":{"fixture":dict(type="local",command=["true"],disabled=True)}}
        if server.compact:
            config["providers"]["fixture"]["models"]["probe"]["limit"] = {"context":65536,"output":8192}
        if task and task.name=="discovery":
            config["agents"][role]["permissions"].append(dict(action="opencode_read_mcp_resource",resource="*",effect="deny"))
        if getattr(server,"replay",None):
            if server.case in ("threshold","host-limit","compact-warm","compact-fail"):
                config["compaction"] = {"auto":False}
            if server.case=="host-limit":
                config["plugins"] = []
            model = f"fixture/{ASTRA}#medium"
            config["agents"][role]["model"] = model
            config["providers"]["fixture"].update(package="@opencode/ai/providers/openai/responses",
                models={ASTRA:dict(name=ASTRA,variants=[dict(id="medium",settings=dict(reasoningEffort="medium"))])})
            if server.case=="keepwarm":
                config["providers"]["fixture"]["settings"]["cache"] = dict(
                    ttl="1h",warming=dict(interval="3 seconds",duration="5 seconds"))
            if server.case=="writes" and role=="reviewer":
                skill = repo/".opencode/skills/deploy/SKILL.md"
                skill.parent.mkdir(parents=True)
                skill.write_text("---\nname: deploy\ndescription: Ship it.\n---\nRun make ship.\n")
            if server.case=="writes":
                config["agents"][role]["permissions"].append(dict(action="edit",resource="src/locked.py",effect="deny"))
            if server.case=="background":
                config["providers"]["fixture"]["models"][ASTRA]["limit"] = dict(context=400000,input=310000,output=128000)
            cfg.write_text(json.dumps(config))
            server.captures = []
            server.calls = 0
            server.queue = list(server.replay)
            run = (shutil.which("opencode"),"--standalone","run","--auto","--agent",role,"-m",model)
            call(*run,"--title","fixture","fixture")
            if server.case=="background":
                verify_background(server,repo)
                return
            if server.case=="hidden":
                verify_hidden(server,repo)
                return
            if server.case=="writes":
                verify_writes(server,repo)
                return
            if server.case=="syntax":
                verify_syntax(server,repo)
                return
            if server.case=="keepwarm":
                verify_keepwarm(server,repo)
                return
            if server.case=="storm":
                verify_storm(server,repo)
                return
            if server.runs is not None:
                verify_reopen(server,lambda *flags: call(*run,*flags,"next"))
                return
            verify_cache(server,repo,call,receipt if server.compact else None)
            return
        cfg.write_text(json.dumps(config))
        server.schema,server.results = None,[]
        wire: list[tuple[str, str]] = []
        server.wire = wire if task else None
        if baseline:
            server.commands = []
        elif task:
            server.commands = ["bin/agent "+command for command,_ in task.steps]
        else:
            server.commands = ["bin/agent read AGENTS.md 1-1","true && grep -rn missing / | wc",
                               "cat AGENTS.md | head -n 1; grep -rl 'agent rules' . | grep AGENTS",
                               "bin/agent run --format cargo-test -- cargo test --lib",
                               "bin/agent run --format cargo-test -- cargo test --bins"]
        run = call(shutil.which("opencode"),"--standalone","run","--auto","--agent",role,"-m","fixture/"+model,"fixture")
        if not server.schema:
            raise RuntimeError(run.stderr[-600:])
        names,size = server.schema
        if not baseline:
            check_surface(role,names)
            if task is None:
                # Reviewed short text, and no MCP tools without a configured server.
                expected = {"read":191,"shell":420,"skill":81}
                assert {n:server.described[n] for n in expected if n in names}=={n:v for n,v in expected.items() if n in names}
                assert role=="lead" or not [n for n in names if "_mcp_" in n or n=="skill"],names
        if task:
            if server.compact:
                assert sum("<template>" in data for data,_ in wire)==1
                resumed = wire[-1][0]
                assert "After compaction" in resumed
                assert ("receipt="+receipt in resumed) == (task.name=="compact")
                assert ("verification unavailable" in resumed) == (task.name=="compact-dirty")
                report_task(task,wire,size,server.policy,counter)
                return
            if task.name=="discovery":
                sets = [{t["function"]["name"] for t in json.loads(data).get("tools",[])} for data,_ in wire]
                sets = [names for names in sets if "shell" in names]
                assert len(sets)==len(task.steps)+1 and "opencode_models" in sets[0]
                assert all(s==sets[0] for s in sets)
            assert len(server.results) == len(task.steps), (task.name,server.results)
            for result, (command,facts) in zip(server.results,task.steps):
                assert all(fact in str(result) for fact in facts), (command,result)
            calls = Path(work)/"calls"
            assert (calls.read_text() if calls.exists() else "") == task.cargo_call
            if resume_head is not None:
                assert not call("git","status","--porcelain").stdout
                assert f"candidate {resume_head}" in str(server.results[0])
            if max_system_bytes is not None and not 0 < server.policy <= max_system_bytes:
                raise AssertionError(f"{task.name}: system_bytes={server.policy}; expected 1..{max_system_bytes}")
            report_task(task,wire,size,server.policy,counter)
            return
        print(role,"base" if baseline else "agent",size,len(names),server.policy,flush=True)
        if baseline:
            return
        if role!="scout":
            first,second,filtered,third,fourth = map(str,server.results)
            assert "agent rules" in first and "bin/agent find" in second
            assert "agent rules" in filtered and "./AGENTS.md" in filtered
            assert ("denied" in third.lower() or "permission" in third.lower() or "Runner only" in third)
            if role in ("worker","runner"):
                assert ("PASS log=" if role=="runner" else "PASS exit=0") in fourth
                assert (Path(work)/"calls").read_text()=="test --bins\n"
            else:
                assert not (Path(work)/"calls").exists()


def instrument(plugin,arm):
    """Trace decisions in the disposable install only. Controls change one old hook."""
    source = plugin.read_text()
    def replace(old,new):
        nonlocal source
        assert source.count(old)==1,old
        source = source.replace(old,new)
    if arm=="no-mask":
        replace("event.messages as ChatMessage[]","[] as ChatMessage[]")
    if arm=="no-nudge":
        replace("if (dupRead)","if (false)")
    if arm=="fixed-tools":
        replace("if (selected.get(key)!==name) Reflect.deleteProperty(event.tools,name)","void name")
    if arm=="host-only":
        replace("if (!compactNow) continue","if (true) continue")
    hook = "event.tools = {}" if "event.tools = {}" in source else "// The host sends this history plus one prompt"
    replace(hook,'trace("summary"); '+hook)
    replace("await ctx.session.compact(", 'trace("threshold"); await ctx.session.compact(')
    replace("if (legacyFailure(event.type))",
            'if(event.type.startsWith("session.compaction.")) trace(event.type+":"+data.reason); if (legacyFailure(event.type))')
    if arm in ("base","after","planned"):
        replace('if (event.status !== "completed" || failed || !receipt) return',
                '''trace((duplicate?"reuse":receipt?"hit":"miss")+":"+capture)
        if (event.status !== "completed" || failed || !receipt) {trace("retain");return}''')
        replace("if (text) {",'trace(text?"reduce":"retain"); if (text) {')
    else:
        replace("(part,text) => archive.resolve(sessionID,part,text)",
                '(part,text) => {const id=archive.resolve(sessionID,part,text); trace(id?"hit":"miss"); return id}')
        replace("setBounded(lastSavedChars,", 'trace(`watermark=${stats.watermark},masked=${stats.maskedCount}`); setBounded(lastSavedChars,')
    plugin.write_text('''import { appendFileSync } from "node:fs"
const trace=(value:string)=>appendFileSync(process.env.HOME+"/trace",value+"\\n")
''' + source)


def canonical(value):
    return compact_json(value).encode()


def fingerprint(value):
    return hashlib.sha256(canonical(value)).hexdigest()[:12]


def byte_categories(size,items,previous,summary):
    if summary:
        return Counter(summary=size)
    parts = Counter(metadata=size)
    for i,(kind,value) in enumerate(items):
        if kind=="settings":
            continue
        n = len(canonical(value))
        parts["metadata"] -= n
        if kind.startswith("schema["):
            key = "schemas"
        elif kind=="instructions" or kind.endswith((":developer",":system")):
            key = "policy"
        elif i>=len(previous) or canonical(previous[i])!=canonical(items[i]):
            key = "new"
        elif kind.endswith(":function_call_output"):
            key = "retained_results"
        elif kind.endswith(":function_call"):
            key = "retained_calls"
        else:
            key = "retained_messages"
        parts[key] += n
    return parts


def policy_sections(message,summary):
    """Count escaped content, assigning separators to the preceding section."""
    text = message["content"]
    markers = [("shared","# Shared rules")]
    if "# Shared shell rules" in text:
        markers.append(("shell","# Shared shell rules"))
    markers.extend([("runner","Runner: execute"),
               ("model","# Your Model"),("skills","Skills provide"),("source","Instructions from:"),
               ("startup","# <project> agent rules"),("bindings","## Project bindings"),("work","## Work\n"),
               ("extensions","## Project extensions\n"),("environment","Today's date:")])
    # Older plugins stripped tools, and this line with them, from summaries.
    if not summary or "Optional host tools:" in text:
        markers.append(("discovery","Optional host tools:"))
    offsets = [text.index(m) for _,m in markers]+[len(text)]
    assert offsets[0]==0 and offsets==sorted(offsets)
    sections = {name:len(canonical(text[a:b]))-2 for (name,_),a,b in zip(markers,offsets,offsets[1:])}
    sections["envelope"] = len(canonical(message))-sum(sections.values())
    return sections


def check_tail(value,visible,records):
    # Rebuild from this request alone. No lookup is needed to use these lines.
    lines = value.split("\n")
    number = r"([1-9][0-9]*)"
    header = re.fullmatch(rf"Read file src/data, lines {number}-{number}",lines[0])
    assert header
    first,final = map(int,header.groups())
    restored = [lines[0]]
    key = None
    prev_ref = True
    for line in lines[1:]:
        ref = re.fullmatch(rf"\[lines {number}-{number}: see latest retained read {number}-{number}; "
                           r"bin/agent log read ([a-f0-9]{32}) --kind record\]",line)
        if not ref:
            restored.append(line)
            prev_ref = False
            continue
        assert not prev_ref
        prev_ref = True
        start,end,old,last = map(int,ref.groups()[:4])
        assert old<start<=end<last and start==first+len(restored)-1
        assert key is None or key==ref[5]
        key = ref[5]
        prefix = f"Read file src/data, lines {old}-{last}\n"
        source = next((text.split("\n") for text in reversed(visible) if text.startswith(prefix)),None)
        assert source is not None and len(source)==last-old+2
        restored.extend(source[start-old+1:end-old+2])
    assert not prev_ref and key is not None and first<=final and len(restored)==final-first+2
    assert all(line.startswith(f"{n}: ") for n,line in enumerate(restored[1:],first))
    row = records[key]
    assert row["tool"]=="read" and row["capture"]=="host" and not row["failed"]
    assert row["output"]=="\n".join(restored)
    return key


def verify_cache(s,repo,call,receipt):
    # Logical prefix: settings, ordered schemas, then ordered Responses input.
    # This does not infer the provider's internal tokenization or cache layout.
    s.extended_read = None
    previous = []
    categories = Counter()
    schema = None
    count = total = results = cursor = 0
    breaks = []
    recovered = set()
    tails = {}
    normal = []
    records = {}
    for file in (repo/"target/agent-records").glob("*.jsonl"):
        for line in file.read_bytes().splitlines(keepends=True):
            records[hashlib.sha256(line).hexdigest()[:32]] = json.loads(line)
    resets = []
    for n,(data,raw,summary,events) in enumerate(s.captures,1):
        size = len(raw)
        assert canonical(data)==raw, "unexpected wire encoding"
        if summary or (n>1 and s.captures[n-2][2]):
            resets.append(n)
        assert data["model"]==ASTRA and data["reasoning"]["effort"]=="medium"
        settings = {k:v for k,v in data.items() if k not in ("input","tools","instructions")}
        tools = data.get("tools",[])
        items = [("settings",settings)] + [(f"schema[{i}]",v) for i,v in enumerate(tools)]
        if "instructions" in data:
            items.append(("instructions",data["instructions"]))
        visible = []
        for i,v in enumerate(data["input"]):
            kind = v.get("role",v.get("type"))
            items.append((f"input[{i}]:{kind}",v))
            if kind=="function_call_output":
                results += len(canonical(v))
                if "see latest retained read" in str(v["output"]):
                    tails[v["output"]] = check_tail(v["output"],visible,records)
                elif isinstance(v["output"],str):
                    visible.append(v["output"])
                for key in re.findall(r"log read ([a-f0-9]{32}) --kind record",str(v)):
                    if key in recovered:
                        continue
                    row = records[key]
                    assert row["capture"]=="host" and not row["failed"]
                    out = call("bin/agent","log","read",key,"--kind","record","--handoff",row["sessionID"],
                               "--limit","400","--budget","8000").stdout
                    assert [re.sub(r"^\d+: ","",line) for line in out.splitlines()]==row["output"].splitlines()
                    recovered.add(key)
        common = next((i for i,(a,b) in enumerate(zip(previous,items)) if canonical(a)!=canonical(b)),
                      min(len(previous),len(items)))
        first = items[common][0] if common<len(items) else "end"
        if previous and not common:
            old = previous[0][1]
            first += ":"+",".join(sorted(k for k in settings.keys() | old.keys()
                                        if k not in settings or k not in old or settings[k]!=old[k]))
        if common<len(previous) and n not in resets:
            breaks.append((n,first))
        if previous and n not in resets and s.arm in ("base","after","planned","together"):
            assert len(items)>len(previous)
        prefix = sum(len(canonical(v)) for _,v in items[:common])
        parts = byte_categories(size,items,[] if n in resets else previous,summary)
        categories.update(parts)
        if s.manifest:
            audit = {} if s.arm not in ("base","after","planned","together") else dict(
                sections=policy_sections(data["input"][0],summary),
                schemas={t["name"]:len(canonical(t)) for t in tools})
            with s.manifest.open("a") as out:
                print(compact_json(dict(case=s.case,arm=s.arm,request=n,summary=summary,
                    bytes=size,sha=fingerprint(data),prefix_bytes=prefix,common=common,first=first,parts=parts,
                    plugin=s.base if s.arm in ("base","together") else s.revision if s.arm in ("after","planned") else s.arm,
                    calls=s.calls,
                    host=s.version,role="runner",model=ASTRA,effort="medium",script=fingerprint(s.replay),
                    items=[(kind,len(canonical(v)),fingerprint(v)) for kind,v in items],**audit)),file=out)
        changed = schema!=fingerprint(tools)
        schema = fingerprint(tools)
        total += size
        count += summary
        if not summary:
            normal.append(data)
        diff = "→".join(f"{fingerprint(seq[common][1])}/{len(canonical(seq[common][1]))}B"
                        if common<len(seq) else "-" for seq in (previous,items))
        if n==1:
            core = [t for t in tools if not t["name"].startswith("opencode_")]
            print(f"{s.case}/{s.arm} schema_bytes={len(canonical(tools))} "
                  f"optional_bytes={len(canonical(tools))-len(canonical(core))}")
        print(f"{s.case}/{s.arm} #{n} sha={fingerprint(data)} settings={fingerprint(settings)} "
              f"schema={schema}{'*' if changed else ''} bytes={size} prefix={common}/{len(previous)}:{prefix}B "
              f"first={first} {diff} events={','.join(events[cursor:])}",flush=True)
        cursor = len(events)
        previous = items
    assert sum(categories.values())==total
    print(f"{s.case}/{s.arm} categories={compact_json(categories)}")
    tail_keys = set(tails.values())
    assert tail_keys<=recovered
    recovered -= tail_keys
    print(f"{s.case}/{s.arm} requests={len(s.captures)} input_bytes={total} result_bytes={results} "
          f"compactions={count} recovered={len(recovered)} tails={len(tail_keys)} breaks={breaks} resets={resets} "
          f"calls={s.calls} end={','.join(s.trace.read_text().splitlines()[cursor:])}",flush=True)
    assert not s.queue and s.calls==len(s.replay)
    assert len(normal)==s.calls+1-int(s.arm=="together")
    assert "prompt_cache_key" in normal[0]
    if s.case=="host-limit":
        a,b = normal
        assert not count and not s.trace.read_text()
        assert canonical(a["input"])==canonical(b["input"][:len(a["input"])])
        assert {k for k in a.keys()|b.keys() if k!="input" and a.get(k)!=b.get(k)}==(
            {"max_output_tokens"} if s.large else set())
        print("plugins=off input_tokens=",250001 if s.large else 100,
              "max_output_tokens=",a["max_output_tokens"],b["max_output_tokens"])
        assert 0<b["max_output_tokens"]<=a["max_output_tokens"]
        return
    expected = {"warm":18,"late":19,"ranges":1}.get(s.case,0)
    if s.arm=="after" and s.case in ("reads","nudge","ranges"):
        expected += 1  # The extended read elides its unchanged overlap.
    assert len(tail_keys)==(expected if s.arm in ("base","after") else 0)
    if s.large:
        if s.arm=="before":
            assert count==2
            trace = s.trace.read_text().splitlines()
            assert "threshold" in trace and "session.compaction.ended:auto" in trace
            assert "session.compaction.ended:manual" in trace
        else:
            assert count==len(s.large)
        resumed = compact_json(normal[-1])
        assert "After compaction" in resumed and SUMMARY.splitlines()[0] in resumed
        assert ("receipt="+receipt in resumed)==(s.case!="dirty")
        assert ("verification unavailable" in resumed)==(s.case=="dirty")
        if s.arm in ("base","after"):
            if s.case=="threshold":
                assert breaks in ([],[(2,"settings:max_output_tokens")])
                assert canonical(normal[1]["input"][:len(normal[0]["input"])])==canonical(normal[0]["input"])
                assert canonical(normal[1]["tools"])==canonical(normal[0]["tools"])
            else:
                assert not breaks
            events = s.trace.read_text().splitlines()
            source = "manual" if s.case=="threshold" else "auto"
            assert events.count("threshold")==int(source=="manual")
            assert events.count("session.compaction.ended:"+source)==count
            assert events.count("summary")==count
            assert sum(e.startswith("session.compaction.started:") for e in events)==count
            assert [i for i,c in enumerate(s.captures) if c[2]]==([2] if s.case=="threshold" else sorted(s.large))
            for i,(_,_,summary,_) in enumerate(s.captures):
                if summary:
                    resume = compact_json(s.captures[i+1][0]["input"])
                    assert resume.count("After compaction")==1
                    assert ("receipt="+receipt in resume)==(s.case!="dirty")
                    assert ("verification unavailable" in resume)==(s.case=="dirty")
            assert "fixture data" in resumed and resumed.count("After compaction")==1
            assert any("fixture data" in str(v.get("output")) for v in normal[-1]["input"]
                       if v.get("type")=="function_call_output")
            if s.case=="resume":
                results = [compact_json(v["output"]) for v in normal[-1]["input"]
                           if v.get("type")=="function_call_output"]
                assert len(results)==6 and "fixture data" in results[0]
                assert "unchanged" in results[-1] and len(recovered)==1
                assert compact_json(records[next(iter(recovered))]["output"])==results[0]
            assert "After compaction" not in compact_json(normal[-1]["input"][0])
            assert normal[-1]["input"][:len(normal[-2]["input"])]==normal[-2]["input"]
            if s.case!="dirty":
                assert receipt in call("bin/agent","log","resume").stdout
        return
    assert not count
    if s.arm!="before":
        assert not breaks
    final = normal[-1]
    outputs = [compact_json(i["output"]) for i in final["input"] if i.get("type")=="function_call_output"]
    assert len(outputs)==len(s.replay)
    if s.case in ("warm","late","mixed","excerpts") and s.base==PHASE4:
        check_plan(s,repo,final,records)
    if s.case in ("boundary","warm"):
        if s.arm=="before":
            assert breaks[0]==(16,"input[3]:function_call_output")
        elif s.arm in ("base","after","planned"):
            assert len(recovered)==1 and "log read" in outputs[0] and len(outputs[0])<600
            assert "inventory-record-090" in records[next(iter(recovered))]["output"]
            if s.case=="warm":
                assert all("fixture data" in text for text in outputs[2:])
        assert "diagnostic" in outputs[1] and "exit" in outputs[1].lower()
    if s.case in ("reads","nudge"):
        if s.arm=="before" and s.case=="nudge":
            assert breaks[0]==(3,"input[0]:developer")
        if s.arm in ("base","after"):
            assert "fixture data" in outputs[0] and "unchanged" in outputs[-3]
            assert len(outputs[-3])<len(outputs[0]) and len(recovered)==1
            assert len(records)==len(outputs)-1 and "changed" in outputs[-1]
    if s.case=="tools":
        assert not any(t["name"]=="opencode_read_mcp_resource" for d in normal for t in d["tools"])
        if s.arm=="before":
            assert breaks[0][1].startswith("schema")
        assert "denied" in outputs[0] and "selected opencode_models" in outputs[1]
    if s.case=="guard":
        assert "[loop-guard]" in compact_json(normal[3])
        if s.arm in ("base","after"):
            assert compact_json(final).count("[loop-guard]")==1
            assert "[loop-guard]" in compact_json(normal[3]["input"][-1])
    if s.case=="ranges":
        for text in outputs[1:3]:
            if "unchanged" in text:
                key = re.search(r"log read ([a-f0-9]{32})",text)[1]
                assert key in recovered and compact_json(records[key]["output"])==outputs[0]
            else:
                assert text==outputs[0]
        assert "fixture data" in outputs[0] and "fixture data" in outputs[3]
        assert "changed" in outputs[-1] and "unchanged" not in outputs[-1]
        if s.arm in ("base","after"):
            assert len(recovered)==1 and all("unchanged" in text for text in outputs[1:3])
    if s.arm=="after" and s.case in ("reads","nudge","ranges"):
        result = final["input"][-1]
        assert result["type"]=="function_call_output"
        s.extended_read = records[tails[result["output"]]]["output"]
    if s.case=="late":
        reads = 1 if s.arm=="planned" else 20
        assert all("fixture data" in text for text in outputs[:reads])
        denied,selected,failed,unloaded,loaded,resources,replaced = outputs[reads:]
        assert "denied" in denied and "selected opencode_models" in selected
        assert "exit=101" in failed and "src/lib.rs:22" in failed
        key = re.search(r"log=([a-f0-9]{32})",failed)[1]
        session = next(row["sessionID"] for row in records.values() if key in row["output"])
        failure = call("bin/agent","log","read",key,"5001-5003","--handoff",session).stdout
        assert "src/lib.rs:22" in failure and "FAILED" in failure
        assert "load it first" in unloaded
        assert "selected opencode_list_mcp_resources" in loaded
        assert any(row["tool"]=="opencode_list_mcp_resources" and not row["failed"]
                   and compact_json(row["output"])==resources for row in records.values())
        assert "load it first" in replaced
        assert (Path(s.work)/"calls").read_text()=="test fail\n"
        assert not any(t["name"]=="opencode_read_mcp_resource" for d in normal for t in d["tools"])


def prompt_items(data):
    """Tools, then input: what a prefix cache can match. Limits are not prompt text."""
    return [(f"schema[{i}]",v) for i,v in enumerate(data.get("tools",[]))]+[
        (f"input[{i}]:{v.get('role',v.get('type'))}",v) for i,v in enumerate(data["input"])]


def verify_reopen(s,resume):
    """Compare each request with the previous one, across processes and into the summary."""
    starts = []
    for flags,queue in s.runs:
        starts.append(len(s.captures))
        s.queue = list(queue)
        resume(*flags)
    assert not s.queue
    previous,breaks,notices = [],[],0
    for n,(data,raw,summary,_) in enumerate(s.captures):
        items = prompt_items(data)
        common = next((i for i,(a,b) in enumerate(zip(previous,items)) if canonical(a)!=canonical(b)),
                      min(len(previous),len(items)))
        kept = sum(len(canonical(v)) for _,v in items[:common])
        first = items[common][0] if common<len(items) else "end"
        # Only a completed summary may replace history. A failed one must leave it alone.
        reset = not summary and n and s.captures[n-1][2] and not s.bad_summary
        if common<len(previous) and not reset:
            breaks.append(("summary" if summary else "restart" if n in starts else "warm",first))
        notices = compact_json(data["input"]).count("[agent-compact notice]")
        print(f"{s.case}/{s.arm} #{n+1} bytes={len(raw)} prefix={common}/{len(previous)}:{kept}B first={first}"
              f"{' summary' if summary else ''}{' restart' if n in starts else ''}{' reset' if reset else ''}"
              f" notices={notices}",flush=True)
        if not summary or not s.bad_summary:
            previous = items
        # The host replays history after a failed summary, without its appended prompt.
    s.breaks = breaks
    print(f"{s.case}/{s.arm} breaks={breaks} summaries={sum(c[2] for c in s.captures)} notices={notices}",flush=True)


def reopen_suite(server,cases):
    def shell(command):
        return ("shell",{"command":command})
    fail,ok = shell("echo FAIL diagnostic; exit 1"),shell("echo ok")
    again = [(("--continue",),[ok])]
    # Expected (kind of request, item prefix) of the breaks before this change.
    scripts = {
        "reopen-clean": ([ok,("read",{"path":"src/data"}),shell("git ls-files src")],again,set(),[]),
        "reopen": ([fail]*3+[ok],again,set(),["restart"]),
        "reopen-fork": ([fail]*3+[ok],[(("--continue","--fork"),[ok])],set(),["restart"]),
        "reopen-compact": ([ok,ok],again,{1},["summary","restart"]),
        "compact-warm": ([fail]*3+[ok,ok],[],{4},["summary"]),
        "compact-auto": ([fail]*3+[ok,ok],[],{4},["summary"]),
        "compact-fail": ([fail]*3+[ok,ok,ok],[],{4},["summary","summary","warm"]),
    }
    server.base = PHASE5
    for case in cases:
        server.case = case
        server.replay,server.runs,server.large,expected = scripts[case]
        server.bad_summary = case=="compact-fail"
        # A manual request comes from the plugin threshold; otherwise the host compacts first.
        for server.arm in ("base","after"):
            with tempfile.TemporaryDirectory() as server.work:
                probe("runner",server,server.arm=="base",TASKS[4] if server.large else TASKS[6])
            kinds = [kind for kind,_ in server.breaks]
            assert kinds==([] if server.arm=="after" else expected),(case,server.arm,server.breaks)
    server.runs,server.bad_summary = None,False


def verify_storm(s,repo):
    """The live alarm fires once, in files and logs, and leaves every request append-only."""
    folder = repo/"target/agent-metrics"
    steps = [json.loads(line) for line in (folder/"steps.jsonl").read_text().splitlines()]
    alerts = [json.loads(line) for line in (folder/"alerts.jsonl").read_text().splitlines()]
    assert len(steps)==len(s.replay)+1 and len({row["run"] for row in steps})==1
    assert [(a["event"],a["steps"],a["tokens"],a["since"],a["ts"]) for a in alerts]==[
        ("write_storm",3,3*142000,steps[1]["ts"],steps[3]["ts"])],alerts
    previous = []
    for data,raw,_,_ in s.captures:
        items = prompt_items(data)
        assert canonical(items[:len(previous)])==canonical(previous)
        assert b"storm" not in raw
        previous = items
    print(f"storm/{s.arm} steps={len(steps)} alerts={len(alerts)} breaks=[]")


def verify_background(s,repo):
    """The host compacts by itself at 85% of the input limit, preparing the summary up to 60k
    earlier with no event. The fixture's 310k limit puts its trigger (263.5k) above our 250k
    request, which must still fire and reuse that summary. At 272k the host fires first."""
    folder = repo/"target/agent-metrics"
    steps = [json.loads(line) for line in (folder/"steps.jsonl").read_text().splitlines()]
    events = [json.loads(line) for line in (folder/"compactions.jsonl").read_text().splitlines()]
    assert [(e["event"],e["reason"]) for e in events]==[("request","threshold"),
        ("session.compaction.started","manual"),("session.compaction.ended","manual")],events
    assert [row["context"] for row in steps[:4]]==list(GROWTH[:4])
    assert not any(row["compactPending"] for row in steps[:4])
    kinds = [summary for _,_,summary,_ in s.captures]
    assert kinds.count(True)==1 and kinds.index(True)==4,kinds
    history = [data["input"] for data,_,summary,_ in s.captures if not summary]
    for old,new in zip(history,history[1:-1]):
        assert canonical(new[:len(old)])==canonical(old)
    assert SUMMARY.splitlines()[0] in compact_json(history[-1])
    # The clipped output is not evidence of the full one.
    records = [json.loads(line) for file in (repo/"target/agent-records").glob("*.jsonl")
               for line in file.read_text().splitlines()]
    assert [r["capture"] for r in records]==["host","partial","host","host","host"]
    print(f"background/{s.arm} steps={len(steps)} summaries=1 request_at={steps[3]['context']} breaks=[]")


def verify_keepwarm(s,repo):
    """The host's keep-warm ping must extend the last request exactly, or it warms nothing."""
    pings = [i for i,(data,_,_,_) in enumerate(s.captures) if "Reply with exactly" in compact_json(data["input"][-1])]
    assert pings,"the host sent no ping"
    for i in pings:
        old,new = prompt_items(s.captures[i-1][0]),prompt_items(s.captures[i][0])
        assert canonical(new[:len(old)])==canonical(old) and "[loop-guard]" in compact_json(new)
        assert s.captures[i][0]["prompt_cache_key"]==s.captures[i-1][0]["prompt_cache_key"]
    steps = [json.loads(line) for line in (repo/"target/agent-metrics/steps.jsonl").read_text().splitlines()]
    assert steps and all(row["cacheTtl"]==3600 for row in steps)
    # The ping stays out of the conversation that follows it.
    normal = [data["input"] for i,(data,_,_,_) in enumerate(s.captures) if i not in pings]
    for old,new in zip(normal,normal[1:]):
        assert canonical(new[:len(old)])==canonical(old)
    print(f"keepwarm/{s.arm} pings={len(pings)} breaks=[]")


def verify_syntax(s,repo):
    """An edit that breaks a file says where in its own result; a sound one adds nothing."""
    outputs = [compact_json(i["output"]) for i in s.captures[-1][0]["input"] if i.get("type")=="function_call_output"]
    assert len(outputs)==len(s.replay)
    good,python,script,repair = outputs
    assert "syntax" not in good and "syntax" not in repair,outputs
    assert "new syntax error: src/x.py:3 '(' was never closed" in python
    assert "new syntax error: src/new.ts:2 " in script
    history = [data["input"] for data,_,_,_ in s.captures]
    for old,new in zip(history,history[1:]):
        assert canonical(new[:len(old)])==canonical(old)
    tools = [data["tools"] for data,_,_,_ in s.captures]
    assert all(t==tools[0] for t in tools) and not [t for t in tools[0] if "_mcp_" in t["name"]]
    print(f"syntax/{s.arm} reported=2 silent=2 breaks=[]")


def verify_writes(s,repo):
    """A role that may edit can write through the shell, except to a file it may not edit."""
    outputs = [compact_json(i["output"]) for i in s.captures[-1][0]["input"] if i.get("type")=="function_call_output"]
    assert len(outputs)==len(s.replay)
    refused = ["edit or write tool" in text for text in outputs]
    for data,_,_,_ in s.captures:
        offered = "skill" in [tool["name"] for tool in data["tools"]],"<available_skills>" in compact_json(data["input"])
        assert offered==((True,True) if s.role=="reviewer" else (False,False)),offered
    if s.role=="reviewer":
        assert refused==[True]*4+[False],outputs
        assert not (repo/"src/new.py").exists() and not (repo/"src/locked.py").exists()
    else:
        assert refused==[False,False,True,False,False],outputs
        assert "syntax" not in outputs[0] and "new syntax error: src/x.py:" in outputs[1],outputs
        assert (repo/"src/new.py").read_text()=="less = 1\n" and not (repo/"src/locked.py").exists()
        assert "K+42" in (repo/"src/x.py").read_text()
    history = [data["input"] for data,_,_,_ in s.captures]
    for old,new in zip(history,history[1:]):
        assert canonical(new[:len(old)])==canonical(old)
    print(f"writes/{s.role} refused={sum(refused)} breaks=[]")


def verify_hidden(s,repo):
    """A cut result names the odd line in its hidden middle, at the end of that same result."""
    outputs = [compact_json(i["output"]) for i in s.captures[-1][0]["input"] if i.get("type")=="function_call_output"]
    assert "hidden lines" in outputs[0] and "15000: odd one out" in outputs[0],outputs[0][-500:]
    assert "hidden lines" not in outputs[1] and "hidden lines" not in outputs[2]
    assert "src/x.py: 2 in fetch" in outputs[3],outputs[3]
    # Over the host's limit of 8,000 bytes, but a diff that a reviewer needs in full.
    assert all(f"+{n}" in outputs[4] for n in range(100000,101501)) and "full output saved" not in outputs[4]
    history = [data["input"] for data,_,_,_ in s.captures]
    for old,new in zip(history,history[1:]):
        assert canonical(new[:len(old)])==canonical(old)
    print(f"hidden/{s.arm} named=1 silent=2 whole=1 breaks=[]")


def check_plan(s,repo,final,records):
    """Require every requested byte in the final context, before offline verification."""
    out = [i["output"] for i in final["input"] if i.get("type")=="function_call_output"]
    def archived(text):
        assert any(r["output"]==text and not r["failed"] and r["capture"]=="host"
                   for r in records.values())
    if s.case in ("warm","late"):
        lines = (repo/"src/data").read_text().splitlines()
        numbered = [f"{i}: {line}" for i,line in enumerate(lines,1)]
        full = f"Read file src/data, lines 1-{len(lines)}\n"+"\n".join(numbered)
        assert out[2 if s.case=="warm" else 0]==full
        archived(full)
        # check_tail independently reconstructs every separate offset from this read.
        return
    for text in out[1:]:
        archived(text)
    if s.case=="mixed":
        warning = "incomplete: 1 heuristic/skipped\n"
        assert out[0].startswith(warning) and "source=worktree" in out[0]
        excerpts = [f"@ {path}:1\n"+(repo/path).read_text() for path in ("src/x.py","src/x.md")]
        assert out[1:]==([warning+"".join(excerpts)] if s.arm=="planned" else [warning+x for x in excerpts])
    else:
        assert (Path(s.work)/"calls").read_text()=="test fail\n"
        failure = compact_json(out[0])
        assert "exit=101" in failure and "src/lib.rs:22" in failure
        key = re.search(r"FAILED log=([a-f0-9]{32})",failure)[1]
        raw, = (Path(s.work)/"cache/agent-logs").glob(f"*/*/{key}.raw")
        lines = raw.read_bytes().splitlines(keepends=True)
        assert len(lines)==5003
        excerpts = ["".join(f"{i}: "+lines[i-1].decode() for i in span)
                    for span in (range(1,3),range(5001,5004))]
        assert out[1:]==(["".join(excerpts)] if s.arm=="planned" else excerpts)


# For each changed Phase 4 description, pin the base and current values as
# (JSON bytes inside the quotes, SHA-256 of the UTF-8 text).
PHASE4_DESCRIPTIONS = {
    "shell": ((305,"d437a005abc7d55cb6b89af2e57f8ad044f8354d7382ecfd5d82f9fd7981dc1c"),
              (420,"41c67258d2c31c45a53ee2dffe2e8bffa5c7639332ac7b124f8307f679e966a3")),
    "edit": ((952,"2d71b0c3a25dacc15b17d53795cc2dec2ef6bd07031a32765ccfe716a08a3ecd"),
             (218,"a8a03c6d4357124424934a2719d09ed55f39a0ab72d6c4ac8a137e298f6aa0e3")),
    "write": ((236,"95008cb3f8ec278237a45d408fc018cab46cc7280bc4b36f58a1ebab0ca78ba8"),
              (116,"605bb6e423610acb4fa1090b1fcdaebe0c87d8824fef53f440471801420ec6ab")),
}


def phase4_schema_delta(tools):
    names = {t["name"] for t in tools}
    return sum(sent[0]-pinned[0] for name,(pinned,sent) in PHASE4_DESCRIPTIONS.items() if name in names)


def without_shipped(developer,server):
    """Rules and the project file change on purpose between the base and now. Each arm must send
    its install's own, verbatim; everything around them must still match the base."""
    text = developer["content"]
    for shipped,mark in ((server.prompt,"<role prompt>"),(server.project,"<project>")):
        assert text.count(shipped)==1,mark
        text = text.replace(shipped,mark)
    return dict(developer,content=text)


def without_skills(data,arm):
    """The request without the host's own skills. Older plugins sent them; this one must not."""
    first,*rest = data["input"]
    text,listed = re.subn(r"Skills provide specialized .*?</available_skills>\n\n","",first["content"],flags=re.S)
    tools = [t for t in data.get("tools",[]) if t["name"]!="skill"]
    old = arm not in ("after","planned")
    assert (listed,len(data.get("tools",[]))-len(tools))==((1,1) if old else (0,0)),(arm,listed)
    return dict(data,input=[dict(first,content=text),*rest],tools=tools)


def paired_shape(server):
    """Compare every request across fresh installs. Summaries compare history only:
    this plugin deliberately keeps the tools, policy and notices older ones dropped."""
    shape = []
    for n,(data,_,summary,_) in enumerate(server.captures,1):
        if not summary:
            data = without_skills(data,server.arm)
        settings = {k:v for k,v in data.items() if k not in ("tools","input","prompt_cache_key")}
        developer,*history = data["input"]
        if server.case in ("reads","nudge","ranges") and server.arm=="after" and n==len(server.captures):
            # Compare the extended read's verified bytes with the historical full read.
            history[-1] = dict(history[-1],output=server.extended_read)
        policy = without_shipped(developer,server)
        tools = [dict(t) for t in data.get("tools",[])]
        if server.base==PHASE4:
            if not summary:
                # Check exact descriptions before comparing all other schema fields.
                for name,(pinned,sent) in PHASE4_DESCRIPTIONS.items():
                    matches = [t for t in tools if t["name"]==name]
                    # The host can offer patch in place of edit and write.
                    if not matches and name!="shell":
                        continue
                    tool, = matches
                    description = tool.pop("description")
                    length,expected = pinned if server.arm in ("base","together") else sent
                    assert len(canonical(description))-2==length,(name,server.arm)
                    assert hashlib.sha256(description.encode()).hexdigest()==expected,(name,server.arm)
        else:
            for tool in tools:
                if tool["name"] in ("patch","read","shell","skill","edit","write"):
                    tool.pop("description",None)
        # Receipts and session IDs vary. Check exact calls and evidence;
        # verify_cache validates the actual output and recovery in each arm.
        # The index parser's version number is the one intended text change since the base.
        items = [re.sub(r"\bparser=\d+-","parser=N-",re.sub(r"\b[a-f0-9]{32}\b","<receipt>",compact_json(v)))
                 for v in history]
        if summary:
            items = [i for i in items if "[agent-compact notice]" not in i]
            tools,policy = None,None
        shape.append((summary,settings,tools,policy,items))
    return shape


def check_summaries(server):
    """A summary request must extend the request the provider cached just before it."""
    for before,(data,_,summary,_) in zip(server.captures,server.captures[1:]):
        if summary:
            old,new = prompt_items(before[0]),prompt_items(data)
            assert canonical(new[:len(old)])==canonical(old)


def compare_plan(case,original,current):
    assert len(current)<len(original) and current[0]==original[0]
    assert all(row[:4]==original[0][:4] for row in current)
    old,new = original[-1][-1],current[-1][-1]
    index = next((i for i,(x,y) in enumerate(zip(old,new)) if x!=y),len(new))
    # History excludes developer. Two items per completed call.
    assert index=={"warm":7,"late":3,"mixed":3,"excerpts":3}[case]
    if case=="late":
        # Removing 19 calls shifts fixture-generated IDs. Compare all remaining
        # arguments, decisions, diagnostics and outputs, ignoring only those IDs.
        def downstream(items):
            return [{k:v for k,v in json.loads(item).items() if k not in ("id","call_id")}
                    for item in items]
        assert downstream(new[3:])==downstream(old[41:])
    print(f"{case} first change: "+("end after request 4" if case=="warm" else
          f"request 3 input[{index+1}]:function_call"))


def cache_suite(server,cases):
    read = ("read",{"path":"src/data"})
    def shell(command):
        return ("shell",{"command":command})
    boundary = [shell("git ls-files src"),shell("echo diagnostic; exit 1")]
    scripts = {
        "boundary": (boundary+[shell(f"echo {i}") for i in range(13)],"no-mask"),
        "warm": (boundary+[("read",{"path":"src/data","offset":i}) for i in range(1,20)],"no-mask"),
        "reads": ([read,shell("echo ok"),read,shell("echo changed >> src/data"),read],None),
        "nudge": ([read,read,shell("echo changed >> src/data"),read],"no-nudge"),
        "tools": ([shell("bin/agent tools load opencode_read_mcp_resource"),
                   shell("bin/agent tools load opencode_models")],"fixed-tools"),
        "guard": ([shell("echo FAIL diagnostic; exit 1")]*3+[shell("echo ok")],None),
        "compact": ([read,read],"host-only"),
        "threshold": ([read,read,read],None),
        "dirty": ([read,read],None),
        "later": ([read,read,read],None),
        "resume": ([read,read]+[shell(f"echo {i}") for i in range(4)]+[read],None),
        "ranges": ([read,("read",{"path":"src/data","offset":1}),
                    ("read",{"offset":1,"path":"src/data"}),("read",{"path":"src/data","offset":2}),
                    shell("echo changed >> src/data"),read],None),
        "late": ([("read",{"path":"src/data","offset":i}) for i in range(1,21)]+[
            shell("bin/agent tools load opencode_read_mcp_resource"),
            shell("bin/agent tools load opencode_models"),shell("bin/agent "+TASKS[2].steps[0][0]),
            ("opencode_list_mcp_resources",{}),shell("bin/agent tools load opencode_list_mcp_resources"),
            ("opencode_list_mcp_resources",{}),("opencode_models",{})],None),
    }
    plans = {}
    if server.base==PHASE4:
        # The read coordinates are known before execution, with no intervening edits.
        plans["warm"] = scripts["warm"][0][:3]
        plans["late"] = scripts["late"][0][:1]+scripts["late"][0][20:]
        refresh = shell("bin/agent index refresh src")
        scripts["mixed"] = ([refresh]+[shell(f"bin/agent get {name} --scope src")
                                       for name in ("fetch","Fetch")],None)
        plans["mixed"] = [refresh,shell("bin/agent get fetch Fetch --scope src")]
        fail = shell("bin/agent "+TASKS[2].steps[0][0])
        log = "bin/agent log read $RECEIPT "
        scripts["excerpts"] = ([fail,shell(log+"1-2"),shell(log+"5001-5003")],None)
        plans["excerpts"] = [fail,shell(log+"1-2 5001-5003")]
    for case in cases or scripts:
        server.case = case
        if case=="storm":
            server.replay,server.large,server.arm = [shell(f"echo {i}") for i in range(5)],set(),"after"
            with tempfile.TemporaryDirectory() as server.work:
                probe("runner",server,False,TASKS[6])
            continue
        if case=="keepwarm":
            server.replay = [shell("echo FAIL diagnostic; exit 1")]*3+[shell("sleep 7"),shell("echo ok")]
            server.large,server.arm = set(),"after"
            with tempfile.TemporaryDirectory() as server.work:
                probe("runner",server,False,TASKS[6])
            continue
        if case=="hidden":
            server.replay = [shell("seq 1 30000 | awk 'NR==15000 {print \"odd one out\"; next} {print \"row\", $0}'; exit 1"),
                             shell("seq 1 30000"),shell("echo ok"),
                             shell("grep -rn 'k+42' src"),
                             shell("seq 100000 101500 > src/n.txt; git add -N src/n.txt; git diff src/n.txt")]
            server.large,server.arm = set(),"after"
            with tempfile.TemporaryDirectory() as server.work:
                probe("runner",server,False,TASKS[6])
            continue
        if case=="writes":
            server.replay = [shell("cat > src/new.py <<'P'\nless = 1\nP"),shell("cat >> src/x.py <<'P'\ny = (\nP"),
                shell("cat > src/locked.py <<'P'\nx = 1\nP"),shell("sed -i 's/k+42/K+42/' src/x.py"),shell("echo ok")]
            server.large,server.arm = set(),"after"
            # The reviewer's project has a skill of its own, so its list stays.
            for server.role in ("runner","reviewer"):
                with tempfile.TemporaryDirectory() as server.work:
                    probe(server.role,server,False,TASKS[6])
            continue
        if case=="syntax":
            def patch(body):
                return ("patch",{"patchText":f"*** Begin Patch\n{body}\n*** End Patch"})
            server.replay = [patch("*** Update File: src/x.py\n@@\n-    return k+42\n+    k += 1\n+    return k+41"),
                patch("*** Update File: src/x.py\n@@\n-    return k+41\n+    return (k+41"),
                patch("*** Add File: src/new.ts\n+const a: number = (1\n+foo()"),
                patch("*** Update File: src/x.py\n@@\n-    return (k+41\n+    return k+41")]
            server.large,server.arm = set(),"after"
            with tempfile.TemporaryDirectory() as server.work:
                probe("runner",server,False,TASKS[6])
            continue
        if case=="background":
            server.replay,server.large,server.arm = [read,shell("seq 1 30000"),shell("echo 2"),shell("echo 3"),shell("echo 4")],set(),"after"
            with tempfile.TemporaryDirectory() as server.work:
                probe("runner",server,False,TASKS[6])
            continue
        if case=="host-limit":
            server.replay = [read]
            for server.large in (set(),{1}):
                server.arm = "high" if server.large else "low"
                with tempfile.TemporaryDirectory() as server.work:
                    probe("runner",server,False,TASKS[4])
            continue
        server.replay,control = scripts[case]
        server.large = {"compact":{1},"threshold":{1},"dirty":{1},"later":{1,3},"resume":{1}}.get(case,set())
        task = TASKS[5] if case=="dirty" else TASKS[4] if server.large else TASKS[6]
        with tempfile.TemporaryDirectory() as root:
            server.work = str(Path(root)/"work")
            startup = None
            paired = server.paired or case in ("ranges","late","resume")
            arms = ["base","after"] if paired else ["before",control,"after"]
            if case in plans:
                arms = ["base","together","planned"] if case in ("mixed","excerpts") else [*arms,"planned"]
            for arm in arms:
                if not arm or case in ("dirty","later","threshold") and arm=="before":
                    continue
                server.arm = arm
                if arm=="planned":
                    server.replay = plans[case]
                Path(server.work).mkdir()
                probe("runner",server,arm not in ("after","planned"),task)
                initial = without_skills(server.captures[0][0],arm)
                fixed = {k:v for k,v in initial.items() if k not in ("tools","prompt_cache_key")}
                if paired:
                    fixed["shape"] = paired_shape(server)
                    fixed["input"] = initial["input"][1:]
                    size = len(canonical(initial["tools"]))
                    total = sum(len(raw)-len(canonical(data))+len(canonical(without_skills(data,arm)))
                                for data,raw,summary,_ in server.captures if not summary)
                    # As sent: JSON writes a newline as two bytes.
                    policy = len(json.dumps(initial["input"][0]["content"],ensure_ascii=False).encode())
                    if arm=="after":
                        check_summaries(server)
                    if arm=="base":
                        base_size = size
                        base_total = total
                        base_policy = policy
                        original = fixed["shape"]
                    elif arm=="together":
                        together = fixed["shape"]
                        assert together[:2]==original[:2] and together[2][:4]==original[3][:4]
                        # Same-turn calls precede both results on Responses.
                        history = original[3][-1]
                        assert together[2][-1]==history[:3]+history[3::2]+history[4::2]
                        assert size==base_size and total<base_total
                    elif arm=="planned":
                        assert size==base_size+phase4_schema_delta(initial["tools"]) and total<base_total
                        compare_plan(case,original,fixed["shape"])
                    elif server.base==PHASE4:
                        delta = sum(phase4_schema_delta(data["tools"])+policy-base_policy
                                    for data,_,summary,_ in server.captures if not summary)
                        if case in ("reads","nudge","ranges"):
                            final_elided = server.captures[-1][0]["input"][-1]["output"]
                            read_delta = len(canonical(final_elided))-len(canonical(server.extended_read))
                            assert read_delta<0
                            delta += read_delta
                        assert size==base_size+phase4_schema_delta(initial["tools"])
                        assert total==base_total+delta
                    else:
                        assert size<base_size and total<base_total
                if arm not in ("planned","together"):
                    assert startup is None or canonical(fixed)==startup
                    startup = canonical(fixed)
                shutil.rmtree(server.work)


if __name__=="__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("roles",nargs="*",help="roles for the original surface probe (default: all)")
    parser.add_argument("--tasks",action="store_true",help="run the seven installed runner workloads instead")
    parser.add_argument("--cache",action="store_true",help="Responses loopback A/B; positional names select scripts")
    parser.add_argument("--paired",action="store_true",help="compare cache scripts against 0029f26")
    parser.add_argument("--manifest",type=Path,help="write ordered Responses item sizes and hashes as JSONL")
    parser.add_argument("--batch",action="store_true",help="mixed get with --tasks; Phase 4 + planned reads with --cache --paired")
    parser.add_argument("--o200k-cache",type=Path,help="prewarmed local o200k_base rank file (tasks only)")
    parser.add_argument("--max-system-bytes",type=int,help="system text ceiling for this OpenCode version (tasks only)")
    args = parser.parse_args()
    if (args.paired or args.manifest) and not args.cache:
        parser.error("--paired and --manifest require --cache")
    if args.cache and args.tasks:
        parser.error("choose either --cache or --tasks")
    if args.tasks and args.roles:
        parser.error("--tasks runs the runner only; omit roles")
    if args.batch and not (args.tasks or args.paired):
        parser.error("--batch requires --tasks or --cache --paired")
    if not args.tasks and (args.o200k_cache is not None or args.max_system_bytes is not None):
        parser.error("--o200k-cache and --max-system-bytes require --tasks")
    if args.max_system_bytes is not None and args.max_system_bytes < 1:
        parser.error("--max-system-bytes must be positive")
    try:
        counter = local_counter(args.o200k_cache)
    except (OSError,ValueError) as e:
        parser.error(str(e))
    with ThreadingHTTPServer(("127.0.0.1",0),Fixture) as server:
        threading.Thread(target=server.serve_forever,daemon=True).start()
        try:
            if args.cache:
                server.paired = args.paired
                server.base = PHASE4 if args.batch else WARM_BASE
                server.manifest = args.manifest
                if server.manifest:
                    server.version = subprocess.check_output(["opencode","--version"],text=True).strip()
                    server.revision = subprocess.check_output(["git","rev-parse","HEAD"],cwd=ROOT,text=True).strip()
                    if subprocess.check_output(["git","status","--porcelain","--",*INSTALL,"lib"],cwd=ROOT):
                        server.revision += "-dirty"
                    server.manifest.touch(exist_ok=False)
                server.runs,server.bad_summary = None,False
                reopened = [c for c in args.roles if c.startswith("reopen") or c in ("compact-warm","compact-auto","compact-fail")]
                if reopened:
                    reopen_suite(server,reopened)
                rest = [c for c in args.roles if c not in reopened]
                if rest or not args.roles:
                    server.base = PHASE4 if args.batch else WARM_BASE
                    cache_suite(server,rest)
            elif args.tasks:
                for task in TASKS + ((BATCH,) if args.batch else ()):
                    probe("runner",server,False,task,counter,args.max_system_bytes)
            else:
                for role in args.roles or ["lead","runner","worker","reviewer","scout"]:
                    for baseline in (True,False):
                        probe(role,server,baseline)
        except subprocess.CalledProcessError as e:
            if not args.cache:
                print(e.stderr[-1000:])
            raise
