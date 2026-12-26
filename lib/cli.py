"""One bounded CLI for local retrieval."""
import os
import sys
# PERF: CLI2 — import per command; argparse, json, sqlite3 and store are not needed by all; tests/startup.py.


def parser(**options):
    import argparse
    # Sizing each option's help loads shutil; only printed help needs the terminal width.
    wide = {} if {"help","-h","--help"} & set(sys.argv) else dict(width=80)

    class Parser(argparse.ArgumentParser):
        def error(self, message):
            raise ValueError(message)
    return Parser(allow_abbrev=False,formatter_class=lambda prog: argparse.HelpFormatter(prog,**wide),**options)


# Names or words first; a trailing path narrows them.
NAMED = {"get","around","refs","text","callers","callees","hierarchy","implementations","impact","bundle"}
# These take no words, so a lone operand can only be a path.
LISTED = {"docs","toc","symbols","tree","entries"}


def relative(path):
    return _relative(path, _absolute_root() if path.startswith("/") else None)


def _absolute_root():
    from store import git
    return os.path.realpath(git("rev-parse","--show-toplevel").decode().rstrip("\n"))


def _relative(path, root):
    """./bin/, bin/ and /repo/bin all mean bin; . is the repository."""
    if path.startswith("/") and root is not None:
        path = os.path.relpath(os.path.realpath(path),root)
    if not path or set(path.split("/")) & {"..",".git"}:
        return path
    path = os.path.normpath(path)
    return "" if path=="." else path


# Ops that read raw source/manifest/git/session state directly rather than AST structure.
NON_AST = {"around", "text", "columns", "endpoints", "churn", "hotspots", "range", "docs", "tree", "audit", "note", "snapshot", "stats"}


def split_dash(argv):
    split = argv.index("--") if "--" in argv else len(argv)
    return argv[:split], argv[split+1:]


def has_flag(argv, name):
    return any(x == name or x.startswith(name + "=") for x in argv)


def find_budget(argv, default=4000):
    budget = default
    for i, arg in enumerate(argv):
        if arg == "--budget" and i + 1 < len(argv) or arg.startswith("--budget="):
            raw = argv[i + 1] if arg == "--budget" else arg.split("=", 1)[1]
            if raw.isdigit():
                budget = min(8000, max(32, int(raw)))
    return budget


SUBCOMMAND_USAGE = {
    "graph": {
        **dict.fromkeys(("callers", "callees", "impact", "hierarchy", "implementations"),
                        "NAME [PATH] [--depth N]"),
        **dict.fromkeys(("imports", "importers", "related", "deps", "cycles", "coupling", "dead", "importance"),
                        "[TARGET] [--depth N]"),
    },
    "links": {
        **dict.fromkeys(("list", "broken", "orphans"), "[--path PATH]"),
        "backlinks": "FILE_OR_ANCHOR_OR_ID [--path PATH]",
        "doc-impact": "SECTION_ID_OR_HEADING_OR_FILE#ANCHOR [--path PATH]",
    },
    "analyze": {
        "diff": "[BASE] [--callers] [--source] | --staged | BASE --sha HEAD",
        **dict.fromkeys(("churn", "hotspots", "complexity", "layers", "coverage", "overview",
                         "taxonomy", "audit", "columns", "endpoints", "entries"), "[--scope SCOPE] [--path PATH]"),
        "ast": "NODE [--path PATH]",
        "cross": "OTHER_REPO",
        "runtime": "--sha SHA --evidence FILE",
        **dict.fromkeys(("cite", "provenance"), "ID... --sha SHA"),
        "range": "PATH A-B [--sha SHA]",
        **dict.fromkeys(("symbols", "toc"), "[FILE] [--nested]"),
        **dict.fromkeys(("docs", "tree"), "[PATH] [--nested]"),
        **dict.fromkeys(("search", "plan", "pack"), "QUERY [--path PATH] [--budget BYTES]"),
        "bundle": "ID... [--path PATH] [--budget BYTES]",
    },
    "session": {
        "note": "--session NAME [--focus VALUE] [--fact VALUE] [--next VALUE] [--edit PATH]",
        **dict.fromkeys(("snapshot", "stats", "purge"), "--session NAME [--scope SCOPE]"),
    },
    "index": {
        "refresh": "[SCOPE] [--file FILE] [--sha SHA]",
        "status": "[SCOPE] [--path PATH] [--sha SHA]",
        **dict.fromkeys(("invalidate", "resolve"), "[SCOPE] [--sha SHA]"),
        "list": "",
        "watch": "[SCOPE] [--interval SECONDS]",
        "watch-status": "[SCOPE]",
    },
    "log": {
        "list": "[--handoff SESSION] [--limit N]",
        "find": "QUERY [ID] [--handoff SESSION]",
        "read": "ID [A-B...] [--handoff SESSION]",
        "batch": "ID:A-B [OTHER:C-D...] [--handoff SESSION]",
        "import": "FILE [--kind log|profile|json|jsonl]",
        "resume": "[ID] [--handoff SESSION]",
    },
}

INDEX_OPS = tuple(SUBCOMMAND_USAGE["index"])
GRAPH_OPS = tuple(SUBCOMMAND_USAGE["graph"])
LINKS_OPS = tuple(op for op in SUBCOMMAND_USAGE["links"] if op!="list")
ANALYZE_OPS = tuple(SUBCOMMAND_USAGE["analyze"])
SESSION_OPS = tuple(SUBCOMMAND_USAGE["session"])
QUERY_OPS = ("symbol", "section", "context", "text", "refs", "around", "get")

GROUPS = {
    "graph": GRAPH_OPS,
    "links": ("list", *LINKS_OPS),
    "analyze": ANALYZE_OPS,
    "session": SESSION_OPS,
}

MOVED = {
    **{op: f"graph {op}" for op in GRAPH_OPS},
    **{op: f"links {op}" for op in LINKS_OPS},
    **{op: f"analyze {op}" for op in ANALYZE_OPS},
    **{op: f"session {op}" for op in SESSION_OPS},
    **{op: f"index {op}" for op in INDEX_OPS},
}

