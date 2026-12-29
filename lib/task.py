"""agent task: get work done without supervision, in any language.

One list per git repository. Each task keeps the user's words, gets its own copy of the
code, must pass the project's check, lands on main as one commit, and is judged by
someone who did not make it. Everything is on disk, so any agent can stop at any time.
"""

import argparse
import ast
import contextlib
import difflib
import fcntl
import hashlib
import html
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import signal
import subprocess
import sys
import time

USAGE = """\
agent task                                 what to do now. Always start here
agent task add "USER'S WORDS" [--proof "CMD"] [--before ID] [--top]
agent task start ID [--why "NEW APPROACH"] get a task and your own copy of the code
agent task proof ID ["CMD"]                show how it is now. Run it after every change
agent task done ID "WHAT CHANGED" [FILE...]   check it and put it on main
agent task judge [ID yes|no "ISSUE"... --checked "WHAT YOU LOOKED AT"]
agent task told ID...                      you compared it yourself and told the user
agent task stuck ID "WHY"                  give up this try. Your work is kept
agent task ask ID "QUESTION"               only the user can decide this
agent task tell ID "USER'S WORDS"          an answer, a correction, or "still wrong"
agent task drop ID "USER'S WORDS"          the user no longer wants it
agent task pause "USER'S WORDS" | resume   start nothing new
agent task show [ID]                       the list, or everything about one task
agent task init                            set up this repository
Use - as the words to read them from standard input."""

CONFIG = ".agent.toml"
DEFAULTS = {"check": "", "workers": 4, "timeout_minutes": 30, "direct": [], "main": ""}
SILENT = 2 * 3600       # A worker without any sign of life for this long has lost its task.
DAY = 24 * 3600
SLOW_CHECK = 10 * 60
IMAGE = re.compile(r"[^\s'\"()<>=\[\]]+\.(?:png|jpe?g|webp|gif|svg)\b", re.I)
PROBLEM = re.compile(r"error|fail|panic|warning|exception|not ok|traceback|✗|✘", re.I)
SECRET = re.compile(r"(^|/)(\.env(\.(?!example|sample).*)?|credentials\.json|id_(rsa|ed25519)|.*\.(pem|p12|key))$")
CHECKS = (("Cargo.toml", "cargo test --quiet"), ("go.mod", "go test ./..."), ("package.json", "npm test"),
          ("pyproject.toml", "python3 -m pytest -q"), ("pom.xml", "mvn -q test"), ("mix.exs", "mix test"),
          ("build.gradle", "./gradlew test"), ("build.gradle.kts", "./gradlew test"), ("Gemfile", "bundle exec rake test"))
HOOK = """#!/bin/sh
# agent task: agents change MAIN only through `agent task done`. People are never stopped.
[ "$1" = prepared ] && [ -z "${AGENT_TASK:-}" ] && [ -n "${T3CODE_THREAD_ID:-}${CLAUDECODE:-}" ] || exit 0
while read -r old new ref; do
    [ "$ref" = "refs/heads/MAIN" ] || continue
    case $new in *[!0]*) ;; *) continue ;; esac
    [ "$new" = "$(git rev-parse -q --verify "$ref")" ] && continue
    echo 'Not allowed: agents change MAIN with `agent task done`. Run `agent task` to see how.' >&2
    exit 1
done
"""


class Stop(Exception):
    """A refusal. The text says what to do instead."""


def git(*args, cwd=None, fine=False, env=None):
    run = subprocess.run(["git", *args], cwd=cwd, capture_output=True, text=True, errors="replace",
                         env={**os.environ, "AGENT_TASK": "1", **(env or {})})
    if run.returncode and not fine:
        raise Stop(f"git {args[0]} failed: {(run.stderr or run.stdout).strip()}")
    return run.stdout.rstrip("\n") if not fine else run


def now():
    return time.time()


def ago(at):
    minutes = int((now() - at) / 60)
    return f"{minutes} min" if minutes < 120 else f"{minutes // 60} h"


def short(text, limit=160):
    text = " ".join(text.split())
    return text if len(text) <= limit else text[:limit - 1] + "…"


# ---------------------------------------------------------------- the repository and its list

class Repo:
    def __init__(self):
        if git("rev-parse", "--git-dir", fine=True).returncode:
            raise Stop("This is not a git repository. Go to the project, or run `git init` and commit once.")
        self.here = Path(git("rev-parse", "--show-toplevel"))
        common = Path(git("rev-parse", "--path-format=absolute", "--git-common-dir"))
        self.home = common / "agent"
        self.file = self.home / "tasks.json"
        name = common.parent.name if common.name == ".git" else common.stem
        cache = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache")
        self.slots = cache / "agent-harness" / f"{name}-{hashlib.sha1(str(common).encode()).hexdigest()[:8]}"
        self.main = self.main_branch()
        self.checkout = next((path for path, branch in self.trees() if branch == self.main), None)
        self.config = self.settings()

    def trees(self):
        path = None
        for line in git("worktree", "list", "--porcelain").splitlines():
            if line.startswith("worktree "):
                path = Path(line[9:])
            elif line.startswith("branch refs/heads/"):
                yield path, line[18:]

    def main_branch(self):
        named = read_config((self.here / CONFIG)).get("main")
        for name in (named, "main", "master", git("branch", "--show-current")):
            if name and not git("rev-parse", "-q", "--verify", f"refs/heads/{name}", fine=True).returncode:
                return name
        raise Stop("This repository has no commits yet. Commit once (`git commit --allow-empty -m Start`), then try again.")

    def settings(self):
        """Main's settings, so a task cannot loosen the check that judges it."""
        shown = git("show", f"{self.main}:{CONFIG}", fine=True)
        found = parse_config(shown.stdout) if not shown.returncode else read_config((self.checkout or self.here) / CONFIG)
        return {**DEFAULTS, **found}

    def slot(self, number):
        return self.slots / str(number)

    @property
    def worker_slot(self):
        """The slot this command runs in, or None for a manager, a judge or a person."""
        inside = self.here.parent == self.slots and self.here.name.isdigit()
        return int(self.here.name) if inside else None

    @contextlib.contextmanager
    def lock(self, name):
        self.home.mkdir(parents=True, exist_ok=True)
        with open(self.home / f"{name}.lock", "w") as handle:
            fcntl.flock(handle, fcntl.LOCK_EX)
            yield

    @contextlib.contextmanager
    def book(self):
        """The list. Changes are saved when the block ends without an error."""
        with self.lock("tasks"):
            book = {"next": 1, "paused": "", "tasks": [], "events": [], "known": {}}
            for file in (self.file, self.file.with_suffix(".bak")):
                try:
                    book = json.loads(file.read_text())
                    break
                except FileNotFoundError:
                    continue
                except ValueError:
                    print(f"agent task: {file} is damaged, using the copy before it", file=sys.stderr)
            before = json.dumps(book)
            yield book
            if json.dumps(book) != before:
                book["events"] = book["events"][-400:]
                fresh = self.file.with_suffix(".new")
                with open(fresh, "w") as out:
                    json.dump(book, out, indent=1, ensure_ascii=False)
                    out.flush()
                    os.fsync(out.fileno())
                if self.file.exists():
                    shutil.copy2(self.file, self.file.with_suffix(".bak"))
                fresh.replace(self.file)


