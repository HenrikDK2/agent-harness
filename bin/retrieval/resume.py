"""Reconcile branch evidence on demand. No saved verification across edits."""
import json
import os
from pathlib import Path
import shlex
import subprocess
import sys
sys.path.insert(0,str(Path(__file__).resolve().parent))
from artifacts import directory, load
from checks import adapter
from store import git


def clean():
    return not git("status","--porcelain","--untracked-files=normal")


def verify(ledger,sha,command,key,session=""):
    root = git("rev-parse","--show-toplevel").decode().rstrip("\n")
    if not sha or sha!=git("rev-parse","HEAD").decode().strip() or not clean():
        raise ValueError("stale SHA or dirty worktree")
    if (ledger["branch"]!=git("rev-parse","--abbrev-ref","HEAD").decode().strip()
            or root!=os.getcwd() or ledger.get("worktree")!=root):
        raise ValueError("wrong branch/worktree")
    if not command or command!=ledger["verify"]:
        raise ValueError("expected exact planned command")
    argv = shlex.split(command)
    if not argv:
        raise ValueError("empty command")
    kind = adapter(argv)
    if not kind and not key:
        if any(a.endswith("bin/agent") and b=="run" for a,b in zip(argv,argv[1:])):
            raise ValueError("plan the inner command, not the capture wrapper")
        return dict(mode="direct",worktree=root)
    if not key:
        raise ValueError("captured verification requires --receipt ID")
    if command!=shlex.join(argv) and any(c in command for c in ";&|<>()`$*?[]{}~\n"):
        raise ValueError("expected literal argv, no shell expansion")
    session = session or os.environ.get("OPENCODE_SESSION_ID") or "local"
    meta,raw = load(directory(session),key,sealed=True)
    if (not kind or meta["format"]!=kind or meta["sha"]!=sha or meta["status"]!="PASS"
            or meta["clean"] is not True or meta["cwd"]!=root or meta["argv"]!=argv
            or meta["exit"]!=0 or meta["signal"]!=0 or meta["timeout"] is not False
            or meta["bytes"]!=raw.stat().st_size):
        raise ValueError("artifact mismatch")
    if kind=="cargo-test":
        from cargo import summarize
        summarize(raw,meta)
    else:
        from checks import summary
        summary(raw,kind,meta)
    if meta["status"]!="PASS":
        raise ValueError("raw evidence did not pass")
    return dict(mode="captured",worktree=root,receipt=key,session=session)


def recheck(ledger,sha):
    saved = ledger.get("verification") or {}
    command = ledger["verified_cmd"]
    row = next((r for r in reversed(ledger["rounds"]) if r.get("agent")=="runner"
                and r.get("sha")==sha and r.get("verdict") in ("ACCEPT","PASS","DONE")), {})
    if (ledger["verified_sha"]!=sha or row.get("summary")!=command
            or any(row.get(k)!=v for k,v in saved.items())
            or saved!=verify(ledger,sha,command,saved.get("receipt"),saved.get("session"))):
        raise ValueError("ledger mismatch")


if __name__=="__main__":
    state = json.loads(Path(sys.argv[1]).read_text())
    if state.get("verified_sha"):
        try:
            recheck(state,state["verified_sha"])
        except (OSError,ValueError,KeyError,TypeError) as error:
            state.pop("verified_sha",None)
            state.pop("verified_cmd",None)
            state["verification_error"] = str(error)
    print(json.dumps(state,ensure_ascii=False,separators=(",",":")))


def packet(folder,key):
    head = git("rev-parse","--verify","HEAD").decode().strip()
    result = subprocess.run([Path(__file__).resolve().parents[1]/"branch","status"],capture_output=True)
    if result.returncode:
        raise ValueError("missing branch ledger; use bin/branch status")
    ledger = json.loads(result.stdout)
    reject = ledger.get("open_reject_sha")
    blockers = []
    if not clean():
        blockers.append("dirty worktree")
    if reject:
        blockers.append("open reject "+reject)
    cmd = ledger.get("verified_cmd")
    if (ledger.get("verified_sha")!=head or not isinstance(cmd,str) or not cmd.strip()
            or cmd!=ledger.get("verify")):
        blockers.append("no matching verification")
    evidence = ledger.get("verification",{})
    recorded = evidence.get("receipt")
    if key and key!=recorded:
        load(folder,key)
        blockers.append("artifact mismatch")
    if ledger.get("verification_error"):
        blockers.append("invalid evidence")
    last = next((r for r in reversed(ledger.get("rounds",[]))
                 if r.get("verdict") in ("BLOCKED","REJECT","PASS","DONE","ACCEPT")), {})
    if last.get("verdict")=="BLOCKED":
        blockers.append(str(last.get("summary","blocked"))[:180])
    yield f"candidate {head}"
    yield "blockers: "+("; ".join(blockers) or "none recorded")
    if not blockers:
        yield ("direct attestation: " if evidence.get("mode")=="direct" else "verified: ")+cmd
        if recorded:
            yield "log: "+recorded+" --handoff "+shlex.quote(evidence["session"])
    yield "goal: "+str(ledger.get("claim",""))[:240]
    yield "files: "+", ".join(ledger.get("paths",[])[:8])
    yield "next: "+("resolve blockers" if blockers else
                   "check integration gates" if ledger.get("accepted_sha")==head else "request pinned review")
