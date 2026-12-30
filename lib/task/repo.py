"""The repository, its settings, and the list of tasks on disk."""

import ast
import calendar
import contextlib
import fcntl
import hashlib
import json
import os
from pathlib import Path
import re
from shlex import quote
import shutil
import subprocess
import sys
import time

CONFIG = ".agent.toml"
DEFAULTS = {"check": "", "daily": "", "workers": 4, "timeout_minutes": 30, "direct": [], "seen": [], "queue": False, "cache_gb": 10, "main": ""}
DAY = 24 * 3600
PLAIN = ("-c", "merge.ff=true", "-c", "commit.gpgsign=false")   # Personal settings that would stop or change what happens here.


class Stop(Exception):
    """A refusal. The text says what to do instead."""


def git(*args, cwd=None, fine=False, env=None, given=None):
    """What git printed. With `fine`, the finished process instead, whatever its exit code."""
    # The project's hooks are for people. They run when main moves, not for the bookkeeping in the copies.
    hooks = [] if args[0] == "rev-parse" or "--ff-only" in args else ["-c", "core.hooksPath=/dev/null"]
    # Only looking must not lock out others. And when another program has the lock, it usually needs only a moment.
    for _ in range(20):
        run = subprocess.run(["git", *PLAIN, *hooks, *args], cwd=cwd, capture_output=True, text=True, errors="surrogateescape", input=given,
                             env={**os.environ, "AGENT_TASK": "1", "GIT_LITERAL_PATHSPECS": "1", "GIT_OPTIONAL_LOCKS": "0", **(env or {})})
        if not run.returncode or "index.lock" not in run.stderr:
            break
        time.sleep(0.25)
    if fine:
        return run
    if run.returncode:
        raise Stop(f"git {args[0]} failed: {(run.stderr or run.stdout).strip()}")
    return run.stdout.rstrip("\n")


def names(*args, cwd):
    """File names from a git command, whatever characters they hold. A rename counts as both names."""
    renames = ["--no-renames"] if args[0] in ("diff", "show") else []
    return [name for name in git(args[0], "-z", *renames, *args[1:], cwd=cwd).split("\0") if name.strip("\n")]


def dirty(path, *where):
    """Files with unsaved changes, new ones included."""
    listed = git("status", "--porcelain", "-z", "-uall", "--no-renames", "--", *where, cwd=path)
    return [entry[3:] for entry in listed.split("\0") if entry]


def git_file(path, name):
    """Where git keeps a file of this one folder. Read directly, as asking git for each one adds up."""
    link = Path(path, ".git")
    shared = name.startswith("hooks/")  # The settings may move those.
    if link.is_dir() and not shared:
        return link / name
    if link.is_file() and not shared and (to := link.read_text(errors="surrogateescape").strip()).startswith("gitdir: "):
        return Path(path, to[8:], name)
    return Path(git("rev-parse", "--path-format=absolute", "--git-path", name, cwd=path))


def git_in(path):
    """How a printed git command begins, so it cannot hit the user's files when run from the wrong folder."""
    return f"git -C {quote(str(path))}"


def started(pid):
    """When a process began, in the same words for every agent, whatever its language and time zone. Empty when it has ended."""
    state, *when = subprocess.run(["ps", "-o", "stat=", "-o", "lstart=", "-p", str(pid)], capture_output=True, text=True,
                                  env={**os.environ, "LC_ALL": "C", "TZ": "UTC0"}).stdout.split() or ["Z"]
    return "" if state.startswith("Z") else " ".join(when)  # Z: ended, but the program that started it did not look yet.


def now():
    return time.time()


def ago(at):
    minutes = int((now() - at) / 60)
    return f"{minutes} min" if minutes < 120 else f"{minutes // 60} h"


def short(text, limit=160):
    text = " ".join(text.split())
    return text if len(text) <= limit else text[:limit - 1] + "…"


def words_from(value):
    text = (sys.stdin.read() if value == "-" else value or "").strip()
    if not text:
        raise Stop("Say it in words, in quotes behind the command.")
    return text


