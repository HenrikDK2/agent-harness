#!/usr/bin/env python3
"""Offline end-to-end harness benchmark.

From the harness root, run ``python3 tests/taskperf.py e5f841f`` and repeat
with the candidate SHA. Use the same host, PATH, TMPDIR, and pair count
(default 20); ``--samples`` includes the raw samples. Use Linux with
pidfd/procfs, Git, awk, and Python 3.12+ on PATH with the already-installed
pins from lib/requirements.txt. Cargo is simulated; no downloads.

Cold = empty harness index/artifact cache; warm = immediate replay with the
same cache, new task session and ledger, no OS cache eviction. Fixture setup,
validation on the host side, and archive extraction are outside timing.
Linux wait4 CPU/RSS and /proc/PID/io include waited-for descendants. RSS is
the largest process peak, not the sum of concurrent processes. Logical I/O
includes pipes; storage I/O is kernel read_bytes/write_bytes. Calls and bytes
measure the scripted visible tool surface, not child-process count.
"""

import argparse
from collections import defaultdict
from io import BytesIO
import json
import math
import os
from pathlib import Path
import re
import selectors
import shlex
import shutil
import signal
import statistics
import subprocess
import sys
import tarfile
import tempfile
import time


SOURCE = "src/lane_37.rs"
DOC = "docs/procedure_29.md"
FILES = 145
SPAN = "50-53"
FACT = "Late ACKs wait 17 ticks before quarantine."
GOAL = "Identify the barrier rule, diagnose its failed check, and reconcile resumed evidence"
NEXT = "Confirm the same rule after context reset"
NEEDLE = "fixture marker: barrier observed 19 ticks, expected 17"
PASS = ["cargo", "test", "--lib", "--offline", "settle_barrier"]
FAIL = ["cargo", "test", "--lib", "--offline", "fails_late_ack"]
CARGO = f"""#!/bin/sh
set -eu
[ "$#" = 4 ] && [ "$1 $2 $3" = "test --lib --offline" ] &&
    [ "$CARGO_NET_OFFLINE" = true ] || exit 98
case "$4" in
    settle_barrier) outcome=ok; status=ok; counts='1 passed; 0 failed'; rc=0 ;;
    fails_late_ack) outcome=FAILED; status=FAILED; counts='0 passed; 1 failed'; rc=101 ;;
    *) exit 98 ;;
esac
printf '   Compiling lane_fixture v0.1.0\\n' >&2
printf 'running 1 test\\n'
awk 'BEGIN {{for (i=0;i<1024;i++) printf "DEBUG lane progress %04d: queue, tick, elapsed and acknowledgement recorded for replay\\n",i}}'
if [ "$rc" = 101 ]; then
    printf '%s\\n' '{NEEDLE}'
    printf 'thread \\"fails_late_ack\\" panicked at src/lane_37.rs:9:\\nassertion failed: late acknowledgement limit\\n'
fi
printf 'test %s ... %s\\n' "$4" "$outcome"
printf 'test result: %s. %s; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\\n' "$status" "$counts"
exit "$rc"
"""


def require(condition, evidence):
    if not condition:
        raise RuntimeError(evidence)


def checked(args, cwd, env):
    result = subprocess.run(args, cwd=cwd, env=env, capture_output=True, timeout=30)
    require(result.returncode == 0, f"{shlex.join(map(str, args))}: {result.returncode} {result.stderr[-500:]!r}")
    return result.stdout


def git(cwd, env, *args):
    return checked(["git", "--no-replace-objects", *args], cwd, env)


