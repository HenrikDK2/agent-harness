"""Reconcile branch evidence on demand. No saved verification across edits."""
import json
import os
from pathlib import Path
import shlex
import subprocess
from artifacts import load
from store import git


def clean():
    return not git("status","--porcelain","--untracked-files=normal")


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
    if key:
        meta,_ = load(folder,key)
        if (meta["sha"]!=head or meta["status"]!="PASS" or not meta.get("clean")
                or meta["cwd"]!=os.getcwd() or shlex.join(meta["argv"])!=cmd):
            blockers.append("artifact mismatch")
    last = next((r for r in reversed(ledger.get("rounds",[]))
                 if r.get("verdict") in ("BLOCKED","REJECT","PASS","DONE","ACCEPT")), {})
    if last.get("verdict")=="BLOCKED":
        blockers.append(str(last.get("summary","blocked"))[:180])
    yield f"candidate {head}"
    yield "blockers: "+("; ".join(blockers) or "none recorded")
    if not blockers:
        yield "verified: "+cmd
        if key:
            yield "log: "+key
    yield "goal: "+str(ledger.get("claim",""))[:240]
    yield "files: "+", ".join(ledger.get("paths",[])[:8])
    yield "next: "+("resolve blockers" if blockers else
                   "check integration gates" if ledger.get("accepted_sha")==head else "request pinned review")