class Repo:
    def __init__(self):
        places = git("rev-parse", "--path-format=absolute", "--git-common-dir", "--show-toplevel", fine=True)
        if places.returncode and not places.stdout:
            raise Stop("This is not a git repository. Go to the project, or run `git init` and commit once.")
        if places.returncode:
            raise Stop(f"This folder holds no files of the project: {places.stderr.strip()}")
        common, self.here = map(Path, places.stdout.splitlines())
        self.home = common / "agent"
        self.file = self.home / "tasks.json"
        self.open_book = None
        name = common.parent.name if common.name == ".git" else common.stem
        cache = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache").resolve()  # As git names the copies.
        self.slots = cache / "agent-harness" / f"{name}-{hashlib.sha1(str(common).encode()).hexdigest()[:8]}"
        self.main = self.main_branch()
        self.checkout = self.main_folder()
        self.config = self.settings()

    def main_folder(self):
        """Where main is checked out now. People switch branches while a check runs."""
        return next((path for path, branch in self.trees() if (branch or self.busy_with(path)) == self.main), None)

    def trees(self):
        path = None
        for line in git("worktree", "list", "--porcelain").splitlines():
            if line.startswith("worktree "):
                path = Path(line[9:])
            elif line.startswith("branch refs/heads/"):
                yield path, line[18:]
            elif line == "detached" and path.parent != self.slots:
                yield path, ""

    def busy_with(self, path):
        """The branch that a half-done rebase or bisect in this folder will move or return to."""
        for file in ("rebase-merge/head-name", "rebase-apply/head-name", "BISECT_START"):
            with contextlib.suppress(OSError, Stop):
                return git_file(path, file).read_text().strip().removeprefix("refs/heads/")
        return ""

    def main_branch(self):
        # Every folder reads the same file, saved or not, so that a worker's copy cannot see another branch than the manager.
        common, saved, named = self.home.parent, self.home / "main", ""
        with contextlib.suppress(Stop):
            if common.name == ".git" or not self.worker_slot:
                named = read_config((common.parent if common.name == ".git" else self.here) / CONFIG).get("main")
        # The current branch is a guess for a repository that was never set up. In a worker's copy it is the task's.
        guess = "" if self.worker_slot else git("branch", "--show-current")
        for name in (named, saved.read_text() if saved.is_file() else "", "main", "master", guess):
            if name and not git("rev-parse", "-q", "--verify", f"refs/heads/{name}", fine=True).returncode:
                if name == named and self.home.is_dir():
                    saved.write_text(name)
                return name
        if not git("rev-parse", "-q", "--verify", "HEAD", fine=True).returncode:
            raise Stop(f'No branch is checked out here, so it is not clear where work goes. Name it in {CONFIG}: main = "BRANCH"')
        raise Stop("This repository has no commits yet, and workers see only what is committed. First put secrets and build output in .gitignore. "
                   "Then: git add -A && git commit --allow-empty -m Start")

    def settings(self):
        """Main's settings, so a task cannot loosen the check that judges it."""
        shown, good = git("show", f"{self.main}:{CONFIG}", fine=True), self.home / "settings.toml"
        file = (self.checkout or self.here) / CONFIG
        # Until it is committed, the file may be on a branch that nobody has open now.
        text = shown.stdout if not shown.returncode else (file if file.is_file() else good).read_text() if file.is_file() or good.is_file() else ""
        self.known = bool(text)
        self.unsaved = bool(self.checkout) and not shown.returncode and file.is_file() and file.read_text() != shown.stdout
        try:
            found = parse_config(text)
        except Stop as why:
            if not good.is_file():
                raise
            print(f"agent task: {why}\nUsing the last settings that worked. Fix {CONFIG} on {self.main}.", file=sys.stderr)
            return {**DEFAULTS, **parse_config(good.read_text())}
        if text and self.home.is_dir() and (not good.is_file() or good.read_text() != text):
            good.write_text(text)
        return {**DEFAULTS, **found}

    def slot(self, number):
        return self.slots / str(number)

    def scratch(self, number):
        """For what the worker in that copy tries out. It goes when the task leaves the copy."""
        return self.slots / f"scratch-{number}"

    @property
    def worker_slot(self):
        """The copy this command runs in, or None for a manager, a judge or a person."""
        inside = self.here.parent == self.slots and self.here.name.isdigit()
        return int(self.here.name) if inside else None

    @contextlib.contextmanager
    def lock(self, name, busy="", task=None):
        """One at a time. With `busy`, refuse with that text instead of waiting. The task shows that it is alive meanwhile."""
        self.home.mkdir(parents=True, exist_ok=True)
        with open(self.home / f"{name}.lock", "w") as handle:
            try:
                fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                if busy:
                    raise Stop(busy) from None
                if task:
                    self.wait(handle, task)
                else:
                    fcntl.flock(handle, fcntl.LOCK_EX)
            yield

    def is_free(self, name):
        with contextlib.suppress(Stop), self.lock(name, busy="in use"):
            return True
        return False

    def people_see(self, name):
        """Whether this file is something to look at, by the project's own list."""
        return any(f"{name}/".startswith(each.rstrip("/") + "/") for each in self.config["seen"])

    def finishing(self, task):
        """Whether its worker only waits for `done`. Then there is room for another worker."""
        return task["state"] == "running" and not self.is_free(f"finish-{task['slot']}")

    def wait(self, handle, task):
        print("agent task: waiting for another task to land or be compared with main. That can take several checks. Do not stop this", file=sys.stderr)
        alive = self.home / "logs" / f"running-{task['id']}-{os.getpid()}"
        alive.parent.mkdir(exist_ok=True)
        try:
            alive.write_text(f"0 -\n{os.getpid()} {started(os.getpid())}")  # Like a running check, so `drop` stops this too.
            while True:
                alive.touch()
                try:
                    return fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
                except BlockingIOError:
                    time.sleep(1)
        finally:
            alive.unlink(missing_ok=True)

    @contextlib.contextmanager
    def book(self):
        """The list. Changes are saved when the outermost block ends without an error."""
        if self.open_book is not None:
            yield self.open_book
            return
        with self.lock("tasks"):
            book = {"next": 1, "paused": "", "tasks": [], "events": [], "known": {}}
            files = [file for file in (self.file, self.file.with_suffix(".bak")) if file.exists()]
            for file in files:
                try:
                    book.update(json.loads(file.read_text()))
                    break
                except ValueError:
                    print(f"agent task: {file} is damaged", file=sys.stderr)
            else:
                if files:
                    raise Stop(f"The list of tasks cannot be read. Tell the user. To begin a new list, they move these away: {' '.join(map(str, files))}")
            before, self.open_book = json.dumps(book), book
            try:
                yield book
            finally:
                self.open_book = None
            if json.dumps(book) != before:
                book["events"] = book["events"][-400:]
                fresh = self.file.with_suffix(".new")
                with open(fresh, "w") as out:
                    json.dump(book, out, indent=1)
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
            found[name] = ast.literal_eval({"true": "True", "false": "False"}.get(value, value))
            good = name in DEFAULTS and type(found[name]) is type(DEFAULTS[name])
        except (ValueError, SyntaxError):
            good = False
        if not good:
            raise Stop(f"{CONFIG} line {number} is wrong: {line}\nIt knows: " + ", ".join(DEFAULTS))
    return found


