"""Compare definitions at two immutable local commits."""
from collections import defaultdict
import re
from query import leaf
from store import Store, commit, git, shown, within
from structure import VERSION


def definitions(db, path):
    if path not in db.files:
        return []
    return next((rows for p,rows,_ in db.records(path) if path==p), [])


def body(db,r):
    return "\n".join(db.source(r["path"])[r["start"]-1:r.get("body",r["end"])])


def normalized(db,r):
    return re.sub(r"\b"+re.escape(r["name"])+r"\b","_",body(db,r))


def compare(old,new,before,after):
    remaining = list(after)
    unmatched = []
    for r in before:
        match = next((s for s in remaining if (r["kind"],r["q"])==(s["kind"],s["q"])),None)
        if match:
            remaining.remove(match)
            if body(old,r)!=body(new,match):
                yield "changed",r,match
            elif r["path"] != match["path"]:
                yield "moved",r,match
        else:
            unmatched.append(r)
    by_shape = defaultdict(list)
    for s in remaining:
        by_shape[(s["kind"],normalized(new,s))].append(s)
    for r in unmatched:
        candidates = by_shape.get((r["kind"],normalized(old,r)),[])
        if len(candidates)==1:
            s = candidates.pop()
            remaining.remove(s)
            yield "rename?",r,s
        else:
            yield "removed",r,None
    for s in remaining:
        yield "added",None,s


def changes(db,a,records):
    if not db.sha or len(a.args)!=1:
        raise ValueError("diff BASE_SHA --sha HEAD_SHA; index both snapshots first")
    old = Store(commit(a.args[0]),db.scope)
    try:
        if not old.exists or any("key" in v and not v["key"].startswith(f"{VERSION}:") for v in old.files.values()):
            raise ValueError("index base with matching scope and parser")
        diff = iter(shown(git("diff","--no-ext-diff","--no-textconv","-M","--name-status","-z",old.sha,db.sha,"--")).split("\0"))
        entries = []
        for status in diff:
            if not status:
                break
            src = next(diff)
            dest = next(diff) if status[0] in "RC" else src
            if any(within(p,db.scope) and within(p,a.path) for p in (src,dest)):
                entries.append((status,src,dest))
        old.prefetch([src for _,src,_ in entries if src in old.files])
        db.prefetch([dest for _,_,dest in entries if dest in db.files])
        changed = set()
        yield "heuristic renames/callers; missing links do not rule out impact"
        for status,src,dest in entries:
            if src!=dest:
                yield f"{status} {src} -> {dest}"
            before,after = definitions(old,src),definitions(db,dest)
            if not before and not after:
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
    finally:
        old.db.close()
