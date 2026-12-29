"""Running the project's check and a task's proof, and telling new problems from old ones."""

import contextlib
import hashlib
import os
from pathlib import Path
import re
import shlex
import shutil
import signal
import subprocess
import sys

import copies
from repo import Stop, dirty, event, fault_task, git, now, short

TIMED_OUT = 124
IMAGE = re.compile(r"[^\s'\"()<>=\[\]]+\.(?:png|jpe?g|webp|gif|svg)\b", re.I)
PROBLEM = re.compile(r"error|fail|panic|warning|exception|not ok|traceback|fatal|abort|killed|cannot|unable|denied|missing|"
                     r"undefined|unresolved|not found|no module|no such|refused|✗|✘", re.I)
BAD = r"(?:errors?|warnings?|problems?|fail\w*)"
COUNT = re.compile(rf"\b(\d+)(?= (?:\w+ )?(?:{BAD}|tests?|pass\w*|ignored|skipped|measured|filtered|ok)\b)", re.I)
BAD_COUNT = re.compile(rf"\b(\d+) (?:\w+ )?{BAD}\b", re.I)
# What differs between two runs of the same code: places, times, addresses. Other numbers can be names: case_1, case_2.
VARIES = re.compile(r"(?<=:)\d+(?::\d+)?\b|(?<=line )\d+|\b\d+(?:\.\d+)?(?= ?(?:ms|s|secs?|seconds?|m|min|minutes?)\b)|0x[0-9a-f]+", re.I)


def run(command, cwd, minutes, log):
    """Exit code, output and seconds. A command that hangs is stopped with everything it started."""
    log.parent.mkdir(parents=True, exist_ok=True)
    began, note = now(), log.parent / f"running-{cwd.name}"
    stop_orphan(note)
    with open(log, "w+b") as out:
        process = subprocess.Popen(command, shell=True, cwd=cwd, stdout=out, stderr=subprocess.STDOUT,
                                   stdin=subprocess.DEVNULL, start_new_session=True)
        try:
            note.write_text(f"{process.pid} {started(process.pid)}")
            while True:
                try:
                    code = process.wait(max(0, min(60, began + minutes * 60 - now())))
                    break
                except subprocess.TimeoutExpired:
                    os.utime(note)  # A sign of life, so a long check does not look like a silent worker.
                    if now() - began >= minutes * 60:
                        kill(process.pid)
                        process.wait()
                        code = TIMED_OUT
                        out.seek(0, os.SEEK_END)
                        out.write(f"\nerror: stopped after {minutes} minutes\n".encode())
                        break
        except BaseException:
            kill(process.pid)
            process.wait()
            raise
        finally:
            note.unlink(missing_ok=True)
        out.seek(0)
        return code, out.read().decode(errors="replace"), now() - began


def kill(group):
    with contextlib.suppress(ProcessLookupError, PermissionError):
        os.killpg(group, signal.SIGKILL)


def started(pid):
    return " ".join(subprocess.run(["ps", "-o", "lstart=", "-p", str(pid)], capture_output=True, text=True).stdout.split())


def stop_orphan(note):
    """Stop what an earlier command left running here when it was itself killed. Only if it is surely the same process."""
    with contextlib.suppress(OSError, ValueError):
        pid, _, when = note.read_text().partition(" ")
        if when and started(int(pid)) == when:
            kill(int(pid))


# ---------------------------------------------------------------- comparing with main

def same_words(text, cwd):
    """A line without what differs between two runs or two folders."""
    return VARIES.sub("#", COUNT.sub("#", text.replace(str(cwd), ""))).strip()


def problems(text, cwd):
    """Lines that name a problem: {line: [times seen, highest number of failures it reports, as printed]}."""
    found = {}
    for line in re.sub(r"\x1b\[[0-9;]*m", "", text).splitlines():
        if PROBLEM.search(line):
            entry = found.setdefault(same_words(line, cwd), [0, 0, line.strip()])
            entry[0] += 1
            entry[1] = max([entry[1], *map(int, BAD_COUNT.findall(line))])
    return found


def added(ours, theirs):
    """The problems in ours that theirs does not have, or has fewer of."""
    return [line for key, (times, count, line) in ours.items() if key not in theirs or times > theirs[key][0] or count > theirs[key][1]]


def check_command(repo, files, cwd, log):
    """The project's check. {files} is every changed name, deleted ones too, in as many runs as the shell can take."""
    command, minutes = repo.config["check"], repo.config["timeout_minutes"]
    groups, size = [[]], 0
    for name in map(shlex.quote, files if "{files}" in command else []):
        if size + len(name) > 90_000:
            groups.append([])
            size = 0
        groups[-1].append(name)
        size += len(name.encode(errors="surrogateescape")) + 1
    code, text, took = 0, "", 0
    for group in groups:
        one, said, seconds = run(command.replace("{files}", " ".join(group)), cwd, minutes, repo.home / "logs" / log)
        code, text, took = code or one, text + said, took + seconds
    if len(groups) > 1:
        (repo.home / "logs" / log).write_text(text)
    return code, text, took


