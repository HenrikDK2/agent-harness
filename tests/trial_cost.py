#!/usr/bin/env python3
"""What agent runs cost, from Claude Code transcripts (JSONL). Totals only, never text.

python3 tests/trial_cost.py AGENT.jsonl...

One JSON row per file: steps, tokens and dollars at the API rates in
bin/retrieval/usage.py. A plan login pays none of these prices, so they only compare arms.
"tools" prices what the run added after its first request: it leaves out the
prefix that the test host sends whatever the harness does.
"""
import json
from pathlib import Path
import sys

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"bin/retrieval"))
import usage


def measure(lines):
    """A message is logged once per content block with the same usage, so count it once."""
    steps = {}
    model = None
    for line in lines:
        row = json.loads(line)
        message = row.get("message") or {}
        spent = message.get("usage")
        if row.get("type")!="assistant" or not spent or message.get("model")=="<synthetic>":
            continue
        model = message.get("model") or model
        old = steps.get(message["id"],{})
        steps[message["id"]] = {key:max(old.get(key,0),spent.get(key) or 0) for key in (
            "input_tokens","cache_read_input_tokens","cache_creation_input_tokens","output_tokens")}
    total = dict(model=model,steps=len(steps),input=0,read=0,write=0,output=0,context=0,cost=0.0,tools=0.0)
    base = None
    for spent in steps.values():
        fresh,read,write,out = spent.values()
        context = fresh+read+write
        rate = usage.rates(model,context)
        if rate is None:
            raise ValueError(f"no price for {model}")
        for key,value in (("input",fresh),("read",read),("write",write),("output",out)):
            total[key] += value
        total["context"] = max(total["context"],context)
        total["cost"] += usage.cost(rate,fresh,out,read,write)
        # Leave out the first request's prefix, sent and then reread by every later step.
        extra = 0 if base is None else max(0,context-base)
        added = min(extra,fresh+write)
        total["tools"] += usage.cost(rate,0,out,extra-added,added)
        base = context if base is None else base
    return total


if __name__ == "__main__":
    for name in sys.argv[1:]:
        with open(name,encoding="utf-8") as file:
            row = measure(file)
        print(json.dumps({"file":Path(name).stem,**{k:round(v,6) if type(v) is float else v for k,v in row.items()}}))