TOPIC_HELP = {
    "query": "bin/agent query symbol|section|context|text|refs|around|get ...\n"
             "  These commands also work directly. Use bin/agent help <cmd> for arguments.",
    "symbol": "bin/agent symbol NAME [SCOPE] [--path PATH] [--source]\n"
              "  Find code declarations by name or ID.",
    "section": "bin/agent section HEADING [SCOPE] [--path PATH] [--source|--subtree|--neighbors]\n"
               "  Find document sections by heading or ID.",
    "context": "bin/agent context QUERY [SCOPE] --budget BYTES [--path PATH]\n"
               "  Pack related indexed source into a byte budget.",
    "text": "bin/agent text WORDS [--path PATH] [--scope SCOPE]\n"
            "  Find indexed lines containing text.",
    "refs": "bin/agent refs IDENTIFIER [--path PATH] [--scope SCOPE]\n"
            "  Find indexed lines mentioning an identifier.",
    "around": "bin/agent around NAME... [--path PATH] [--budget BYTES]\n"
              "  Show a declaration and where its name appears.",
    "get": "bin/agent get NAME_OR_ID... [--path PATH] [--subtree]\n"
           "  Read the source of indexed declarations or sections.",
    "tools": "bin/agent tools search|regex|load WORD\n"
             "  Discover optional tools on hosts exposing AGENT_AVAILABLE.",
    "read": "bin/agent read FILE [A-B] | read FILE:A-B OTHER:C-D\n"
            "  Example: bin/agent read README.md 1-20",
    "find": "bin/agent find REGEX [PATH...] [-i -F -w -l -C N -g GLOB]\n"
            "  Example: bin/agent find -e TODO -e FIXME lib/",
    "outline": "bin/agent outline FILE...\n"
               "  Example: bin/agent outline README.md lib/cli.py",
    "data": 'bin/agent data FILE [--sql "SELECT ..."] [--limit N] [--budget BYTES]\n'
            "  Inspect columns or query CSV, TSV, JSON, JSONL or SQLite. Use data as the table for flat files.",
    "run": "bin/agent run [--format cargo-test|check] [--timeout SECONDS] [--force] -- COMMAND\n"
           "  Capture supported Cargo and git diff --check commands, node --test, pytest,\n"
           "  python3 -m unittest or python3 -m pytest.",
    "check": "bin/agent check [--raw] [--timeout SECONDS] [--force] -- COMMAND\n"
             "  Run a Cargo check or a command from a committed .agent-checks.json.",
    "cargo-lock": "bin/agent cargo-lock [--exclusive] [--slots N] [--] CMD...\n"
                  "  Run a command under the shared Cargo build lock (2 light slots on >=12 cores).",
    "crates": "bin/agent crates [FILTER]\n"
              "  List Rust workspace crates and their test targets.",
    "graph": (
        "graph: call, import, type, and dependency queries (--scope . --path P --depth 1..5 --json)\n"
        "  bin/agent graph callers|callees|impact|hierarchy|implementations NAME [PATH]\n"
        "  bin/agent graph imports|importers|related|deps|cycles|coupling|dead|importance [TARGET]\n"
        "  note: callers/callees/impact accept 16-hex IDs; default depth is 2 for impact, 1 otherwise."
    ),
    "links": (
        "links: local Markdown link checks (--scope . --path P --json)\n"
        "  bin/agent links [list] [--path P]          list local Markdown links\n"
        "  bin/agent links backlinks TARGET         links to a file, anchor, or section ID\n"
        "  bin/agent links broken|orphans           missing targets/anchors or unlinked sections\n"
        "  bin/agent links doc-impact SECTION       reverse impact by ID, file#anchor, or heading"
    ),
    "analyze": (
        "analyze: diffs, history, structure, listings, and evidence (--scope . --path P --sha SHA --json)\n"
        "  bin/agent analyze diff [BASE] | diff --staged | diff BASE --sha HEAD [--callers] [--source]\n"
        "  bin/agent analyze churn|hotspots | overview|coverage|complexity|layers|audit\n"
        "  bin/agent analyze ast NODE | cross OTHER_REPO | runtime --evidence FILE | taxonomy | columns|endpoints\n"
        "  bin/agent analyze cite|provenance ID... --sha SHA | range PATH A-B | docs|tree [--nested] | toc|symbols\n"
        "  bin/agent analyze search|plan|pack QUERY | bundle ID... | entries"
    ),
    "session": (
        "session: indexed reading history (--session NAME --scope . --json)\n"
        "  bin/agent session note --session NAME [--focus V] [--fact V] [--next V] [--edit PATH]\n"
        "  bin/agent session snapshot|stats --session NAME\n"
        "  bin/agent session purge --session NAME   clears indexed reading history only"
    ),
    "index": (
        "index: manage cached repository indexes ([SCOPE] defaults to cwd/.; --sha FULL)\n"
        "  bin/agent index refresh [SCOPE] [--file FILE] | status [SCOPE] [--path P] | resolve [SCOPE]\n"
        "  bin/agent index invalidate [SCOPE] | list | watch [SCOPE] [--interval S] | watch-status [SCOPE]"
    ),
    "log": (
        "log: inspect captured run logs and archives (--handoff SESSION --column N --budget BYTES --json)\n"
        "  bin/agent log list | find QUERY [ID] | read ID [A-B...] | batch ID:A-B OTHER:C-D\n"
        "  bin/agent log import FILE [--kind log|profile|json|jsonl] | resume [ID]"
    ),
    "branch": (
        "branch: branch ledger, contracts, rounds, landing, and metrics ([--branch NAME])\n"
        "  bin/agent branch init|contract|round|status|land|list|metrics|prune-remotes ...\n"
        "  run bin/agent branch --help for full subcommand usage."
    ),
    "harness": (
        "harness: sync and verify harness files\n"
        "  bin/agent harness sync [--json|--subagent] [DIR]\n"
        "  bin/agent harness doctor\n"
        "  bin/agent harness check-paths [FILE...]"
    ),
}

OVERVIEW_HELP = (
    "usage: bin/agent CMD ... (use . for repo scope)\n"
    "  direct: read, find, outline, data, crates, tools\n"
    "  read and find also take --as=PROGRAM\n"
    "  query: symbol, section, context, text, refs, around, get\n"
    "  groups: index, graph, links, analyze, session, log, branch, harness\n"
    "  checks: run, check, cargo-lock\n"
    "more: bin/agent help <cmd>"
)


