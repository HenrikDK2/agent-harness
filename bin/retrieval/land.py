"""Land one accepted, verified branch: every check, the fast-forward and the cleanup in one command. Never pushes."""
import os
from pathlib import Path
import sys
from resume import read, status
from store import git


def text(*args):
    return git(*args).decode().rstrip("\n")


def contains(ref,sha):
    """Whether sha is already part of ref."""
    return text("merge-base",ref,sha)==text("rev-parse",sha+"^{commit}")


def exists(ref):
    return bool(text("for-each-ref","--format=x",ref))


def trees():
    """Folder of the main worktree, and of each checked-out branch."""
    found,main = {},""
    for block in text("worktree","list","--porcelain").split("\n\n"):
        rows = dict(line.split(" ",1) for line in block.split("\n") if " " in line)
        main = main or rows["worktree"]
        if "branch" in rows:
            found[rows["branch"].removeprefix("refs/heads/")] = rows["worktree"]
    return main,found


def blockers(ledger,head,base):
    """Why this commit may not land. One that base already contains only needs its acceptance."""
    if ledger.get("open_reject_sha"):
        yield "open reject at "+ledger["open_reject_sha"][:12]
    if ledger.get("accepted_sha")!=head:
        yield f"accepted {(ledger.get('accepted_sha') or 'nothing')[:12]}, but the branch is at {head[:12]}"
    if contains(base,head):
        return
    if ledger.get("verified_sha")!=head or ledger.get("verified_cmd")!=ledger.get("verify"):
        yield f"no valid runner PASS for {head[:12]} ({ledger.get('verification_error') or 'none recorded'}): {ledger.get('verify')}"
    for ref in (base,"refs/remotes/origin/"+base):
        if (ref==base or exists(ref)) and not contains(head,ref):
            yield f"{ref.removeprefix('refs/remotes/')} has commits this branch lacks: merge it, then review and check the result"
            break
    for other in ledger.get("depends_on") or []:
        if exists("refs/heads/"+other) and not contains(head,"refs/heads/"+other):
            yield f"depends on {other}, which is not included"


def land(path,base):
    if os.environ.get("AGENT_ROLE","lead")!="lead":
        raise ValueError("only the lead lands; return the SHA")
    path = Path(path)
    if not path.is_file():
        raise ValueError(f"no ledger at {path}")
    ledger = read(path)
    branch,home = ledger["branch"],os.getcwd()
    main,found = trees()
    if branch==base:
        raise ValueError(f"already on {base}; name the branch with --branch")
    remote,unseen = exists("refs/remotes/origin/"+base),""
    if remote:
        try:
            git("fetch","--quiet","origin",base)
        except ValueError:
            unseen = f" (origin did not answer, so its {base} may have moved)"
    if not exists("refs/heads/"+base) or found.get(branch)!=ledger.get("worktree"):
        raise ValueError(f"needs a local {base} and {branch} checked out in {ledger.get('worktree')}")
    tree = found[branch]
    # Recorded evidence only counts in the worktree it came from.
    os.chdir(tree)
    head = text("rev-parse","HEAD")
    reasons = list(blockers(status(path),head,base))
    if reasons:
        raise ValueError("not landed: "+"; ".join(reasons))
    size = "already included" if contains(base,head) else text("diff","--shortstat",base,head).strip()
    if base in found:
        git("-C",found[base],"merge","--ff-only","--quiet",head)
    else:
        git("fetch","--quiet",".",f"{head}:refs/heads/{base}")
    lines = [f"landed {head} on {base}: {size}"]
    done = path.parent/"landed"
    done.mkdir(exist_ok=True)
    # A name used before keeps its earlier record.
    kept,again = done/path.name,2
    while kept.exists():
        kept,again = done/f"{path.stem}.{again}.json",again+1
    path.replace(kept)
    try:
        if tree==main:
            git("switch","--quiet",base)
        elif Path(home).is_relative_to(tree):
            raise ValueError("this shell is inside it")
        else:
            os.chdir(main)
            git("worktree","remove",tree)
        # Merged by the check above. "branch -d" would compare with the upstream or HEAD instead.
        git("branch","--quiet","-D",branch)
        lines.append(f"removed branch {branch}"+("" if tree==main else f" and worktree {tree}"))
    except ValueError as error:
        lines.append(f"kept worktree {tree} and branch {branch}: {str(error).strip()}")
    if remote:
        lines.append(f"not pushed{unseen}: git push origin {base}")
    return lines


def main():
    try:
        print("\n".join(land(*sys.argv[1:3])))
    except (OSError,ValueError,KeyError) as error:
        sys.exit(f"branch: {error}")
