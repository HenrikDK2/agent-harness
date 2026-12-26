"""Report local step, review and route telemetry. Costs are API-rate estimates."""
from collections import defaultdict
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
    loads = json.loads
    with open(path, "r", encoding="utf-8", errors="replace") as f:
        for line in f:
            if line == "\n":
                continue
            s = line.strip()
            if not s:
                continue
            try:
                obj = loads(s)
                if type(obj) is dict:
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


def _extract_row(r):
    # PERF: MET1 — single-pass row extraction and shared compaction index; tests/storms.py.
    rget = r.get
    raw_inp = rget("input")
    if raw_inp is None:
        inp, e1 = 0, False
    elif type(raw_inp) is int and 0 <= raw_inp <= MAX_INT:
        inp, e1 = raw_inp, False
    else:
        inp, e1 = 0, True

    raw_cr = rget("cacheRead")
    if raw_cr is None:
        cr, e2 = 0, False
    elif type(raw_cr) is int and 0 <= raw_cr <= MAX_INT:
        cr, e2 = raw_cr, False
    else:
        cr, e2 = 0, True

    raw_cw = rget("cacheWrite")
    if raw_cw is None:
        cw, e3 = 0, False
    elif type(raw_cw) is int and 0 <= raw_cw <= MAX_INT:
        cw, e3 = raw_cw, False
    else:
        cw, e3 = 0, True

    incomplete = e1 or e2 or e3 or raw_inp is None or raw_cr is None or raw_cw is None

    raw_mc = rget("maskedChars")
    if raw_mc is None:
        mc, e4 = 0, False
    elif type(raw_mc) is int and 0 <= raw_mc <= MAX_INT:
        mc, e4 = raw_mc, False
    else:
        mc, e4 = 0, True

    raw_out = rget("output")
    if raw_out is None:
        out, e5 = 0, False
    elif type(raw_out) is int and 0 <= raw_out <= MAX_INT:
        out, e5 = raw_out, False
    else:
        out, e5 = 0, True

    tot_in = inp + cr + cw
    raw_ctx = rget("context")
    if raw_ctx is None:
        ctx, e6 = tot_in, False
    elif type(raw_ctx) is int and 0 <= raw_ctx <= MAX_INT:
        ctx, e6 = (raw_ctx if raw_ctx > tot_in else tot_in), False
    else:
        ctx, e6 = tot_in, True

    bad_fields = int(e1) + int(e2) + int(e3) + int(e4) + int(e5) + int(e6)
    unk_out = 1 if (raw_out is None or e5) else 0
    add_out = 0 if unk_out else out

    comp_val = rget("compacted")
    if comp_val is True:
        comp = 1
    else:
        comp = 0
        if comp_val not in (None, False):
            bad_fields += 1

    stuck_val = rget("stuck")
    if stuck_val is True:
        stuck = 1
    else:
        stuck = 0
        if stuck_val not in (None, False):
            bad_fields += 1

    rate = usage.rates(rget("model"), ctx, rget("cacheTtl"))
    if rate is None:
        row_cost = 0.0
        unpriced = True
    else:
        unpriced = bool(cw and rate[3] is None)
        row_cost = (inp * rate[0] + out * rate[1] + cr * rate[2] + cw * (rate[3] or 0)) / 1_000_000
    return (inp, add_out, unk_out, cr, cw, mc, ctx, comp, stuck, bad_fields, incomplete, row_cost, unpriced)


def _apply_extracted(b, vals):
    inp, add_out, unk_out, cr, cw, mc, ctx, comp, stuck, bad_fields, incomplete, row_cost, unpriced = vals
    if incomplete:
        b["incomplete"] = True
    b["bad_fields"] += bad_fields
    b["steps"] += 1
    b["inp"] += inp
    b["cr"] += cr
    b["cw"] += cw
    b["unk_out"] += unk_out
    b["out"] += add_out
    b["mc"] += mc
    b["comp"] += comp
    b["stuck"] += stuck
    if ctx > b["max_ctx"]:
        b["max_ctx"] = ctx
    if unpriced:
        b["has_unpriced"] = True
    b["cost"] += row_cost