def rewrite_argv(argv):
    """Map the tiered command surface onto internal op names before argparse."""
    if not argv:
        return argv
    cmd = argv[0]
    if cmd == "help":
        if len(argv) == 1 or (len(argv) == 2 and argv[1] in ("-h", "--help")):
            sys.stdout.write(OVERVIEW_HELP + "\n")
            sys.exit(0)
        if len(argv) == 2 and argv[1] in TOPIC_HELP:
            sys.stdout.write(TOPIC_HELP[argv[1]] + "\n")
            sys.exit(0)
        raise ValueError(f"unknown help topic: {' '.join(argv[1:])}; choose {', '.join(TOPIC_HELP)}")
    if cmd in MOVED:
        sys.stderr.write(f"agent: moved: use bin/agent {MOVED[cmd]}\n")
        sys.exit(2)
    if cmd in TOPIC_HELP and len(argv) >= 2 and argv[1] in ("-h", "--help"):
        sys.stdout.write(TOPIC_HELP[cmd] + "\n")
        sys.exit(0)
    if len(argv) > 2 and (cmd in SUBCOMMAND_USAGE or cmd == "query"):
        head, _ = split_dash(argv[2:])
        if "-h" in head or "--help" in head:
            subcommand = argv[1]
            usage = SUBCOMMAND_USAGE.get(cmd, {}).get(subcommand)
            if usage is not None:
                sys.stdout.write(f"bin/agent {cmd} {subcommand} {usage}".rstrip() + "\n")
                sys.exit(0)
            if cmd == "query" and subcommand in QUERY_OPS:
                sys.stdout.write(TOPIC_HELP[subcommand] + "\n")
                sys.exit(0)
    if cmd in GROUPS or cmd == "query":
        if cmd == "links":
            if len(argv) == 1 or argv[1].startswith("-"):
                return ["links", *argv[1:]]
            if argv[1] == "list":
                return ["links", *argv[2:]]
            if argv[1] in LINKS_OPS:
                return argv[1:]
            sys.stderr.write(f"agent: unknown links command: {argv[1]}\n{TOPIC_HELP['links']}\n")
            sys.exit(2)
        if len(argv) == 1:
            sys.stderr.write(TOPIC_HELP[cmd] + "\n")
            sys.exit(2)
        if argv[1] not in (QUERY_OPS if cmd == "query" else GROUPS[cmd]):
            sys.stderr.write(f"agent: unknown {cmd} command: {argv[1]}\n{TOPIC_HELP[cmd]}\n")
            sys.exit(2)
        return rewrite_argv(argv[1:]) if cmd == "query" else argv[1:]
    return argv


PATH_OPTIONS = ("repo", "sha", "scope", "path", "lang", "kind", "hash", "session",
                "focus", "fact", "next", "edit", "file")
INT_OPTIONS = {"offset": 0, "limit": 30, "budget": 4000, "depth": None}
FLAG_OPTIONS = ("nested", "subtree", "preview", "fuzzy", "source", "callers", "repeat", "neighbors", "json", "staged")
FIELDS = ("all", "name", "qualified", "signature", "doc")
QUERY_DEFAULTS = dict.fromkeys((*PATH_OPTIONS, "evidence"), "") | {
    "interval": 1.0, "handoff": "", "column": 0, "field": "all",
} | INT_OPTIONS | dict.fromkeys(FLAG_OPTIONS, False)
DATA_DEFAULTS = {"sql": "", "limit": 30, "budget": 4000}
FAST_OPS = {*QUERY_OPS, *GROUPS, *GRAPH_OPS, *LINKS_OPS, *ANALYZE_OPS, *SESSION_OPS, "index"}


def fast_options(argv, defaults):
    # PERF: CLI3 — literal operands and exact long options need no argparse; tests/startup.py.
    # Leave ambiguous tokens, uncommon representations and every diagnostic to argparse.
    from types import SimpleNamespace
    values = defaults.copy()
    operands = []
    tokens = iter(argv)
    for token in tokens:
        if not token.startswith("-"):
            operands.append(token)
            continue
        if not token.startswith("--"):
            return None
        name, equal, value = token[2:].partition("=")
        if name not in defaults:
            return None
        default = defaults[name]
        if type(default) is bool:
            if equal:
                return None
            values[name] = True
            continue
        if not equal:
            value = next(tokens, None)
            if value is None or value.startswith("-"):
                return None
        if type(default) is int or default is None:
            if len(value)>9 or not value.isascii() or not value.isdecimal():
                return None
            value = int(value)
        elif type(default) is float or name=="field" and value not in FIELDS:
            return None
        values[name] = value
    return SimpleNamespace(args=operands, **values)


def query_options(argv):
    if argv and argv[0] in FAST_OPS:
        opts = fast_options(argv[1:], QUERY_DEFAULTS)
        if opts is not None:
            opts.op = argv[0]
            return opts
    p = parser(prog="bin/agent",description=__doc__, epilog=(
        "groups: index, graph, links, analyze, session, log, branch, harness; "
        "top-level: symbol, section, context, text, refs, around, get, data, run, tools, help"))
    p.add_argument("--evidence",default="")
    p.add_argument("--interval",type=float,default=1.0)
    p.add_argument("op", help="index|symbol|section|context|text|refs|around|get|graph|links|analyze|session|log|tools|data|run|help")
    p.add_argument("args", nargs="*")
    p.add_argument("--handoff",default="",help="log: explicitly read another session in this worktree")
    p.add_argument("--column",type=int,default=0,help="log: continue inside a long row")
    for opt in PATH_OPTIONS:
        p.add_argument("--"+opt, default="")
    p.add_argument("--field",choices=FIELDS,default="all")
    for opt, default in INT_OPTIONS.items():
        p.add_argument("--"+opt, type=int, default=default)
    for opt in FLAG_OPTIONS:
        p.add_argument("--"+opt, action="store_true")
    return p.parse_intermixed_args(argv)


def data_options(argv):
    if argv and not argv[0].startswith("-"):
        opts = fast_options(argv[1:], DATA_DEFAULTS)
        if opts is not None:
            opts.file, opts.extra_sql = argv[0], opts.args
            return opts
    p = parser(prog="bin/agent data",description="Columns and types of a CSV, JSONL or SQLite file, or one read-only SELECT.")
    p.add_argument("file")
    p.add_argument("extra_sql",nargs="*")
    p.add_argument("--sql",default=DATA_DEFAULTS["sql"],help="one SELECT; the table is data, or the SQLite file's own tables")
    for opt in ("limit", "budget"):
        p.add_argument("--"+opt,type=int,default=DATA_DEFAULTS[opt])
    return p.parse_intermixed_args(argv)


