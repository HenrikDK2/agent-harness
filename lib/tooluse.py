"""Where tool output and idle time cost money, from local records. Prints totals only.

No path, argument or file text is printed. Tokens are estimated as bytes/4 and prices
are API rates, so treat every dollar figure as an estimate.
"""
from bisect import bisect_left
from collections import Counter, defaultdict
import glob
import json
import os
import re
import statistics
import usage

READ = re.compile(r"Read file (.+), lines (\d+)-(\d+)\n")
CEILINGS = (150_000,200_000,250_000,300_000,400_000)
# Assumed when no session recorded a compaction: what remains, beside the summary's text.
KEPT = 17_000
SUMMARY = 2_000
ROWS = 20
WORD = r""""(?:[^"\\]|\\.)*"|'[^']*'|\$\([^()]*\)|[^\s;&|"'$]|\$"""
# What a command does first says nothing about what it is for: entering a folder, setting variables.
LEAD = re.compile(rf"""\s*(?:cd(?:\s+(?:{WORD})+)?[ \t]*(?:&&|;|\n)|(?:export\s+)?[A-Za-z_]\w*=(?:{WORD})*(?:\s*(?:&&|;)|(?=\s)))""")


def label(row):
    """The tool, and for shell the program, never its arguments."""
    tool = row.get("tool") if isinstance(row.get("tool"),str) else "unknown"
    if tool not in ("shell","bash"):
        return tool
    found = re.match(r'\{"command":"((?:[^"\\]|\\.)*)',str(row.get("args")))
    command = found[1] if found else ""
    try:
        command = json.loads(f'"{command}"')
    except ValueError:
        pass  # A record cut inside an escape is labelled from its raw text.
    at = 0
    while lead := LEAD.match(command,at):
        at = lead.end()
    words = command[at:].split()
    if not words:
        return "shell"
    program = words[0].rsplit("/",1)[-1]
    if not re.fullmatch(r"[\w.+-]{1,20}",program):
        return "shell"
    second = words[1] if len(words)>1 else ""
    if program in ("git","agent","branch","cargo","npm") and re.fullmatch(r"[a-z][a-z-]{0,15}",second):
        program += " "+second
    return "shell "+program


def visible_again(rows,compacted):
    """Read bytes whose numbered line an earlier read already showed, since the last compaction."""
    seen,total,again = {},0,0
    pending = sorted(compacted)
    for row in rows:
        now = usage.seconds(row)
        while pending and now is not None and pending[0]<=now:
            pending.pop(0)
            seen.clear()
        output = row.get("output")
        if row.get("tool")!="read" or row.get("failed") or row.get("capture")!="host" or not isinstance(output,str):
            continue
        header = READ.match(output)
        if not header:
            continue
        total += len(output.encode())
        lines = seen.setdefault(header[1],{})
        for text in output[header.end():].split("\n"):
            number = text.partition(": ")[0]
            if number.isdigit():
                if lines.get(number)==text:
                    again += len(text.encode())+1
                lines[number] = text
    return total,again


def rates(model,context,ttl=None):
    """Plan logins have no API price of their own, so use the same model's API rate."""
    if isinstance(model,str):
        for plan in usage.PLANS:
            model = model.removeprefix(plan)
    return usage.rates(model,context,ttl)


MAX_INT = 10**18


def _counters(row):
    values = usage.counters(row)
    return values if values and all(v<=MAX_INT for v in values) else None


