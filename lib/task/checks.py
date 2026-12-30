"""Running the project's check and a task's proof, and telling new problems from old ones."""

import contextlib
import hashlib
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import signal
import subprocess
import sys
import tempfile
import time

sys.path.append(str(Path(__file__).resolve().parent.parent))
import closed
import copies
from copies import hide, ignored, inside_submodules, set_apart
from repo import CONFIG, DEFAULTS, Stop, dirty, event, fault_task, find, git, git_in, names, now, parse_config, read_config, repairing, short, started

AGENT = str(Path(__file__).resolve().parents[2] / "bin/agent")
TIMED_OUT = 124
CANNOT_RUN = (126, 127)     # What a shell answers when the command itself is missing.
MISSING = re.compile(r"No module named|MODULE_NOT_FOUND|command not found|\bsh: .*: not found|executable file not found|is not recognized", re.I)
RAN = re.compile(r"\b(\d+ (passed|failed|tests?)|FAIL|FAILED|PASS)\b")
IMAGE = re.compile(r"[^\s'\"()<>=\[\]]+\.(?:png|jpe?g|webp|gif|svg)\b", re.I)
PROBLEM = re.compile(r"error|fail|panic|warning|exception|not ok|traceback|fatal|abort|killed|cannot|unable|denied|missing|"
                     r"undefined|unresolved|not found|no module|no such|refused|✗|✘|✕|✖|×|●|"
                     # A crash, and lines that only say where.
                     r"segmentation|core dumped|\bsig(?:segv|abrt|bus|ill|fpe|kill)\b|exit success|^(?: *--> *)?[^\s:]+\.\w+:\d|^/\S+\.\w+$", re.I)
BAD = r"(?:errors?|warnings?|problems?|fail\w*)"
LABEL = r"(?<!\bexpected )\b(?:errors|warnings|problems|failures|failed|fail)(?::? +|=)"
BAD_COUNT = re.compile(rf"\b(?P<one>\d+) (?!expected )(?:\w+ )?{BAD}\b|{LABEL}(?P<other>\d+)\b", re.I)
TALLY = re.compile(rf"[,;|]? *(?:# (?:\w+ )?{BAD}\b|{LABEL}#)", re.I)  # `2 failed, 1 error` becomes `1 failed` when some are fixed.
# What differs between two runs of the same code: times, folders, addresses, and every number that stands alone.
# A number in a name stays, as in case_1, E0308 or test_add[2-3].
VARIES = re.compile(r"(?<=/nix/store/)[0-9a-z]{32}|\d{4}-\d\d-\d\d[T ]\d\d[:_]\d\d(?:[:_]\d\d)?\S*|(?:/tmp|/dev/shm|/var/folders)/[^\s:'\"]+|0x[0-9a-f]+|"
                    r"(?:< ?)?\b(?:\d+(?:\.\d+)? ?(?:h|m|min|minutes?|s|secs?|seconds?|ms|[µun]s)\b ?)+(?:\(\d+:\d\d:\d\d\) ?)?|\[gw\d+\]", re.I)
NUMBER = re.compile(r"\w\[[^\]]*\]|\b\d+(?:\.\d+)?\b")
GOOD = re.compile(r"[,;|]? *# (?:pass(?:ed|ing)?|skipped|ignored|pending|todo|deselected|total|xfailed|xpassed|expected fail)\b|"
                  r"[,;|]? *\b(?:(?:skipped|expected failures)=|(?:Skipped|Incomplete|Risky): )#| *\((?:(?:, )?# (?:slow|leaky|flaky))+\)|"
                  r"^There w(?:as|ere) | \((?:run `cargo |# duplicate).*\)$", re.I)  # The first test that passes adds this.