def read_config(file):
    return parse_config(file.read_text()) if file.is_file() else {}


# ---------------------------------------------------------------- tasks

def find(book, key):
    """The task by its number. A worker may add the try, as in 3.2."""
    key = str(key).lstrip("#Tt").partition(".")[0]
    for task in book["tasks"]:
        if str(task["id"]) == key:
            return task
    raise Stop(f"There is no task {key}. See `agent task show`.")


def moved_on(book, task):
    """Whether it is no longer the try that was seen: dropped, corrected, or begun anew."""
    own = find(book, task["id"])
    return own["state"] != task["state"] or len(own["tries"]) != len(task["tries"])


def new_task(book, words, proof="", top=False, **more):
    task = {"id": book["next"], "words": [words], "state": "open", "proof": proof, "changed_proof": [], "issues": [],
            "tries": [], "needs": [], "slot": None, "before": None, "after": None, "landed": [], "added": now(), **more}
    book["next"] += 1
    book["tasks"].insert(0 if top else len(book["tasks"]), task)
    return task


def first_in_line(book, task):
    book["tasks"].remove(task)
    book["tasks"].insert(0, task)


def unjudged_plan(book, task):
    """The plan that added this task, while it is not accepted. Most plans are sent back, so work begun before that is often thrown away.
    A dropped plan holds nothing back: the lead hears which tasks it left."""
    plan = task.get("planned_by")
    return [plan] if plan and find(book, plan)["state"] not in ("accepted", "dropped") else []


