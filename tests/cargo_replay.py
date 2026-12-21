"""Real, dependency-free Cargo workload. Compare equal evidence after a host cap."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]


def measure(argv,expected):
    start = time.monotonic()
    result = subprocess.run(argv,cwd=repo,env=env,stdout=subprocess.PIPE,stderr=subprocess.STDOUT)
    elapsed = round(1000*(time.monotonic()-start),1)
    if result.returncode!=expected:
        raise RuntimeError(result.stdout[-1000:])
    return result.stdout,elapsed


with tempfile.TemporaryDirectory() as work:
    repo = Path(work)/"consumer"
    repo.mkdir()
    env = dict(os.environ,HOME=work,XDG_CACHE_HOME=work,CARGO_NET_OFFLINE="true",AGENT_ROLE="runner",
               OPENCODE_SESSION_ID="test",AGENT_HARNESS_NO_SYNC="1",GIT_CONFIG_NOSYSTEM="1",
               GIT_AUTHOR_DATE="2026-01-01T00:00:00Z",GIT_COMMITTER_DATE="2026-01-01T00:00:00Z")
    measure(["git","init","-q"],0)
    harness = repo/".agent-harness"
    harness.mkdir()
    for name in ("bin","AGENTS.md.template"):
        (harness/name).symlink_to(ROOT/name)
    measure(["sh",ROOT/"install.sh"],0)
    (repo/".gitignore").write_text("target/\n.agent-harness/\nCargo.lock\n")
    (repo/"Cargo.toml").write_text('[package]\nname="probe"\nversion="0.1.0"\nedition="2021"\n[lib]\npath="lib.rs"\n')
    (repo/"lib.rs").write_text('''#[test] fn good() {}
#[test] fn broken() {
    for _ in 0..800 { println!("padding padding"); }
    panic!("expected 17 overlays");
}
''')
    measure(["git","add","."],0)
    measure(["git","-c","user.name=test","-c","user.email=test@example.com","commit","-qm","fixture"],0)
    print(measure(["git","rev-parse","HEAD"],0)[0].decode().strip())
    prefix = ["bin/agent","run","--format","cargo-test","--"]
    cargo = ["cargo","test","--lib","--offline"]
    for warm in [False,True]:
        for label,wrap in [("direct",[]),("agent",prefix)]:
            env["CARGO_TARGET_DIR"]=str(repo/"target"/label)
            raw,ms = measure(wrap+cargo,101)
            visible = b"".join(raw.splitlines(keepends=True)[:400])[:8000]
            needle = b"expected 17 overlays"
            calls = 1
            if not wrap:
                if needle not in raw:
                    raise RuntimeError(raw[-1200:])
                # Optimistic baseline: host already retained the full merged stream.
                archived = Path(work)/"host.log"
                archived.write_bytes(raw)
                more,cost = measure(["bin/agent","find",needle.decode(),archived],0)
                visible += more
                ms += cost
                calls += 1
            assert needle in visible and b"broken" in visible,visible[-900:]
            print(json.dumps(dict(label=label,warm=warm,calls=calls,bytes=len(visible),ms=round(ms,1))))
    good,_ = measure(prefix+cargo+["good"],0)
    assert b"PASS log=" in good and b"passed=1" in good
