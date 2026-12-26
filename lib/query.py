"""Ranked reading plans and evidence-backed context selection."""
from collections import Counter, defaultdict
from functools import lru_cache
from math import log
import re
from pathlib import Path
from store import git, shown
import rust


COMMON = frozenset("a an and are as at by do does for from how if in into is it of on or that the this to what when where which with".split())
CAMEL = re.compile(r"(?<=[a-z0-9])(?=[A-Z])|(?<=[A-Z])(?=[A-Z][a-z])")
TESTS = re.compile(r"(^|/)(tests?|__tests__|spec)/|(^|/)test_|[._]test\.")
WORD = re.compile(r"[^\W\d_]+|\d+")
IDENT = re.compile(r"\w+")
RANK_FIELDS = ("doc", "signature", "qualified", "name")
RANK_WEIGHTS = (1, 1.5, 2, 4)


def _stem(path):
    name = path.rsplit("/", 1)[-1]
    head, dot, _ = name.rpartition(".")
    return head if dot and head else name


@lru_cache(maxsize=4096)
def stem(word):
    """One form for the plain endings, so 'escaping' finds 'escape'."""
    for end in ("ing","ed","es","s"):
        if word.endswith(end) and len(word)-len(end)>=3 and not word.endswith("ss"):
            word = word[:-len(end)]
            break
    if len(word)>3 and word[-1]==word[-2] and word[-1] not in "ls":
        return word[:-1]
    return word[:-1] if len(word)>3 and word[-1]=="e" else word


@lru_cache(maxsize=4096)
def terms(text):
    return frozenset(stem(w.casefold()) for w in WORD.findall(CAMEL.sub(" ",text)))


def rank(db, items, query, fuzzy=False, field="all"):
    # A later body can outrank an earlier hit. Scan all candidates, one file at a time.
    with db.scan() as source:
        return ranked(source,items,query,fuzzy,field)


def ranked(source, items, query, fuzzy, field):
    if fuzzy:
        from difflib import SequenceMatcher
    needle = query.casefold()
    words = set(IDENT.findall(needle))
    if not words or len(query)>500:
        raise ValueError("use a nonempty query of at most 500 characters")
    wanted = {stem(w) for w in WORD.findall(needle) if w not in COMMON} or terms(query)
    small = {w for w in words if w in COMMON}
    hits, partial, seen = [], [], Counter()
    all_fields = field=="all"
    # PERF: RANK2 — choose fields once, then use the same normalized text and term weights;
    # tests/retrieval_perf.py.
    field_index = None if all_fields else RANK_FIELDS.index(field)
    weighted_fields = tuple(enumerate(RANK_WEIGHTS)) if all_fields else ((field_index,RANK_WEIGHTS[field_index]),)
    for r in items:
        raw_name, raw_qualified = r["name"], r["q"]
        name, qualified = raw_name.casefold(), raw_qualified.casefold()
        exact_name = needle==name or needle==qualified
        if all_fields and (exact_name or name in words and ("_" in name or len(name)>4)):
            hits.append((100 if exact_name else 90,0,r))
            continue
        doc, signature = r["doc"], r["sig"]
        if field in ("all","doc") and r["kind"] == "section":
            doc = section_text(source,r)
        if all_fields:
            text = " ".join((name,qualified,signature,doc)).casefold()
        else:
            text = (doc,signature,qualified,name)[field_index].casefold()
        if needle in text:
            score = 100 if exact_name else 85 if all_fields and needle in name else 70
        elif fuzzy and len(name)<200 and (sim:=SequenceMatcher(None,needle,name).ratio())>=0.65:
            score = int(50*sim)
        else:
            # PERF: RANK1 — a stem starts its word, so text without it holds no such term; tests/retrieval_perf.py.
            if not any(w in text for w in wanted):
                continue
            # Where each word sits, best place first: a name says more than prose.
            place = {}
            fields = (doc,signature,raw_qualified,raw_name)
            for index,weight in weighted_fields:
                place.update(dict.fromkeys(wanted&terms(fields[index]),weight))
            if field in ("all","name"):
                # dictsort and tokeniter hold the word without a boundary around it.
                place.update((w,2) for w in wanted if len(w)>3 and place.get(w,0)<2 and w in name)
                if place:
                    place.update((w,2) for w in small if w in terms(raw_name))
            if place:
                seen.update(place.keys())
                partial.append((int(60*len(place)/len(wanted)),r,place,len(terms(raw_name))))
            continue
        hits.append((score,0,r))
    # A word that few symbols contain decides more than one that many do.
    rare = {w:log(1+len(items)/n) for w,n in seen.items()}
    for score,r,place,size in partial:
        fit = sum(rare[w]*weight for w,weight in place.items())*(len(place)/len(wanted))**.5/(1+size/10)
        hits.append((score,fit*(.5 if TESTS.search(r["path"]) else 1),r))
    hits.sort(key=lambda hit: (-hit[0] if hit[0]>=70 or fuzzy else 0,-hit[1],hit[2]["path"],hit[2]["start"]))
    return [(score,r) for score,_,r in hits]