PAGE = "ARCHITECTURE.md"  # The parts of the project and their rules, as the research of a new one wrote them.
FOLLOW = f"{PAGE} says the parts of the project, what each may use of the others, where new things go and how long a small change may take."


def research_first(book, task):
    """The open research of a new project, when this task writes code and so waits for it."""
    from workflows import flow, kind  # It needs this file.
    research = next((each for each in book["tasks"] if each.get("fault") == "new project" and each["state"] not in ("accepted", "dropped")), None)
    return research["id"] if research and not repairing(book, task) and flow(task)["result"] != "words" and kind(task) not in ("text", "art") else None


def waits_for(book, task):
    """The unfinished tasks that must come before this one: its parts, those the manager put before it, and the plan that added it.
    A repair of the way of working waits for its parts alone, as all other work meets its fault until it is done."""
    from real import proves  # It needs this file.
    before = [] if task.get("fault") else [*unjudged_plan(book, task), *task.get("behind", []), *proves(book, task), *filter(None, [research_first(book, task)])]
    return [each for each in dict.fromkeys([*task["needs"], *before]) if find(book, each)["state"] not in ("accepted", "dropped")]


def failures(task):
    return [each["failed"] for each in task["tries"] if each.get("failed")]


def event(book, kind, **more):
    book["events"].append({"at": now(), "kind": kind, **more})


def me(book):
    """This agent's own ID where the app gives one: its thread, and behind a colon which subagent of it, as the closed room says it.
    Empty when unknown, or when all agents share one. Where the thread alone is meant, take the part before the colon."""
    thread, agent = "" if book.get("shared") else os.environ.get("T3CODE_THREAD_ID", ""), os.environ.get("AGENT_ID", "")
    return f"{thread}:{agent}" if agent else thread


# What the user alone can decide. All else is for the manager, and a worker's question never reaches the user by itself.
ONLY = {"login": "a login or key that only they have", "money": "it costs money", "publish": "something leaves this computer", "delete": "something of theirs is lost for good",
        "files": "their own open or unsaved files", "wish": "nothing they ever wrote or showed tells what they want"}


DEAREST = re.compile(r"opus|fable|astra", re.I)  # The strongest model of each provider. It costs many times what the middle one does.


def notes():
    """The files in which the app of this agent keeps what it says and does, the last one written in front."""
    found = []
    agent = os.environ.get("AGENT_ID", "")  # A subagent has a file of its own, and only that one says what it did.
    for variable, places in (("CLAUDE_CODE_SESSION_ID", (".claude/projects/*/{}.jsonl", ".claude/projects/*/{}/subagents/*.jsonl")), ("CODEX_THREAD_ID", (".codex/sessions/*/*/*/*{}.jsonl",))):
        if re.fullmatch(r"[\w-]{8,}", key := os.environ.get(variable, "")):
            if agent and variable == "CLAUDE_CODE_SESSION_ID":
                places = (f".claude/projects/*/{{}}/subagents/agent-{agent}.jsonl",)
            moved = os.environ.get("CODEX_HOME") if variable == "CODEX_THREAD_ID" else ""
            found += [file for place in places for file in (Path(moved).glob(place.removeprefix(".codex/").format(key)) if moved else Path.home().glob(place.format(key)))]
    with contextlib.suppress(OSError):
        return sorted(found, key=lambda file: file.stat().st_mtime, reverse=True)
    return []


