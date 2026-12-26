"""Classify recorded model steps and price them. Pure: no files, no clock."""
from datetime import datetime

# USD per 1M tokens: input, output, cache read, cache write. Prices are published
# API rates (docs/agents/providers/*.md), Anthropic writes at the 5-minute rate.
# A context above the limit moves the whole request to the second row.
RATES = (
    ("gpt-6.3-astra",272_000,(8.0,40.0,.40,10.0),(16.0,60.0,.80,20.0)),
    ("gpt-6.2-sol",272_000,(2.0,10.0,.10,2.5),(4.0,15.0,.20,5.0)),
    ("gpt-6.1-terra",272_000,(1.0,5.0,.05,1.25),(2.0,7.5,.10,2.5)),
    ("gpt-6-luna",272_000,(.10,.50,.01,.125),(.20,.75,.02,.25)),
    ("opus",None,(4.0,20.0,.20,5.0),None),
    ("sonnet",None,(2.0,10.0,.10,2.5),None),
    ("haiku",100_000,(.10,.50,.01,.125),(.50,2.50,.05,.625)),
    # No write rate is listed for Google, so requests that report writes stay partly unpriced.
    ("gemini-4-neon",None,(3.0,15.0,.15,None),None),
    ("gemini-helium",None,(1.50,7.50,.075,None),None),
    ("gemini-3.8-flash",None,(.75,3.75,.075,None),None),
    ("gemini-3.5-flash-lite",None,(.30,2.50,.03,None),None),
)
CLAUDE = ("opus","sonnet","haiku","fable")
PLANS = ("claude-agent/","google-ai-plan/")

# Keep these and classify() in step with .opencode/compact/logic.ts; both run
# .opencode/compact/steps.fixture.json.
SPIKE_TOKENS = 20_000
STORM_STEPS = 3
IDLE_SECONDS = 30*60
IDLE_SECONDS_ANTHROPIC = 5*60
CLASSES = ("cold","reset","idle","warm","unknown")


def rates(model,context,ttl=None):
    """None when a step has no API price: unknown model or a subscription provider.
    ttl is the step's configured cache lifetime; Claude writes for an hour cost twice the input rate."""
    name = model.lower() if isinstance(model,str) else ""
    if name.startswith(PLANS):
        return None
    for key,limit,normal,above in RATES:
        if key in name:
            row = above if limit and context>limit else normal
            return (*row[:3],2*row[0]) if key in CLAUDE and number(ttl) and ttl>=3600 else row
    return None


def cost(rate,fresh,output,read,write):
    """USD for one step, without writes when their rate is unlisted."""
    return (fresh*rate[0]+output*rate[1]+read*rate[2]+write*(rate[3] or 0))/1_000_000


def number(value):
    return value if type(value) is int and value>=0 else None


def seconds(row):
    try:
        return datetime.fromisoformat(str(row.get("ts")).replace("Z","+00:00")).timestamp()
    except ValueError:
        return None


def counters(row):
    """Uncached input, cache reads and cache writes; None if any is missing."""
    values = tuple(number(row.get(k)) for k in ("input","cacheRead","cacheWrite"))
    return None if None in values or not sum(values) else values


def lifetime(row):
    """Seconds a cache entry lasts: as configured and recorded, else the provider's default."""
    if number(row.get("cacheTtl")):
        return row["cacheTtl"]
    model = row.get("model")
    name = model.lower() if isinstance(model,str) else ""
    return IDLE_SECONDS_ANTHROPIC if ("claude" in name or any(k in name for k in CLAUDE)) else IDLE_SECONDS


def classify(previous,row):
    """Why a step could or could not reuse the session's cache.

    warm is the only class that should have hit. A restart is still warm: the
    provider keeps the cache, so a miss there means that the prefix changed.
    """
    if counters(row) is None:
        return "unknown"
    if previous is None:
        return "cold"
    if row.get("afterCompaction") is True or previous.get("compacted") is True or previous.get("model")!=row.get("model"):
        return "reset"
    then,now = seconds(previous),seconds(row)
    # Step ends are recorded, so a gap includes this step's own run time.
    if then is not None and now is not None and now-then>=lifetime(row):
        return "idle"
    return "warm"


def spike(kind,row):
    """A warm step that sent a large part of its context again at full price."""
    values = counters(row)
    if kind!="warm" or values is None:
        return False
    fresh,read,write = values
    return fresh+write>=SPIKE_TOKENS and read*2<fresh+read+write


def walk(rows):
    """Yield (row, class, streak) for one session. A step without counters neither
    extends nor ends a streak."""
    previous,streak = None,0
    for row in rows:
        kind = classify(previous,row)
        if kind!="unknown":
            streak = streak+1 if spike(kind,row) else 0
            previous = row
        yield row,kind,streak
