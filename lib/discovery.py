"""Rank only the optional names supplied for this host request."""
from collections import Counter
from math import log
import re


def search(names: list[str], query: str, regex: bool) -> list[str]:
    pattern = r"[\w.^$-]{1,80}" if regex else r"[\w.^$\s-]{1,80}"
    if not query.strip() or not re.fullmatch(pattern,query):
        raise ValueError("use words, underscore-separated terms or a bounded name pattern")
    if regex:
        return sorted(n for n in names if re.search(query,n,re.I))
    docs = {n:Counter(n.lower().split("_")) for n in names if n}
    if not docs:
        return []
    terms = set(re.findall("[a-z0-9]+",query.lower()))
    size = len(docs)
    mean = sum(d.total() for d in docs.values())/size
    scores: dict[str,float] = {}
    for term in sorted(terms):
        df = sum(term in d for d in docs.values())
        weight = log(1+(size-df+.5)/(df+.5))
        for name,d in docs.items():
            if d[term]:
                scores[name] = scores.get(name,0.)+weight*d[term]*2.2/(d[term]+1.2*(.25+.75*d.total()/mean))
    if scores:
        return sorted(scores,key=lambda n:(-scores[n],n))
    from difflib import get_close_matches
    vocabulary = sorted({token for d in docs.values() for token in d})
    return ["suggestion: "+name for name in sorted(docs)
            if any(t in docs[name] for word in terms for t in get_close_matches(word,vocabulary,1,.8))]