# Success, and the progress of a build. The name in such a line may well be `returns_error`.
FINE = re.compile(r"^(?!.*FAIL).*\bPASSED\b|\.\.\. (?:ok(?: \(\d[^)]*\))?$|ignored\b)|^\[ +(?:RUN|OK) +\]|^\[ *\d+(?:%|/\d+) ?\] (?:Building|Linking|Built|Generating|Compiling) |^>>> |^\s*(?:✓|✔|√|▶|ok\b|PASS\b|Passed\b|Start +\d+: |=== (?:RUN|PAUSE|CONT|NAME)|--- PASS)|Passed +[\d.]+ sec| OK +[\d.]+ ?s\b|' passed \(|"
                  r"^warning: build failed, waiting for other jobs|^\s*Cancell?ing due to test failure|^A worker process has failed to exit gracefully|"
                  r"^\s*# Subtest: |^test\w* \([\w.]+\)$|"  # Only names of tests, before they ran.
                  r"Failures: 0, Errors: 0\b|^\S+\.py [.FEsxX]+ *(?:\[.*\])?$|^\s*(?:Compiling|Checking|Download(?:ing|ed)) \S+ v\d|"
                  r"^\s*(?:Running (?:unittests|tests/)|Doc-tests)|^\s*(?:\S*/)?(?:cc|c\+\+|gcc|g\+\+|clang(?:\+\+)?) |^test result: ok\.|^\[INFO\] Running |^\S+\.py: \d+ warnings?$|^\?\s.*\[no test files\]$|^\s*[○↓] ")
# Only passes on that a command failed, and not why.
PASSED_ON = re.compile(r"^make(?:\[\d+\])?: \*\*\* .*\] Error \d+|^error: Recipe `.*` failed|ELIFECYCLE|[Cc]ommand failed with exit code|"
                       r"^npm (?:ERR!|error) (?:Lifecycle script|code \d|errno \d|path|workspace|location|command|Exit status|Test failed|A complete log)|"
                       r"^error: script \".*\" exited with code")
FAILED = re.compile(r"(?<!due to test )\bfail(?:ed|ures?)?:? +[1-9]|\b[1-9]\d* fail(?:ed|ures?)\b", re.I)  # `PASS: 3  FAIL: 1` is no success.
REPEATED = re.compile(r"([=.*-])\1+")


class Later(Exception):
    """What to do once the worker's copy is as it was before the check."""


def run(command, cwd, minutes, log, key, watch=None):
    """Exit code, output and seconds. A command that hangs is stopped with everything it started. `watch` looks at what it runs
    each second, and what it returns stops it too."""
    log.parent.mkdir(parents=True, exist_ok=True)
    # This clock stands still while the computer sleeps.
    began, waited, note = time.monotonic(), 0, log.parent / f"running-{key}-{os.getpid()}"
    for old in log.parent.glob("running-*"):
        stop_orphan(old)
    with open(log, "w+b") as out:
        # In the closed room, whoever runs it: no window on the user's screen, and main as it is.
        process = subprocess.Popen([AGENT, "room", "only", str(log.parent.parent.parent), command], cwd=cwd, stdout=out, stderr=subprocess.STDOUT,
                                   stdin=subprocess.DEVNULL, start_new_session=True)
        try:
            note.write_text(f"{process.pid} {started(process.pid)}\n{os.getpid()} {started(os.getpid())}")
            looked = began
            while True:
                step = max(0, min(1 if watch else 60, began + waited + minutes * 60 - time.monotonic()))
                try:
                    code = process.wait(step)
                    break
                except subprocess.TimeoutExpired:
                    if watch and (why := watch(process.pid)):
                        kill(process.pid)
                        process.wait()
                        code = 1
                        out.seek(0, os.SEEK_END)
                        out.write(f"\nerror: stopped: {why}\n".encode())
                        break
                    if time.monotonic() - looked < 60 and time.monotonic() - began - waited < minutes * 60:
                        continue
                    gap, looked = time.monotonic() - looked, time.monotonic()
                    with contextlib.suppress(OSError):
                        os.utime(note)  # A sign of life, so a long check does not look like a silent worker.
                    if waited < 5 * minutes * 60 and waits_for_lock(process.pid):
                        waited += gap
                    elif time.monotonic() - began - waited >= minutes * 60:
                        kill(process.pid)
                        process.wait()
                        code = TIMED_OUT
                        out.seek(0, os.SEEK_END)
                        out.write(f"\nerror: stopped after {minutes:g} minutes\n".encode())
                        break
        except BaseException:
            kill(process.pid)
            process.wait()
            raise
        finally:
            kill(process.pid)  # What it left running would answer the next run, such as an old server.
            note.unlink(missing_ok=True)
        out.seek(0)
        return code, out.read().decode(errors="replace"), time.monotonic() - began - waited


