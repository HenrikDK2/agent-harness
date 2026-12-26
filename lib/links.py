"""Local Markdown links. Do not fetch destinations."""
from collections import defaultdict
import posixpath
import re


ANCHOR_ID = re.compile(r"\{#([^}]+)\}\s*$")
SLUG_STRIP = re.compile(r"[^\w -]")
REF_DEF = re.compile(r"^\s*\[([^]]+)\]:\s*<?([^ >]+)")
FENCE_OPEN = re.compile(r" {0,3}(`{3,}|~{3,})")
INLINE_LINK = re.compile(r"\]\((?:<([^>]+)>|([^ )]+))")
REF_LINK = re.compile(r"\[([^]]+)\]\[([^]]*)\]")
SCHEME = re.compile(r"\w+:|//")


def slug(name):
    match = ANCHOR_ID.search(name)
    if match:
        return match[1]
    return SLUG_STRIP.sub("", name.lower()).replace(" ", "-")


def section_id(sections, anchors, target):
    slug_target = target.removeprefix("#")
    if not slug_target.strip():
        raise ValueError("use bin/agent links doc-impact SECTION (ID, heading or file#anchor)")
    if re.fullmatch(r"[0-9a-fA-F]{16}", target):
        hits = [r for r in sections if r["id"] == target.lower()]
    else:
        path, _, anchor = target.partition("#")
        if "%" in path or "%" in anchor:
            from urllib.parse import unquote
            path, anchor = unquote(path), unquote(anchor)
        hits = anchors.get((posixpath.normpath(path.lstrip("/")), anchor), ()) if path and anchor else ()
        if not hits:
            hits = [r for r in sections if target in (r["q"], r["name"], ANCHOR_ID.sub("", r["name"]).rstrip())
                    or slug_target == slug(r["name"])]
    if len(hits) == 1:
        return hits[0]["id"]
    if hits:
        candidates = "; ".join(f'{r["id"]} {r["path"]}:{r["start"]} {r["q"]}'
                               for r in sorted(hits, key=lambda r: (r["path"], r["start"])))
        raise ValueError(f"ambiguous Markdown section {target!r}: {candidates}; use a section ID")
    raise ValueError(f"unknown Markdown section {target!r}; use bin/agent section <name> "
                     "or bin/agent analyze toc <file>")


def links(db, items, op, target):
    if op == "backlinks" and not target:
        raise ValueError("backlinks requires a file, anchor, or section ID")
    sections = [r for r in items if r["lang"] == "markdown"]
    paths = {r["path"] for r in sections}
    anchors = defaultdict(list)
    for r in sections:
        anchors[r["path"], slug(r["name"])].append(r)
    if op == "doc-impact":
        target = section_id(sections, anchors, target)
    db.prefetch(paths)
    need_inbound = op == "orphans"
    headings = defaultdict(list)
    if need_inbound:
        for r in sections:
            headings[r["path"]].append(r)
        for path,rows in headings.items():
            headings[path] = [r["id"] for r in rows if " > " not in r["q"]] or [rows[0]["id"]]
    need_reverse = op == "doc-impact"
    inbound = set()
    reverse = defaultdict(set)
    sources = {}
    references = {}
    for path in paths:
        lines = sources[path] = db.source(path)
        references[path] = {m[1].casefold(): m[2] for line in lines
                            if "]:" in line and (m := REF_DEF.match(line.rstrip("\r")))}
    fences = {}
    unquote = None
    if not need_reverse:
        yield "heuristic Markdown links; missing links do not rule out impact"
    for r in sections:
        path = r["path"]
        fence = ""
        fence_close = None
        for i, line in enumerate(sources[path][r["start"]-1:r["body"]], r["start"]):
            if fence:
                if fence_close.fullmatch(line):
                    fence = ""
                    fence_close = None
                continue
            mark = FENCE_OPEN.match(line)
            if mark:
                fence = mark[1]
                fence_close = fences.get(fence)
                if fence_close is None:
                    fence_close = fences[fence] = re.compile(r" {0,3}" + fence[0] + r"{%d,}[ \t]*\r?" % len(fence))
                continue
            # PERF: LINK1 — skip link regexes on prose and decode only encoded destinations;
            # tests/retrieval_perf.py.
            inline = "](" in line
            refs = "][" in line
            if not (inline or refs):
                continue
            destinations = [a or b for a, b in INLINE_LINK.findall(line)] if inline else []
            if refs:
                for label, ref in REF_LINK.findall(line):
                    key = (ref or label).casefold()
                    destinations.append(references[path].get(key, "[undefined:" + key + "]"))
            for dest in destinations:
                if SCHEME.match(dest):
                    continue
                raw_rel, _, raw_frag = dest.partition("#")
                relative, fragment = raw_rel.split("?", 1)[0], raw_frag
                if "%" in relative or "%" in fragment:
                    if unquote is None:
                        from urllib.parse import unquote
                    relative, fragment = unquote(relative), unquote(fragment)
                if relative.startswith("/"):
                    file = posixpath.normpath(relative.lstrip("/"))
                else:
                    file = posixpath.normpath(posixpath.join(posixpath.dirname(path), relative)) if relative else path
                candidates = anchors.get((file, fragment), ()) if fragment else ()
                if fragment:
                    if need_inbound:
                        inbound.update(s["id"] for s in candidates)
                    if need_reverse and candidates:
                        src_id = r["id"]
                        for s in candidates:
                            reverse[s["id"]].add(src_id)
                elif need_inbound and file in db.files:
                    inbound.update(headings.get(file,()))
                if op in ("orphans", "doc-impact"):
                    continue
                state = ("outside or missing" if file not in db.files else
                         "missing anchor" if fragment and not candidates else
                         "ambiguous" if len(candidates) > 1 else "linked")
                if op == "broken" and state == "linked":
                    continue
                if op == "backlinks" and target not in (file, fragment) and not any(s["id"] == target for s in candidates):
                    continue
                yield f"{state} {path}:{i} -> {file}#{fragment}"
    if op == "doc-impact":
        seen, front = {target}, {target}
        while front:
            front = {parent for child in front for parent in reverse[child]} - seen
            seen.update(front)
        yield from sorted(seen - {target})
    if op == "orphans":
        for r in sections:
            if r["id"] not in inbound:
                yield f'{r["id"]} {r["path"]}:{r["start"]} {r["q"]}'