def lines(db, files, pattern, identifier=False, *, allow_empty=False):
    if (not pattern and not allow_empty) or len(pattern)>500:
        raise ValueError("invalid query")
    if not pattern:
        with db.scan() as source:
            for path, info in sorted(files.items()):
                if "hash" not in info or info["issue"]=="encoding":
                    continue
                for i,line in enumerate(source(path),1):
                    yield path,i,line
        return
    needle = pattern.casefold()
    ascii_needle = pattern.isascii()
    # In Python re.I, 'i'/'I' also matches dotless 'ı', whose casefold() is 'ı'.
    # So the casefold prefilter is exact on ASCII lines, and on non-ASCII lines without 'i'.
    safe_cf = ascii_needle and "i" not in needle
    rx = re.compile((r"(?<!\w)" if identifier else "")+re.escape(pattern)+(r"(?!\w)" if identifier else ""), re.I)
    with db.scan() as source:
        for path, info in sorted(files.items()):
            if "hash" not in info or info["issue"]=="encoding":
                continue
            for i,line in enumerate(source(path),1):
                if line.isascii():
                    if ascii_needle and needle not in line.casefold():
                        continue
                    if not identifier and ascii_needle:
                        yield path,i,line
                        continue
                elif safe_cf and needle not in line.casefold():
                    continue
                if rx.search(line):
                    yield path,i,line


def elsewhere(files, code, named, where):
    """Say what the text search covered, so nobody has to repeat it."""
    def first(names, count):
        return ", ".join(names[:count])+(f", +{len(names)-count} more" if len(names)>count else "")
    unread = sorted(p for p,v in files.items() if "hash" not in v or v["issue"]=="encoding")
    others = defaultdict(list)
    for path,i,_ in named:
        if path not in code:
            others[path].append(str(i))
    hits = first([f"{path}:{first(rows,3)}" for path,rows in others.items()],5)
    return (f"outside code{where}: "+(hits or f"no match in {len(set(files)-set(code)-set(unread))} other text files") +
            (f"; not searched (binary, too large or unreadable): {first(unread,3)}" if unread else ""))


# Imports and comments: the listed line already says everything.
PLAIN = re.compile(r"(import|from|use)\b|export\s*[{*]|#|//|/?\*\s")


def surroundings(source, name, hits, owners, room):
    """The function around each use, or a few lines of a long one, while whole pieces fit in room bytes."""
    parts, covered, shown = [], defaultdict(set), 0
    for path,i,line in hits:
        inside = [r for r in owners.get(path,()) if r["start"]<=i<=r["end"]]
        # A bare name outside any symbol is one row of a longer import.
        if i in covered[path] or PLAIN.match(line.strip()) or not inside and line.strip(" \t,")==name:
            shown += 1
            continue
        text = source(path)
        owner = min(inside,key=lambda r:r["end"]-r["start"]) if inside else {"start":i-2,"end":i+3}
        start, end = owner["start"], owner["end"]
        if end-start>40:
            start, end = max(start,i-8), min(end,i+8)
        start, end = max(1,start), min(len(text),end)
        size = sum(len(text[n-1].encode())+1 for n in range(start,end+1) if n not in covered[path])+len(path)+10
        if size>room:
            break
        room -= size
        covered[path].update(range(start,end+1))
        parts.append((path,start,end))
        shown += 1
    return parts, shown