class Carry:
    """What one token costs from the step that first sends it until a compaction drops it."""
    def __init__(self,steps):
        self.times,self.send = [],[]
        rows = [row for row in steps if usage.seconds(row) is not None]
        following = 0.0
        for i in range(len(rows)-1,-1,-1):
            row = rows[i]
            raw_ctx = row.get("context")
            context = raw_ctx if type(raw_ctx) is int and 0<=raw_ctx<=MAX_INT else 0
            rate = rates(row.get("model"),context,row.get("cacheTtl"))
            known = rate is not None and rate[3] is not None and following is not None
            self.times.append(usage.seconds(row))
            self.send.append(rate[3]+following if known else None)
            # Nothing sent before a compaction is read by the step after it.
            following = 0.0 if row.get("afterCompaction") else following+rate[2] if known else None
        for values in (self.times,self.send):
            values.reverse()

    def price(self,size,at):
        """USD for a result recorded at this time, or None when it cannot be known."""
        i = bisect_left(self.times,at)
        if i==len(self.times) or self.send[i] is None:
            return None
        return size/4*self.send[i]/1_000_000


def idle(steps):
    """Steps after a gap longer than the cache lifetime, and what their lost cache cost."""
    count,extra,unpriced = 0,0.0,0
    for row,kind,_ in usage.walk(steps):
        if kind!="idle":
            continue
        values = _counters(row)
        if values is None:
            continue
        fresh,read,write = values
        rate = rates(row.get("model"),fresh+read+write,row.get("cacheTtl"))
        if not usage.spike("warm",row):
            continue
        count += 1
        if rate is None:
            unpriced += 1
        else:
            extra += (fresh*(rate[0]-rate[2])+write*((rate[3] or rate[0])-rate[2]))/1_000_000
    return count,extra,unpriced


def ceiling(steps,limit,kept):
    """Replay one session's context growth, compacting at limit. Reading, writing and summaries only."""
    context,total,compactions,previous = 0,0.0,0,None
    for row in steps:
        values = _counters(row)
        if values is None:
            continue
        real = sum(values)
        rate = rates(row.get("model"),real,row.get("cacheTtl"))
        if rate is None or rate[3] is None:
            return None
        grown = real if previous is None else max(0,real-previous)
        if previous is not None and row.get("afterCompaction"):
            grown = 0
        previous = real
        price = rates(row.get("model"),context+grown,row.get("cacheTtl"))
        total += (context*price[2]+grown*price[3])/1_000_000
        context += grown
        if context>=limit:
            compactions += 1
            total += (context*price[2]+SUMMARY*price[1])/1_000_000
            context = min(context,kept)
            total += context*price[3]/1_000_000
    return total,compactions


def load(folder,pattern="*.jsonl"):
    """Records by session. Output text is needed only for reads, so sizes replace the rest."""
    sessions = defaultdict(list)
    for name in sorted(glob.glob(os.path.join(glob.escape(folder),pattern))):
        with open(name,encoding="utf-8",errors="replace") as file:
            for line in file:
                try:
                    row = json.loads(line)
                except (json.JSONDecodeError,ValueError,RecursionError):
                    continue
                if not isinstance(row,dict):
                    continue
                output = row.get("output")
                if isinstance(output,str):
                    encoded = output.encode("utf-8","replace")
                    row["size"] = len(encoded)
                    row["mark"] = hash(output)
                    if row.get("tool")=="read":
                        row["output"] = encoded.decode("utf-8")
                    else:
                        row.pop("output",None)
                else:
                    row["size"] = None
                    row["mark"] = None
                    row.pop("output",None)
                sessions[row.get("sessionID") if isinstance(row.get("sessionID"),str) else "unknown"].append(row)
    return sessions


def lookups(metrics_dir):
    """How lookups in files of the checkout were run, as the shell guard counted them."""
    total = Counter()
    for _name,rows in load(metrics_dir,"lookups.jsonl").items():
        for row in rows:
            total.update({key:row[key] for key in ("asked","rewritten","refused","left") if type(row.get(key)) is int})
    count = sum(total.values())
    if not count:
        return "lookups: unknown (none counted)"
    share = lambda key: f"{total[key]} ({100*total[key]/count:.1f}%)"
    return (f"lookups: {count}; through bin/agent: asked {share('asked')}, rewritten by guard {share('rewritten')}; "
            f"refused {share('refused')}; left as written {share('left')}")