def parse_config(text):
    """`name = value` lines, where values look the same in TOML and Python."""
    found = {}
    for number, line in enumerate(text.splitlines(), 1):
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        name, _, value = (part.strip() for part in line.partition("="))
        try:
            found[name] = ast.literal_eval(value)
            good = name in DEFAULTS and type(found[name]) is type(DEFAULTS[name])
        except (ValueError, SyntaxError):
            good = False
        if not good:
            raise Stop(f"{CONFIG} line {number} is wrong: {line}\nIt knows: " + ", ".join(DEFAULTS))
    return found


def read_config(file):
    return parse_config(file.read_text()) if file.is_file() else {}


def find(book, key):
    key = str(key).lstrip("#Tt")
    for task in book["tasks"]:
        if str(task["id"]) == key:
            return task
    raise Stop(f"There is no task {key}. See `agent task show`.")


def event(book, kind, **more):
    book["events"].append({"at": now(), "kind": kind, **more})


def me():
    """This agent's own ID where the app gives one. Unknown agents are let through."""
    return os.environ.get("T3CODE_THREAD_ID", "")


def words_from(value):
    text = (sys.stdin.read() if value == "-" else value or "").strip()
    if not text:
        raise Stop("Say it in words. For example: " + USAGE.splitlines()[1])
    return text


# ---------------------------------------------------------------- running commands

def run(command, cwd, minutes, log):
    """Exit code, output and seconds. A command that hangs is stopped with everything it started."""
    log.parent.mkdir(parents=True, exist_ok=True)
    began = now()
    with open(log, "w+b") as out:
        process = subprocess.Popen(command, shell=True, cwd=cwd, stdout=out, stderr=subprocess.STDOUT,
                                   stdin=subprocess.DEVNULL, start_new_session=True)
        try:
            code = process.wait(minutes * 60)
        except BaseException as why:
            with contextlib.suppress(ProcessLookupError):
                os.killpg(process.pid, signal.SIGKILL)
            process.wait()
            if not isinstance(why, subprocess.TimeoutExpired):
                raise
            code = 124
            out.write(f"\nerror: stopped after {minutes} minutes\n".encode())
        out.seek(0)
        return code, out.read().decode(errors="replace"), now() - began


def problems(text, cwd):
    """Lines that name a problem, without the numbers and paths that differ between two runs."""
    found = {}
    for line in re.sub(r"\x1b\[[0-9;]*m", "", text).splitlines():
        if PROBLEM.search(line):
            found.setdefault(re.sub(r"\d+", "#", line.replace(str(cwd), "")).strip(), line.strip())
    return found


def tail(text, lines=12):
    kept = [line[:220] for line in text.splitlines() if line.strip()][-lines:]
    return "\n".join("  " + line for line in kept)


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


def check(repo, files, cwd, base):
    """None when the change adds no problem that main does not already have, else what it broke."""
    config = repo.config
    if not config["check"]:
        return None
    fill = lambda names: config["check"].replace("{files}", " ".join(map(shlex.quote, names)))
    code, text, took = run(fill(files), cwd, config["timeout_minutes"], repo.home / "logs" / f"check-{cwd.name}.log")
    state = hashlib.sha1((git("rev-parse", "HEAD^{tree}", cwd=cwd) + git("diff", "HEAD", cwd=cwd)).encode()).hexdigest()
    with repo.book() as book:
        if not code and any(e.get("state") == state and e["code"] for e in book["events"] if e["kind"] == "check"):
            event(book, "flaky")
        event(book, "check", seconds=took, code=code, state=state)
        known = {line for line, at in book["known"].items() if at > now() - DAY / 2}
    if not code:
        return None
    ours = problems(text, cwd)
    if ours and code != 124 and ours.keys() <= known:
        return None
    # Is it ours, or was main already like this?
    with repo.lock("base"):
        clean = repo.slots / "base"
        prepare(repo, clean, base)
        print("agent task: the check failed. Checking whether main fails the same way", file=sys.stderr)
        there = [name for name in files if (clean / name).exists()]
        code_main, text_main, _ = run(fill(there), clean, config["timeout_minutes"], repo.home / "logs/check-main.log")
    theirs = problems(text_main, clean)
    if code_main:
        with repo.book() as book:
            event(book, "main fails", text=short(next(iter(theirs.values()), tail(text_main, 1)), 200))
            book["known"].update(dict.fromkeys(theirs, now()))
        new = [line for key, line in ours.items() if key not in theirs]
        if not new and code != 124:
            return None
    else:
        new = list(ours.values())
    shown = "\n".join("  " + line[:220] for line in new[:20]) or tail(text)
    return f"{shown}\nEverything: {repo.home / 'logs' / f'check-{cwd.name}.log'}"


# ---------------------------------------------------------------- copies of the code