def waits_for_lock(group):
    """Whether it stands in line for a lock, such as one build at a time. That is not the check being slow."""
    listed = subprocess.run(["ps", "-A", "-o", "pid=,ppid=,pgid=,comm="], capture_output=True, text=True).stdout.splitlines()
    listed = [line.split(None, 3) for line in listed if line.strip()]
    parents = {parent for _, parent, _, _ in listed}  # With a child, it has the lock and runs the command.
    return any(of == str(group) and os.path.basename(name.strip()) == "flock" and pid not in parents for pid, _, of, name in listed)


def kill(group):
    with contextlib.suppress(ProcessLookupError, PermissionError):
        os.killpg(group, signal.SIGKILL)


def stop_orphan(note):
    """Stop what an `agent task` that was itself killed left running. Only if it is surely the same process."""
    with contextlib.suppress(OSError, ValueError):
        (pid, when), (owner, since) = (line.split(" ", 1) for line in note.read_text().splitlines())
        if started(int(owner)) == since:
            return
        if when and started(int(pid)) == when:
            kill(int(pid))
        note.unlink(missing_ok=True)


def stop_running(repo, key):
    """Stop the check or proof of a dropped task. `agent task` itself cleans up behind it."""
    for note in (repo.home / "logs").glob(f"running-{key}-*"):
        with contextlib.suppress(OSError, ValueError, IndexError):
            owner, since = note.read_text().splitlines()[1].split(" ", 1)
            if started(int(owner)) == since:
                os.kill(int(owner), signal.SIGTERM)
                for _ in range(100):
                    if started(int(owner)) != since:
                        break
                    time.sleep(0.1)


# ---------------------------------------------------------------- comparing with main

def same_words(text, cwd):
    """A line without what differs between two runs or two folders."""
    text = VARIES.sub("#", text.replace(str(cwd), ""))
    text = NUMBER.sub(lambda found: found[0] if "[" in found[0] else "#", text)
    text = re.sub(r"([(\[]) +", r"\1", REPEATED.sub(r"\1", GOOD.sub("", text)))  # `[ 66%]` and `[100%]`
    return " ".join(text.replace("(#)", "").split())  # Some print the time only of what was slow.


def problems(text, cwd):
    """Lines that name a problem: {line: [times seen, highest number of each kind that it reports, as printed]}, the last as a list."""
    found = {}
    for line in re.sub(r"\x1b\[[0-9;]*m", "", text).splitlines():
        if PROBLEM.search(line) and (FAILED.search(line) or not FINE.search(line)):
            words = re.sub(r"(# (?:\w+ )?\w+?)s\b", r"\1", TALLY.sub("", same_words(line, cwd)))  # `1 file`, `2 files`
            entry = found.setdefault(words, [0, {}, []])
            entry[0] += 1
            if len(entry[2]) < 20 and line.strip() not in entry[2]:
                entry[2].append(line.strip())
            if re.search(r"\d passed", line):  # Another test that passes may use the same old call.
                line = re.sub(r"\d+ warnings?", "", line)
            entry[1] = most(entry[1], {re.search(BAD, each[0], re.I)[0][:4].lower(): int(each["one"] or each["other"])
                                       for each in BAD_COUNT.finditer(VARIES.sub("#", line))})  # `Failed 2.11 sec` is no count.
    return found


def most(one, other):
    return {kind: max(one.get(kind, 0), other.get(kind, 0)) for kind in {**one, **other}}