def check(repo, task, files, cwd, base):
    """None when the change adds no problem that main does not already have, else what it broke."""
    if not repo.config["check"]:
        return None
    log = f"check-{cwd.name}.log"
    usual = usual_seconds(repo)
    print("agent task: running the project's check" + (f", usually {usual / 60:.0f} min" if usual > 90 else ""), file=sys.stderr)
    code, text, took = check_command(repo, files, cwd, log)
    state = hashlib.sha1((git("rev-parse", "HEAD^{tree}", cwd=cwd) + git("diff", "HEAD", cwd=cwd)).encode(errors="replace")).hexdigest()
    with repo.book() as book:
        if not code and any(e.get("state") == state and e["code"] for e in book["events"] if e["kind"] == "check"):
            event(book, "flaky")
        event(book, "check", seconds=took, code=code, state=state)
        known = book["known"].get("problems", {}) if book["known"].get("base") == base else {}
    if not code:
        return None
    ours = problems(text, cwd)
    if ours and code != TIMED_OUT and not added(ours, known):
        return None
    # Is it ours, or was main already like this?
    with repo.lock("base"):
        clean = repo.slots / "base"
        copies.prepare(repo, clean, base)
        print("agent task: the check failed. Checking whether main fails the same way", file=sys.stderr)
        code_main, text_main, _ = check_command(repo, files, clean, "check-main.log")
    theirs = problems(text_main, clean)
    new = list(line for _, _, line in ours.values())
    if code_main == TIMED_OUT:
        needs_repair(repo, task, "slow check", f"The check does not finish within {repo.config['timeout_minutes']} minutes, even on {repo.main}, "
                     "so nothing can be checked. Make it faster, or test only what {files} can affect.")
    elif code_main:
        with repo.book() as book:
            event(book, "main fails", text=short(next((line for _, _, line in theirs.values()), copies.tail(text_main, 1)), 200))
            if book["known"].get("base") != base:
                book["known"] = {"base": base, "problems": {}}
            for key, (times, count, line) in theirs.items():
                old = book["known"]["problems"].get(key, [0, 0, line])
                book["known"]["problems"][key] = [max(times, old[0]), max(count, old[1]), line]
        new = added(ours, theirs)
        if not new and code != TIMED_OUT:
            alike = lambda output, folder: [same_words(line, folder) for line in output.splitlines()]
            if ours or alike(text, cwd) == alike(text_main, clean):
                return None
            needs_repair(repo, task, "main fails", f"{repo.main} fails its own check without naming a problem, so new problems cannot be told "
                         f"from old ones. It ends with: {short(copies.tail(text_main, 2), 200)}")
    shown = "\n".join("  " + line[:220] for line in new[:20]) or copies.tail(text)
    return f"{shown}\nEverything: {repo.home / 'logs' / log}"


def usual_seconds(repo):
    with repo.book() as book:
        times = sorted(each["seconds"] for each in book["events"] if each["kind"] == "check" and not each["code"])[-9:]
    return times[len(times) // 2] if times else 0


def needs_repair(repo, task, fault, text):
    """This task is finished but cannot be checked. It waits for the repair, and nobody is blamed."""
    if task.get("fault") == fault:
        return
    with repo.book() as book:
        repair = fault_task(book, fault, text)
        copies.put_back(repo, book, task["id"], "open", needs=repair["id"])
    raise Stop(f"{text}\nTask {repair['id']} repairs that first. Your work is kept and lands after it. Report and stop.")


# ---------------------------------------------------------------- proofs

def keep_pictures(repo, text, cwd, label):
    """Copies of the pictures a text names, so they stay as they were."""
    kept, folder = [], repo.home / "pictures"
    for name in dict.fromkeys(IMAGE.findall(text)):
        source = Path(cwd, name.removeprefix("file://")).expanduser()
        if source.is_file() and len(kept) < 6 and source.stat().st_size < 30e6:
            folder.mkdir(parents=True, exist_ok=True)
            target = folder / f"{label}-{len(kept) + 1}{source.suffix.lower()}"
            shutil.copyfile(source, target)
            kept.append(str(target))
    return kept


def take_proof(repo, task, cwd, label):
    """Run the proof. Files it creates are remembered, so `done` leaves them out of the work."""
    own = task.get("slot") and cwd == repo.slot(task["slot"])
    before = set(dirty(cwd)) if own else set()
    code, text, _ = run(task["proof"], cwd, repo.config["timeout_minutes"], repo.home / "logs" / f"{task['id']}-{label}.log")
    if own and (made := set(dirty(cwd)) - before - set(git("diff", "-z", "--name-only", "HEAD", cwd=cwd).split("\0"))):
        with repo.book() as book:
            for each in book["tasks"]:
                if each["id"] == task["id"]:
                    each["made"] = sorted(made.union(each.get("made", [])))
    return {"code": code, "text": copies.tail(text), "pictures": keep_pictures(repo, text + " " + task["proof"], cwd, f"{task['id']}-{label}")}


@contextlib.contextmanager
def with_live_files(repo, path, files):
    """The worker's copy with the live files on top, as main will be once both have landed."""
    try:
        for name in files:
            source, target = repo.checkout / name, path / name
            target.parent.mkdir(parents=True, exist_ok=True)
            if source.is_file():
                shutil.copy2(source, target)
            else:
                target.unlink(missing_ok=True)
        yield
    finally:
        for name in files:
            if git("cat-file", "-e", f"HEAD:{name}", cwd=path, fine=True).returncode:
                (path / name).unlink(missing_ok=True)
            else:
                git("checkout", "-q", "HEAD", "--", name, cwd=path)