def save_leftovers(path, name):
    """Commit whatever is unfinished in a copy, so nothing is ever lost."""
    if git("status", "--porcelain", cwd=path):
        git("add", "-A", cwd=path)
        git("commit", "-q", "--no-verify", "-m", f"Unfinished: {name}", cwd=path)
        if not git("branch", "--show-current", cwd=path):
            git("branch", f"task/leftover-{int(now())}", cwd=path)


def prepare(repo, path, revision):
    """A clean copy at `revision`. Ignored files such as build caches stay, which keeps builds fast."""
    if not (path / ".git").exists():
        git("worktree", "prune", cwd=repo.home)
        path.parent.mkdir(parents=True, exist_ok=True)
        git("worktree", "add", "-q", "--force", "--detach", path, revision, cwd=repo.home)
        return
    save_leftovers(path, "found in a copy nobody was using")
    git("checkout", "-q", "--detach", revision, cwd=path)


def release(repo, task):
    """Free the copy. The unfinished work stays on the task's branch."""
    path = repo.slot(task["slot"]) if task.get("slot") else None
    task["slot"] = None
    if path and (path / ".git").exists():
        save_leftovers(path, f"task {task['id']}")
        git("checkout", "-q", "--detach", cwd=path)


def last_sign(repo, task):
    """When this task last showed life: a command, or an edit in its copy."""
    latest, path = task.get("seen", 0), repo.slot(task["slot"])
    if path.is_dir():
        for line in git("status", "--porcelain", "-uall", cwd=path, fine=True).stdout.splitlines():
            with contextlib.suppress(OSError):
                latest = max(latest, (path / line[3:].strip('"')).stat().st_mtime)
    return latest


# ---------------------------------------------------------------- commands: the list

def new_task(book, words, proof="", top=False, **more):
    task = {"id": book["next"], "words": [words], "state": "open", "proof": proof, "changed_proof": [], "issues": [],
            "tries": [], "needs": [], "slot": None, "before": None, "after": None, "landed": [], "added": now(), **more}
    book["next"] += 1
    book["tasks"].insert(0 if top else len(book["tasks"]), task)
    return task


def failures(task):
    return [each["failed"] for each in task["tries"] if each.get("failed")]


def add(repo, args):
    words = words_from(args.words)
    if not ((repo.checkout or repo.here) / CONFIG).exists():
        init(repo, args)
    with repo.book() as book:
        for task in book["tasks"]:
            if not args.new and task["state"] != "dropped" and difflib.SequenceMatcher(
                    None, words.lower(), task["words"][0].lower()).ratio() > 0.85:
                raise Stop(f"That looks like task {task['id']} ({task['state']}): {short(task['words'][0])}\n"
                           f'Still wrong or more to say: agent task tell {task["id"]} "..."\nReally different: add --new')
        parent = find(book, args.before) if args.before else None
        task = new_task(book, words, args.proof or "", args.top)
        task["reference"] = keep_pictures(repo, words, Path.cwd(), f"{task['id']}-reference")
        if parent:
            parent["needs"].append(task["id"])
            book["tasks"].remove(task)
            book["tasks"].insert(book["tasks"].index(parent), task)
    print(f"Added task {task['id']}.")
    if not parent:
        print(f'More than a few hours of work? Split it: agent task add "PART" --before {task["id"]}')


def tell(repo, args):
    if repo.worker_slot:
        raise Stop(f'Only the manager passes on the user\'s words. You can use: agent task ask {args.id} "..."')
    words = words_from(args.words)
    with repo.book() as book:
        task = find(book, args.id)
        was = task["state"]
        task["words"].append(words)
        task.setdefault("reference", []).extend(keep_pictures(repo, words, Path.cwd(), f"{task['id']}-reference{len(task['words'])}"))
        if was == "accepted" or was == "judging":
            task["tries"][-1]["failed"] = f"the user said: {words}"
            task["issues"] = []  # The next judge starts over, with the user's correction.
            event(book, "user rejected", task=task["id"])
        if was != "running":
            task.update(state="open", told=False, question="")
            book["tasks"].remove(task)
            book["tasks"].insert(0, task)
    print(f"Task {task['id']} has it" + (". Its worker is running: send them the same words now." if was == "running"
                                         else " and is first in line. Now run: agent task"))


def drop(repo, args):
    if repo.worker_slot:
        raise Stop("Only the user drops a task. Use `stuck` or `ask`.")
    words = words_from(args.words)
    with repo.book() as book:
        task = find(book, args.id)
        release(repo, task)
        task.update(state="dropped", dropped=words)
    print(f"Dropped task {task['id']}. If a worker had it, stop that worker.")


def pause(repo, args):
    with repo.book() as book:
        book["paused"] = words_from(args.words)
    print("Paused. Running tasks finish, nothing new starts. Later: agent task resume")


def resume(repo, args):
    with repo.book() as book:
        book["paused"] = ""
    print("Resumed. Now run: agent task")


# ---------------------------------------------------------------- commands: the worker

def brief(repo, task):
    path, tries = repo.slot(task["slot"]), len(failures(task))
    lines = [f"TASK {task['id']}" + (f", try {tries + 1}" if tries else ""), "", "The user said:"]
    lines += ["  " + words.replace("\n", "\n  ") for words in task["words"]]
    if task.get("reference"):
        lines += ["Match these pictures: " + " ".join(task["reference"])]
    if tries:
        lines += ["", "Earlier tries failed. Do not repeat them:"] + [f"  {short(why, 400)}" for why in failures(task)[-3:]]
    if task["issues"]:
        lines += ["The judge listed these. Fix every one:"]
        lines += [f"  {number}. {issue}" for number, issue in enumerate(task["issues"][-1], 1)]
    if task["tries"][-1].get("why"):
        lines += [f"The new approach: {task['tries'][-1]['why']}"]
    lines += ["", f"1. Work in your own copy: cd {path}"]
    if repo.config["direct"] and repo.checkout:
        lines += [f"   Except {', '.join(repo.config['direct'])}: edit those in {repo.checkout} and name the files in `done`."]
    if task["proof"]:
        lines += [f"2. See the problem first: agent task proof {task['id']}      ({short(task['proof'], 120)})"]
    else:
        lines += ["2. Choose a command that shows the result where the user would see it. A test, a number or a picture:",
                  f'   agent task proof {task["id"]} "COMMAND"']
    lines += ["3. Change only what the user asked for. Run the proof again after each change. Two guesses failed? Research first.",
              f'4. agent task done {task["id"]} "WHAT CHANGED"      runs the checks and puts it on {repo.main}', "",
              f'Cannot solve it: agent task stuck {task["id"]} "WHY".  Only the user can decide: agent task ask {task["id"]} "QUESTION".',
              "Do not start agents, commit to " + repo.main + ", or wait for the judge. After `done`, report in five lines: what works now,",
              "the proof, and everything you did not test or are unsure about."]
    return "\n".join(lines)