def added(ours, theirs):
    """The problems in ours that theirs does not have, or has fewer of."""
    new = []
    for key, (times, counts, lines) in ours.items():
        old_times, old_counts, old_lines = theirs.get(key, (0, {}, []))
        if times > old_times or any(count > old_counts.get(kind, 0) for kind, count in counts.items()):
            new += [line for line in lines if line not in old_lines] or lines[:1]
    return new


def known_problems(repo, book, files, base):
    """The problems main is known to have. One seen before other work landed still counts if none of that touched these files or the check:
    was it repaired since, then this change has the repair too."""
    lines, fits = book["known"].get("problems", {}), {base: True}
    for *_, at in lines.values():
        if at not in fits:
            since = names("diff", "--name-only", at, base, cwd=repo.home) if copies.within(at, base, repo.home) else None
            fits[at] = since is not None and not set(since).intersection(files) and not rules_changed(repo, at, base, since)
    return {key: entry for key, (*entry, at) in lines.items() if fits[at]}


def checking_files(repo, files):
    """The changed files that decide how work is checked: the settings, the scripts they name, and what lies beside those scripts."""
    words = [word.strip("'\"").removeprefix("./") for word in re.split(r"[\s;&|]+", repo.config["check"] + " " + repo.config["daily"])]
    if re.search(r"\b(make|just|npm|pnpm|yarn|bun)\b", " ".join(words)):  # The command itself is written in these.
        words += [name for name in files if os.path.basename(name).lower() in ("makefile", "gnumakefile", "justfile", "package.json")]
    beside = {os.path.dirname(word) for word in words if git("cat-file", "-t", f"{repo.main}:{word}", cwd=repo.home, fine=True).stdout.strip() == "blob"} - {""}
    return [name for name in files if name == CONFIG or name in words or os.path.dirname(name) in beside]


def rules_changed(repo, old, new, files):
    """Whether work is checked in another way since. Other settings, such as the number of workers, change no result."""
    check = lambda at: parse_config(git("show", f"{at}:{CONFIG}", cwd=repo.home, fine=True).stdout).get("check")
    return any(name != CONFIG or check(old) != check(new) for name in checking_files(repo, files))


def wasting(repo, cwd, pid, tests=True):
    """One sentence when what runs below this process, in this copy, costs too much."""
    top = str(cwd)
    return closed.wasted([pid, *closed.below(pid)], lambda at: top if (at + "/").startswith(top + "/") else "", str(repo.home.parent), tests)


def repair_optimized(repo, why):
    """The check is never stopped, or nothing would land. The lead gets one step: repair it."""
    with repo.book() as book:
        fault_task(book, "optimized check", f"The check or the daily check makes an optimized build, and there are {closed.OPTIMIZED}. Seen: {why}")


def check_command(repo, task, config, files, cwd, log):
    """The project's check. {files} is every changed name, deleted ones too, in as many runs as the shell can take."""
    command, minutes = config["check"], config["timeout_minutes"]
    groups, size = [[]], 0
    for name in map(shlex.quote, files if "{files}" in command else []):
        if size + len(name) > 90_000:
            groups.append([])
            size = 0
        groups[-1].append(name)
        size += len(name.encode(errors="surrogateescape")) + 1
    code, text, took, seen = 0, "", 0, []
    look = lambda pid: seen.append(wasting(repo, cwd, pid, tests=False)) or ""  # Only noted.
    for group in groups:
        one, said, seconds = run(command.replace("{files}", " ".join(group)), cwd, minutes, repo.home / "logs" / log, task["id"], look)
        code, text, took = code or one, text + said, took + seconds
    if len(groups) > 1:
        (repo.home / "logs" / log).write_text(text)
    if why := next(filter(None, seen), ""):
        repair_optimized(repo, why)
    return code, text, took