def setup(repo, env):
    repo.mkdir()
    (repo / ".gitignore").write_text("target/\n")
    (repo / "src").mkdir()
    (repo / "docs").mkdir()
    for i in range(96):
        body = f"// Lane {i}: packet movement in the settlement queue.\n"
        for j in range(12):
            body += (
                f"pub fn lane_{i}_{j}(tick: u64, pending: u64) -> u64 {{\n"
                f"    tick.saturating_add(pending).min({101+i+j})\n"
                "}\n\n"
            )
        if i == 37:
            body += (
                "pub fn settle_barrier(elapsed: u64) -> bool {\n"
                "    const QUARANTINE_TICKS: u64 = 17;\n"
                "    elapsed >= QUARANTINE_TICKS\n"
                "}\n"
            )
        (repo / f"src/lane_{i:02}.rs").write_text(body)
    for i in range(48):
        body = f"# Procedure {i}\n\nRouting notes for lane {i}.\n\n"
        for j in range(12):
            body += f"## Queue step {i}.{j}\n\nCheck the queue counters before opening the lane.\n\n"
        if i == 29:
            body += f"## Late acknowledgement\n\n{FACT}\n"
        (repo / f"docs/procedure_{i:02}.md").write_text(body)
    git(repo, env, "init", "-q", "--initial-branch=taskperf")
    git(repo, env, "add", ".")
    git(repo, env, "-c", "user.name=Task Perf", "-c", "user.email=taskperf@example.invalid",
        "commit", "-qm", "Pin workload fixture")
    require(Path(os.fsdecode(git(repo, env, "rev-parse", "--show-toplevel")).strip()) == repo, repo)
    return git(repo, env, "rev-parse", "HEAD").decode().strip()