def arguments():
    argv = rewrite_argv(sys.argv[1:])
    a = query_options(argv)
    a.public = a.op
    budget_set = has_flag(argv, "--budget")
    # One name leaves room for the code around its uses, still within the 8,000 bytes the host shows.
    # Two names also get the full roomy budget for their plain use lists, without adding excerpts.
    a.roomy = a.op=="around" and len(a.args)==1 and not budget_set
    if a.op=="around" and len(a.args) in (1,2) and not budget_set:
        a.budget = 7800
    default_limit = not has_flag(argv, "--limit")
    a.stretch = a.limit==30 and default_limit
    if a.op=="log" and a.args[:1]==["read"] and len(a.args)>=3 and default_limit:
        a.limit = 400
    if a.staged and (a.op!="diff" or a.sha or a.args):
        raise ValueError("--staged takes only analyze diff without BASE or --sha")
    if a.op in NAMED and len(a.args)>1 and not a.path and not a.evidence and (
            a.args[-1]=="." or "/" in a.args[-1] and os.path.exists(a.args[-1])):
        a.path = a.args.pop()
    elif a.op in LISTED and len(a.args)==1 and not a.path and os.path.exists(a.args[0]):
        a.path = a.args.pop()
    if a.op=="index" and a.args and a.args[0] in INDEX_OPS:
        a.op = a.args.pop(0)
        if a.args:
            if a.scope or len(a.args)!=1:
                raise ValueError("one index scope")
            a.scope = a.args.pop()
        if a.op=="refresh":
            a.op = "refresh" if a.file else "index"
            a.args = [relative(a.file) if not a.repo else a.file] if a.file else []
        elif a.file:
            raise ValueError("--file requires index refresh")
    elif a.file:
        raise ValueError("--file requires index refresh")
    elif a.op in ("symbol","section","context"):
        if len(a.args)==2 and not a.scope:
            a.scope = a.args.pop()
        if len(a.args)!=1:
            raise ValueError("provide QUERY SCOPE (. for repository); several names: get NAME...")
        if a.op=="context":
            if not budget_set:
                raise ValueError("context requires --budget BYTES")
            a.op = "pack"
        else:
            a.op = "search"
    elif a.op=="bundle":
        a.op = "context"
    if not a.repo:
        # PERF: RET2 — absolute options in one request share repository discovery;
        # tests/startup.py.
        root = None
        for field in ("scope", "path", "edit", "evidence"):
            path = getattr(a,field)
            if path.startswith("/") and root is None:
                root = _absolute_root()
            setattr(a,field,_relative(path,root))
    elif a.scope==".":
        a.scope = ""
    return a


class Line(str):
    """A source line and the range still to come, starting with it."""
    span = ("",0,0,"")

    def resume(self):
        path,start,end,pin = self.span
        return f"next: bin/agent analyze range {path} {start}-{end}{pin}\n".encode()


def render(rows, budget):
    result = bytearray()
    count = 0
    marks = []
    for row in rows:
        if isinstance(row,Line):
            marks.append((len(result),row))
        for part in row.split("\n"):
            line = (part+"\n").encode()
            if count>=399 or len(result)+len(line)>budget:
                # Drop whole lines until the command for the rest fits, but show at least one.
                while isinstance(row,Line) and len(marks)>1:
                    size,first = marks.pop()
                    resume = first.resume()
                    if size+len(resume)+14<=budget:
                        return (result[:size]+resume).decode()+"… truncated\n"
                prefix = result if count>=399 else result+line
                return prefix[:budget-14].decode(errors="ignore")+"… truncated\n"
            result.extend(line)
            count += 1
    return result.decode()