def check(repo, task, files, cwd, base):
    """None when the change adds no problem that main does not already have, else what it broke."""
    config = repo.config
    with repo.book() as book:
        repair = repairing(book, task)
    if repair and (cwd / CONFIG).is_file():  # It may have to change the check itself. The judge is told.
        config = {**DEFAULTS, **read_config(cwd / CONFIG)}
    remark(repo, task, "" if config["check"] else "This project has no check, so nothing was tested.")
    if not config["check"]:
        return None
    log = f"check-{task['id']}.log"  # By task, so it is still there when the next one is built in the same copy.
    before = set(dirty(cwd))
    state = fingerprint(cwd, before)
    usual = usual_seconds(repo)
    print("agent task: running the project's check" + (f", usually {usual / 60:.0f} min" if usual > 90 else ""), file=sys.stderr)
    with remember_made(repo, task, cwd, before):
        code, text, took = check_command(repo, task, config, files, cwd, log)
    with repo.book() as book:
        if not code and any(e.get("state") == state and e["code"] for e in book["events"] if e["kind"] == "check"):
            event(book, "flaky")
        event(book, "check", seconds=took, code=code, state=state)
    if not code:
        return None
    ours = problems(text, cwd)
    nothing_new = f"{repo.main} already fails its own check. This adds no new problem, but the check did not show that it works."
    differs = lambda other: "" if other in (code, None) else f" It ended with exit {code} here and {other} on {repo.main}: did it stop early?"
    names_one = lambda found: any(not PASSED_ON.search(lines[0]) for _, _, lines in found.values())
    named = names_one(ours)
    crashed = code < 0 or 128 < code < 160  # Stopped by a signal, so the rest of the check did not run.

    def all_known():
        with repo.book() as book:
            known = known_problems(repo, book, files, base)
            code_known = book["known"].get("code")
        if not named or crashed or code in (TIMED_OUT, *CANNOT_RUN) or added(ours, known):
            return False
        remark(repo, task, nothing_new + differs(code_known))
        return True

    if all_known():
        return None
    # Is it ours, or was main already like this?
    with repo.lock("base", task=task):
        if all_known():  # Another worker found out meanwhile.
            return None
        clean = repo.slots / "base"
        copies.prepare(repo, clean, base, keep=False)
        print("agent task: the check failed. Checking whether main fails the same way", file=sys.stderr)

        def on_main(again):
            for name in again:  # Or `make` would not build them again there, and say nothing of their old warnings.
                with contextlib.suppress(OSError):
                    os.utime(clean / name, follow_symlinks=False)
            code_main, text_main = 0, ""
            for choice in range(2):  # A name that only the change has would make main look broken.
                old = stand_ins(clean, files, choice) if "{files}" in config["check"] else files
                if old or code in CANNOT_RUN:
                    code_main, text_main, _ = check_command(repo, task, config, old, clean, "check-main.log")
                if not any(name in text_main for name in set(old) - set(files)):
                    break  # Otherwise the stand-in has problems of its own, which could hide those of the new file.
            return code_main, text_main

        code_main, text_main = on_main(files)
        blamed = added(ours, problems(text_main, clean)) if code_main not in (0, TIMED_OUT) else []
        if blamed and all(re.search("warning", line, re.I) and not any(os.path.basename(name) in line for name in files) for line in blamed):
            code_main, text_main = on_main(names("ls-files", cwd=clean))  # Only warnings elsewhere: maybe this copy built what was built there before.
    theirs = problems(text_main, clean)
    new = added(ours, theirs)
    if code_main == TIMED_OUT:
        needs_repair(repo, task, "slow check", f"The check does not finish within {repo.config['timeout_minutes']} minutes, even on {repo.main}, "
                     "so nothing can be checked. Make it faster, or test only what {files} can affect.")
    elif code_main in CANNOT_RUN or code_main and cannot_start(text_main):  # The worker may have installed in its copy what is missing there.
        needs_repair(repo, task, "check cannot run", f"The check cannot run in a fresh copy of {repo.main}, so nothing can be checked: "
                     f"{short(copies.tail(text_main, 2), 200)}\nLet the `check` in {CONFIG} first install or build what git does not hold.")
    elif code_main:
        # A repair's new check may only need what main does not have yet. That is no fault of main.
        with repo.book() if config["check"] == repo.config["check"] else contextlib.nullcontext({"events": [], "known": {}}) as book:
            event(book, "main fails", text=short(next((lines[0] for _, _, lines in theirs.values()), copies.tail(text_main, 1)), 200))
            book["known"]["code"], known = code_main, book["known"].setdefault("problems", {})
            for key, (times, counts, lines) in theirs.items():
                old = known.pop(key, [""])
                old = old if old[-1] == base else [0, {}, []]
                known[key] = [max(times, old[0]), most(counts, old[1]), list(dict.fromkeys([*old[2], *lines]))[:20], base]
            recent = list(dict.fromkeys(at for *_, at in known.values()))[-10:]
            book["known"]["problems"] = {key: entry for key, entry in known.items() if entry[-1] in recent}
        if not new and code != TIMED_OUT and not (crashed and code != code_main):
            alike = lambda output, folder: [same_words(line, folder) for line in output.splitlines()]
            if named or alike(text, cwd) == alike(text_main, clean):
                remark(repo, task, nothing_new + differs(code_main))
                return None
            if not names_one(theirs):  # Else what is unnamed here, such as a wrong format, is new.
                needs_repair(repo, task, "main fails", f"{repo.main} fails its own check without naming a problem, so new problems cannot be told "
                             f"from old ones. It ends with: {short(copies.tail(text_main, 2), 200)}")
    if wrote := rewritten(cwd, before):
        folder = set_apart(repo, task, cwd, wrote)
    telling = [] if all(map(PASSED_ON.search, new)) else new
    shown = "\n".join("  " + line[:220] for line in telling[:20]) or copies.tail(text)
    return (f"{shown}\nEverything: {repo.home / 'logs' / log}"
            + (f"\nThese changed while the check ran, and were put back: {', '.join(wrote[:10])}. The new versions are in {folder}" if wrote else "")
            + tell_made(repo, task))


