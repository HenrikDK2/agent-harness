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
    sections = [r for r in items if r["lang"]=="markdown"]
    paths = {r["path"] for r in sections}
    db.prefetch(paths)
    anchors = defaultdict(list)
    for r in sections:
        anchors[r["path"],slug(r["name"])].append(r)
    inbound = set()
    yield "heuristic Markdown links; missing links do not rule out impact"
    for r in sections:
        path = r["path"]
        for i,line in enumerate(db.source(path)[r["start"]-1:r["body"]],r["start"]):
            for dest in re.findall(r"\]\(([^ )]+)",line):
                if re.match(r"\w+:|//",dest):
                    continue
                relative,_,fragment = unquote(dest).partition("#")
                file = posixpath.normpath(posixpath.join(posixpath.dirname(path),relative)) if relative else path
                candidates = anchors[file,fragment] if fragment else []
                if fragment:
                    inbound.update(s["id"] for s in candidates)
                state = ("outside or missing" if file not in db.files else
                         "missing anchor" if fragment and not candidates else
                         "ambiguous" if len(candidates)>1 else "linked")
                if op=="broken" and state=="linked":
                    continue
                if op=="backlinks" and target not in (file,fragment,*[s["id"] for s in candidates]):
                    continue
                if op!="orphans":
                    yield f"{state} {path}:{i} -> {file}#{fragment}"
    if op=="orphans":
        for r in sections:
            if r["id"] not in inbound:
                yield f'{r["id"]} {r["path"]}:{r["start"]} {r["q"]}'