def uses(db, files, records, row, room, limit=0, offset=0, more="", where="", spare=0):
    """Every line that names a symbol, outside its definition. Tests come last, other files are counted.
    A page has 20 lines, or 40 if that shows them all, and never more than room bytes.
    With spare bytes, a complete list of at most 12 non-import/comment uses also returns surrounding code."""
    from structure import DOCS
    name = row["name"]
    owners = {path:rows for path,rows,_ in records}
    calls = {path for path,_,edges in records if any(k=="call" and leaf(t)==name for _,k,t,_ in edges)}
    code = {p:v for p,v in files.items() if v.get("lang") and v["lang"] not in DOCS}
    word = re.compile(r"(?<!\w)"+re.escape(name)+r"(?!\w)")
    end = row.get("body",row["end"])
    with db.scan() as source:
        named = [(path,i,line) for path,info in sorted(files.items()) if "hash" in info and info["issue"]!="encoding"
                 for i,line in enumerate(source(path),1)
                 # The plain test is far cheaper than the pattern and rejects nearly every line.
                 if name in line and word.search(line) and not (path==row["path"] and row["start"]<=i<=end)]
    found = [(bool(re.search(r"(^|[/_.-])(tests?|specs?)([/_.-]|$)",path)),path,i,line)
             for path,i,line in named if path in code]
    found.sort(key=lambda hit:(hit[0],hit[1] not in calls,*hit[1:3]))
    tests = sum(hit[0] for hit in found)
    shown = [f"uses of {name}: {len(found)} lines"+(f", {tests} in tests" if tests else "")]
    if not offset:
        shown.append(elsewhere(files,code,named,where))
    page = []
    previous = ""
    size = len("\n".join(shown).encode())
    for _,path,i,line in found[offset:offset+(limit or 40)]:
        inside = [r for r in owners.get(path,()) if r["start"]<=i<=r["end"]]
        owner = min(inside,key=lambda r:r["end"]-r["start"])["q"] if inside else ""
        text = line.strip()
        entry = ["@ "+path] if path!=previous else []
        entry.append(f"{i}{' in '+owner if owner else ''}: {text if len(text)<=160 else text[:160]+'…'}")
        previous = path
        size += len("\n".join(entry).encode())+1
        if size>room and page:
            break
        page.append(entry)
    if not limit and offset+len(page)<len(found):
        del page[20:]
    shown += [line for entry in page for line in entry]
    end = offset+len(page)
    if end<len(found):
        shown.append(f"+{len(found)-end} more: bin/agent around {name}{more} --offset {end}")
    parts = []
    if spare and not offset and end==len(found) and found:
        substantive = sum(
            not PLAIN.match(line.strip()) and not (
                not any(r["start"]<=i<=r["end"] for r in owners.get(path,())) and line.strip(" \t,")==name
            )
            for _,path,i,line in found
        )
        if 0<substantive<=12:
            with db.scan() as source:
                parts, count = surroundings(source,name,[hit[1:] for hit in found],owners,spare)
            if parts:
                shown.append("code around these uses:" if count==len(found) else f"code around the first {count} uses:")
    return shown, parts


def entry_score(r):
    path = Path(r["path"])
    return (5*(r["name"] in ("main","run","start","setup","bootstrap")) +
            3*(path.stem.lower() in ("main","index","lib","app","readme","__init__")) +
            2*(r["kind"] in ("class","struct","interface","trait")) - len(path.parts))


def block(r):
    return r["path"],r["start"],r.get("body",r["end"])


def section_text(source,r):
    path,start,end = block(r)
    return "\n".join(source(path)[start-1:end])