def add_row(b, r):
    _apply_extracted(b, _extract_row(r))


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
    """PERF: MET1 — group steps in recorded order with a shared compaction index; tests/storms.py."""
    source = compaction_ends(compactions) if ended is None else ended
    waiting_by = {name: sorted(times) for name, times in source.items() if times}
    cursors = {name: 0 for name in waiting_by}
    sessions = defaultdict(list)
    for row in step_rows:
        name = as_label(row.get("sessionID"))
        waiting = waiting_by.get(name)
        if waiting is not None:
            idx = cursors[name]
            n = len(waiting)
            if idx < n:
                now = usage.seconds(row)
                if now is not None and waiting[idx] <= now:
                    while idx < n and waiting[idx] <= now:
                        idx += 1
                    cursors[name] = idx
                    row = dict(row, afterCompaction=True)
        sessions[name].append(row)
    return sessions


def longest_storm(steps):
    """Longest run of warm spikes: length, first and last row."""
    best = (0, None, None)
    start = None
    for row, kind, streak in steps:
        if streak == 1 and kind == "warm":
            start = row
        if streak > best[0]:
            best = (streak, start, row)
    return best


def summarize(rows):
    total = new_bucket()
    classes = {}
    best_len = 0
    best_first = None
    best_last = None
    start = None
    spikes = 0
    prev_run = None
    restarts = 0
    for row, kind, streak in usage.walk(rows):
        vals = _extract_row(row)
        _apply_extracted(total, vals)
        bucket = classes.get(kind)
        if bucket is None:
            bucket = classes[kind] = new_bucket()
        _apply_extracted(bucket, vals)
        if kind == "warm" and streak > 0:
            spikes += 1
            if streak == 1:
                start = row
            if streak > best_len:
                best_len = streak
                best_first = start
                best_last = row
        run = row.get("run")
        if isinstance(run, str):
            if prev_run is not None and run != prev_run:
                restarts += 1
            prev_run = run
    return {
        "total": total, "classes": classes, "storm": best_len,
        "spikes": spikes,
        "span": (best_first.get("ts"), best_last.get("ts")) if best_len else (None, None),
        "restarts": restarts,
    }


def print_sessions(sessions, *, summaries=None):
    items = summaries.items() if summaries is not None else ((name, summarize(rows)) for name, rows in sessions.items())
    found = sorted(items, key=lambda item: (-item[1]["total"]["cost"], item[0]))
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
            vals = _extract_row(r)
            _apply_extracted(tot, vals)
            _apply_extracted(by_branch[as_label(r.get("branch"))], vals)
            _apply_extracted(by_model[as_label(r.get("model"))], vals)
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
        summaries = None
        if detail:
            summaries = {name: summarize(rows) for name, rows in sessions.items()}
            for name in sorted(summaries):
                if name == "unknown":
                    continue
                s = summaries[name]
                if s["storm"] >= usage.STORM_STEPS:
                    alerts.append(f"write_storm={s['storm']} warm steps in a row resent their context in {name} "
                                  f"({s['span'][0]}..{s['span'][1]}; bin/agent branch metrics --sessions)")
        else:
            for name, rows in sorted(sessions.items()):
                if name == "unknown":
                    continue
                length, first, last = longest_storm(usage.walk(rows))
                if length >= usage.STORM_STEPS:
                    alerts.append(f"write_storm={length} warm steps in a row resent their context in {name} "
                                  f"({first.get('ts')}..{last.get('ts')}; bin/agent branch metrics --sessions)")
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
            print_sessions(sessions, summaries=summaries)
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
    try:
        with os.scandir(branches_dir) as it:
            branch_files = sorted(
                entry.path for entry in it
                if entry.name.endswith(".json") and not entry.name.startswith(".") and entry.is_file()
            )
    except OSError:
        branch_files = []
    for fp in branch_files:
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