def money(value,partial=0):
    return "unknown" if value is None else f"${value:.4f}{'+' if partial else ''}"


def report(metrics_dir,sessions,compactions=(),*,ended=None):
    """sessions: steps by session, as metrics.by_session returns them."""
    records = load(os.path.join(os.path.dirname(os.path.normpath(metrics_dir)),"agent-records"))
    if ended is None:
        ended = defaultdict(list)
        for row in compactions:
            sid = row.get("sessionID")
            if row.get("event")=="session.compaction.ended" and isinstance(sid,str) and (at := usage.seconds(row)) is not None:
                ended[sid].append(at)
    totals = defaultdict(Counter)
    read_bytes = again = 0
    for session,rows in records.items():
        steps = sessions.get(session,[])
        latest = {}
        compacted = ended.get(session,[])
        carry = Carry(steps)
        for row in rows:
            entry = totals[label(row)]
            entry["calls"] += 1
            entry["failed"] += row.get("failed") is True
            now = usage.seconds(row)
            if row["size"] is None:
                entry["unknown"] += 1
                continue
            entry["bytes"] += row["size"]
            tool_val,args_val = row.get("tool"),row.get("args")
            key = (tool_val if isinstance(tool_val,str) else repr(tool_val),
                   args_val if isinstance(args_val,str) else json.dumps(args_val,sort_keys=True,default=str))
            old = latest.get(key)
            if old and old[0]==row["mark"] and not any(old[1]<at<=(now or 0) for at in compacted):
                entry["repeats"] += 1
            latest[key] = row["mark"],now or 0
            price = carry.price(row["size"],now) if now is not None else None
            if price is None:
                entry["unpriced"] += 1
            else:
                entry["cost"] += price
        total,seen = visible_again(rows,compacted)
        read_bytes += total
        again += seen
    print(lookups(metrics_dir))
    print(f"by_tool: ({sum(t['calls'] for t in totals.values())} recorded calls in {len(records)} sessions; "
          "carried_est = sending the result once, then re-reading it each step; all prices are API rates, plan logins included)")
    order = sorted(totals.items(),key=lambda item:(-item[1]["cost"],-item[1]["bytes"],item[0]))
    for name,entry in order[:ROWS]:
        cost = None if entry["unpriced"] and not entry["cost"] else entry["cost"]
        print(f"  {name}\tcalls={entry['calls']}\tbytes={entry['bytes']}\tfailed={entry['failed']}\t"
              f"repeats={entry['repeats']}\tcarried_est={money(cost,entry['unpriced'])}")
    if len(order)>ROWS:
        print(f"  ... {len(order)-ROWS} more tools")
    print(f"reads already visible: {again} of {read_bytes} bytes ({100*again/read_bytes:.1f}%)" if read_bytes
          else "reads already visible: unknown (no recorded native reads)")
    gaps = [idle(steps) for steps in sessions.values()]
    count,extra,unpriced = (sum(values) for values in zip(*gaps)) if gaps else (0,0.0,0)
    print(f"idle gaps that lost the cache: {count}\textra_est={money(None if count and unpriced==count else extra,unpriced)}")
    after = [sum(usage.counters(r)) for steps in sessions.values() for r in steps if r.get("afterCompaction") and usage.counters(r)]
    kept = int(statistics.median(after)) if after else KEPT
    print(f"compaction ceilings: (simulated from recorded growth; {kept} tokens kept, "
          f"{'recorded median' if after else 'assumed'}; ignores rules a summary loses)")
    for limit in CEILINGS:
        results = [ceiling(steps,limit,kept) for steps in sessions.values()]
        priced = [r for r in results if r]
        print(f"  {limit}\tcache_est={money(sum(r[0] for r in priced) if priced else None,len(results)-len(priced))}\t"
              f"compactions={sum(r[1] for r in priced) if priced else 'unknown'}")
