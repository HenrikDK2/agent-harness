"""Compare local snapshots and worktree changes."""
from collections import defaultdict, deque
from contextlib import closing
import os
import re
from shlex import quote
from query import leaf
from store import Store, commit, git, repo_root, safe, shown, within
from structure import VERSION


DIFF = ("diff","--no-ext-diff","--no-textconv","-M")


def definitions(db, path):
    if path not in db.files:
        return []
    return next((rows for p,rows,_ in db.records(path) if path==p), [])


def body(db,r):
    return "\n".join(db.source(r["path"])[r["start"]-1:r.get("body",r["end"])])


def normalized(db,r):
    return re.sub(r"\b"+re.escape(r["name"])+r"\b","_",body(db,r))


def compare(old,new,before,after):
    # PERF: DIFF1 — queue duplicate names in encounter order and consume each row once;
    # tests/retrieval_perf.py.
    after = list(after)
    by_name = defaultdict(deque)
    for i, s in enumerate(after):
        by_name[s["kind"],s["q"]].append(i)
    consumed = set()
    unmatched = []
    for r in before:
        matches = by_name.get((r["kind"],r["q"]))
        if matches:
            i = matches.popleft()
            consumed.add(i)
            match = after[i]
            if body(old,r)!=body(new,match):
                yield "changed",r,match
            elif r["path"] != match["path"]:
                yield "moved",r,match
        else:
            unmatched.append(r)
    by_shape = defaultdict(list)
    for i,s in enumerate(after):
        if i not in consumed:
            by_shape[(s["kind"],normalized(new,s))].append(i)
    for r in unmatched:
        candidates = by_shape.get((r["kind"],normalized(old,r)),[])
        if len(candidates)==1:
            i = candidates.pop()
            consumed.add(i)
            yield "rename?",r,after[i]
        else:
            yield "removed",r,None
    for i,s in enumerate(after):
        if i not in consumed:
            yield "added",None,s


def indexed(db):
    return db.exists and all(v.get("key",f"{VERSION}:").startswith(f"{VERSION}:") for v in db.files.values())


def entries_for(revs,scope,path):
    diff = iter(shown(git(*DIFF,"--name-status","-z",*revs,"--")).split("\0"))
    for status in diff:
        if not status:
            break
        src = next(diff)
        dest = next(diff) if status[0] in "RC" else src
        if any(within(p,scope) and within(p,path) for p in (src,dest)):
            yield status,src,dest


def declarations(old,db,a,entries,records,*,pinned=False):
    old.prefetch([src for _,src,_ in entries if src in old.files])
    db.prefetch([dest for _,_,dest in entries if dest in db.files])
    changed = set()
    yield "heuristic renames/callers; missing links do not rule out impact"
    for status,src,dest in entries:
        if pinned and src!=dest:
            yield f"{status} {src} -> {dest}"
        before = definitions(old,src) if pinned or status[0]!="A" else []
        after = definitions(db,dest) if pinned or status[0]!="D" else []
        if pinned and not before and not after:
            yield f"{status} {dest} no declarations"
        for action,r,s in compare(old,db,before,after):
            desc = [f'{v["id"]} {v["path"]}:{v["start"]}-{v["end"]} {v["q"]}' for v in (r,s) if v]
            yield action+" "+" -> ".join(desc)
            changed.update(v["name"] for v in (r,s) if v)
            if a.source:
                yield body(db,s) if s else body(old,r)
    if a.callers:
        for path,_rows,edges in records:
            for owner,kind,target,i in edges:
                if kind=="call" and leaf(target) in changed:
                    yield f"caller? {path}:{i} {owner} -> {target}"


def changes(db,a,records):
    if not db.sha or len(a.args)!=1:
        raise ValueError("diff BASE_SHA --sha HEAD_SHA; index both snapshots first")
    old = Store(commit(a.args[0]),db.scope)
    with closing(old.db):
        if not indexed(old):
            raise ValueError("index base with matching scope and parser; run "
                             f"bin/agent index refresh {quote(db.scope or '.')} --sha {old.sha}")
        entries = list(entries_for((old.sha,db.sha),db.scope,a.path))
        yield from declarations(old,db,a,entries,records,pinned=True)


def local_changes(a):
    if len(a.args)>1:
        raise ValueError("analyze diff [BASE] or analyze diff --staged")
    scope = safe(a.scope) if a.scope else ""
    os.chdir(repo_root())
    if a.staged:
        revs = ("--cached",)
    else:
        base = a.args[0] if a.args else "HEAD"
        sha = git("rev-parse","--verify","--end-of-options",base+"^{commit}").decode().strip()
        revs = (sha,)
    entries = list(entries_for(revs,scope,a.path))
    if not entries:
        yield "no changes"
        return
    for status,src,dest in entries:
        yield f"{status} {src} -> {dest}" if src!=dest else f"{status} {dest}"
    if not a.staged:
        old = Store(sha,scope)
        with closing(old.db):
            if indexed(old):
                db = Store("",scope)
                with closing(db.db):
                    db.refresh()
                    yield from declarations(old,db,a,entries,db.records() if a.callers else ())
    # Use the same path intersection as the file list. The outer renderer enforces the wire cap.
    path = a.path if within(a.path,scope) else scope
    patch = git(*DIFF,"--no-color","--no-relative","-U1",*revs,"--",*([path] if path else []),max_output=a.budget)
    yield from shown(patch).removesuffix("\n").split("\n")
