"""Replay four read-only Anima evidence checks. No checkout changes or model calls."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import tarfile
import io

AGENT = str(Path(__file__).resolve().parents[1]/"bin/agent")
HARNESS = "34a16f73a9a71d95f500768188f277b90a1597f4"
TIP = "a5aa15f0bf35f3070350fb05d1fdbf642601631d"
BASE = "ff1d60433002d2940baccb1256afe8a874543528"
HEAD = "0603b300f6fe541e85cee461c250c0a75ea7e3d8"
SMOKE = "engine/crates/core/fx/src/smoke"
OVERLAY = "engine/crates/tools/play/src/edit/model_edit/overlay.rs"
RULES = "engine/docs/development/simulation/rules"
PROJECTION = SMOKE+"/projection.rs"
DOC = RULES+"/determinism.md"


def run(label, commands, facts):
    outputs = []
    start = time.perf_counter()
    for cmd in commands:
        result = subprocess.run(cmd,capture_output=True,env=env,cwd=repo)
        if result.returncode:
            raise RuntimeError((cmd,result.stderr))
        outputs.append(result.stdout)
    ms = round(1000*(time.perf_counter()-start),1)
    text = b"".join(outputs).decode()
    missed = [fact for fact in facts if fact not in text]
    print(json.dumps(dict(task=label,calls=len(outputs),bytes=len(text.encode()),ms=ms,missed=missed)))
    if missed:
        raise ValueError(text[:1500])


def replay(name,scope,sha,baseline,queries,facts,base=None):
    env["XDG_CACHE_HOME"] = str(temp/name)
    sources = [base,sha] if base else [sha]
    index = [[AGENT,"index","refresh",scope,"--sha",s] for s in sources]
    pinned = [[AGENT,*q,"--scope",scope,"--sha",sha] for q in queries]
    baseline = [[legacy,*cmd[1:]] if cmd[0]==AGENT else cmd for cmd in baseline]
    run(name+":baseline",baseline,facts)
    run(name+":index",index,[])
    print("cache bytes",sum(p.stat().st_size for p in (temp/name).rglob("*") if p.is_file()))
    run(name+":first",pinned,facts)
    run(name+":warm",pinned,facts)
    run(name+":baseline-warm",baseline,facts)


if __name__=="__main__":
    with tempfile.TemporaryDirectory() as work:
        temp = Path(work)
        archive = subprocess.check_output(["git","archive",HARNESS,"bin"],cwd=Path(AGENT).parents[1])
        with tarfile.open(fileobj=io.BytesIO(archive)) as tar:
            tar.extractall(temp,filter="data")
        legacy = str(temp/"bin/peek")  # Historical executable from HARNESS, not the current checkout.
        repo = temp/"repo"
        source = Path(sys.argv[1]).resolve(strict=True)
        env = dict(os.environ,GIT_NO_LAZY_FETCH="1",GIT_ALLOW_PROTOCOL="file")
        subprocess.run(["git","clone","-q","--shared","--no-checkout",source,repo],check=True,env=env)
        subprocess.run(["git","restore","--source",TIP,"--",SMOKE,RULES],cwd=repo,env=env,check=True)
        replay("trace",SMOKE,TIP,[[AGENT,"find",r"scan_line\(|fn prefixes|self.prefixes\(",SMOKE]],
               [["impact","scan_line","--depth","2"]],["prefixes","scan_line","projection.rs",":149",":165",":89"])
        replay("review",OVERLAY,HEAD,[["git","diff","-U0",BASE,HEAD,"--",OVERLAY]],
               [["diff",BASE,"--callers"]],["draw_selected_faces","draw_wireframe_edges","draw_vertex_dots"],BASE)
        replay("docs",RULES,TIP,[[AGENT,"find","renaming",RULES]],
               [["section","renaming","--preview","--limit","1"]],
               ["determinism.md","renaming changes its draws","reordering does not"])
        replay("resume",SMOKE,TIP,[[AGENT,"read",PROJECTION,"171-188"],[AGENT,"read",PROJECTION,"171-188"]],
               [["range",PROJECTION,"171-188","--session","smoke"],
                ["note","--session","smoke","--focus","scan_line","--fact","front and back start at 1.0; projection.rs:178","--next","check stride"],
                ["snapshot","--session","smoke"]],["front","back","1.0","stride"])
