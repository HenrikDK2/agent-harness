"""Probe installed OpenCode through a loopback-only scripted provider; no inference."""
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

ROOT = Path(__file__).resolve().parents[1]
BASE = "34a16f73a9a71d95f500768188f277b90a1597f4"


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
            if not n:
                self.server.schema = (names,len(json.dumps(tools,ensure_ascii=False,separators=(",",":")).encode()))
                self.server.policy = sum(len(m["content"].encode()) for m in messages if m["role"]=="system" and isinstance(m["content"],str))
            else:
                self.server.results = results
            if "shell" in names and n<len(self.server.commands):
                fn = {"name":"shell","arguments":json.dumps({"command":self.server.commands[n]})}
                delta = {"tool_calls":[dict(index=0,id=f"call_{n}",type="function",function=fn)]}
                reason = "tool_calls"
        self.send_response(200)
        self.send_header("Content-Type","text/event-stream")
        self.end_headers()
        for part,end in [(delta,None),({},reason)]:
            frame = dict(id="fixture",model="probe",object="chat.completion.chunk",created=1,
                         choices=[dict(index=0,delta=part,finish_reason=end)])
            self.wfile.write(("data: "+json.dumps(frame)+"\n\n").encode())
        self.wfile.write(b"data: [DONE]\n\n")


def probe(role,server,baseline):
    with tempfile.TemporaryDirectory() as work:
        repo = Path(work)/"consumer"
        repo.mkdir()
        env = dict(PATH=work+":"+os.environ["PATH"],HOME=work,PROBE_KEY="fixture",AGENT_HARNESS_NO_SYNC="1",
                   AGENT_MEASURE_SCHEMAS="1",XDG_CONFIG_HOME=work+"/config",XDG_DATA_HOME=work+"/data",
                   XDG_CACHE_HOME=work+"/cache",XDG_STATE_HOME=work+"/state")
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
        cargo = Path(work)/"cargo"
        cargo.write_text("#!/bin/sh\necho \"$*\" >> \"$HOME/calls\"\necho 'running 1 test'\necho 'test result: ok. 1 passed; 0 failed; 0 ignored;'\n")
        cargo.chmod(0o755)
        call("git","add","bin")
        call("git","-c","user.email=test@example.com","-c","user.name=test","commit","-qm","fixture")
        cfg = repo/".opencode/opencode.jsonc"
        config = json.loads(re.sub(r"(?m)^\s*//.*","",cfg.read_text()))
        config["agents"][role].update(mode="primary",model="fixture/probe")
        config["default_agent"] = role
        config["providers"] = {"fixture":dict(name="loopback",env=["PROBE_KEY"],
            package="@opencode/ai/providers/openai-compatible",
            settings=dict(baseURL=f"http://127.0.0.1:{server.server_port}/v1"),models={"probe":{"name":"probe"}})}
        config["agents"][role]["permissions"].append(dict(action="shell",resource="cargo test --lib",effect="deny"))
        cfg.write_text(json.dumps(config))
        server.schema,server.results = None,[]
        server.commands = ["bin/agent read AGENTS.md 1-1","true && rg missing | wc",
                           "bin/agent run --format cargo-test -- cargo test --lib",
                           "bin/agent run --format cargo-test -- cargo test --bins"]
        if baseline:
            server.commands = []
        run = call(shutil.which("opencode"),"--standalone","run","--auto","--agent",role,"-m","fixture/probe","fixture")
        if not server.schema:
            raise RuntimeError(run.stderr[-600:])
        names,size = server.schema
        print(role,"base" if baseline else "agent",size,len(names),server.policy,flush=True)
        if baseline:
            return
        assert "read" in names and not {"grep","glob"}.intersection(names)
        if role!="scout":
            first,second,third,fourth = map(str,server.results)
            assert "agent rules" in first and "bin/agent find" in second
            assert ("denied" in third.lower() or "permission" in third.lower() or "Runner only" in third)
            if role=="runner":
                assert "PASS log=" in fourth and (Path(work)/"calls").read_text()=="test --bins\n"
            else:
                assert not (Path(work)/"calls").exists()


if __name__=="__main__":
    with ThreadingHTTPServer(("127.0.0.1",0),Fixture) as server:
        threading.Thread(target=server.serve_forever,daemon=True).start()
        try:
            for role in sys.argv[1:] or ["lead","runner","worker","worker-big","reviewer","scout"]:
                for baseline in (True,False):
                    probe(role,server,baseline)
        except subprocess.CalledProcessError as e:
            print(e.stderr[-1000:])
            raise
