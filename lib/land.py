"""Land one accepted branch: every check, the merge of base, the fast-forward and the cleanup. Never pushes."""
import os
from pathlib import Path
import sys
from resume import clean, read
from artifacts import git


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
        wt = os.path.realpath(rows["worktree"])
        main = main or wt
        if "branch" in rows:
            found[rows["branch"].removeprefix("refs/heads/")] = wt
    return main,found


def blockers(ledger,head,base):
    """Why this commit may not land. One that base already contains only needs its acceptance."""
    if ledger.get("open_reject_sha"):
        yield "open reject at "+ledger["open_reject_sha"][:12]
    if ledger.get("accepted_sha")!=head:
        yield f"accepted {(ledger.get('accepted_sha') or 'nothing')[:12]}, but the branch is at {head[:12]}"
    if contains(base,head):
        return
    if not clean():
        yield "dirty worktree"
    for other in ledger.get("depends_on") or []:
        ref = "refs/heads/"+other
        if exists(ref) and not contains(head,ref) and not contains(base,ref):
            yield f"depends on {other}, which is not included"


def join(base,tree):
    """Merge what base gained into the accepted branch and name what was merged. A conflict undoes it all."""
    start,merged = text("rev-parse","HEAD"),[]
    for ref in (base,"refs/remotes/origin/"+base):
        if (ref!=base and not exists(ref)) or contains("HEAD",ref):
            continue
        name = ref.removeprefix("refs/remotes/")
        try:
            git("merge","--ff","--no-edit","--quiet",ref)
        except ValueError as error:
            clashed = text("diff","--name-only","--diff-filter=U").replace("\n",", ")
            if Path(text("rev-parse","--git-path","MERGE_HEAD")).exists():
                git("merge","--abort")
            git("reset","--quiet","--keep",start)
            if clashed:
                raise ValueError(f"not landed: {name} conflicts with this branch in {clashed}: merge it in {tree}, "
                                 "resolve, commit, and have a reviewer accept that commit") from None
            raise ValueError(f"not landed: could not merge {name}: {str(error).strip()}") from None
        merged.append(name)
    return merged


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
    wt_path = found.get(branch)
    ledger_wt = ledger.get("worktree")
    if not exists("refs/heads/"+base) or not wt_path or not ledger_wt:
        raise ValueError(f"needs a local {base} and {branch} checked out in {ledger.get('worktree')}")
    tree = wt_path
    if os.path.realpath(wt_path)!=os.path.realpath(ledger_wt):
        real_ledger = os.path.realpath(ledger_wt)
        dotgit = os.path.join(real_ledger,".git")
        main_git = os.path.join(main,".git")
        target = os.path.realpath(main_git) if os.path.exists(main_git) else main
        if wt_path==main and os.path.islink(dotgit) and os.path.isdir(dotgit) and os.path.realpath(dotgit)==target:
            tree = main = real_ledger
        else:
            raise ValueError(f"needs a local {base} and {branch} checked out in {ledger.get('worktree')}")
    # Recorded evidence only counts in the worktree it came from.
    os.chdir(tree)
    head = text("rev-parse","HEAD")
    reasons = list(blockers(ledger,head,base))
    if reasons:
        raise ValueError("not landed: "+"; ".join(reasons))
    included,accepted = contains(base,head),head
    merged = [] if included else join(base,tree)
    head = text("rev-parse","HEAD")
    size = "already included" if included else text("diff","--shortstat",base,head).strip()
    try:
        if base in found:
            git("-C",found[base],"merge","--ff-only","--quiet",head)
        else:
            git("fetch","--quiet",".",f"{head}:refs/heads/{base}")
    except ValueError:
        # Leave the branch as it was accepted, so landing can simply be tried again.
        git("reset","--quiet","--keep",accepted)
        raise
    lines = [f"landed {head} on {base}: {size}"]
    if merged:
        lines.append(f"merged {' and '.join(merged)} into accepted {accepted[:12]} without conflicts")
    done = path.parent/"landed"
    done.mkdir(exist_ok=True)
    # A name used before keeps its earlier record.
    kept,again = done/path.name,2
    while kept.exists():
        kept,again = done/f"{path.stem}.{again}.json",again+1
    path.replace(kept)
    removed_tree = False
    try:
        if tree==main:
            git("switch","--quiet",base)
        elif Path(home).resolve().is_relative_to(Path(tree).resolve()):
            raise ValueError("this shell is inside it")
        else:
            os.chdir(main)
            git("worktree","remove",tree)
            removed_tree = True
        # Merged by the check above. "branch -d" would compare with the upstream or HEAD instead.
        git("branch","--quiet","-D",branch)
        lines.append(f"removed branch {branch}"+("" if tree==main else f" and worktree {tree}"))
    except ValueError as error:
        if removed_tree:
            lines.append(f"removed worktree {tree}; kept branch {branch}: {str(error).strip()}")
        else:
            lines.append(f"kept worktree {tree} and branch {branch}: {str(error).strip()}")
    if remote:
        lines.append(f"not pushed{unseen}: git push origin {base}")
    return lines


def main():
    try:
        if len(sys.argv)<3:
            raise ValueError("usage: land <ledger> <base>")
        print("\n".join(land(sys.argv[1],sys.argv[2])))
    except (OSError,ValueError,KeyError) as error:
        sys.exit(f"branch: {error}")