def cannot_start(text):
    """A tool that is not installed says so in a few lines. A long output that mentions it comes from a check that did run."""
    return bool(MISSING.search(text)) and not RAN.search(text) and len(text.splitlines()) < 25


def stand_ins(clean, files, choice=0):
    """The names main has. For a new file, the nearest one of its kind, so that main's check does the same steps."""
    if all(os.path.lexists(clean / name) for name in files):
        return files
    kinds = {}
    for name in names("ls-files", cwd=clean):
        for place in ((os.path.dirname(name), Path(name).suffix), Path(name).suffix, None):
            kinds.setdefault(place, []).append(name)
    found = []
    for name in files:
        folder, kind = os.path.dirname(name), Path(name).suffix
        while not os.path.lexists(clean / name) and folder and (folder, kind) not in kinds:
            folder = os.path.dirname(folder)
        found.append(name if os.path.lexists(clean / name) else (kinds.get((folder, kind)) or kinds.get(kind) or kinds.get(None, [None]))[-choice])
    return list(dict.fromkeys(name for name in found if name))


def fingerprint(cwd, unsaved):
    """The same for the same files, saved or not."""
    seen = hashlib.sha1(git("rev-parse", "HEAD^{tree}", cwd=cwd).encode())
    for name in sorted(unsaved):
        seen.update(name.encode(errors="replace") + ((cwd / name).read_bytes() if (cwd / name).is_file() else b""))
    return seen.hexdigest()


def remark(repo, task, text, also=False):
    """What `done` and the judge must know about the check."""
    with repo.book() as book:
        own = find(book, task["id"])
        own["unchecked"] = " ".join(dict.fromkeys(filter(None, [own.get("unchecked") if also else "", text])))


