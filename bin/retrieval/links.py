"""Local Markdown links. Do not fetch destinations."""
from collections import defaultdict
import posixpath
import re
from urllib.parse import unquote


def slug(name):
    match = re.search(r"\{#([^}]+)\}\s*$",name)
    if match:
        return match[1]
    return re.sub(r"[^\w -]","",name.lower()).replace(" ","-")


def links(db,items,op,target):
    if op=="backlinks" and not target:
        raise ValueError("backlinks requires a file, anchor, or section ID")
    sections = [r for r in items if r["lang"]=="markdown"]
    paths = {r["path"] for r in sections}
    db.prefetch(paths)
    anchors = defaultdict(list)
    for r in sections:
        anchors[r["path"],slug(r["name"])].append(r)
    inbound = set()
    reverse = defaultdict(set)
    references = {}
    for path in paths:
        references[path] = {m[1].casefold():m[2] for line in db.source(path)
                            if (m:=re.match(r"^\s*\[([^]]+)\]:\s*<?([^ >]+)",line))}
    yield "heuristic Markdown links; missing links do not rule out impact"
    for r in sections:
        path = r["path"]
        fence = ""
        for i,line in enumerate(db.source(path)[r["start"]-1:r["body"]],r["start"]):
            if fence:
                if re.fullmatch(r" {0,3}"+fence[0]+r"{%d,}[ \t]*"%len(fence),line):
                    fence = ""
                continue
            mark = re.match(r" {0,3}(`{3,}|~{3,})",line)
            if mark:
                fence = mark[1]
                continue
            destinations = re.findall(r"\]\((?:<([^>]+)>|([^ )]+))",line)
            destinations = [a or b for a,b in destinations]
            for label,ref in re.findall(r"\[([^]]+)\]\[([^]]*)\]",line):
                key = (ref or label).casefold()
                destinations.append(references[path].get(key,"[undefined:"+key+"]"))
            for dest in destinations:
                if re.match(r"\w+:|//",dest):
                    continue
                relative,_,fragment = unquote(dest).partition("#")
                relative = relative.split("?",1)[0]
                if relative.startswith("/"):
                    file = posixpath.normpath(relative.lstrip("/"))
                else:
                    file = posixpath.normpath(posixpath.join(posixpath.dirname(path),relative)) if relative else path
                candidates = anchors[file,fragment] if fragment else []
                if fragment:
                    inbound.update(s["id"] for s in candidates)
                    for s in candidates:
                        reverse[s["id"]].add(r["id"])
                state = ("outside or missing" if file not in db.files else
                         "missing anchor" if fragment and not candidates else
                         "ambiguous" if len(candidates)>1 else "linked")
                if op=="broken" and state=="linked":
                    continue
                if op=="backlinks" and target not in (file,fragment,*[s["id"] for s in candidates]):
                    continue
                if op not in ("orphans","doc-impact"):
                    yield f"{state} {path}:{i} -> {file}#{fragment}"
    if op=="doc-impact":
        if not any(r["id"]==target for r in sections):
            raise ValueError("use Markdown section ID")
        seen,front = {target},{target}
        while front:
            front = {parent for child in front for parent in reverse[child]}-seen
            seen.update(front)
            yield from sorted(front)
    if op=="orphans":
        for r in sections:
            if r["id"] not in inbound:
                yield f'{r["id"]} {r["path"]}:{r["start"]} {r["q"]}'