def start(repo, args):
    with repo.book() as book:
        task = find(book, args.id)
        key, failed, taken_over = task["id"], failures(task), False
        if book["paused"]:
            raise Stop(f"Paused by the user: {book['paused']}. Start nothing until `agent task resume`.")
        if task["state"] == "running":
            same = me() and task["tries"][-1]["who"] == me() or repo.worker_slot == task["slot"]
            quiet = now() - last_sign(repo, task)
            if same:
                print(brief(repo, task))
                return
            if quiet < SILENT:
                raise Stop(f"Another worker has task {key} (last sign of life {ago(now() - quiet)} ago). Run `agent task` for other work.")
            event(book, "silent", task=key)
            taken_over = True
            task["tries"][-1]["ended"] = "went silent"
        elif task["state"] != "open":
            raise Stop(f"Task {key} is {task['state']}. Run `agent task` for other work.")
        waits = [n for n in task["needs"] if find(book, n)["state"] not in ("accepted", "dropped")]
        if waits:
            raise Stop(f"Task {key} needs {', '.join(map(str, waits))} first.")
        listed = "\n".join(f"  {short(why, 300)}" for why in failed)
        fresh_help = any(find(book, n).get("closed", 0) > task["tries"][-1]["at"] for n in task["needs"]) if failed else False
        if len(failed) >= 4 and not fresh_help and len(failed) % 4 == 0:
            raise Stop(f"Task {key} failed {len(failed)} times:\n{listed}\nTrying again will not help. Find what is missing and add it as "
                       f'smaller tasks: agent task add "PART" --before {key}\nOr let the user choose: agent task ask {key} "..."')
        if len(failed) >= 2 and not (args.why or "").strip():
            raise Stop(f"Task {key} failed {len(failed)} times:\n{listed}\nSay why, and what will be different: "
                       f'agent task start {key} --why "..."')
        if not taken_over:
            used = {each["slot"] for each in book["tasks"] if each["slot"]}
            free = [n for n in range(1, repo.config["workers"] + 1) if n not in used]
            if not free:
                raise Stop(f"All {repo.config['workers']} places are in use. Wait until one finishes: end your turn.")
            task["slot"] = free[0]
        task.update(state="running", seen=now())
        task["tries"].append({"who": me(), "at": now(), "why": args.why or ""})
        event(book, "start", task=key)
    if not taken_over:
        try:
            path, branch = repo.slot(task["slot"]), f"task/{key}"
            prepare(repo, path, repo.main)
            exists = not git("rev-parse", "-q", "--verify", f"refs/heads/{branch}", cwd=path, fine=True).returncode
            if exists and len(failed) >= 2:  # Twice wrong: start clean, and keep the old try to look at.
                git("branch", "-M", branch, f"{branch}-try{len(failed)}", cwd=path)
                exists = False
            git("checkout", "-q", *([] if exists else ["-b"]), branch, cwd=path)
        except BaseException:
            with repo.book() as book:
                task = find(book, key)
                task.update(state="open", slot=None)
                task["tries"].pop()
            raise
    print(brief(repo, task))


def mine(repo, book, key):
    task = find(book, key)
    if task["state"] != "running":
        raise Stop(f"Task {task['id']} is {task['state']}, not running. Start it first: agent task start {task['id']}")
    owner = task["tries"][-1]["who"]
    if owner and me() and owner != me():
        raise Stop(f"Another worker has task {task['id']} now. Stop here. Your work is on branch task/{task['id']}.")
    task["seen"] = now()
    return task


def proof(repo, args):
    with repo.book() as book:
        task = find(book, args.id)
        if task["state"] == "running":
            mine(repo, book, args.id)
        if args.command:
            if task["proof"] and task["proof"] != args.command and task["before"]:
                task["changed_proof"].append(task["proof"])
                task["before"] = None
            task["proof"] = args.command
        if not task["proof"]:
            raise Stop(f'Say how to see it: agent task proof {task["id"]} "COMMAND"')
        first = task["before"] is None
    late = first and task["state"] == "running" and bool(
        git("status", "--porcelain", cwd=repo.slot(task["slot"])) or git("diff", "--name-only", f"{repo.main}...HEAD", cwd=repo.slot(task["slot"])))
    shown = {**take_proof(repo, task, repo.here, "before" if first else "now"), "late": late}
    with repo.book() as book:
        if first:
            find(book, args.id)["before"] = shown
    print(("BEFORE" if first else "NOW") + f"  exit {shown['code']}\n{shown['text']}")
    if shown["pictures"]:
        print("Open: " + " ".join(shown["pictures"] + task.get("reference", [])))
    if late:
        print("You had already changed something, so this does not show how it was. The judge is told.")
    elif first and not shown["code"] and not shown["pictures"]:
        print("It already succeeds, so it proves little. Prefer a command that fails until the task is done.")


def take_proof(repo, task, cwd, label):
    code, text, _ = run(task["proof"], cwd, repo.config["timeout_minutes"], repo.home / "logs" / f"{task['id']}-{label}.log")
    return {"code": code, "text": tail(text), "pictures": keep_pictures(repo, text + " " + task["proof"], cwd, f"{task['id']}-{label}")}


def conflicts(path):
    return git("diff", "--name-only", "--diff-filter=U", cwd=path).splitlines()


