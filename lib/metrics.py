"""Report local step, review and route telemetry. Costs are API-rate estimates."""
from collections import defaultdict
import glob
import json
import os
import sys
import usage

SESSIONS = 20
MAX_INT = 10**18


def as_int(val):
    if val is None:
        return 0, False
    if type(val) is int and 0 <= val <= MAX_INT:
        return val, False
    return 0, True


def load_jsonl(path):
    if not os.path.isfile(path):
        return [], 0
    rows = []
    skipped = 0
    with open(path, "r", encoding="utf-8", errors="replace") as f:
        for line in f:
            line = line.strip()
            if not line:
                continue
            try:
                obj = json.loads(line)
                if isinstance(obj, dict):
                    rows.append(obj)
                else:
                    skipped += 1
            except (json.JSONDecodeError, ValueError, RecursionError):
                skipped += 1
    return rows, skipped


def new_bucket():
    return {
        "steps": 0, "inp": 0, "out": 0, "unk_out": 0,
        "cr": 0, "cw": 0, "mc": 0, "comp": 0, "stuck": 0,
        "max_ctx": 0, "cost": 0.0, "has_unpriced": False, "bad_fields": 0,
        "incomplete": False,
    }


def as_label(val, default="unknown"):
    if isinstance(val, str):
        s = val.strip()
        if s:
            return s
    return default


def add_row(b, r):
    inp, e1 = as_int(r.get("input"))
    cr, e2 = as_int(r.get("cacheRead"))
    cw, e3 = as_int(r.get("cacheWrite"))
    if e1 or e2 or e3 or any(r.get(k) is None for k in ("input", "cacheRead", "cacheWrite")):
        b["incomplete"] = True
    mc, e4 = as_int(r.get("maskedChars"))
    raw_out = r.get("output")
    out, e5 = (0, False) if raw_out is None else as_int(raw_out)
    ctx_raw = r.get("context")
    ctx, e6 = (inp + cr + cw, False) if ctx_raw is None else as_int(ctx_raw)
    ctx = max(ctx, inp + cr + cw)
    b["bad_fields"] += int(e1) + int(e2) + int(e3) + int(e4) + int(e5) + int(e6)
    b["steps"] += 1
    b["inp"] += inp
    b["cr"] += cr
    b["cw"] += cw
    if raw_out is None or e5:
        b["unk_out"] += 1
    else:
        b["out"] += out
    b["mc"] += mc
    if r.get("compacted") is True:
        b["comp"] += 1
    elif r.get("compacted") not in (None, False):
        b["bad_fields"] += 1
    if r.get("stuck") is True:
        b["stuck"] += 1
    elif r.get("stuck") not in (None, False):
        b["bad_fields"] += 1
    if ctx > b["max_ctx"]:
        b["max_ctx"] = ctx
    rate = usage.rates(r.get("model"), ctx, r.get("cacheTtl"))
    if rate is None:
        b["has_unpriced"] = True
    else:
        if cw and rate[3] is None:
            b["has_unpriced"] = True
        b["cost"] += usage.cost(rate, inp, out, cr, cw)


def hit_pct(b):
    tot = b["inp"] + b["cr"] + b["cw"]
    return b["cr"] * 100.0 / tot if tot and not b["incomplete"] else None


def fmt_hit(b):
    pct = hit_pct(b)
    return "n/a" if pct is None else f"{pct:.1f}%"


def group_input(b):
    return f"inp={b['inp']}\tcache_read={b['cr']}\tcache_write={b['cw']}\thit={fmt_hit(b)}"


def fmt_cost(b):
    if b["has_unpriced"] and b["cost"] == 0.0:
        return "n/a"
    return f"${b['cost']:.4f}{'+' if b['has_unpriced'] else ''}"


def compaction_ends(compactions):
    """Map session ID to recorded session.compaction.ended timestamps in seconds."""
    ended = defaultdict(list)
    for row in compactions:
        if row.get("event") == "session.compaction.ended" and (at := usage.seconds(row)) is not None:
            ended[as_label(row.get("sessionID"))].append(at)
    return ended


def by_session(step_rows, compactions, *, ended=None):
    """Group steps in recorded order, marking the first step after each finished compaction."""
    source = compaction_ends(compactions) if ended is None else ended
    waiting_by = {name: list(times) for name, times in source.items()}
    sessions = defaultdict(list)
    for row in step_rows:
        name = as_label(row.get("sessionID"))
        now = usage.seconds(row)
        waiting = waiting_by.get(name)
        if waiting and now is not None and min(waiting) <= now:
            waiting_by[name] = [at for at in waiting if at > now]
            row = dict(row, afterCompaction=True)
        sessions[name].append(row)
    return sessions


