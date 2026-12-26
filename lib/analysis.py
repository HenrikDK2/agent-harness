"""Local joins. Keep compiler observations separate from syntactic candidates."""
from collections import Counter, defaultdict
import os
import re
from store import Store, git, shown, workfile


def analyze(db,a,items,records):
    # PERF: CLI3 — overview and other manifest analyses do not load query or AST tooling;
    # tests/startup.py.
    if a.evidence or a.op=="runtime":
        from evidence import locations
        if a.op not in ("refs","runtime") or not a.evidence or not db.sha:
            raise ValueError("use refs ID or runtime with --evidence FILE --sha SHA")
        symbols = [r for r in items if r["kind"]!="section"]
        kind = "typescript" if a.op=="refs" else "runtime"
        hashes = {p:v["hash"] for p,v in db.files.items() if "hash" in v}
        import json
        raw = workfile(a.evidence)
        data = json.loads(raw)
        if not isinstance(data,dict) or not isinstance(data.get("hashes"),dict):
            raise ValueError("invalid evidence")
        lines = {p:db.source(p) for p in data["hashes"] if p in hashes}
        rows = locations(raw,db.sha,hashes,lines,kind)
        yield f"imported {kind} evidence; trusted local producer required; unobserved sites unknown"
        if kind=="typescript":
            if len(a.args)!=1:
                raise ValueError("refs ID --evidence FILE")
            matches = [r for r in symbols if r["lang"]=="ts" and r["id"]==a.args[0]]
            if len(matches)!=1:
                raise ValueError("use exact TypeScript symbol ID")
            target = matches[0]
            for p,i,q,j,_,name in rows:
                if (p,i,name)==(target["path"],target["start"],target["name"]):
                    yield f"{q}:{j} {lines[q][j-1]}"
        else:
            counts = Counter()
            definitions = defaultdict(list)
            for r in symbols:
                definitions[r["path"],r["start"]].append(r)
            for path,i,_,_,count,_ in rows:
                matches = definitions[path,i]
                if len(matches)!=1:
                    raise ValueError("ambiguous or absent runtime definition")
                counts[matches[0]["id"]] += count
            for key,count in counts.most_common():
                yield f"{key} hits={count}"
    elif a.op=="overview":
        sections = [r for r in items if r["kind"]=="section"]
        yield f"files={len(records)} documents={len({r['path'] for r in sections})} sections={len(sections)} symbols={len(items)-len(sections)}"
        for path,rows,edges in records:
            yield f"{path} declarations={len(rows)} edges={len(edges)}"
    elif a.op=="cross":
        from pathlib import Path
        if len(a.args)!=1:
            raise ValueError("cross OTHER_REPO")
        root = Path.cwd()
        peer = None
        try:
            os.chdir(a.args[0])
            peer = Store()
            if not peer.exists or peer.refresh(True):
                raise ValueError("absent or stale peer index")
            candidates = defaultdict(list)
            for path,rows,_ in peer.records():
                for row in rows:
                    if row["kind"]!="section":
                        candidates[row["name"]].append((path,row["id"]))
            yield f"heuristic name links to {Path.cwd()}; no dispatch proof"
        finally:
            if peer is not None:
                peer.db.close()
            os.chdir(root)
        for path,_,edges in records:
            for _,kind,name,line in edges:
                if kind in ("import","call"):
                    targets = candidates.get(name.split(".")[-1],[])
                    for dest,key in targets:
                        yield f"{path}:{line} -> {dest} {key}"+(" ambiguous" if len(targets)>1 else "")
    elif a.op=="coverage":
        from query import section_text
        symbols = [r for r in items if r["kind"]!="section"]
        names = defaultdict(list)
        for r in symbols:
            names[r["name"]].append(r)
            if r["name"]!=r["q"]:
                names[r["q"]].append(r)
        hits = defaultdict(set)
        ambiguous = set()
        with db.scan():
            for r in items:
                if r["kind"]!="section":
                    continue
                for name in set(re.findall(r"\b\w+(?:\.\w+)*",section_text(db.source,r))):
                    if len(names.get(name,()))==1:
                        hits[names[name][0]["id"]].add(r["id"])
                    elif name in names:
                        ambiguous.add(name)
        yield f"heuristic mentions={len(hits)}/{len(symbols)} ambiguous={len(ambiguous)}"
        for r in symbols:
            ids = sorted(hits[r["id"]])
            yield f'{r["id"]} {r["q"]} '+(" ".join(ids) or "undocumented?")
    elif a.op=="taxonomy":
        from query import section_text
        yield "heuristic terms, tags and roles"
        with db.scan():
            for r in items:
                if r["kind"]!="section":
                    continue
                body = section_text(db.source,r)
                for term in re.findall(r"(?mi)^(?:tags?|roles?|term):\s*([^\n]+)|^(.+?)\n: ",body):
                    yield r["id"]+" "+(term[0] or term[1])
    elif a.op=="layers":
        from query import imports
        from store import within
        rules = []
        for pair in a.args:
            parts = pair.split(":")
            if len(parts)!=2 or not parts[0].strip("/") or not parts[1].strip("/"):
                raise ValueError("layers expects SRC:DST pairs")
            rules.append((parts[0].strip("/"),parts[1].strip("/")))
        graph = imports(records)
        yield f"heuristic DOT; files={len(records)} dependencies={sum(map(len,graph.values()))}"
        import json
        yield "digraph G {"
        for path,targets in sorted(graph.items()):
            for target in sorted(targets):
                forbidden = any(within(path,src) and within(target,dst) for src,dst in rules)
                yield f"{json.dumps(path)} -> {json.dumps(target)};"+(" // violation" if forbidden else "")
        yield "}"
    elif a.op=="provenance":
        from structure import BINARY
        if not db.sha:
            raise ValueError("pin --sha for blame")
        wanted = set(a.args)
        targets = [r for r in items if r["id"] in wanted]
        if not targets or len(targets)!=len(wanted) or any(r["lang"] in BINARY for r in targets):
            raise ValueError("use exact IDs with physical source lines")
        yield "declaration line provenance"
        for row in targets:
            start = row["start"]
            yield shown(git("blame","-l","-L",f"{start},{start}",db.sha,"--",row["path"])).rstrip()
    else:
        import ast
        import warnings
        if a.op=="ast":
            if len(a.args)!=1 or not isinstance(cls:=getattr(ast,a.args[0],None),type) or not issubclass(cls,ast.AST):
                raise ValueError("ast NODE (Python, e.g. Call)")
            yield "Python AST: "+a.args[0]
        else:
            yield "Python AST: branch estimate, decorators, identical body candidates"
        groups = defaultdict(list)
        with db.scan(), warnings.catch_warnings():
            warnings.simplefilter("ignore",SyntaxWarning)
            for path,_rows,_ in records:
                if db.files[path]["lang"]!="python":
                    continue
                if db.files[path]["issue"]=="encoding":
                    yield f"{path}: skipped, not UTF-8"
                    continue
                text = "\n".join(db.source(path)).removeprefix("\ufeff")
                try:
                    tree = ast.parse(text)
                except (SyntaxError,ValueError,MemoryError,RecursionError):
                    yield f"{path}: skipped invalid syntax"
                    continue
                for node in ast.walk(tree):
                    if a.op=="ast":
                        if isinstance(node,cls) and hasattr(node,"lineno"):
                            yield f"{path}:{node.lineno}-{node.end_lineno} {ast.unparse(node)[:180]}"
                        continue
                    if not isinstance(node,(ast.FunctionDef,ast.AsyncFunctionDef)):
                        continue
                    parts = list(ast.walk(node))
                    complexity = 1+sum(isinstance(n,(ast.If,ast.For,ast.While,ast.IfExp,ast.ExceptHandler,ast.comprehension)) for n in parts)
                    decorators = ",".join(ast.unparse(n) for n in node.decorator_list)
                    label = f"{path}:{node.lineno} {node.name}"
                    groups[tuple(ast.dump(n) for n in node.body)].append(label)
                    yield f"{label} complexity={complexity} decorators={decorators}"+(" extract?" if complexity>=8 else "")
        for group in groups.values():
            if len(group)>1:
                yield "similar: "+"; ".join(group)