@contextlib.contextmanager
def remember_made(repo, task, cwd, before):
    """New files that a check or proof writes are left out of the work."""
    unseen, inside, ended = set(ignored(cwd)), inside_submodules(cwd), False
    try:
        yield
        ended = True
    finally:  # Also when it is stopped from outside, or the next `done` would take these files for the worker's.
        if new := inside_submodules(cwd) - inside:
            hide(cwd, new)
            print("New files that it wrote inside submodules are left out: " + short(", ".join(sorted(f"{module}/{name}" for module, name in new)), 300)
                  + "\nPart of the work? `git add -f` them inside the submodule.", file=sys.stderr)
        made, hidden = set(dirty(cwd)) - before, set(ignored(cwd)) - unseen
        wrote = rewritten(cwd, before) if made else []
        made -= set(wrote)
        if made or hidden:
            with repo.book() as book:
                own = find(book, task["id"])
                own["made"] = sorted(made.union(own.get("made", [])))
                own["ignored"] = sorted(hidden.union(own.get("ignored", [])))
        if wrote and not ended:
            print(f"These changed while it ran, and were put back: {', '.join(wrote[:10])}. The new versions are in {set_apart(repo, task, cwd, wrote)}", file=sys.stderr)


def tell_made(repo, task):
    """Say once which new files will be left out."""
    with repo.book() as book:
        own = find(book, task["id"])
        new = [name for name in own.get("made", []) if name not in own.get("told_made", [])]
        own["told_made"] = [*own.get("told_made", []), *new]
    return (f"\nNew files, written while the check or proof ran: {short(', '.join(new), 600)}\n"
            f"Part of the work? {git_in(repo.slot(own['slot']))} add FILE. Otherwise `done` leaves them out.") if new else ""


def rewritten(cwd, before):
    """Files that git knows and that changed since."""
    return sorted(set(names("diff", "--name-only", "HEAD", cwd=cwd)) - before)


