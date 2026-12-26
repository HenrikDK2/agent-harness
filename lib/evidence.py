"""Validate locally exported source locations against a pinned manifest."""
from collections.abc import Mapping, Sequence
import json


def locations(raw: bytes, sha: str, sources: Mapping[str,str], lines: Mapping[str,Sequence[str]],
              kind: str) -> list[tuple[str,int,str,int,int,str]]:
    data: object = json.loads(raw)
    if not isinstance(data,dict) or not sha or data.get("sha")!=sha or data.get("kind")!=kind:
        raise ValueError("missing or stale evidence; pin --sha")
    hashes = data.get("hashes")
    rows = data.get("rows")
    if not isinstance(hashes,dict) or not isinstance(rows,list) or not rows:
        raise ValueError("missing hashes or observations")
    if any(not isinstance(h,str) or sources.get(p)!=h for p,h in hashes.items()):
        raise ValueError("stale evidence hashes")
    result: list[tuple[str,int,str,int,int,str]] = []
    for row in rows:
        if not isinstance(row,list) or len(row)!=(6 if kind=="typescript" else 5):
            raise ValueError("expected [definition,line,use,line,count] plus compiler name for TypeScript")
        path,start,use,line,count = row[:5]
        name = row[5] if kind=="typescript" else ""
        if not isinstance(name,str) or kind=="typescript" and not name:
            raise ValueError("missing compiler name")
        for file,num in ((path,start),(use,line)):
            if (not isinstance(file,str) or file not in hashes or type(num)!=int
                    or file not in lines or not 1<=num<=len(lines[file])):
                raise ValueError("invalid observation location")
        if type(count)!=int or count<0:
            raise ValueError("invalid count")
        result.append((path,start,use,line,count,name))
    return result