def same_wish(one, other):
    """The same words, apart from little ones. A single other word can be another wish: level 2, level 3."""
    words = lambda text: [word for word in re.findall(r"\w+", text.lower()) if word not in ("the", "a", "an", "please", "still", "is", "are")]
    return words(one) == words(other)


def model():
    """The model that runs this command, from the notes its own app keeps. Empty when unknown."""
    with contextlib.suppress(OSError, IndexError):
        return re.findall(rb'"model":"([a-z][^"]*)"', notes()[0].read_bytes())[-1].decode()
    return ""


def beside(book, task):
    """The pictures that both judges accepted last. What is new has to look as if it belongs there."""
    return [picture for key, picture in book.get("standard", []) if key != task["id"] and os.path.exists(picture)]


def unopened(pictures, since=0):
    """Those of these pictures that this agent did not open since then, by the notes of its app. None when nobody can know."""
    wanted = {picture: re.compile(rb'path\W{1,6}[^"\\]*' + re.escape(os.path.basename(picture).encode())) for picture in pictures}
    files = notes() if wanted else []
    with contextlib.suppress(OSError):
        for line in (line for file in files for line in open(file, "rb") if b"path" in line):
            when = re.search(rb'"timestamp": ?"([\d-]+T[\d:]+)', line)
            if when and calendar.timegm(time.strptime(when[1].decode(), "%Y-%m-%dT%H:%M:%S")) + 1 >= since:
                wanted = {picture: name for picture, name in wanted.items() if not name.search(line)}
    return list(wanted) if files else []


def repairing(book, task):
    """Whether this task repairs the way of working, itself or as a part of one that does."""
    return bool(task.get("fault")) or any(repairing(book, each) for each in book["tasks"] if task["id"] in each["needs"]
                                          and each["state"] not in ("accepted", "dropped"))


CHECK_FAULTS = ("slow check", "optimized check")


def fault_task(book, name, text):
    """The open task that repairs this fault in the way of working, made or reopened when there is none."""
    if name == "slow check":  # A check is one command with one time, so which part of it is slow only a look can tell.
        text += ("\nLead, before anyone starts it: find out from the times in .git/agent/logs whether building or testing takes it. Testing? Then `agent task drop` this one, "
                 "and add a speed task for the tests. Building? Then this task makes the quick build quick: only what changed is built again, code split into parts that build "
                 "by themselves, one cache for all copies, a quick linker, no optimizing, tools started once. Its proof: the time of the same small change, before and after.")
    other = next((each for each in book["tasks"] if name in CHECK_FAULTS and each.get("fault") in CHECK_FAULTS and each["fault"] != name
                  and each["state"] not in ("accepted", "dropped")), None)
    if other:  # Two workers would change the same check at once.
        if name not in other.setdefault("also", []):
            other["also"].append(name)
            other["words"].append(f"Also in this check: {text}")
        return other
    task = next((each for each in reversed(book["tasks"]) if each.get("fault") == name), None)
    if not task:
        return new_task(book, f"Fix the way of working: {text}\nChange the cause, not the symptom. Never loosen a check to get past it. "
                        "Is `agent` itself at fault? Then ask the user.", top=True, fault=name)
    if task["state"] in ("accepted", "dropped"):
        task["words"][1:] = [f"It came back: {text}"]
        # Back within a day: that repair did not work, and counts as a failed try. The daily check always comes back.
        rounds = [each for each in task["tries"] if each.get("back")] if name != "daily" and now() - task.get("closed", 0) < DAY else None
        tries = [] if rounds is None else [*rounds, {"who": "", "at": now(), "why": "", "back": True, "failed": f"accepted, but it came back: {short(text)}"}]
        # A new round. What proved the last one says nothing about this one.
        task.update(state="open", added=now(), told=False, judged=0, proof="", before=None, after=None, landed=[], tries=tries, issues=[], still=[],
                    changed_proof=[], message="", restarted=0, looked=None, also=[])
        first_in_line(book, task)
    return task