def usual_seconds(repo):
    with repo.book() as book:
        times = sorted(each["seconds"] for each in book["events"] if each["kind"] == "check" and each["code"] not in CANNOT_RUN)[-9:]
    return times[len(times) // 2] if times else 0


def needs_repair(repo, task, fault, text):
    """This task is finished but cannot be checked. It waits for the repair, and nobody is blamed."""
    with repo.book() as book:
        if repairing(book, task):  # Repairs never wait for each other.
            return
    raise Later(repo, task, fault, text)


def wait_for_repair(repo, task, fault, text):
    with repo.book() as book:
        dropped = next((each for each in reversed(book["tasks"]) if each.get("fault") == fault), {"state": ""})
        if dropped["state"] == "dropped":
            copies.put_back(repo, book, task, "asking", about=dropped["id"], only="wish", put=0, finished=find(book, task["id"]).get("said", ""),
                            question=f"{text} You dropped the repair, task {dropped['id']}. This work cannot land without it. "
                                     "Repair it after all, or drop this one too?")
    if dropped["state"] == "dropped":
        raise Stop(f"{text}\nThe user dropped the repair of that, so the user is asked. Your work is kept. Report and stop.")
    with repo.book() as book:
        repair = fault_task(book, fault, text)
    with repo.book() as book:
        copies.put_back(repo, book, task, "open", needs=repair["id"], finished=find(book, task["id"]).get("said", ""))
    raise Stop(f"{text}\nTask {repair['id']} repairs that first. Your work is kept and lands after it. Report and stop.")


# ---------------------------------------------------------------- proofs

def keep_pictures(repo, text, cwd, label, fresh=lambda file: True):
    """Copies of the pictures a text names, so they stay as they were."""
    kept, folder = [], repo.home / "pictures"
    for name in dict.fromkeys(IMAGE.findall(text)):
        source = Path(cwd, name.removeprefix("file://")).expanduser()
        if source.is_file() and fresh(source) and len(kept) < 6 and source.stat().st_size < 30e6:
            folder.mkdir(parents=True, exist_ok=True)
            target = folder / f"{label}-{len(kept) + 1}{source.suffix.lower()}"
            shutil.copyfile(source, target)
            kept.append(str(target))
    return kept


LONG = closed.LONG  # Seconds. A run that takes this long is not for trying things out.


def proof_of(repo, task, cwd):
    """What this proof would be about: the command, and the content of all that the task changed. Nothing when that cannot be told."""
    with tempfile.TemporaryDirectory() as folder:
        env, index = {"GIT_INDEX_FILE": f"{folder}/index"}, copies.git_file(cwd, "index")
        if index.exists():
            shutil.copyfile(index, env["GIT_INDEX_FILE"])
        made = [f":(exclude,literal){name}" for name in task.get("made", [])]
        base = git("merge-base", repo.main, "HEAD", cwd=cwd, fine=True).stdout.strip()
        if not base or git("add", "-A", "--", ".", *made, cwd=cwd, fine=True, env=env).returncode:
            return ""
        changed = git("diff-index", "--cached", "--no-renames", base, cwd=cwd, env=env)
    return hashlib.sha1("\n".join([task["proof"], *(" ".join(line.split(" ")[1::2]) for line in changed.splitlines())]).encode(errors="replace")).hexdigest()


def last_proof(repo, task):
    with contextlib.suppress(OSError, ValueError):
        return json.loads((repo.home / "logs" / f"{task['id']}-last.json").read_text())
    return {}


def same_again(repo, task, cwd):
    """The result of the last run, when the same run would only cost time: it went well or takes long, and nothing changed since."""
    last = last_proof(repo, task)
    return last if last and (not last["shown"]["code"] or last["seconds"] >= LONG) and last["about"] == proof_of(repo, task, cwd) != "" else {}


def take_proof(repo, task, cwd, label, again=True, cut=0):
    """Run the proof. Files it creates are remembered, so `done` leaves them out of the work. With `cut`, it is stopped after that many seconds."""
    if not again and (last := same_again(repo, task, cwd)):
        return {**last["shown"], "pictures": keep_pictures(repo, " ".join(last["shown"]["pictures"]), cwd, f"{task['id']}-{label}")}
    before = set(dirty(cwd))
    own, began = task.get("slot") and cwd == repo.slot(task["slot"]), now()
    unseen = set(ignored(cwd))
    with remember_made(repo, task, cwd, before) if own else contextlib.nullcontext():
        minutes = min(repo.config["timeout_minutes"], cut / 60) if cut else repo.config["timeout_minutes"]
        stopped = []

        def watch(pid):
            why = wasting(repo, cwd, pid, tests=not task.get("fault"))  # A repair of the check may have to run it all.
            stopped.extend(filter(None, [why]))
            return why

        code, text, seconds = run(task["proof"], cwd, minutes, repo.home / "logs" / f"{task['id']}-{label}.log", task["id"], watch)
    # A reference, or a picture of an earlier run, does not show how it is now. A picture that is itself the work does.
    work = {cwd / name for name in before.union(names("diff", "--name-only", repo.main, cwd=cwd)).difference(task.get("made", []))}
    fresh = lambda file: file.stat().st_mtime > began - 0.05 or file in work
    shown = {"code": code, "text": copies.tail(text), "pictures": keep_pictures(repo, text + " " + task["proof"], cwd, f"{task['id']}-{label}", fresh)}
    if cwd == repo.slot("build"):  # The next proof there may not lean on this one. A build cache may stay.
        for name in set(ignored(cwd)) - unseen:
            if not (cwd / name / "CACHEDIR.TAG").exists():
                copies.remove(cwd / name)
    if not cut and not stopped and code not in (TIMED_OUT, *CANNOT_RUN) and task.get("kind") != "speed":  # A measurement takes long on purpose.
        with repo.book() as book:
            event(book, "proof", seconds=seconds)
    if own and code != TIMED_OUT:  # A run that was cut off tells nothing about the whole.
        with repo.book() as book:
            made = find(book, task["id"]).get("made", [])
        (repo.home / "logs" / f"{task['id']}-last.json").write_text(json.dumps({"about": proof_of(repo, {**task, "made": made}, cwd), "seconds": seconds, "shown": shown}))
    return shown