def context(db, files, items, records, selected):
    parts = [block(r) for r in selected]
    paths = {r["path"] for r in selected}
    names = {r["name"] for r in selected}
    imports, tests, callers = [],[],[]
    for path,rows,edges in records:
        if path not in files:
            continue
        owners = None
        for owner,kind,target,i in edges:
            if kind=="import" and path in paths:
                imports.append((path,i,i))
            if kind=="call" and leaf(target) in names:
                # PERF: CTX2 — index only matched files; keep row order within each owner.
                if owners is None:
                    owners = defaultdict(list)
                    for r in rows:
                        owners[r["q"]].append(r)
                caller = next((r for r in owners.get(owner,()) if r["start"]<=i<=r["end"]),None)
                (tests if "test" in path or "test" in owner else callers).append(block(caller) if caller else (path,i,i))
    for r in items:
        if r["kind"]!="section" and "test" in r["name"] and any(name in r["name"] for name in names):
            tests.append(block(r))
    yield from parts+imports+tests+callers
    if not names or not any(r["kind"]=="section" for r in items):
        return
    with db.scan() as source:
        for r in items:
            if r["kind"]!="section":
                continue
            if any(r["path"]==s["path"] and (s["start"]<r["start"]<=s["end"] or
                   r["start"]<s["start"]<=r["end"]) for s in selected):
                yield block(r)
            else:
                # PERF: CTX2 — join once per section, regardless of selected name count.
                text = section_text(source,r)
                if any(name in text for name in names):
                    yield block(r)


def leaf(target):
    return target.replace("::",".").split(".")[-1]


def imports(records):
    modules = defaultdict(set)
    for path,_,_ in records:
        modules[_stem(path)].add(path)
    graph = defaultdict(set)
    for path,_,edges in records:
        for _,kind,target,_ in edges:
            if kind=="import":
                for word in IDENT.findall(target):
                    graph[path].update(modules.get(word,()))
        graph[path].discard(path)
    return graph


def cycles(graph):
    done, active = set(), {}
    for root in graph:
        if root in done:
            continue
        stack = [(root,iter(sorted(graph[root])))]
        active[root] = 0
        while stack:
            dest = next(stack[-1][1],None)
            if dest is None:
                node,_ = stack.pop()
                del active[node]
                done.add(node)
            elif dest in active:
                yield " -> ".join([n for n,_ in stack[active[dest]:]]+[dest])
            elif dest not in done:
                active[dest] = len(stack)
                stack.append((dest,iter(sorted(graph[dest]))))