def measured(argv, repo, env):
    """Capture merged stdout; collect non-perturbed I/O from the unreaped child."""
    start = time.perf_counter_ns()
    with subprocess.Popen(argv, cwd=repo, env=env, stdout=subprocess.PIPE,
                          stderr=subprocess.STDOUT, start_new_session=True) as proc:
        pidfd = os.pidfd_open(proc.pid)
        try:
            with selectors.DefaultSelector() as selector:
                selector.register(proc.stdout, selectors.EVENT_READ, "pipe")
                selector.register(pidfd, selectors.EVENT_READ, "pid")
                deadline = time.monotonic() + 30
                chunks = []
                total = 0
                while selector.get_map():
                    events = selector.select(max(0, deadline - time.monotonic()))
                    require(events and time.monotonic() < deadline, f"timeout: {argv}")
                    for key, _ in events:
                        if key.data == "pid":
                            selector.unregister(key.fileobj)
                        elif chunk := os.read(key.fd, 65536):
                            total += len(chunk)
                            require(total <= 8000, f"output exceeded host cap: {argv}")
                            chunks.append(chunk)
                        else:
                            selector.unregister(key.fileobj)
            end = time.perf_counter_ns()
            usage = {
                key: int(value)
                for key, value in (line.split(":") for line in Path(f"/proc/{proc.pid}/io").read_text().splitlines())
            }
            _, status, resources = os.wait4(proc.pid, 0)
            proc.returncode = os.waitstatus_to_exitcode(status)
        except BaseException:
            try:
                os.killpg(proc.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            raise
        finally:
            os.close(pidfd)
    raw = b"".join(chunks)
    return proc.returncode, raw.decode(), {
        "wall_ms": (end-start)/1e6,
        "cpu_ms": 1000*(resources.ru_utime+resources.ru_stime),
        "peak_rss_kib": resources.ru_maxrss,
        "read_calls": usage["syscr"],
        "write_calls": usage["syscw"],
        "read_bytes": usage["rchar"],
        "write_bytes": usage["wchar"],
        "storage_read_bytes": usage["read_bytes"],
        "storage_write_bytes": usage["write_bytes"],
        "tool_calls": 1,
        "output_bytes": len(raw),
    }


def workload(repo, head, archive, env, cold):
    metrics = defaultdict(list)

    def call(command, *args, rc=0, has=()):
        argv = [str(archive / "bin" / command), *args]
        result, text, usage = measured(argv, repo, env)
        require(result == rc, f"{command} {shlex.join(args)}: expected exit {rc}, got {result}: {text[-1200:]}")
        for item in has:
            require(item in text, f"{command} {shlex.join(args)}: missing {item!r}: {text[-1200:]}")
        for key, value in usage.items():
            metrics[key].append(value)
        return text

    require(git(repo, env, "rev-parse", "HEAD").decode().strip() == head
            and not git(repo, env, "status", "--porcelain"), "fixture HEAD changed or dirty before workload")
    index = call("agent", "index", "refresh", has=(f"files={FILES}",))
    require(re.search(r"\bparser=\d+-ts0\.25\.2-rs0\.24\.0(?=\s|$)", index),
            f"pinned Rust parser not active: {index}")
    counts = re.search(r"\bparsed=(\d+) changed=(\d+)", index)
    require(counts and tuple(map(int, counts.groups())) == ((FILES, FILES) if cold else (0, 0)), index)
    legacy = (archive/"bin/branch").is_file()
    def branch(*args, rc=0, has=()):
        return call("branch", *args, rc=rc, has=has) if legacy else call("agent", "branch", *args, rc=rc, has=has)
    branch("init", "--force", "--paths", f"{SOURCE},{DOC}", GOAL, shlex.join(PASS))
    session = ("--session", "auto")
    lookup = ("range", SOURCE, SPAN, *session) if legacy else ("analyze", "range", SOURCE, SPAN, *session)
    call("agent", "symbol", "settle_barrier", ".", "--limit", "3", has=(SOURCE, "settle_barrier"))
    call("agent", "section", "Late acknowledgement", ".", "--subtree", has=(DOC, FACT))
    call("agent", *lookup, has=("settle_barrier", "QUARANTINE_TICKS: u64 = 17"))
    call("agent", *lookup, has=("unchanged; --repeat to reread",))
    call("agent", *(("note",) if legacy else ("session", "note")), *session, "--focus", GOAL, "--fact", FACT, "--next", NEXT, has=("saved",))
    failure = call("agent", "run", "--format", "cargo-test", "--", *FAIL, rc=101,
                   has=("FAILED log=", "exit=101 signal=0 complete=true", head,
                        "passed=0 failed=1 ignored=0", "assertion failed: late acknowledgement limit"))
    require(NEEDLE not in failure, "fixture marker visible without log recovery")
    fail_id = receipt(failure)
    call("agent", "log", "find", NEEDLE, fail_id, has=(f"{fail_id}:1027 {NEEDLE}",))
    meta = json.loads(call("agent", "log", "read", fail_id))
    require(meta["sha"] == head and meta["status"] == "FAILED" and meta["clean"]
            and meta["complete"] and meta["exit"] == 101 and meta["bytes"] > 8000
            and meta["lines"] > 400 and meta["argv"] == FAIL, "failed capture metadata mismatch")
    success = call("agent", "run", "--format", "cargo-test", "--", *PASS,
                   has=("PASS log=", "exit=0 signal=0 complete=true", head, "passed=1 failed=0 ignored=0"))
    pass_id = receipt(success)
    # Historical archives predate receipts. Exercise each revision's own protocol.
    branch_src = archive/"bin/branch" if legacy else archive/"lib/branch.py"
    proof = ("--receipt", pass_id) if "--receipt" in branch_src.read_text() else ()
    branch("round", "--sha", head, *proof, "runner", "PASS", shlex.join(PASS))
    call("agent", *(("snapshot",) if legacy else ("session", "snapshot")), *session, has=(GOAL, FACT, NEXT, f"range {SOURCE} {SPAN}"))
    call("agent", "log", "resume", fail_id,
         has=(f"candidate {head}", "blockers: artifact mismatch", "next: resolve blockers"))
    call("agent", "log", "resume", pass_id,
         has=(f"candidate {head}", "blockers: none recorded", f"verified: {shlex.join(PASS)}",
              f"log: {pass_id}", "next: request pinned review"))
    call("agent", *lookup, has=("settle_barrier", "QUARANTINE_TICKS: u64 = 17"))
    require(git(repo, env, "rev-parse", "HEAD").decode().strip() == head
            and not git(repo, env, "status", "--porcelain"), "fixture HEAD changed or dirty after workload")
    return {key: (max(values) if key == "peak_rss_kib" else sum(values)) for key, values in metrics.items()}


def receipt(output):
    match = re.search(r"\blog=([a-f0-9]{32})\b", output)
    require(match, f"no receipt: {output}")
    return match[1]


def summarize(samples):
    def percentiles(values):
        return {"median": round(statistics.median(values), 3),
                "p95": round(sorted(values)[math.ceil(.95*len(values))-1], 3)}
    return {key: percentiles([row[key] for row in samples]) for key in samples[0]}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("sha", help="local harness commit (full or abbreviated SHA)")
    parser.add_argument("--pairs", type=int, default=20)
    parser.add_argument("--samples", action="store_true", help="include raw sample metrics in JSON")
    opts = parser.parse_args()
    require(re.fullmatch(r"[a-fA-F0-9]{7,64}", opts.sha) and opts.pairs >= 1, "expected local SHA and positive sample count")
    require(hasattr(os, "pidfd_open") and Path("/proc/self/io").is_file(), "Linux pidfd/procfs required")
    origin = Path.cwd()
    offline = {**os.environ, "GIT_NO_LAZY_FETCH": "1", "GIT_TERMINAL_PROMPT": "0", "GIT_CONFIG_NOSYSTEM": "1"}
    offline = {key: value for key, value in offline.items()
               if not key.startswith("GIT_") or key in ("GIT_NO_LAZY_FETCH", "GIT_TERMINAL_PROMPT", "GIT_CONFIG_NOSYSTEM")}
    offline["GIT_CONFIG_GLOBAL"] = os.devnull
    actual = git(origin, offline, "rev-parse", "HEAD").decode().strip()
    sha = git(origin, offline, "rev-parse", "--verify", f"{opts.sha}^{{commit}}").decode().strip()
    require((origin / "bin/agent").is_file(), "run from the harness checkout root")
    with tempfile.TemporaryDirectory(prefix="taskperf-") as temp:
        work = Path(temp).resolve()
        archive, repo, shim = (work / name for name in ("archive", "fixture", "shim"))
        for d in (archive, shim, work / "home", work / "scratch"):
            d.mkdir()
        env = dict(offline, PATH=f"{shim}:{offline['PATH']}", LC_ALL="C", TZ="UTC", HOME=str(work / "home"),
                   TMPDIR=str(work / "scratch"), CARGO_NET_OFFLINE="true", CARGO_INCREMENTAL="0",
                   AGENT_ROLE="runner", AGENT_HARNESS_NO_SYNC="1", GIT_AUTHOR_DATE="2026-01-01T00:00:00Z",
                   GIT_COMMITTER_DATE="2026-01-01T00:00:00Z")
        for flag in ("PYTHONPATH", "PYTHONHOME", "RIPGREP_CONFIG_PATH"):
            env.pop(flag, None)
        archive_dirs = ("bin", "lib") if "lib" in git(origin, offline, "ls-tree", "--name-only", sha).decode().splitlines() else ("bin",)
        with tarfile.open(fileobj=BytesIO(git(origin, offline, "archive", sha, *archive_dirs))) as tar:
            tar.extractall(archive, filter="data")
        (shim / "cargo").write_text(CARGO)
        (shim / "cargo").chmod(0o755)
        for tool in ("git", "python3", "awk"):
            require(shutil.which(tool, path=env["PATH"]), f"missing {tool}")
        require(shutil.which("cargo", path=env["PATH"]) == str(shim / "cargo"), "Cargo shim inactive")
        checked(["python3", "-IB", "-c", "import tree_sitter, tree_sitter_rust"], work, env)
        head = setup(repo, env)
        groups = {"cold": [], "warm": []}
        print(f"pwd={origin} HEAD={actual} archived={sha} fixture={head} pairs={opts.pairs}", file=sys.stderr)
        print("command=" + shlex.join(sys.argv), file=sys.stderr)
        for i in range(opts.pairs):
            cache = work / f"cache{i:02}"
            require(not cache.exists(), f"cold cache exists: {cache}")
            for label, cold in (("cold", True), ("warm", False)):
                groups[label].append(workload(repo, head, archive,
                    dict(env, XDG_CACHE_HOME=str(cache), OPENCODE_SESSION_ID=f"taskperf-{label}"), cold))
            shutil.rmtree(cache)
        result = {"sha": sha, "fixture_sha": head, "pairs": opts.pairs, "cold": summarize(groups["cold"]),
                  "warm": summarize(groups["warm"])}
        if opts.samples:
            result["samples"] = groups
        print(json.dumps(result, indent=2))


if __name__ == "__main__":
    try:
        main()
    except (RuntimeError, ValueError, OSError, subprocess.SubprocessError) as error:
        print(f"BLOCKED {error}", file=sys.stderr)
        sys.exit(1)