def done(repo, args):
    message = re.sub(r"(?im)^\s*co-authored-by:.*\n?", "", words_from(args.words)).strip()
    with repo.book() as book:
        task = mine(repo, book, args.id)
        key, path = task["id"], repo.slot(task["slot"])
    if not message:
        raise Stop("Say what changed.")
    direct = named_files(repo, args.files)
    # 1. Everything in the worker's copy belongs to this task.
    marked = [name for name in conflicts(path) if (path / name).is_file()
              and re.search(r"^(<{7}|>{7}) ", (path / name).read_text(errors="replace"), re.M)]
    if marked:
        raise Stop("Still in conflict: " + ", ".join(marked) + ". Edit both versions into one, then run `done` again.")
    git("add", "-A", cwd=path)
    secret = [name for name in git("diff", "--cached", "--name-only", "--diff-filter=A", cwd=path).splitlines() + direct if SECRET.search(name)]
    if secret:
        raise Stop("These look like secrets: " + ", ".join(secret) + f". Add them to .gitignore, or ask the user: agent task ask {key} \"...\"")
    if git("diff", "--cached", "--name-only", cwd=path) or (Path(git("rev-parse", "--path-format=absolute", "--git-dir", cwd=path)) / "MERGE_HEAD").exists():
        git("commit", "-q", "--no-verify", "--allow-empty", "-m", message, cwd=path)
    landed, shown = land(repo, task, path, message, direct)
    with repo.book() as book:
        task = find(book, key)
        task.update(state="judging", after=shown, message=message, seen=now(), settings_changed=False)
        task["landed"] += landed
        files = [name for commit in landed for name in git("show", "--format=", "--name-only", commit).splitlines()]
        task["settings_changed"] = CONFIG in files
        release(repo, task)
        page(repo, book)
    git("branch", "-D", f"task/{key}", cwd=repo.home, fine=True)
    print(f"Task {key} is on {repo.main}: {' '.join(landed) or 'no files changed'}. The judge looks at it later.")
    print("Report now in five lines: what works, the proof, and everything not tested or unsure. Then stop.")


def named_files(repo, names):
    """Files edited straight in the main checkout, such as content the user watches live."""
    if names and not repo.checkout:
        raise Stop(f"{repo.main} is not checked out anywhere, so it has no files to name.")
    found = []
    for name in names:
        name = os.path.relpath(Path(name).absolute() if repo.here == repo.checkout else repo.checkout / name, repo.checkout)
        if not any(name.startswith(folder.rstrip("/") + "/") or name == folder for folder in repo.config["direct"]):
            raise Stop(f"{name} belongs in your own copy, which `done` takes whole. Name only files under: "
                       + (", ".join(repo.config["direct"]) or f"nothing, as {CONFIG} lists no `direct` folders"))
        if not git("status", "--porcelain", "--", name, cwd=repo.checkout):
            raise Stop(f"{name} has no changes in {repo.checkout}.")
        found.append(name)
    return found


def land(repo, task, path, message, direct):
    """Check the change on top of the newest main, then move main. Only the move itself is one at a time."""
    title = f"{message}\n\nTask: {task['id']}"
    checked, shown, landed = None, None, []
    for _ in range(8):
        base = git("rev-parse", repo.main, cwd=path)
        if git("merge", "-q", "--no-edit", base, cwd=path, fine=True).returncode:
            clash = conflicts(path)
            with repo.book() as book:
                event(book, "conflict", task=task["id"])
            if not clash:
                raise Stop(f"Git could not bring in {repo.main}. Run `git merge {repo.main}` in {path} to see why.")
            raise Stop(f"{repo.main} changed the same lines. Both versions are now in your files:\n  " + "\n  ".join(clash)
                       + "\nEdit them into one that keeps both intentions, then run the same `done` again.")
        files = git("diff", "--name-only", base, "HEAD", cwd=path).splitlines()
        if not files and not direct:
            earlier = git("log", "--format=%h", f"--grep=^Task: {task['id']}$", f"--since=@{int(task['tries'][-1]['at'])}", base, cwd=path)
            if earlier:  # An earlier `done` was cut off after landing.
                return earlier.splitlines(), shown or (take_proof(repo, task, path, "after") if task["proof"] else None)
            if not task["proof"]:
                raise Stop(f"Nothing changed in {path}. Did you edit somewhere else? Move the change there.\n"
                           f'Already fine without changes? Show it: agent task proof {task["id"]} "COMMAND", then `done` again.')
        moved = set(git("diff", "--name-only", checked, base, cwd=path).splitlines()) if checked else set(files)
        if checked is None or moved & set(files):
            print("agent task: running the project's check", file=sys.stderr)
            broken = check(repo, files, path, base) if files else None
            broken = broken or (check(repo, direct, repo.checkout, base) if direct else None)
            if broken:
                raise Stop(f"The change breaks something that works on {repo.main}:\n{broken}\nFix it, then run the same `done` again.")
            if task["proof"]:
                shown = take_proof(repo, task, repo.here if direct else path, "after")
                if shown["code"]:
                    raise Stop(f"The proof fails (exit {shown['code']}):\n{shown['text']}\nKeep working, or: agent task stuck {task['id']} \"WHY\"")
            checked = base
        with repo.lock("landing"):
            if git("rev-parse", repo.main, cwd=path) != base:
                continue
            if files:
                commit = git("commit-tree", "HEAD^{tree}", "-p", base, "-m", title, cwd=path)
                move_main(repo, task, commit, base)
                landed.append(git("rev-parse", "--short", commit, cwd=path))
            if direct:
                git("add", "--", *direct, cwd=repo.checkout)
                git("commit", "-q", "--no-verify", "-m", title, "--only", "--", *direct, cwd=repo.checkout)
                landed.append(git("rev-parse", "--short", "HEAD", cwd=repo.checkout))
        return landed, shown
    raise Stop(f"{repo.main} kept changing. Run the same `done` again.")


