"""Reconcile branch evidence on demand. No saved verification across edits."""
import json, os, sys
from artifacts import digest, directory, fast_git_info, git as _default_git, load
git = _default_git


def clean():
    return not git("status","--porcelain","--untracked-files=normal")


def verify(ledger,sha,command,key,session=""):
    from pathlib import Path
    import shlex
    from checks import adapter
    root,head,branch = git("rev-parse","--show-toplevel","HEAD","--abbrev-ref","HEAD").decode().rstrip("\n").rsplit("\n",2)
    if not sha:
        raise ValueError(f"missing --sha SHA (HEAD is {head})")
    if sha!=head:
        raise ValueError(f"stale --sha {sha} (HEAD is {head})")
    if not clean():
        raise ValueError("dirty worktree: commit or stash changes")
    cwd = Path(os.getcwd()).resolve()
    root_path = Path(root).resolve()
    if (ledger["branch"]!=branch
            or not cwd.is_relative_to(root_path) or ledger.get("worktree")!=root):
        raise ValueError("wrong branch/worktree")
    if not command or command!=ledger["verify"]:
        raise ValueError("expected exact planned command")
    argv = shlex.split(command)
    if not argv:
        raise ValueError("empty command")
    kind = adapter(argv)
    if not kind:
        import reuse
        if reuse.bound(argv,reuse.config(root)):
            kind = "bound"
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
    expected = dict(format=kind, sha=sha, status="PASS", clean=True, cwd=root, argv=argv,
                    exit=0, signal=0, timeout=False, bytes=raw.stat().st_size)
    mismatches = []
    for field, value in expected.items():
        actual = meta.get(field)
        if (actual is not value if isinstance(value, bool) else actual != value) or (field=="format" and not kind):
            name = "command" if field=="argv" else field
            mismatches.append(f"{name}={repr(actual)[:160]}" if field in meta else f"{name} missing")
    if mismatches:
        hint = ""
        if kind:
            format_flag = "cargo-test" if kind=="cargo-test" else "check"
            hint = f"; capture a fresh receipt with bin/agent run --format {format_flag} -- {shlex.join(argv)}"
        raise ValueError(f"artifact mismatch ({', '.join(mismatches)}){hint}")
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
    raw_saved = ledger.get("verification")
    if raw_saved is not None and not isinstance(raw_saved,dict):
        raise ValueError("invalid verification")
    saved = raw_saved or {}
    command = ledger["verified_cmd"]
    raw_rounds = ledger.get("rounds")
    rounds = raw_rounds if isinstance(raw_rounds,list) else []
    row = next((r for r in reversed(rounds) if isinstance(r,dict) and r.get("agent")=="runner"
                and r.get("sha")==sha and r.get("verdict") in ("ACCEPT","PASS","DONE")), {})
    if (ledger["verified_sha"]!=sha or row.get("summary")!=command
            or any(row.get(k)!=v for k,v in saved.items())
            or saved!=verify(ledger,sha,command,saved.get("receipt"),saved.get("session"))):
        raise ValueError("ledger mismatch")


def read(path):
    try:
        with open(path,"rb") as fh:
            state = json.loads(fh.read().decode(errors="replace"))
    except (ValueError,RecursionError) as error:
        raise ValueError(f"damaged ledger {path} ({error}); repair it, or start again with init --force") from None
    rounds = state.get("rounds") or [] if isinstance(state,dict) else None
    if not isinstance(rounds,list) or not all(isinstance(r,dict) for r in rounds):
        raise ValueError(f"damaged ledger {path} (not a ledger); repair it, or start again with init --force")
    return state


def status(path):
    """Read a ledger, dropping a recorded verification that no longer holds."""
    state = read(path)
    if state.get("verified_sha"):
        try:
            recheck(state,state["verified_sha"])
        except (OSError,ValueError,KeyError,TypeError,AttributeError) as error:
            state.pop("verified_sha",None)
            state.pop("verified_cmd",None)
            state.pop("verification",None)
            state["verification_error"] = str(error)
    return state


def current():
    """The ledger bin/agent branch uses for this worktree and branch; tests/startup.py compares both."""
    from pathlib import Path
    import re
    if git is _default_git and (info := fast_git_info()) is not None and info[2] is not None:
        common_parent, branch = Path(info[1]).parent, info[2]
    else:
        common,branch = git("rev-parse","--git-common-dir","--abbrev-ref","HEAD").decode().rstrip("\n").rsplit("\n",1)
        common_parent = Path(common).resolve().parent
    prefix = re.sub(rb"[^A-Za-z0-9._-]",b"_",branch.encode()).decode()[:120] or "unknown"
    return common_parent/"target"/"agent"/"branches"/(prefix+"-"+digest(branch)[:8]+".json")


def main():
    try:
        print(json.dumps(status(sys.argv[1]),ensure_ascii=False,separators=(",",":")))
    except (OSError,ValueError) as error:
        sys.exit(f"branch: {error}")


def packet(folder,key):
    info = fast_git_info() if git is _default_git else None
    head = info[3] if info and info[3] is not None else git("rev-parse","--verify","HEAD").decode().strip()
    # PERF: CLI2 — read the ledger here instead of starting bin/agent branch and a second Python.
    try:
        ledger = status(current())
    except (OSError,ValueError,AttributeError) as error:
        raise ValueError("missing branch ledger; use bin/agent branch init, then bin/agent branch status") from error
    reject = ledger.get("open_reject_sha")
    blockers = []
    if not clean():
        blockers.append("dirty worktree")
    if isinstance(reject,str) and reject:
        blockers.append("open reject "+reject)
    cmd = ledger.get("verified_cmd")
    verified = (ledger.get("verified_sha")==head and isinstance(cmd,str) and bool(cmd.strip())
                and cmd==ledger.get("verify"))
    accepted = ledger.get("accepted_sha")==head
    # An accepted commit may land before the gate has run on it.
    if not verified and not accepted:
        blockers.append("no matching verification")
    raw_evidence = ledger.get("verification")
    evidence = raw_evidence if isinstance(raw_evidence,dict) else {}
    recorded = evidence.get("receipt")
    if key and key!=recorded:
        load(folder,key)
        blockers.append("artifact mismatch")
    if ledger.get("verification_error"):
        blockers.append("invalid evidence")
    raw_rounds = ledger.get("rounds")
    rounds = raw_rounds if isinstance(raw_rounds,list) else []
    last = next((r for r in reversed(rounds)
                 if isinstance(r,dict) and r.get("verdict") in ("BLOCKED","REJECT","PASS","DONE","ACCEPT")), {})
    if last.get("verdict")=="BLOCKED":
        blockers.append(str(last.get("summary","blocked"))[:180])
    yield f"candidate {head}"
    yield "blockers: "+("; ".join(blockers) or "none recorded")
    if verified and not blockers:
        yield ("direct attestation: " if evidence.get("mode")=="direct" else "verified: ")+cmd
        if recorded:
            import shlex
            yield "log: "+recorded+" --handoff "+shlex.quote(evidence["session"])
    yield "goal: "+str(ledger.get("claim",""))[:240]
    raw_paths = ledger.get("paths")
    paths = [p for p in raw_paths if isinstance(p,str)] if isinstance(raw_paths,list) else []
    yield "files: "+", ".join(paths[:8])
    yield "next: "+("resolve blockers" if blockers else
                   "land" if accepted else "request pinned review")