def longest_storm(steps):
    """Longest run of warm spikes: length, first and last row."""
    best = (0, None, None)
    start = None
    for row, kind, streak in steps:
        if streak == 1 and usage.spike(kind, row):
            start = row
        if streak > best[0]:
            best = (streak, start, row)
    return best


def summarize(rows):
    steps = list(usage.walk(rows))
    total = new_bucket()
    classes = {}
    for row, kind, _ in steps:
        add_row(total, row)
        add_row(classes.setdefault(kind, new_bucket()), row)
    length, first, last = longest_storm(steps)
    runs = [r.get("run") for r in rows if isinstance(r.get("run"), str)]
    return {
        "total": total, "classes": classes, "storm": length,
        "spikes": sum(usage.spike(kind, row) for row, kind, _ in steps),
        "span": (first.get("ts"), last.get("ts")) if length else (None, None),
        "restarts": sum(a != b for a, b in zip(runs, runs[1:])),
    }


def print_sessions(sessions):
    found = sorted(((name, summarize(rows)) for name, rows in sessions.items()),
                   key=lambda item: (-item[1]["total"]["cost"], item[0]))
    print(f"by_session: ({len(found)}, highest api_est first; only warm steps should have hit; billing=unverified)")
    for name, s in found[:SESSIONS]:
        total = s["total"]
        print(f"  {name}\tsteps={total['steps']}\thit={fmt_hit(total)}\tmax_ctx={total['max_ctx']}\t"
              f"restarts={s['restarts']}\tapi_est={fmt_cost(total)}")
        for kind in usage.CLASSES:
            if kind in s["classes"]:
                b = s["classes"][kind]
                print(f"    {kind}\tsteps={b['steps']}\t{group_input(b)}\tapi_est={fmt_cost(b)}")
        if s["spikes"]:
            print(f"    spikes={s['spikes']}\tlongest_storm={s['storm']}\t{s['span'][0]}..{s['span'][1]}")
    if len(found) > SESSIONS:
        print(f"  ... {len(found) - SESSIONS} more sessions")


