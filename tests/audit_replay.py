"""Offline matched fixtures. Pass a checkout of the audit base, then the candidate."""
import json
import os
from pathlib import Path
import re
import statistics
import subprocess
import sys
import tempfile
import time


def replay(root: Path, work: Path) -> None:
    repo = work/"consumer"
    repo.mkdir()
    env = dict(os.environ, HOME=str(work), XDG_CACHE_HOME=str(work/"cache"), GIT_ALLOW_PROTOCOL="file",
               OPENCODE_SESSION_ID="fixture", AGENT_ROLE="runner", AGENT_HARNESS_NO_SYNC="1",
               CARGO_NET_OFFLINE="true", GIT_CONFIG_NOSYSTEM="1",
               GIT_AUTHOR_DATE="2000-01-01T00:00:00Z", GIT_COMMITTER_DATE="2000-01-01T00:00:00Z")

    def call(*args: str, rc: int = 0) -> bytes:
        result = subprocess.run(args, cwd=repo, env=env, capture_output=True)
        assert result.returncode == rc, (args,result.stdout[-500:],result.stderr[-500:])
        return result.stdout

    def report(name: str, start: float, *outputs: bytes) -> float:
        ms = (time.perf_counter()-start)*1000
        print(name,len(outputs),"calls",sum(map(len,outputs)),"bytes",round(ms,1),"ms")
        return ms

    print(root)
    call("git","init","-q")
    harness = repo/".agent-harness"
    harness.mkdir()
    for name in ("bin","docs","AGENTS.md.template",".opencode","skills","install.sh"):
        (harness/name).symlink_to(root/name)
    call("sh",".agent-harness/install.sh","--opencode")
    (repo/".gitignore").write_text("target/\nnode_modules/\nCargo.lock\n.agent-harness\n.opencode\n")
    (repo/"Cargo.toml").write_text('[package]\nname="probe"\nversion="0.1.0"\n[lib]\npath="lib.rs"\n')
    (repo/"lib.rs").write_text('''#[test] fn broken() {
    for _ in 0..800 { println!("  --> warning.rs:21:3"); }
    panic!("expected 17 overlays");
}
#[test] fn clean() {
    for _ in 0..800 { println!("  --> warning.rs:21:3"); }
}
''')
    for n in (8,512):
        folder = repo/str(n)
        folder.mkdir()
        for i in range(n):
            (folder/f"{i:04}.txt").write_text(f"needle {i}\nneedle again\n"+"x"*16384+"\n")
    call("git","add",".")
    call("git","-c","user.name=T","-c","user.email=t@example.org","commit","-qm","fixture")
    sha = call("git","rev-parse","HEAD").decode().strip()
    agent = "bin/agent"
    for scope in ("8","512"):
        env["XDG_CACHE_HOME"] = str(work/("cache-"+scope))
        query = (agent,"text","needle","--limit","1","--scope",scope,"--sha",sha)
        start = time.perf_counter()
        index = call(agent,"index","refresh",scope,"--sha",sha)
        expected = call(*query)
        report(scope+" cold",start,index,expected)
        assert b"0000.txt:1 needle 0\nnext --offset 1" in expected
        for label,cmd in [("warm",query),("direct",(agent,"read",scope+"/0000.txt","1-1"))]:
            times = []
            for _ in range(5):
                start = time.perf_counter()
                out = call(*cmd)
                times.append((time.perf_counter()-start)*1000)
                assert out == (expected if label=="warm" else b"1: needle 0\n")
            print(scope,label,len(out),"bytes",round(statistics.median(times),1),"ms median")
    for label in ("cold","warm"):
        start = time.perf_counter()
        failure = call(agent,"run","--format","cargo-test","--","cargo","test","--lib","--offline",rc=101)
        key = failure.split(b"log=")[1].split()[0].decode()
        evidence = [failure]
        if b"expected 17 overlays" not in failure:
            evidence.append(call(agent,"log","find","panicked at",key))
            i = int(evidence[-1].split(b":")[1].split()[0])
            evidence.append(call(agent,"log","read",key,f"{i}-{i+1}"))
        report("panic "+label,start,*evidence)
        assert all(s in b"".join(evidence) for s in (b"broken",b"lib.rs:3",b"expected 17 overlays"))
        meta = json.loads(call(agent,"log","read",key))
        assert meta["argv"]==["cargo","test","--lib","--offline"] and meta["exit"]==101
        assert meta["bytes"]>8000
    start = time.perf_counter()
    success = call(agent,"run","--format","cargo-test","--","cargo","test","--lib","--offline","clean","--","--nocapture")
    report("noisy pass",start,success)
    key = success.split(b"log=")[1].split()[0].decode()
    assert b"PASS log=" in success and json.loads(call(agent,"log","read",key))["bytes"]>8000
    module = repo/"node_modules/@opencode/plugin"
    module.mkdir(parents=True)
    (module/"index.js").write_text("exports.Plugin = {define: x => x};\n")
    # Exercise first-delivery reduction and record recovery via bin/agent log read.
    stub = call("node","--input-type=module","-e",'''
        import plugin from "./.opencode/compact/index.ts"
        const hooks = {}, hook = (key,fn)=>{hooks[key]=fn}
        const close = await plugin.setup({tool:{hook},session:{hook},event:{subscribe:()=>[]}})
        const sessionID = "fixture"
        const lines = Array.from({length: 500}, (_, i) => i === 0 ? "stride 42 a.txt" : `src/item-${i}.txt`)
        const output = lines.join("\\n") + "\\n"
        const event = {
          id: "call-1", tool: "shell", sessionID, status: "completed",
          input: { command: "git ls-files" },
          result: { content: [{ type: "text", text: output }], metadata: { exit: 0, truncated: false } },
        }
        await hooks["execute.after"](event)
        console.log(event.result.content[0].text)
        close()
    ''')
    assert b"log read " in stub and b"--kind record" in stub
    start = time.perf_counter()
    match = re.search(rb"log read ([a-f0-9]{32})",stub)
    recovery = []
    if match:
        key = match[1].decode()
    else:
        recovery.append(call(agent,"log","find","stride","--kind","record"))
        key = recovery[-1].split(b":")[0].decode()
    recovery.append(call(agent,"log","read",key,"--kind","record"))
    report("resume",start,*recovery)
    assert recovery[-1] == ("1: stride 42"+"λ"*600+"\n").encode()
    print("stub",len(stub),"bytes")


if __name__ == "__main__":
    for checkout in sys.argv[1:]:
        with tempfile.TemporaryDirectory() as tmp:
            replay(Path(checkout).resolve(),Path(tmp))