def graph_query(op, records, items, target, depth):
    yield "heuristic resolution; missing links do not rule out impact"
    if op in ("deps","cycles","coupling"):
        graph = imports(records)
        if op=="cycles":
            yield from cycles(graph)
            return
        incoming = Counter(v for paths in graph.values() for v in paths)
        for path,paths in graph.items():
            if target and target not in path:
                continue
            if op=="coupling":
                yield f"{path} in={incoming[path]} out={len(paths)}"
            else:
                for dep in sorted(paths):
                    yield path+" -> "+dep
        return
    if op in ("dead","importance"):
        # PERF: GRAPH1 — count calls directly from the validated records; tests/retrieval_perf.py.
        counts = Counter(leaf(t) for _,_,links in records for _,k,t,_ in links if k=="call")
        for r in sorted(items,key=lambda r:-counts[r["name"]]):
            n = counts[r["name"]]
            if r["kind"] in ("def","fn","func","function") and (op=="importance" or not n):
                yield f'{n} call sites {r["q"]} {r["path"]}:{r["start"]}'
        return
    if not target and op!="imports":
        raise ValueError("provide a target")
    edge_rows = ((p,owner,k,t,i) for p,_,links in records for owner,k,t,i in links)
    if op=="imports":
        seen = set()
        previous_path = ""
        for path,owner,kind,t,i in edge_rows:
            if kind!="import" or (target and target not in path) or (path,i,owner,t) in seen:
                continue
            seen.add((path,i,owner,t))
            proof = "AST" if path.endswith((".py",".pyi")) else (
                "syntax" if path.endswith(".rs") and rust.available else "~")
            if path!=previous_path:
                yield "@ "+path
                previous_path = path
            yield f"1 {proof} :{i} {owner or '<module>'} {kind} {t}"
        return
    edges = list(edge_rows)
    stems = {}
    def stem_of(path):
        value = stems.get(path)
        if value is None:
            value = stems[path] = _stem(path)
        return value
    want_call_dst = op in ("callers","impact","related")
    want_call_src = op in ("callees","related")
    want_base_dst = op in ("implementations","hierarchy","impact")
    want_base_src = op=="hierarchy"
    want_imp = op in ("importers","impact")
    by_dst = defaultdict(list) if (want_call_dst or want_base_dst) else None
    by_src = defaultdict(list) if (want_call_src or want_base_src) else None
    by_imp = defaultdict(list) if want_imp else None
    leaf_cache = {}
    def leaf_of(name):
        value = leaf_cache.get(name)
        if value is None:
            value = leaf_cache[name] = leaf(name)
        return value
    meta = []
    for idx,(path,owner,kind,t,i) in enumerate(edges):
        owner_leaf = leaf_of(owner)
        t_leaf = leaf_of(t)
        meta.append((owner_leaf,t_leaf))
        if kind=="import":
            if want_imp:
                for word in set(IDENT.findall(t)):
                    by_imp[word].append(idx)
        elif kind=="base":
            if want_base_dst:
                by_dst[t].append(idx)
                if t_leaf!=t:
                    by_dst[t_leaf].append(idx)
            if want_base_src:
                by_src[owner].append(idx)
                if owner_leaf!=owner:
                    by_src[owner_leaf].append(idx)
        else:
            if want_call_dst:
                by_dst[t].append(idx)
                if t_leaf!=t:
                    by_dst[t_leaf].append(idx)
            if want_call_src:
                by_src[owner].append(idx)
                if owner_leaf!=owner:
                    by_src[owner_leaf].append(idx)
    frontier = {target}
    if op in ("importers","impact") and any(p==target for p,_,_ in records):
        frontier.add(stem_of(target))
    seen = set()
    previous_path = ""
    multi_step = op in ("impact","callers","callees","hierarchy","implementations")
    for step in range(1,depth+1):
        candidates = set()
        for key in frontier:
            if by_dst is not None:
                candidates.update(by_dst.get(key,()))
            if by_src is not None:
                candidates.update(by_src.get(key,()))
            if by_imp is not None:
                candidates.update(by_imp.get(key,()))
        following = set()
        for idx in sorted(candidates):
            path,owner,kind,t,i = edges[idx]
            if (path,i,owner,t) in seen:
                continue
            seen.add((path,i,owner,t))
            owner_leaf,t_leaf = meta[idx]
            proof = "AST" if path.endswith((".py",".pyi")) else (
                "syntax" if path.endswith(".rs") and rust.available else "~")
            if path!=previous_path:
                yield "@ "+path
                previous_path = path
            yield f"{step} {proof} :{i} {owner or '<module>'} {kind} {t}"
            if op in ("impact","callers","implementations"):
                if owner:
                    following.add(owner)
                if owner_leaf:
                    following.add(owner_leaf)
                if op=="impact":
                    following.add(stem_of(path))
            elif op=="callees":
                following.add(t)
                following.add(t_leaf)
            elif op=="hierarchy":
                if owner:
                    following.add(owner)
                if owner_leaf:
                    following.add(owner_leaf)
                following.add(t)
                following.add(t_leaf)
        if not multi_step:
            return
        frontier = following-frontier
        if not frontier:
            return


def history(db, files, hotspots=False):
    log = git("log","-100","--format=","--name-only","-z",db.sha or "HEAD","--",*([db.scope] if db.scope else []))
    counts = Counter(p for p in shown(log).split("\0") if p in files)
    if not hotspots:
        for path,count in counts.most_common():
            yield f"{count} touches {path}"
        return
    counts = {p:n for p,n in counts.items() if files[p].get("lang") in ("python","rust","go","ts","js")
              and files[p]["issue"]!="encoding"}
    db.prefetch(counts)
    ranked = []
    for path,count in counts.items():
        branches = sum(len(re.findall(r"\b(?:if|for|while|match|case|except|catch)\b",line))
                       for line in db.source(path))
        ranked.append((count*(branches+1),path,count,branches))
    for score,path,count,branches in sorted(ranked,reverse=True):
        yield f"~{score} {path} touches={count} branch-words={branches}"