def main():
    argv = sys.argv[1:]
    detail = argv[-1:] == ["--sessions"]
    by_tool = argv[-1:] == ["--tools"]
    metrics_dir, branches_dir = argv[:2]
    steps_path, rounds_path, routes_path = (os.path.join(metrics_dir, n) for n in ("steps.jsonl", "rounds.jsonl", "routes.jsonl"))
    step_rows, step_skip = load_jsonl(steps_path)
    round_rows, round_skip = load_jsonl(rounds_path)
    route_rows, route_skip = load_jsonl(routes_path)
    skipped_total = step_skip + round_skip + route_skip

    alerts = []
    if skipped_total > 0:
        alerts.append(f"skipped_lines={skipped_total} (steps={step_skip} rounds={round_skip} routes={route_skip})")

    bad_route_flags = 0

    if step_rows:
        tot = new_bucket()
        by_branch = defaultdict(new_bucket)
        by_model = defaultdict(new_bucket)
        for r in step_rows:
            add_row(tot, r)
            add_row(by_branch[as_label(r.get("branch"))], r)
            add_row(by_model[as_label(r.get("model"))], r)
        print(
            f"steps={tot['steps']} input={tot['inp']} cache_read={tot['cr']} "
            f"({fmt_hit(tot)} hit) cache_write={tot['cw']} output={tot['out']} "
            f"unknown_output={tot['unk_out']} masked_kb={tot['mc']/1024.0:.1f} "
            f"compactions={tot['comp']} stuck={tot['stuck']} api_est={fmt_cost(tot)} billing=unverified"
        )
        if tot["bad_fields"] > 0:
            alerts.append(f"bad_fields={tot['bad_fields']} (non-numeric/non-bool telemetry values)")
        pct = hit_pct(tot)
        if tot["steps"] >= 5 and pct is not None and pct < 80.0:
            alerts.append(f"cache_hit={fmt_hit(tot)} (<80% target)")
        # A good average hides a storm, so look at each session on its own.
        compactions = load_jsonl(os.path.join(metrics_dir, "compactions.jsonl"))[0]
        compacted_ends = compaction_ends(compactions)
        sessions = by_session(step_rows, compactions, ended=compacted_ends)
        for name, rows in sorted(sessions.items()):
            if name == "unknown":
                continue
            s = summarize(rows)
            if s["storm"] >= usage.STORM_STEPS:
                alerts.append(f"write_storm={s['storm']} warm steps in a row resent their context in {name} "
                              f"({s['span'][0]}..{s['span'][1]}; bin/agent branch metrics --sessions)")
        if tot["comp"] > 0:
            alerts.append(f"compactions={tot['comp']} (consider splitting large groups earlier)")
        if tot["stuck"] > 0:
            alerts.append(f"stuck={tot['stuck']} (loop guard triggered)")
        for model, b in sorted(by_model.items()):
            if "haiku" in model.lower() and b["max_ctx"] >= 90_000:
                alerts.append(f"haiku_context={b['max_ctx']} on {model} (>=90k cliff guard)")

        print("by_branch:")
        for name, b in sorted(by_branch.items()):
            print(
                f"  {name}\tsteps={b['steps']}\t{group_input(b)}\t"
                f"max_ctx={b['max_ctx']}\tcomp={b['comp']}\tstuck={b['stuck']}\tapi_est={fmt_cost(b)}"
            )
        print("by_model:")
        for name, b in sorted(by_model.items()):
            print(
                f"  {name}\tsteps={b['steps']}\t{group_input(b)}\t"
                f"max_ctx={b['max_ctx']}\tapi_est={fmt_cost(b)}"
            )
        if detail:
            print_sessions(sessions)
        if by_tool:
            from tooluse import report
            report(metrics_dir, sessions, ended=compacted_ends)
    else:
        print(f"steps=0 hit=n/a (no {steps_path} yet)")

    if round_rows:
        acc = sum(1 for r in round_rows if r.get("verdict") == "ACCEPT")
        rej = sum(1 for r in round_rows if r.get("verdict") == "REJECT")
        esc = sum(1 for r in round_rows if r.get("verdict") == "ESCALATE")
        tot_r = acc + rej + esc
        rate = (acc * 100.0 / (acc + rej)) if (acc + rej) > 0 else 0.0
        rpa = f" rounds_per_accept={tot_r / acc:.2f}" if acc > 0 else ""
        print(f"reviews={tot_r} accept={acc} reject={rej} escalate={esc} accept_rate={rate:.1f}%{rpa}")
        if (acc + rej) >= 2 and rate < 75.0:
            alerts.append(f"accept_rate={rate:.1f}% (<75% target)")
    else:
        print(f"reviews=0 (no {rounds_path} yet)")

    item_counts = []
    if os.path.isdir(branches_dir):
        for fp in sorted(glob.glob(os.path.join(branches_dir, "*.json"))):
            try:
                with open(fp, "r", encoding="utf-8") as fh:
                    d = json.load(fh)
            except Exception:
                continue
            if not isinstance(d, dict):
                continue
            it = d.get("items")
            if type(it) is int and 0 < it <= MAX_INT:
                item_counts.append(it)
    if item_counts:
        avg_items = sum(item_counts) / len(item_counts)
        solo = sum(1 for it in item_counts if it < 5)
        print(f"batches={len(item_counts)} avg_items={avg_items:.1f} solo_branches={solo}")
        if solo > 0:
            alerts.append(f"solo_branches={solo} (<5 items)")
        if avg_items < 5.0:
            alerts.append(f"avg_items={avg_items:.1f} (<5.0 target)")

    if route_rows:
        counts = defaultdict(int)
        blocked = 0
        for r in route_rows:
            blk = r.get("blocked")
            if blk is True:
                blocked += 1
            elif blk not in (None, False):
                bad_route_flags += 1
            role_lbl = as_label(r.get("role"), "?")
            raw_band = r.get("band")
            band_lbl = str(raw_band) if type(raw_band) is int and 1<=raw_band<=6 else "?"
            key = f"{role_lbl}:b{band_lbl}"
            counts[key] += 1
        summary = " ".join(f"{k}={v}" for k, v in sorted(counts.items()))
        print(f"routes={len(route_rows)} blocked={blocked} {summary}".rstrip())
        if bad_route_flags > 0:
            alerts.append(f"bad_route_fields={bad_route_flags} (non-bool blocked values)")
        if blocked > 0:
            alerts.append(f"blocked_routes={blocked} (provider exhausted or invalid band)")

    if alerts:
        for a in alerts:
            print(f"alert: {a}")
