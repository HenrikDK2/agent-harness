"""Probe installed OpenCode through a loopback-only scripted provider; no inference.

Tasks count compact JSON request objects and response deltas, not SSE framing or
reported usage. Pass --o200k-cache an already cached rank file to also count tokens.
"""
import argparse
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
import threading
import tarfile
import io
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
BASE = "34a16f73a9a71d95f500768188f277b90a1597f4"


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
    if role in {"worker", "worker-big", "runner"}:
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
        data = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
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
            delta = {"content":"## Objective\n- Check fetch\n\n## Requirements\n- (none)\n\n## Decisions\n- (none)\n\n## Work State\n### Completed\n- Read file\n\n### Active\n- Verify\n\n### Blocked\n- (none)\n\n## Next Move\n1. Check ledger\n\n## Relevant Files\n- `src/x.py`: fetch\n\n## Important Context\n- (none)"}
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


def probe(role,server,baseline,task: Task | None = None,
          counter: Callable[[str], int] | None = None,max_system_bytes: int | None = None) -> None:
    with tempfile.TemporaryDirectory() as work:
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
        if baseline:
            data = subprocess.check_output(["git","archive",BASE],cwd=ROOT)
            with tarfile.open(fileobj=io.BytesIO(data)) as tar:
                tar.extractall(harness,filter="data")
        else:
            for name in ("bin","docs","AGENTS.md.template",".opencode","install.sh"):
                (harness/name).symlink_to(ROOT/name)
        call("sh",harness/"install.sh","--opencode")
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
            call("bin/branch","init","--items","5","--owner","sample","--paths","src","fetch key","cargo test --bins")
            receipt = call("bin/agent","run","--format","cargo-test","--","cargo","test","--bins").stdout.split("log=")[1].split()[0]
            call("bin/branch","round","--sha",resume_head,"--receipt",receipt,"runner","PASS","cargo test --bins")
            assert (Path(work)/"calls").read_text()=="test --bins\n"
            (Path(work)/"calls").unlink()
            if task.name=="compact-dirty":
                (repo/"src/x.py").write_text("def fetch(k): return k+43\n")
        cfg = repo/".opencode/opencode.jsonc"
        config = json.loads(re.sub(r"(?m)^\s*//.*","",cfg.read_text()))
        config["agents"][role].update(mode="primary",model="fixture/probe")
        config["default_agent"] = role
        config["providers"] = {"fixture":dict(name="loopback",env=["PROBE_KEY"],
            package="@opencode/ai/providers/openai-compatible",
            settings=dict(baseURL=f"http://127.0.0.1:{server.server_port}/v1"),models={"probe":{"name":"probe"}})}
        config["agents"][role]["permissions"].append(dict(action="shell",resource="cargo test --lib",effect="deny"))
        if server.compact:
            config["providers"]["fixture"]["models"]["probe"]["limit"] = {"context":65536,"output":8192}
        if task and task.name=="discovery":
            config["agents"][role]["permissions"].append(dict(action="opencode_read_mcp_resource",resource="*",effect="deny"))
        cfg.write_text(json.dumps(config))
        server.schema,server.results = None,[]
        wire: list[tuple[str, str]] = []
        server.wire = wire if task else None
        if baseline:
            server.commands = []
        elif task:
            server.commands = ["bin/agent "+command for command,_ in task.steps]
        else:
            server.commands = ["bin/agent read AGENTS.md 1-1","true && rg missing | wc",
                               "bin/agent run --format cargo-test -- cargo test --lib",
                               "bin/agent run --format cargo-test -- cargo test --bins"]
        run = call(shutil.which("opencode"),"--standalone","run","--auto","--agent",role,"-m","fixture/probe","fixture")
        if not server.schema:
            raise RuntimeError(run.stderr[-600:])
        names,size = server.schema
        if not baseline:
            check_surface(role,names)
        if task:
            if server.compact:
                systems = [" ".join(str(m["content"]) for m in json.loads(data)["messages"] if m["role"]=="system") for data,_ in wire]
                assert any("<template>" in data for data,_ in wire)
                assert any("After compaction" in s for s in systems),run.stdout[-500:]
                assert ("receipt="+receipt in " ".join(systems)) == (task.name=="compact")
                assert ("verification unavailable" in " ".join(systems)) == (task.name=="compact-dirty")
                report_task(task,wire,size,server.policy,counter)
                return
            if task.name=="discovery":
                sets = [{t["function"]["name"] for t in json.loads(data).get("tools",[])} for data,_ in wire]
                sets = [names for names in sets if "shell" in names]
                assert len(sets)==len(task.steps)+1 and all("opencode_models" not in names for names in sets[:-1]),sets
                assert sets[-1]-sets[0]=={"opencode_models"} and not any("opencode_list_mcp_events" in s for s in sets),sets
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
            first,second,third,fourth = map(str,server.results)
            assert "agent rules" in first and "bin/agent find" in second
            assert ("denied" in third.lower() or "permission" in third.lower() or "Runner only" in third)
            if role=="runner":
                assert "PASS log=" in fourth and (Path(work)/"calls").read_text()=="test --bins\n"
            else:
                assert not (Path(work)/"calls").exists()


if __name__=="__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("roles",nargs="*",help="roles for the original surface probe (default: all)")
    parser.add_argument("--tasks",action="store_true",help="run the four installed runner workloads instead")
    parser.add_argument("--batch",action="store_true",help="also run lookup with one mixed get (tasks only)")
    parser.add_argument("--o200k-cache",type=Path,help="prewarmed local o200k_base rank file (tasks only)")
    parser.add_argument("--max-system-bytes",type=int,help="system text ceiling for this OpenCode version (tasks only)")
    args = parser.parse_args()
    if args.tasks and args.roles:
        parser.error("--tasks runs the runner only; omit roles")
    if args.batch and not args.tasks:
        parser.error("--batch requires --tasks")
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
            if args.tasks:
                for task in TASKS + ((BATCH,) if args.batch else ()):
                    probe("runner",server,False,task,counter,args.max_system_bytes)
            else:
                for role in args.roles or ["lead","runner","worker","worker-big","reviewer","scout"]:
                    for baseline in (True,False):
                        probe(role,server,baseline)
        except subprocess.CalledProcessError as e:
            print(e.stderr[-1000:])
            raise
