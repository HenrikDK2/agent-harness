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
            name = os.environ.get("OPENCODE_SESSION_ID","")
        if not name or len(name)>200:
            raise ValueError("provide --session NAME or auto in OpenCode")
        self.db = db
        self.key = digest(json.dumps([db.key,name]))
        db.db.execute("BEGIN IMMEDIATE")
        row = db.db.execute("SELECT state FROM sessions WHERE id=?", (self.key,)).fetchone()
        self.state = json.loads(row[0]) if row else {}
        current = digest(json.dumps(db.files,sort_keys=True))
        if self.state.get("version")!=current:
            self.state = dict(version=current,reads={},failed=[],edits=self.state.get("edits",[]),
                              focus=self.state.get("focus",""),next=self.state.get("next",""),facts=[],
                              calls=0,suppressed=0)

    def update(self,a,result,*,complete):
        s = self.state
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
                    raise ValueError("unknown edit path")
                s["edits"] = (s["edits"]+[a.edit])[-8:]
        elif a.op=="snapshot":
            result = "\n".join(f"{k}: {json.dumps(s[k],ensure_ascii=False)}"
                               for k in ("focus","next","facts","edits","failed"))
            result += "\nreads: "+", ".join(list(s["reads"].values())[-6:])+"\n"
            s["reads"].clear()  # Compaction may discard previously delivered bodies.
        elif a.op in ("get","range","context","pack","search","text","plan","refs"):
            s["calls"] = s.get("calls",0)+1
            label = (a.op+" "+" ".join(a.args))[:120]
            if "absent" in result.splitlines():
                s["failed"] = (s["failed"]+[label])[-6:]
            elif complete:
                # Legacy keys could represent evidence clipped by the outer frame.
                key = digest("delivered\0"+label+"\0"+result)
                if key in s["reads"] and not a.repeat:
                    result = "unchanged; --repeat to reread\n"
                    s["suppressed"] = s.get("suppressed",0)+1
                s["reads"][key] = label
                if len(s["reads"])>60:
                    del s["reads"][next(iter(s["reads"]))]
        self.db.db.execute("INSERT OR REPLACE INTO sessions VALUES (?,?)",(self.key,json.dumps(s)))
        self.db.db.commit()
        return result