def present(rows,budget,machine,error=False,*,id_limit=None):
    truncation = "… truncated\n"
    if id_limit is None:
        text = render(rows,budget)
        cut = machine and text.endswith(truncation)
    else:
        from itertools import islice
        # A JSON line escapes its newline and shares the enclosing object.
        overhead = len(b'{"text":"","truncated":false}\n') if machine else 0
        row_size = 18 if machine else 17
        end = min(id_limit,399,(budget-overhead)//row_size)
        ids = list(islice(rows,end+1))
        if ids and not end:
            from pages import BudgetTooSmall
            raise BudgetTooSmall(f"increase --budget BYTES (minimum {overhead+row_size})")
        cut = len(ids)>end
        if cut and not machine:
            end = min(end,398,(budget-len(truncation.encode()))//row_size)
        text = "".join(row+"\n" for row in ids[:end])
        if cut and not machine:
            text += truncation
    if not machine:
        return text
    import json
    def encode(value,cut):
        return json.dumps({"error" if error else "text":value,"truncated":cut},
                          ensure_ascii=False,separators=(",",":"))+"\n"
    output = encode(text,cut)
    if len(output.encode())<=budget:
        return output
    lo,hi = 0,len(text)
    while lo<hi:
        mid = (lo+hi+1)//2
        if len(encode(text[:mid],True).encode())<=budget:
            lo = mid
        else:
            hi = mid-1
    return encode(text[:lo],True)


def describe(r, nested=False):
    label = r["q"]
    if nested and r["kind"] == "section":
        label = "  "*label.count(" > ")+r["name"]
    return f'{r["id"]} {r["path"]}:{r["start"]}-{r["end"]} {r["kind"]} {label} {r["sig"]}'.rstrip()


def page(rows, a, start=0):
    """Rows from the offset on; start is the offset of rows[0]. The next offset is always exact:
    a page ends at the limit, or earlier when the budget is spent. Without an explicit limit, a
    short rest that fits is shown now rather than in a second call."""
    rows = rows[a.offset-start:]
    if not rows:
        yield "absent"
        return
    end = a.limit+15 if a.stretch and a.limit < len(rows) <= a.limit+15 else a.limit
    room = a.budget-300
    for i,row in enumerate(rows[:end]):
        room -= len(row.encode())+1
        if room<0 and i:
            end = min(i,a.limit)
            break
    yield from rows[:end]
    if end < len(rows):
        yield f"next --offset {a.offset+end}"


def visible_page(rows, a):
    # PERF: RET2 — leave the lookahead needed for stretch and continuation without formatting
    # every row in the index; tests/retrieval_perf.py.
    from itertools import islice
    return islice(rows,a.offset,a.offset+a.limit+(16 if a.stretch else 1))


def exact_matches(items, names):
    # PERF: BATCH2 index only requested keys and retain only the diagnostic prefix.
    matches = {name: ([], []) for name in names}
    import re
    ids = any(re.fullmatch("[0-9a-f]{16}",name) for name in matches)
    for r in items:
        qualified, name = r["q"], r["name"]
        if (ids or "id" in r) and (hit := matches.get(r["id"])) and len(hit[0]) < 10:
            hit[0].append(r)
        if (hit := matches.get(qualified)) and len(hit[1]) < 10:
            hit[1].append(r)
        if name != qualified and (hit := matches.get(name)) and len(hit[1]) < 10:
            hit[1].append(r)
    return matches


class Ambiguous(ValueError):
    hint = "; pass an ID or --path"


def one(matches, name):
    ids, aliases = matches[name]
    hits = ids or aliases
    # A heading often repeats the name of the code it documents. "section" finds the heading.
    code = [r for r in hits if r["kind"]!="section"] if len(hits)<10 else []
    if len(code)==1:
        hits = code
    if len(hits) > 1:
        raise Ambiguous("ambiguous: "+"; ".join(
            f'{r["id"]} {r["path"]}:{r["start"]} {r["kind"]} {r["q"]}' for r in hits))
    if hits:
        return hits[0]
    raise ValueError("absent: "+name)


# One match was found, but some files of its kind were not fully parsed.
PARTIAL = "partial coverage; another definition may exist"


def ranges(db, parts, room=0):
    """Source lines once each. With room, stop near that many bytes and say how to go on."""
    seen = set()
    used = 0
    pin = (f" --scope {db.scope}" if db.scope else "")+(f" --sha {db.sha}" if db.sha else "")
    with db.source_batch() as source:
        for path, start, end in parts:
            lines = source(path)
            if start < 1 or end < start or end > len(lines):
                raise ValueError("invalid range")
            previous = False
            for i in range(start, end+1):
                if (path,i) in seen:
                    previous = False
                    continue
                if not previous:
                    yield f"@ {path}:{i}"
                line = Line(lines[i-1])
                line.span = path,i,end,pin
                used += len(line.encode())+1
                if room and used>room and i>start:
                    yield line.resume().decode().rstrip("\n")
                    return
                yield line
                seen.add((path,i))
                previous = True


def folded(db, items, row, room):
    """A class too long for the room: its opening lines and each member's signature."""
    start, end = row["start"], row.get("body",row["end"])
    if room<1500 or row["kind"]=="section":
        return
    lines = db.source(row["path"])[start-1:end]
    if len("\n".join(lines).encode())+len(row["path"])+20<=room:
        return
    inside = [r for r in items if r["path"]==row["path"] and r["q"].rpartition(".")[0]==row["q"] and start<r["start"]<=end]
    if len(inside)<3:
        return
    result = [f"@ {row['path']}:{start}"]
    used = 0
    for line in lines[:inside[0]["start"]-start]:
        used += len(line.encode())+1
        if used>room//4:
            result.append("...")
            break
        result.append(line)
    result += [f"{r['start']}-{r['end']}: {r['sig'] or r['name']}" for r in inside]
    result.append(f"members only, class ends at line {end}; one: bin/agent get {row['q']}.{inside[0]['name']}"
                  f"; all: bin/agent analyze range {row['path']} {start}-{end}"+(f" --sha {db.sha}" if db.sha else ""))
    if len("\n".join(result).encode())>=room-200:
        result[-len(inside)-1:-1] = [", ".join(f"{r['start']} {r['name']}" for r in inside)]
    return result if len("\n".join(result).encode())<room-200 else None


def retrieve(db, a):
    from store import within
    from structure import DOCS
    files = {p:v for p,v in db.files.items() if within(p,a.path) and (not a.lang or v.get("lang")==a.lang)}
    if a.path and not any(within(p,a.path) for p in db.files):
        raise ValueError(f"no indexed files under {a.path}")
    if a.op in ("docs", "tree"):
        if a.op=="tree" and a.nested:
            seen = set()
            entries = []
            for path in sorted(files):
                parts = path.split("/")
                for i,part in enumerate(parts):
                    key = tuple(parts[:i+1])
                    if key not in seen:
                        entries.append("  "*i+part+("/" if i<len(parts)-1 else ""))
                        seen.add(key)
            yield from page(entries,a)
            return
        yield from page([p for p,v in sorted(files.items()) if a.op=="tree" or v.get("lang") in DOCS], a)
        return
    if a.op == "range":
        import re
        if len(a.args)!=2 or not (span:=re.fullmatch(r"(\d{1,9})(?:-(\d{0,9}))?",a.args[1])):
            raise ValueError("analyze range PATH START-END")
        path = a.args[0] if a.args[0] in files else relative(a.args[0])
        if path not in files:
            raise ValueError("not indexed: "+a.args[0])
        if a.hash and files[path].get("hash") != a.hash:
            raise ValueError("hash mismatch")
        start, last = int(span[1]), len(db.source(path))
        end = last if span[2]=="" else int(span[2] or start)
        if not 1<=start<=end<=last:
            raise ValueError(f"invalid range {a.args[1]}: {path} has {last} lines")
        yield from ranges(db, [(path,start,end)])
        return
    # PERF: RET1 filter before JSON decoding and occurrence-ID generation.
    # Graph/context need edges even when --kind excludes their declarations.
    def include(path, lang):
        if a.op=="diff":
            return a.callers
        if path not in files or a.op in ("text","columns","endpoints","churn","hotspots") or a.op=="refs" and not a.evidence:
            return False
        if a.op in ("links","backlinks","broken","orphans","doc-impact"):
            return lang=="markdown"
        docs = lang in DOCS
        if a.public in ("symbol","symbols") and docs or a.public in ("section","toc") and not docs:
            return False
        if a.kind and a.op in ("search","plan","entries","get","toc","symbols"):
            return docs == (a.kind=="section")
        return True

    records = list(db.records("" if a.op=="diff" else a.path, include=include))
    items = [r for p,rows,_ in records if p in files for r in rows if not a.kind or r["kind"] == a.kind]
    if a.op=="cite":
        from structure import BINARY
        matches = exact_matches(items,a.args)
        citations = []
        for key in a.args:
            row = one(matches,key)
            if row["lang"] in BINARY:
                raise ValueError("use exact IDs with physical source lines")
            if key!=row["id"]:
                from shlex import quote
                scope = f" --scope {quote(db.scope)}" if db.scope else ""
                raise ValueError(f"use exact IDs with physical source lines; for {key} use: "
                                 f"bin/agent analyze cite {row['id']} --sha {db.sha}{scope}")
            path = row["path"]
            import json
            citations.append(json.dumps(dict(id=key,path=path,sha=db.sha,hash=files[path]["hash"],
                                             start=row["start"],end=row["end"]),ensure_ascii=False))
        yield from page(citations,a)
        return
    if a.evidence or a.op in ("runtime","overview","coverage","complexity","ast","layers","cross","taxonomy","provenance"):
        from analysis import analyze
        results = analyze(db,a,items,records)
        yield next(results)
        yield from page(list(results),a)
        return
    if a.public in ("symbol","section"):
        docs = a.public=="section"
        items = [r for r in items if (r["kind"]=="section")==docs]
        names = a.args[0].split(",")
        matches = exact_matches(items,names)
        by_id = all(matches[n][0] for n in names)
        if a.source or a.neighbors or a.subtree or by_id:
            chosen = [one(matches,n) for n in names]
            if not by_id and any(
                v["issue"] and (not v.get("lang") or (v["lang"] in DOCS)==docs) for v in files.values()):
                yield PARTIAL
            if a.neighbors:
                seen = set()
                for r in chosen:
                    same = [s for s in items if s["path"]==r["path"]]
                    pos = same.index(r)
                    parent_q = r["q"].rpartition(" > ")[0] if docs else ""
                    parent = next((s for s in reversed(same[:pos]) if parent_q and s["q"]==parent_q
                                   and s["start"]<=r["start"]<=s["end"]),None)
                    neighbors = same[max(0,pos-1):pos+2]
                    if parent:
                        neighbors.insert(0,parent)
                    for s in neighbors:
                        if not docs or s["id"] not in seen:
                            yield describe(s)
                            seen.add(s["id"])
                if not a.source and not a.subtree:
                    return
            yield from ranges(db, [(r["path"],r["start"],r["end"] if a.subtree else r.get("body",r["end"])) for r in chosen])
            return
    if a.op in ("get","context","around") and a.args:
        matches = exact_matches(items,a.args)
        issues = None
        partial = False
        # Resolve aliases and coverage first, deferring ambiguous IDs as before.
        for name in a.args:
            if matches[name][0]:
                continue
            row = one(matches,name)
            if issues is None:
                issues = {v.get("lang") or "" for v in files.values() if v["issue"]}
            partial |= "" in issues or row["lang"] in issues
        # around searches every file as text, so another definition shows up among the uses.
        if partial and a.op!="around":
            yield PARTIAL
    if a.op in ("links","backlinks","broken","orphans","doc-impact"):
        from links import links
        results = links(db,items,a.op," ".join(a.args))
        if a.op=="doc-impact":
            from itertools import islice
            yield from islice(results,a.offset,None)
        else:
            yield next(results)
            yield from page(list(results),a)
    elif a.op in ("search","plan","pack","entries"):
        from query import rank, entry_score, context
        hits = (sorted([(0,r) for r in items],key=lambda pair:-entry_score(pair[1])) if a.op=="entries"
                else rank(db,items," ".join(a.args),a.fuzzy,a.field))
        if hits and a.op=="pack":
            selected = [r for _,r in hits[a.offset:a.offset+min(3,a.limit)]]
            exact = sum(score==100 for score,_ in hits)
            yield (f"fresh {db.sha or 'worktree'}; heuristic context; omitted={len(hits)-len(selected)}"
                   + ("; ambiguous" if exact>1 else "") + ("; low-confidence" if hits[0][0]<50 else ""))
            yield from ranges(db, context(db,files,items,records,selected))
            return
        def result(score,r):
            preview = ""
            if a.preview:
                import re
                body = db.source(r["path"])[r["start"]-1:r.get("body",r["end"])]
                text = " ".join(body)
                needle = " ".join(a.args)
                hit = re.search(re.escape(needle),text,re.I) if needle else None
                pos = hit.start() if hit else max(0,text.find(needle))
                start = max(0,pos-45)
                preview = " | "+text[start:start+128]
            return ("low-confidence " if score<50 and a.op!="entries" else "")+describe(r)+preview
        yield from page([result(score,r) for score,r in hits[a.offset:a.offset+a.limit+(16 if a.stretch else 1)]],a,a.offset if hits else 0)
    elif a.op=="context" and a.args:
        from query import context
        yield "heuristic context"
        yield from ranges(db,context(db,files,items,records,[one(matches,name) for name in a.args]))
    elif a.op=="around" and a.args:
        from query import uses
        yield "name-based: other symbols may share the name; aliases and dynamic calls do not show"
        share = max(400,(min(a.budget,4000 if a.roomy else a.budget)-300)//len(a.args))
        for name in a.args:
            row = one(matches,name)
            body = "\n".join(db.source(row["path"])[row["start"]-1:row.get("body",row["end"])])
            more = "".join(f" --{k} {v}" for k,v in (("scope",db.scope),("path",a.path),("sha",db.sha)) if v)
            room = share-(0 if a.offset else min(share//2,len(body.encode())+len(row["path"])+20))-len(more)-80
            found, parts = uses(db,files,records,row,room,0 if a.stretch else a.limit,a.offset,more,
                                f" in {a.path or db.scope}" if a.path or db.scope else "",3600 if a.roomy else 0)
            used = len("\n".join(found).encode())
            if a.offset:
                yield from found
                continue
            size = max(share//2,share-used)
            yield from folded(db,items,row,size) or ranges(db,[(row["path"],row["start"],row.get("body",row["end"]))],size)
            yield from found
            yield from ranges(db,parts)
    elif a.op in ("text","refs","columns","endpoints"):
        import re
        from itertools import islice
        from query import lines
        query = " ".join(a.args)
        if a.op=="refs" and not query:
            raise ValueError("provide identifier")
        shortcut = {"endpoints":r"(?i)\b(get|post|put|delete|patch|route)\s*\(|^\s*/\S+:",
                    "columns":r"(?i)\b(table|column|select|schema|fields?|integer|varchar|text|boolean)\b"}.get(a.op)
        if shortcut or a.op=="refs":
            yield "heuristic matches; missing links do not rule out impact"
        candidates = lines(db,files,query,a.op=="refs",allow_empty=bool(shortcut))
        matches = (f"{p}:{i} {line.strip()[:200]}" for p,i,line in candidates if not shortcut or re.search(shortcut,line))
        yield from page(list(islice(matches,a.offset+a.limit+(16 if a.stretch else 1))),a)
    elif a.op=="diff":
        from changes import changes
        yield from changes(db,a,records)
    elif a.op in ("churn","hotspots"):
        from query import history
        yield "last 100 commits touching scope; file frequency"
        yield from page(list(history(db,files,a.op=="hotspots")),a)
    elif a.op in ("imports","importers","callers","callees","hierarchy","implementations","related","impact","deps","cycles","coupling","dead","importance"):
        import re
        from query import graph_query
        depth = a.depth if a.depth is not None else (2 if a.op=="impact" else 1)
        if not 1<=depth<=5:
            raise ValueError("depth 1..5")
        target = " ".join(a.args)
        if re.fullmatch("[0-9a-f]{16}",target):
            target = next((r["q"] for r in items if r["id"]==target),target)
        results = graph_query(a.op,[rec for rec in records if rec[0] in files],items,target,depth)
        yield next(results)
        found = list(results)
        if not found and a.op=="callers" and target and not a.offset:
            # A decorator, a callback or a name in a string is a use without a call.
            from query import lines
            name = target.rsplit(".",1)[-1]
            own = {(r["path"],r["start"]) for r in items if r["name"]==name}
            named = [f"{p}:{i} {line.strip()[:120]}" for p,i,line in lines(db,files,name,True)
                     if name in line and (p,i) not in own and not re.match(r"\s*(def|class|fn|function)\b",line)]
            if named:
                yield f"no direct call; {len(named)} lines name it"
                yield from named[:12]
                if len(named)>12:
                    yield f"all: bin/agent around {name}"
                return
        yield from page(found,a)
    elif a.op in ("toc","symbols"):
        rows = (r for r in items if (r["kind"]=="section")== (a.op=="toc"))
        yield from page([describe(r,a.nested) for r in visible_page(rows,a)],a,a.offset)
    elif a.op == "get" and a.args:
        chosen = [one(matches,name) for name in a.args]
        if len(chosen)==1 and (outline:=folded(db,items,chosen[0],a.budget)):
            yield from outline
            return
        yield from ranges(db, [(r["path"],r["start"],r["end"] if a.subtree else r.get("body",r["end"])) for r in chosen])
    else:
        raise ValueError("unknown query or missing argument; bin/agent help")


def run(a):
    if a.op=="tools":
        if "AGENT_AVAILABLE" not in os.environ:
            raise ValueError("optional tool discovery requires AGENT_AVAILABLE (only available on hosts exposing "
                             "optional tools); usage: bin/agent tools search|regex|load WORD")
        from discovery import search
        if not 32<=a.budget<=8000 or not 1<=a.limit<=400 or not 0<=a.offset<=sys.maxsize-401:
            raise ValueError("budget 32..8000, limit 1..400, offset >=0")
        if len(a.args)!=2:
            raise ValueError("use bin/agent tools search|regex|load WORD")
        action,word = a.args
        choices = os.environ["AGENT_AVAILABLE"].split(",")
        if action=="load" and word in choices:
            yield "selected "+word
        elif action in ("search","regex"):
            yield from page(search(choices,word,action=="regex"),a)
        else:
            raise ValueError("unsupported discovery request")
        return
    if a.op=="log":
        from artifacts import lookup
        if a.repo or a.session or not 32<=a.budget<=8000 or not 1<=a.limit<=400 or not 0<=a.offset<=sys.maxsize-401:
            raise ValueError("use current worktree, --handoff SESSION, valid budget and page")
        yield from lookup(a)
        return
    if a.op=="cite" and (not a.args or not a.sha or a.evidence):
        raise ValueError("use bin/agent analyze cite ID... --sha SHA")
    from store import Store, within, safe
    if a.repo:
        os.chdir(a.repo)
    if not 32 <= a.budget <= 8000 or not 1 <= a.limit <= 400 or not 0 <= a.offset <= sys.maxsize-401:
        raise ValueError("budget 32..8000, limit 1..400, offset >=0")
    if a.path:
        safe(a.path)
    if a.op=="diff" and not a.sha:
        from changes import local_changes
        yield from local_changes(a)
        return
    if a.op in ("index","refresh") and len(a.args)>1:
        raise ValueError("one scope or file only")
    if a.args and a.op in ("list","links","resolve","invalidate","status","docs","toc","symbols","tree","entries","snapshot","note","audit"):
        raise ValueError("use --path or --scope instead of positional paths")
    db = Store(a.sha, a.args[0] if a.op=="index" and a.args else a.scope)
    if a.op=="purge":
        from session import Session
        if a.args or a.handoff:
            raise ValueError("purge --session NAME clears indexed reading history only")
        session = Session(db,a.session)
        count = db.db.execute("DELETE FROM sessions WHERE id=?",(session.key,)).rowcount
        db.db.commit()
        yield f"reading sessions removed={count}; logs and branch evidence retained"
        return
    if a.op in ("watch","watch-status"):
        import fcntl
        from pathlib import Path
        import time
        from store import digest
        if db.sha or not .1<=a.interval<=3600:
            raise ValueError("watch worktree only; interval 0.1..3600")
        import gc
        gc.enable()    # runs until stopped
        cache = Path(db.db.execute("PRAGMA database_list").fetchone()[2]).parent
        with (cache/(digest(db.key)+".watch")).open("a") as lock:
            try:
                fcntl.flock(lock,fcntl.LOCK_EX|fcntl.LOCK_NB)
            except BlockingIOError:
                if a.op=="watch-status":
                    yield "watching"
                    return
                raise ValueError("watch already active")
            if a.op=="watch-status":
                yield "stopped"
                return
            if a.json:
                raise ValueError("watch streams text")
            first = True
            while True:
                try:
                    changes = db.refresh()
                except ValueError:
                    changes = []
                if changes or first:
                    print(f"watching changed={len(changes)} parsed={db.parsed}",flush=True)
                first = False
                time.sleep(a.interval)
                db.db.close()
                db = Store("",a.scope)
    if a.op == "list":
        yield from page([row[0] for row in db.db.execute("SELECT id FROM manifests ORDER BY id")], a)
        return
    if a.op == "invalidate":
        db.db.execute("""DELETE FROM manifests WHERE id=? OR NOT CASE
            WHEN typeof(files)='text' AND instr(files,char(0))=0 AND json_valid(files)
            THEN json_type(files)='object' ELSE 0 END""", (db.key,))
        db.db.execute("""DELETE FROM cache WHERE id NOT IN (
            SELECT json_extract(value,'$.key') FROM manifests, json_each(files)
            WHERE json_valid(files) AND json_type(files)='object'
              AND json_type(value)='object' AND json_extract(value,'$.key') IS NOT NULL)""")
        db.db.execute("DELETE FROM renditions WHERE id NOT IN (SELECT id FROM cache)")
        db.db.commit()
        yield "invalidated"
        return
    first = not db.exists and a.op != "index"
    if first and (a.hash or a.evidence or a.op in ("status","refresh","resolve","cite")):
        from shlex import quote
        pin = f" --sha {db.sha}" if db.sha else ""
        raise ValueError(f"absent index: run bin/agent index refresh {quote(db.scope or '.')}{pin}")
    from structure import VERSION
    indexing = a.op in ("index","refresh")
    # Pinned evidence and status report a changed tree. Other queries follow it.
    strict = not indexing and bool(db.sha or a.hash or a.evidence or a.op=="status")
    headers = []
    if first:
        # Parsed files are shared between scopes, so a new scope is mostly bookkeeping.
        db.refresh()
        if not db.files:
            db.db.execute("DELETE FROM manifests WHERE id=?", (db.key,))
            db.db.commit()
            raise ValueError(f"no files under {db.scope or 'this repository'}")
        if a.op!="doc-impact":
            msg = f"indexed {len(db.files)} files"
            headers.append(msg)
            yield msg
    changed = [] if first or db.sha and db.exists and not indexing and all(
        v.get("key",str(VERSION)+":").startswith(str(VERSION)+":") for v in db.files.values()
    ) else db.refresh(strict, a.args[0] if a.op=="refresh" and a.args else "")
    if changed and strict:
        raise ValueError(f"stale ({len(changed)}): {changed[0]}; refresh")
    if a.op=="resolve":
        yield db.key
        return
    if a.op=="doc-impact":
        yield from retrieve(db,a)
        return
    if changed and not indexing:
        msg = f"refreshed {len(changed)}: {changed[0]}"
        headers.append(msg)
        yield msg
    # Non-AST ops read source, git, manifest or session directly; parsing gaps do not limit them.
    non_ast = a.op in NON_AST or a.op=="refs" and not a.evidence
    issue_count = 0 if non_ast else sum(1 for v in db.files.values() if v["issue"])
    if issue_count:
        msg = f"incomplete: {issue_count} heuristic/skipped"
        headers.append(msg)
        yield msg
    elif db.scope:
        headers.append("scoped")
        yield "scoped"
    if indexing or a.op=="status":
        yield f"files={len(db.files)} parsed={db.parsed} changed={len(changed)} parser={VERSION} source={db.sha or 'worktree'}"
        if a.op=="status":
            rows = ((p,v) for p,v in db.files.items() if within(p,a.path))
            yield from page([f'{p} {v.get("hash","-")} {v["issue"]}' for p,v in visible_page(rows,a)],a,a.offset)
        return
    if a.op=="audit":
        from session import audit
        yield from page(list(audit(db)),a)
    elif a.session or a.op in ("note","snapshot","stats"):
        from session import Session
        ledger = Session(db,a.session)
        result = "saved\n" if a.op in ("note","snapshot","stats") else render(retrieve(db,a),a.budget)
        # Replay the outer framing before recording a read, including its header.
        framed = present([*headers,result.rstrip("\n")],a.budget,a.json)
        import json
        cut = json.loads(framed)["truncated"] if a.json else framed.endswith("… truncated\n")
        yield from ledger.update(a,result,complete=not cut).rstrip("\n").split("\n")
    else:
        yield from retrieve(db,a)


def failures():
    """Evaluated only when something fails, so sqlite3 need not be loaded to be caught."""
    database = sys.modules.get("sqlite3")
    return (ValueError, OSError, OverflowError, KeyError, TypeError, RecursionError,
            *([database.Error] if database else []))


def repaired(error):
    """Replace a damaged index once: everything in it comes from the source files."""
    store = sys.modules.get("store")
    if not store:
        return False
    if isinstance(error,store.Damaged):
        error.repair()
        return True
    return store.set_aside(error)


def plain(argv):
    """Discovery takes two literal words, so it can skip building the option parser."""
    if len(argv)!=3 or argv[0]!="tools" or argv[1] not in ("search","regex","load") or argv[2].startswith("-"):
        return None
    from types import SimpleNamespace
    return SimpleNamespace(op="tools",args=argv[1:],offset=0,limit=30,budget=4000,json=False,stretch=True)


def main():
    os.umask(0o077)
    budget = 4000
    try:
        if len(sys.argv)==3 and sys.argv[1] in TOPIC_HELP and sys.argv[2] in ("-h","--help"):
            rewrite_argv(sys.argv[1:])
        if sys.argv[1:2]==["run"]:
            from capture import capture
            from checks import adapter
            p = parser(prog="bin/agent run",usage="bin/agent run [--format cargo-test|check] [--timeout SECONDS] [--force] -- COMMAND",
                       epilog="COMMAND: cargo test, build, check, clippy, nextest run or fmt --check; git diff --check; "
                              "node --test; python3 -m unittest; pytest or python3 -m pytest. Run anything else directly.")
            p.add_argument("--format",choices=["cargo-test","check"])
            p.add_argument("--timeout",type=float,default=900)
            p.add_argument("--force",action="store_true",help="run even if these inputs already passed")
            head, argv = split_dash(sys.argv[2:])
            opts,rest = p.parse_known_args(head)
            if rest or not argv:
                raise ValueError("expected "+p.usage)
            kind = adapter(argv)
            from reuse import bound
            if not kind and not bound(argv) and argv[0] not in ("cargo","bin/run","git","node","python3","pytest"):
                raise ValueError("run this command directly; bin/agent run takes "+p.epilog.split(": ")[1].split(". ")[0])
            rc,rows = capture(argv,opts.timeout,opts.format or ("cargo-test" if kind=="cargo-test" else "check"),force=opts.force)
            sys.stdout.write(render(rows,budget))
            sys.exit(rc)
        if sys.argv[1:2]==["check"]:
            head, argv = split_dash(sys.argv[2:])
            p = parser(prog="bin/agent check",usage="bin/agent check [--raw] [--timeout SECONDS] [--force] -- COMMAND (cargo test|build|check|clippy|nextest run or committed .agent-checks.json)")
            p.add_argument("--raw",action="store_true",help="all output, for a filter")
            p.add_argument("--timeout",type=float,default=0)
            p.add_argument("--force",action="store_true",help="run even if these inputs already passed")
            if not argv:
                from argparse import REMAINDER
                from shlex import join
                p.add_argument("command",nargs=REMAINDER)
                opts, rest = p.parse_known_args(head)
                if rest or opts.command:
                    command = join([*rest,*opts.command])
                    raise ValueError(f"put -- before COMMAND: bin/agent check -- {command}")
                raise ValueError(f"expected {p.usage}; example: bin/agent check -- cargo test")
            opts = p.parse_args(head)
            from capture import check
            sys.exit(check(argv,opts.timeout,raw=opts.raw,force=opts.force))
        if sys.argv[1:2]==["data"]:
            from data import run as data
            opts = data_options(sys.argv[2:])
            if opts.extra_sql:
                raise ValueError('pass SQL with --sql: bin/agent data FILE --sql "SELECT ..."')
            if not 32<=opts.budget<=8000 or not 1<=opts.limit<=400:
                raise ValueError("budget 32..8000, limit 1..400")
            budget = opts.budget
            sys.stdout.write(render(data(opts),budget))
            return
        budget = find_budget(sys.argv[1:], budget)
        # PERF: GC1 — records are plain trees, so a one-shot query only pays for collection; tests/retrieval_perf.py.
        import gc
        gc.disable()
        here = os.getcwd()
        args = plain(sys.argv[1:]) or arguments()
        budget = min(8000,max(32,args.budget))
        id_limit = args.limit if args.op=="doc-impact" else None
        try:
            text = present(run(args),budget,args.json,id_limit=id_limit)
        except failures() as error:
            if not repaired(error):
                raise
            os.chdir(here)
            text = present(run(plain(sys.argv[1:]) or arguments()),budget,args.json,id_limit=id_limit)
        sys.stdout.write(text)
    except KeyboardInterrupt:
        sys.exit(130)
    except failures() as error:
        head, _ = split_dash(sys.argv[1:])
        want_json = sys.argv[1:2] not in (["run"],["check"],["data"]) and "--json" in head
        hint = error.hint if isinstance(error,Ambiguous) else ""
        pages = sys.modules.get("pages")
        if pages and isinstance(error, pages.BudgetTooSmall) and (not want_json or head[:2]==["links","doc-impact"]):
            budget = max(budget, 128)
        sys.stderr.write(present(["agent: "+str(error)+hint],budget,want_json,True))
        sys.exit(2)