def move_main(repo, task, commit, base):
    if not repo.checkout:
        git("update-ref", f"refs/heads/{repo.main}", commit, base, cwd=repo.home)
        return
    moved = git("merge", "-q", "--ff-only", commit, cwd=repo.checkout, fine=True)
    if moved.returncode:
        with repo.book() as book:
            event(book, "main has edits", task=task["id"])
        raise Stop(f"{repo.checkout} has unsaved edits in the same files:\n{tail(moved.stderr)}\nThey are someone else's. Do not touch them. "
                   f'Give the task back: agent task stuck {task["id"]} "main has unsaved edits in FILE". Your work is kept.')


def stop_work(repo, args, state):
    words = words_from(args.words)
    with repo.book() as book:
        task = find(book, args.id)
        if task["state"] not in ("running", "open"):
            raise Stop(f"Task {task['id']} is {task['state']}.")
        if repo.worker_slot:
            mine(repo, book, args.id)
        release(repo, task)
        if state == "asking":
            task.update(state="asking", question=words)
        else:
            if not task["tries"]:
                task["tries"].append({"who": me(), "at": now(), "why": ""})
            task["tries"][-1]["failed"] = words
            task["state"] = "open"
            event(book, "stuck", task=task["id"])
    print(f"Saved. The work so far is on branch task/{task['id']}. " + (
        "Others continue while the user decides." if state == "asking" else "Someone will take a new approach.") + " Report and stop.")


# ---------------------------------------------------------------- commands: judge and manager

def judge(repo, args):
    if not args.id:
        with repo.book() as book:
            waiting = [task for task in book["tasks"] if task["state"] == "judging"][:5]
        if not waiting:
            print("Nothing to judge. Stop here.")
            return
        print("You are the judge. Trust pictures, output and the running result, never the report. Judge only what is listed.\n")
        for task in waiting:
            print(evidence(task) + "\n")
        print("Find EVERY issue before you answer: go through each thing the user asked for, then what the change could have broken.\n"
              "Do not stop at the first. Issues you leave out now cannot be raised later. Then, once per task:\n"
              '  agent task judge ID yes --checked "everything you looked at"\n'
              '  agent task judge ID no "issue" "issue" "issue" --checked "everything you looked at"\n'
              "Not an issue: taste, extra wishes, and problems that were there before.")
        return
    with repo.book() as book:
        task = find(book, args.id)
        if task["state"] != "judging":
            raise Stop(f"Task {task['id']} is {task['state']}, not waiting for a judge.")
        if me() and me() in [each["who"] for each in task["tries"]] or repo.worker_slot:
            raise Stop("Someone who worked on it cannot judge it.")
        if args.verdict not in ("yes", "no") or not (args.checked or "").strip():
            raise Stop('Answer yes or no, and say what you looked at: agent task judge ID no "issue" "issue" --checked "..."')
        issues = [issue.strip() for issue in args.issues if issue.strip()]
        if (args.verdict == "no") != bool(issues):
            raise Stop("`no` needs every issue, each in its own quotes. `yes` takes none: with an open issue it is a no.")
        if task["issues"] and args.verdict == "no":
            count = len(task["issues"][-1])
            late = [issue for issue in issues if not re.match(r"broke:", issue, re.I)
                    and not (re.match(r"\d+", issue) and 1 <= int(re.match(r"\d+", issue)[0]) <= count)]
            if late:
                raise Stop(f"This is a second look. Begin each issue with the number of an earlier one (1 to {count}), or `broke:` if "
                           "the new change caused it.\nAnything else was there before. Add it as its own task instead:\n"
                           + "\n".join(f'  agent task add "{issue}"' for issue in late))
        task["checked"] = args.checked.strip()
        event(book, "judged", task=task["id"], yes=args.verdict == "yes")
        if args.verdict == "yes":
            task.update(state="accepted", told=False, closed=now(), issues=[])
        else:
            task["issues"].append(issues)
            task["tries"][-1]["failed"] = "the judge said: " + "; ".join(issues)
            task["state"] = "open"
            book["tasks"].remove(task)
            book["tasks"].insert(0, task)
        page(repo, book)
    print(f"Task {task['id']}: {args.verdict}. More waiting? agent task judge")


def evidence(task):
    lines = [f"TASK {task['id']}. The user said:"] + ["  " + words.replace("\n", "\n  ") for words in task["words"]]
    lines += [f"  On main: {' '.join(task['landed']) or 'no files changed'}. See it: git show --stat {task['landed'][-1]}"] if task["landed"] else []
    lines += [f"  Claimed: {short(task.get('message', ''), 300)}"]
    if task.get("reference"):
        lines += ["  Reference: " + " ".join(task["reference"])]
    if task["proof"]:
        lines += [f"  Proof: {task['proof']}"]
    for label in ("before", "after"):
        if shown := task.get(label):
            lines += [f"  {label.title()}: exit {shown['code']} {' '.join(shown['pictures'])}", tail(shown["text"], 5)]
    if task["proof"] and not task.get("before"):
        lines += ["  Nobody showed how it was before. Is this proof really about what the user said?"]
    if (task.get("before") or {}).get("late"):
        lines += ["  `Before` was taken after the work had begun, so it proves nothing. Look at how it was yourself: git show COMMIT~1:FILE"]
    if task["changed_proof"]:
        lines += [f"  The proof was changed during the work. It was: {'; '.join(task['changed_proof'])}"]
    if not task["proof"]:
        lines += ["  No proof was given. Look at the change itself, and run it if you can."]
    if task.get("settings_changed"):
        lines += [f"  It changes {CONFIG}, which decides how work is checked. Reject it if checking became weaker."]
    if task["issues"]:
        lines += ["  Issues last time. Check that each is gone:"] + [f"    {n}. {issue}" for n, issue in enumerate(task["issues"][-1], 1)]
    return "\n".join(line for line in lines if line)


def told(repo, args):
    with repo.book() as book:
        for key in args.ids:
            task = find(book, key)
            if task["state"] != "accepted":
                raise Stop(f"Task {key} is {task['state']}, not accepted. Do not tell the user it is done.")
            task["told"] = True
    print("Noted. Now run: agent task")


