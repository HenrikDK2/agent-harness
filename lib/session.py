"""Opt-in local reading ledger, keyed by corpus and session."""
from collections import defaultdict
import json
import os
from pathlib import Path
from store import digest


def audit(db):
    seen = defaultdict(set)
    for path,info in db.files.items():
        if not (Path(path).name in ("AGENTS.md","CLAUDE.md","GEMINI.md") or "docs/agents/" in path):
            continue
        if "hash" not in info or info["issue"]=="encoding":
            yield "skipped "+path
            continue
        lines = db.source(path)
        words = sum(len(line.split()) for line in lines)
        if words>=340:
            yield f"{words} words {path}"
        for line in lines:
            if len(line.strip())>=50:
                seen[line.strip()].add(path)
    for line,paths in seen.items():
        if len(paths)>1:
            yield f"duplicate {line[:64]}: "+", ".join(sorted(paths))


class Session:
    def __init__(self,db,name):
        if name=="auto":
            name = os.environ.get("OPENCODE_SESSION_ID") or os.environ.get("T3CODE_THREAD_ID","")
        if not name or len(name)>200:
            raise ValueError("provide --session NAME or auto in OpenCode or T3 Code")
        self.db = db
        self.key = digest(json.dumps([db.key,name]))
        self.current = digest(json.dumps(db.files,sort_keys=True))
        self.state = None

    @staticmethod
    def _str_list(value):
        return [x for x in value if isinstance(x,str)] if isinstance(value,list) else []

    def _load(self):
        row = self.db.db.execute("SELECT state FROM sessions WHERE id=?", (self.key,)).fetchone()
        try:
            state = json.loads(row[0]) if row else {}
            if not isinstance(state,dict):
                state = {}
        except (ValueError,TypeError):
            state = {}
        edits = self._str_list(state.get("edits"))
        focus = state["focus"] if isinstance(state.get("focus"),str) else ""
        nxt = state["next"] if isinstance(state.get("next"),str) else ""
        same = state.get("version")==self.current
        raw_reads = state.get("reads")
        reads = {}
        if isinstance(raw_reads,dict):
            for key,entry in raw_reads.items():
                if isinstance(entry,str) and same:
                    reads[key] = {"label": entry,"corpus": self.current}
                elif isinstance(entry,dict) and isinstance(entry.get("label"),str):
                    hashes = entry.get("files")
                    if same or isinstance(hashes,dict) and hashes and all(
                            isinstance(h,str) and h==self.db.files.get(p,{}).get("hash") for p,h in hashes.items()):
                        reads[key] = entry
        calls = state.get("calls")
        suppressed = state.get("suppressed")
        return dict(version=self.current,reads=reads,failed=self._str_list(state.get("failed")) if same else [],
                    edits=edits,focus=focus,next=nxt,facts=self._str_list(state.get("facts")) if same else [],
                    calls=calls if type(calls) is int and calls>=0 else 0,
                    suppressed=suppressed if type(suppressed) is int and suppressed>=0 else 0)

    def update(self,a,result,*,complete):
        self.db.db.execute("BEGIN IMMEDIATE")
        try:
            s = self.state = self._load()
            if a.op=="stats":
                result = (f'query calls={s.get("calls",0)} suppressed={s.get("suppressed",0)} '
                          f'recent misses={len(s["failed"])} cached reads={len(s["reads"])}\n')
            elif a.op=="note":
                if not (a.focus or a.fact or a.next or a.edit):
                    raise ValueError("note --focus/--fact/--next/--edit VALUE")
                for name in ("focus","next"):
                    if getattr(a,name):
                        s[name] = getattr(a,name)[:240]
                if a.fact:
                    s["facts"] = list(dict.fromkeys(s["facts"]+[a.fact[:240]]))[-5:]
                if a.edit:
                    if a.edit not in self.db.files:
                        raise ValueError(f"unknown edit path: {a.edit}")
                    s["edits"] = (s["edits"]+[a.edit])[-8:]
            elif a.op=="snapshot":
                result = "\n".join(f"{k}: {json.dumps(s[k],ensure_ascii=False)}"
                                   for k in ("focus","next","facts","edits","failed"))
                result += "\nreads: "+", ".join(entry["label"] for entry in list(s["reads"].values())[-6:])+"\n"
                s["reads"].clear()  # Compaction may discard previously delivered bodies.
            elif a.op in ("get","range","context","pack","search","text","plan","refs"):
                s["calls"] = s.get("calls",0)+1
                label = (a.op+" "+" ".join(a.args))[:120]
                lines = result.splitlines()
                if lines==["absent"] or (a.op=="refs" and len(lines)==2 and lines[1]=="absent"):
                    s["failed"] = (s["failed"]+[label])[-6:]
                elif complete:
                    # Legacy keys could represent evidence clipped by the outer frame.
                    key = digest("delivered\0"+label+"\0"+result)
                    if key in s["reads"] and not a.repeat:
                        result = "unchanged; --repeat to reread\n"
                        s["suppressed"] = s.get("suppressed",0)+1
                    hashes = {}
                    if a.op in ("get","range"):
                        for line in lines:
                            if line.startswith("@ "):
                                path,sep,number = line[2:].rpartition(":")
                                if sep and number.isdecimal() and (h := self.db.files.get(path,{}).get("hash")):
                                    hashes[path] = h
                    s["reads"][key] = dict(label=label,files=hashes) if hashes else dict(label=label,corpus=self.current)
                    if len(s["reads"])>60:
                        del s["reads"][next(iter(s["reads"]))]
            self.db.db.execute("INSERT OR REPLACE INTO sessions VALUES (?,?)",(self.key,json.dumps(s)))
            self.db.db.commit()
            return result
        except BaseException:
            self.db.db.rollback()
            raise