def faults(repo, book):
    """What is wrong with the way of working itself, from the record alone. (name, what to do about it)"""
    recent = [each for each in book["events"] if each["at"] > now() - DAY]
    of = lambda kind: [each for each in recent if each["kind"] == kind]
    checks, judged = [each for each in of("check") if not each["code"]][-5:], of("judged")[-10:]
    if of("main fails"):
        yield "main fails", f"{repo.main} fails its own check, so every worker meets problems they did not cause. First: {of('main fails')[-1]['text']}"
    if len(checks) >= 3 and sorted(each["seconds"] for each in checks)[len(checks) // 2] > SLOW_CHECK:
        minutes = sorted(each["seconds"] for each in checks)[len(checks) // 2] / 60
        yield "slow check", f"The check takes {minutes:.0f} minutes, which slows every task. Find the slow part, and test only what {{files}} can affect."
    if len(of("flaky")) >= 2:
        yield "flaky check", "The check failed and then passed on the same code. Find the test that does this and make it reliable."
    if len(of("conflict")) >= 4:
        yield "conflicts", f"Workers keep changing the same lines ({len(of('conflict'))} conflicts in a day). Split the shared file, or put tasks in order with --before."
    if len(of("main has edits")) >= 2:
        yield "main has edits", f"Unsaved edits in {repo.checkout} keep blocking finished work. Find whose they are and get them committed."
    if len(of("silent")) >= 3:
        yield "silent workers", f"{len(of('silent'))} workers disappeared in a day. Find out why: allowance used up, crashes, or tasks that are too large."
    if len(judged) >= 6 and sum(not each["yes"] for each in judged) * 2 > len(judged):
        yield "often rejected", "More than half of the finished work is rejected. Read the issues, and add the rule or proof that would have caught them earlier."


def improve(repo, book):
    """Turn the worst fault into a task. One at a time, so improving never crowds out the work itself."""
    flows = [task for task in book["tasks"] if task.get("fault")]
    if any(task["state"] not in ("accepted", "dropped") for task in flows):
        return
    for name, text in faults(repo, book):
        last = next((task for task in reversed(flows) if task["fault"] == name), None)
        if last and last["state"] == "dropped":
            continue
        if last:
            seen = [each["at"] for each in book["events"] if each["kind"] == name]
            if now() - last["closed"] < DAY and not any(at > last["closed"] for at in seen):
                continue
            last["tries"][-1]["failed"] = f"it came back: {text}"
            last.update(state="open", told=False)
        else:
            new_task(book, f"Fix the way of working: {text}\nChange the cause, not the symptom. Never loosen a check to get past it. "
                     "Is `agent` itself at fault? Then ask the user.", top=True, fault=name)
        return


def manage(repo, args):
    if repo.worker_slot:
        with repo.book() as book:
            task = next((each for each in book["tasks"] if each["slot"] == repo.worker_slot), None)
        print(brief(repo, task) if task else "Your task is finished or was given back. Report and stop.")
        return
    with repo.book() as book:
        improve(repo, book)
        tasks = book["tasks"]
        closed = {task["id"] for task in tasks if task["state"] in ("accepted", "dropped")}
        by = lambda state: [task for task in tasks if task["state"] == state]
        silent = [task for task in by("running") if now() - last_sign(repo, task) > SILENT]
        ready = [task for task in by("open") if closed.issuperset(task["needs"])]
        free = 0 if book["paused"] else max(0, repo.config["workers"] - len(by("running")))
        fresh = [task for task in by("accepted") if not task.get("told")]
        steps = []
        if by("judging"):
            steps += [f"{len(by('judging'))} waiting for the judge. Message the judge you already have, or start one (mid-tier model, new after 20 tasks):\n"
                      f"     cd {repo.checkout or repo.here} && agent task judge     and do what it prints"]
        if fresh:
            steps += ["Accepted. Be the user's critic before you tell them: open the proof and hold it against every word they said.\n"
                      + "\n".join(f"     {task['id']}: {short(task['words'][-1], 110)}\n        "
                                  + (" ".join((task["after"] or {}).get("pictures", [])) or f"agent task show {task['id']}") for task in fresh[:5])
                      + '\n     Not what they asked: agent task tell ID "what is wrong".  Right: tell them, then agent task told ID...']
        if by("asking"):
            steps += ["Ask the user all of these in one message, then: agent task tell ID \"ANSWER\"\n"
                      + "\n".join(f"     {task['id']}: {task['question']}" for task in by("asking"))]
        for task in (silent + ready)[:free + len(silent)]:
            hard = len(failures(task)) >= 2
            steps += [f"Start a new worker ({'strongest model, another provider than before' if hard else 'mid-tier model'}) with exactly this message:\n"
                      f"     cd {repo.checkout or repo.here} && agent task start {task['id']}" + (' --why "..."' if hard else "") + "     and do what it prints\n"
                      f"     ({short(task['words'][0], 110)})" + (f"\n     It failed {len(failures(task))} times. Work out why first: agent task show {task['id']}" if hard else "")]
        counts = {state: len(by(state)) for state in ("running", "judging", "open", "asking", "accepted")}
    print("YOU ARE THE MANAGER. You never edit, build or search code. Workers do that.\n\n"
          "FIRST, did the user just write something? Write it down before anything else, in their words, then run `agent task` again:\n"
          '     something new:         agent task add "..."          (one per result they would notice, small related things together)\n'
          '     about an older task:   agent task tell ID "..."      (a complaint, an answer, "still wrong")\n'
          '     wants everything to stop: agent task pause "..."')
    print("\nNow: " + (", ".join(f"{count} {state}" for state, count in counts.items() if count) or "no tasks yet"))
    if book["paused"]:
        print(f"PAUSED by the user: {book['paused']}\nStart no workers. Finish the steps below, then stop.")
    for number, step in enumerate(steps, 1):
        print(f"\n{number}. {step}")
    if any("Start a new worker" in step for step in steps):
        print("\n(You cannot start agents? Then run the worker's command yourself, and let another agent judge.)")
    print("\n" + ("Do all steps now, in one go, then" if steps else "Nothing for you to do. So")
          + " end your turn. No waiting or polling. Run `agent task` again when a worker or the user writes.\n"
          "A worker's report is a claim. Only what is accepted, and what you then compared yourself, is done.")


def show(repo, args):
    with repo.book() as book:
        if not args.id:
            for task in book["tasks"]:
                if task["state"] not in ("accepted", "dropped"):
                    more = f" needs {', '.join(map(str, task['needs']))}" if task["needs"] else ""
                    print(f"{task['id']:>4} {task['state']:8} {len(failures(task)) or ' '} {short(task['words'][-1], 100)}{more}")
            finished = [str(task["id"]) for task in book["tasks"] if task["state"] == "accepted"]
            print(f"Accepted: {', '.join(finished[-40:]) or 'none'}\nPictures and results: {repo.home / 'results.html'}")
            return
        task = find(book, args.id)
    print(f"{task['state'].upper()}\n{evidence(task)}")
    for why in failures(task):
        print(f"  Failed: {why}")
    old = git("branch", "--list", "--format=%(refname:short)", f"task/{task['id']}*").split()
    if old:
        print("  Unfinished work: " + " ".join(old))
    if task.get("checked"):
        print(f"  The judge looked at: {task['checked']}")


def page(repo, book):
    """One local page with every result: what was asked, before, after and the verdict."""
    parts = []
    for task in sorted(book["tasks"], key=lambda each: -each.get("seen", 0))[:100]:
        if not task["landed"] and not task["after"]:
            continue
        views = "".join(f'<figure><figcaption>{label}</figcaption><img loading="lazy" src="{html.escape(Path(picture).as_uri())}"></figure>'
                        for label, group in (("Wanted", task.get("reference")), ("Before", (task["before"] or {}).get("pictures")),
                                             ("After", (task["after"] or {}).get("pictures"))) for picture in group or [])
        why = "; ".join(task["issues"][-1]) if task["issues"] else task.get("message", "")
        parts.append(f"<section><h2>{task['id']}. {html.escape(short(task['words'][0], 200))}</h2>"
                     f"<p><b class={task['state']}>{task['state']}</b> {html.escape(why)} <small>{' '.join(task['landed'])}</small></p>{views}</section>")
    (repo.home / "results.html").write_text("""<!doctype html><meta charset="utf-8"><meta http-equiv="refresh" content="60"><title>Results</title>
<style>body{font:16px system-ui;max-width:1400px;margin:2rem auto;padding:0 1rem;background:#16181b;color:#e8e6e1}h2{font-size:1.1rem}
section{border-top:1px solid #3a3d42;padding:1rem 0}figure{display:inline-block;width:32%;margin:0}img{width:100%}
b{color:#d9a441}.accepted{color:#6fbf73}small{color:#9a9a94}</style><h1>Results</h1>""" + "\n".join(parts))


def init(repo, args):
    root = repo.checkout or repo.here
    file = root / CONFIG
    if not file.exists():
        guess = next((command for name, command in CHECKS if (root / name).is_file()), "")
        if not guess and (root / "Makefile").is_file():
            guess = next((f"make {name}" for name in ("check", "test") if re.search(rf"^{name}:", (root / "Makefile").read_text(), re.M)), "")
        file.write_text(f"""# How agents work here. They start with: agent task
# Must pass before work reaches {repo.main}. Any command. {{files}} becomes the changed files.
check = {json.dumps(guess)}
# Workers at the same time.
workers = {DEFAULTS['workers']}
# A check or proof that takes longer is stopped.
timeout_minutes = {DEFAULTS['timeout_minutes']}
# Folders edited straight in the main checkout, for content you watch live.
direct = []
""")
        print(f"Wrote {file}. " + (f"Its check is `{guess}`." if guess else "It has no check yet: add the command that tests this project."))
    hook = Path(git("rev-parse", "--path-format=absolute", "--git-path", "hooks/reference-transaction", cwd=root))
    if hook.exists() and "agent task" not in hook.read_text():
        print(f"{hook} already exists, so nothing stops agents from changing {repo.main} directly.")
    else:
        hook.parent.mkdir(parents=True, exist_ok=True)
        hook.write_text(HOOK.replace("MAIN", repo.main))
        hook.chmod(0o755)
        print(f"Agents can now change {repo.main} only with `agent task done`.")
    print(f"Commit {CONFIG}, then run: agent task")


# ---------------------------------------------------------------- the command line

class Parser(argparse.ArgumentParser):
    def error(self, message):
        name = self.prog.split()[-1]
        lines = [line for line in USAGE.splitlines() if line.startswith(f"agent task {name}")]
        raise Stop(f"{message}\n" + ("\n".join(lines) or USAGE))


def parser():
    top = Parser(prog="agent task", add_help=False)
    commands = top.add_subparsers(dest="name", parser_class=Parser)

    def command(name, action, *words):
        made = commands.add_parser(name, prog=f"agent task {name}", add_help=False)
        made.set_defaults(action=action)
        for word in words:
            made.add_argument(word)
        return made

    made = command("add", add, "words")
    made.add_argument("--proof")
    made.add_argument("--before")
    made.add_argument("--top", action="store_true")
    made.add_argument("--new", action="store_true")
    command("start", start, "id").add_argument("--why")
    command("proof", proof, "id").add_argument("command", nargs="?")
    command("done", done, "id", "words").add_argument("files", nargs="*")
    made = command("judge", judge)
    made.add_argument("id", nargs="?")
    made.add_argument("verdict", nargs="?")
    made.add_argument("issues", nargs="*")
    made.add_argument("--checked")
    command("told", told).add_argument("ids", nargs="+")
    command("stuck", lambda repo, args: stop_work(repo, args, "open"), "id", "words")
    command("ask", lambda repo, args: stop_work(repo, args, "asking"), "id", "words")
    command("tell", tell, "id", "words")
    command("drop", drop, "id", "words")
    command("pause", pause, "words")
    command("resume", resume)
    command("show", show).add_argument("id", nargs="?")
    command("init", init)
    return top


def main(argv):
    if argv and argv[0] in ("-h", "--help", "help"):
        print(USAGE)
        return 0
    try:
        args = parser().parse_args(argv)
        getattr(args, "action", manage)(Repo(), args)
        return 0
    except Stop as why:
        print(f"agent task: {why}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
