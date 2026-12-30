"""The build queue: workers hand in their work and stop. One builder in the background checks all that waits in one go."""

import contextlib
import os
from pathlib import Path
import subprocess
import sys
import time

from checks import TIMED_OUT, Later, check, checking_files, problems, rewritten, rules_changed, run, take_proof, wait_for_repair, wasting, repair_optimized
from copies import prepare, set_apart, put_back, settle, submodules, tail, unfinished, unused, within
from landing import judged, blobs, bring_in_main, changed_files, finish, forward, in_the_way, land, landed, saved, still_checked, take_live
from problems import builder_stopped
from repo import CONFIG, DAY, Stop, dirty, event, fault_task, find, first_in_line, git, moved_on, names, now, repairing, short
from results import page
from workflows import flow

BEGAN_AS = os.path.realpath(__file__)


def waiting(repo):
    """The tasks in the queue, those that came first in front. None while the user wants all to stand still."""
    with repo.book() as book:
        if book["paused"]:
            return []
        return sorted((task for task in book["tasks"] if task["state"] in ("queued", "building")), key=lambda task: task["queued"])


def hand_in(repo, task, path, message, left, live, look=False):
    """Conflicts are for the worker, who knows the work. All that takes long comes after they have gone."""
    base = git("rev-parse", repo.main, cwd=path)
    bring_in_main(repo, task, path, base)
    if live and not take_live(repo, task, path, message, live):
        return False
    files, tip, branch = changed_files(repo, path, base), git("rev-parse", "HEAD", cwd=path), f"agent-work/{task['id']}"
    if not files or files == [CONFIG] and not rules_changed(repo, base, tip, files):
        return False  # Nothing to build, so `done` can say at once what is wrong, or land it.
    more = {}
    if look:  # The judge first. It is built only once that one says yes.
        seen = [name for name in files if repo.people_see(name)]
        shown = take_proof(repo, task, path, "after", again=False) if task["proof"] else {"code": 0, "text": "", "pictures": []}
        if wrote := rewritten(path, set()):
            set_apart(repo, task, path, wrote)
        if shown["code"] or not shown["pictures"] and (seen or flow(task)["stages"]):
            raise Stop((f"The proof fails:\n{shown['text']}" if shown["code"] else "The proof prints no path of a picture that it made, so the judge has nothing to look at."
                        + (f" People see {short(', '.join(seen), 200)}, so nothing of it lands before a judge saw it." if seen else ""))
                       + f'\nThen `done` again. Another proof: agent task proof {task["called"]} "COMMAND"')
        more = {"see": f"git diff {repo.main}...agent-work/{task['id']}", "after": shown, "message": message, "empty": False, "saw": blobs(path, seen), "check_changed": sorted(set(checking_files(repo, files)))}
    with repo.book() as book:
        put_back(repo, book, task, "judging" if look else "queued", finished=message, left=left[:20], queued=now(), sent_back="", **more)
        if (found := tip_of(repo, task["id"])) != tip:  # Nobody looked at this part, such as for secrets.
            late = unused(f"{branch}-late", repo.home)
            git("branch", "-m", branch, late, cwd=repo.home)
            git("branch", branch, tip, cwd=repo.home)
            print(f"NOT handed in: files that changed while `done` was running. They are on branch {late}. Say so in your report: "
                  + short(", ".join(names("diff", "--name-only", tip, found, cwd=repo.home)), 300))
        if look:
            page(repo, book)
    if not look:
        start_builder(repo)
    return True


def start_builder(repo):
    """Start one if work waits and none is there. It outlives the agent that started it. Returns what the last one said if that was cut off."""
    log = repo.home / "logs" / "builder.log"
    if not waiting(repo) or not repo.is_free("builder"):
        return ""
    said = tail(log.read_text(errors="replace"), 3) if log.exists() else ""
    if said:
        with contextlib.suppress(Exception):
            builder_stopped(repo.home, log)
    in_background(repo, "build", log)
    return said


def in_background(repo, name, log):
    log.parent.mkdir(exist_ok=True)
    keep = ["-X", f"pycache_prefix={sys.pycache_prefix}"] if sys.pycache_prefix else ["-B"]
    with open(log, "w") as out:
        subprocess.Popen([*of_its_own(first=name == "build"), sys.executable, "-IS", *keep, str(Path(__file__).parent), name], cwd=repo.checkout or repo.here,
                         stdin=subprocess.DEVNULL, stdout=out, stderr=out, start_new_session=True)


def of_its_own(first=False):
    """Closing a thread ends all that systemd counts to it, and a new session does not change that. So give it a scope of its own, under the same limits.
    The one builder goes first: finished work waits for it, while ten workers each build something too."""
    with contextlib.suppress(OSError, subprocess.SubprocessError, StopIteration):
        groups = Path("/proc/self/cgroup").read_text().strip().rpartition(":")[2].split("/")
        inside = next(name for name in reversed(groups) if name.endswith(".slice"))
        scope = ["systemd-run", "--user", "--scope", "--quiet", "--collect", f"--slice={inside}", *(["-p", "CPUWeight=500"] if first else [])]
        if f"user@{os.getuid()}.service" in groups and not subprocess.run([*scope, "true"], capture_output=True, timeout=10).returncode:
            return scope
    return []


def daily_due(repo):
    with repo.book() as book:
        return repo.config["daily"] and not book["paused"] and now() - book.get("daily", 0) > DAY and not any(
            task.get("fault") == "daily" and task["state"] not in ("accepted", "dropped") for task in book["tasks"])


def start_daily(repo):
    if daily_due(repo) and repo.is_free("daily"):
        in_background(repo, "daily", repo.home / "logs" / "daily.log")


def daily(repo, args):
    """The large check of main, once a day. It needs no agent, unless it finds something to repair."""
    with repo.lock("daily"):
        if not daily_due(repo):
            return
        path, command, log = repo.slot("daily"), repo.config["daily"], "check-daily.log"
        prepare(repo, path, repo.main, keep=False)
        seen = []
        code, text, _ = run(command, path, repo.config["timeout_minutes"], repo.home / "logs" / log, "daily", lambda pid: seen.append(wasting(repo, path, pid, tests=False)) or "")
        if why := next(filter(None, seen), ""):
            repair_optimized(repo, why)
        found = [lines[0] for _, _, lines in problems(text, path).values()][:20]
        with repo.book() as book:
            book["daily"] = now()
            if code:
                fault_task(book, "daily", f"`{command}` " + (f"does not finish within {repo.config['timeout_minutes']} minutes" if code == TIMED_OUT else "fails")
                           + f" on {repo.main}. It says:\n{short(chr(10).join(found) or tail(text), 2000)}\nAll of it: {repo.home / 'logs' / log}")


def updated():
    """Whether a newer `agent` was installed since this process began."""
    return os.path.realpath(__file__) != BEGAN_AS


def build(repo, args):
    os.environ.update(AGENT_BUILDER="1")  # So that the project's own line for builds can let this one go first.
    while not updated() and waiting(repo):  # Look again after letting go of the lock: work may have come in at that moment.
        with repo.lock("builder"):
            pick_up(repo)
            smaller, alone = [], set()  # The parts of a batch that did not work as a whole.
            while not updated() and (keys := [task["id"] for task in waiting(repo)]):
                smaller = [left for group in smaller if (left := [key for key in group if key in keys])]
                # Work on the check itself goes before the rest: it may be what makes checking them quick, and they are checked by it later anyway.
                if rules := [key for key in keys if key not in alone and on_the_check(repo, key)]:
                    alone.add(rules[0])
                    together(repo, rules[:1])
                else:  # All that waits is one batch. A check takes nearly as long for one as for ten.
                    smaller += reversed(together(repo, smaller.pop() if smaller else keys))
        (repo.home / "logs" / "builder.log").write_text("")  # It ended well.
    start_builder(repo)  # With work always waiting, this one would never end, and the newer `agent` never build.


def on_the_check(repo, key):
    """Whether this changes how work is checked. Without a common start with main it is told apart later."""
    changed = git("diff", "-z", "--name-only", "--no-renames", f"{repo.main}...refs/heads/agent-work/{key}", cwd=repo.home, fine=True).stdout
    return bool(checking_files(repo, [name for name in changed.split("\0") if name]))


def pick_up(repo):
    """What a builder that was cut off left behind."""
    with repo.book() as book:
        for task in book["tasks"]:
            if task["state"] == "building":  # What a check left in the copy is not the work.
                prepare(repo, repo.slot("build"), repo.main, keep=False)
                git("branch", "-f", f"agent-work/{task['id']}", task["tip"], cwd=repo.home)
                task.update(state="queued", slot=None)
            if task["state"] == "queued" and set(landed(repo, task, since=task["tries"][-1]["at"])).difference(task["landed"]):
                # It is on main already. Never again, as people may have undone it since.
                tip = git("rev-parse", "-q", "--verify", f"refs/heads/agent-work/{task['id']}", cwd=repo.home, fine=True).stdout.strip()
                finish(repo, task, repo.slot("build"), task["finished"], None, head=tip)


def wait(repo, args):
    """For a manager with nobody at work: ends when the builder has something for it, or when another one is manager."""
    def others():
        with repo.book() as book:
            return book.get("manager"), [(task["id"], task["state"]) for task in book["tasks"] if task["state"] not in ("queued", "building")]
    manager, before = others()
    while (now := others()) == (manager, before) and waiting(repo):
        start_builder(repo)
        time.sleep(2)
    print("Now run: agent task" if now[0] == manager else "Another manager has taken over, so there is nothing to do here. End your turn.")


def together(repo, keys):
    """Check these as one and put each on main as its own commit. Returns the smaller groups to try next, when that did not work."""
    repo.config = repo.settings()  # What landed since may have changed them.
    with repo.book() as book:  # The user may have dropped one, or said more about it.
        keys = [key for key in keys if find(book, key)["state"] == "queued"]
    if len(keys) < 2:
        for key in keys:
            by_itself(repo, key)
        return []
    path = repo.slot("build")
    with repo.lock("landing"), repo.lock("landing-live"):
        base = git("rev-parse", repo.main, cwd=repo.home)
        joined, apart = join(repo, path, keys, base)
        if len(joined) < 2:
            return [[key] for key in keys]
        ids = [task["id"] for task, _, _ in joined]
        try:
            files = sorted({name for _, _, files in joined for name in files})
            broken = check(repo, joined[0][0], files, path, base)
        except Later as why:
            for task, _, _ in joined:
                with contextlib.suppress(Stop):
                    wait_for_repair(repo, task, *why.args[2:])
            return [[key] for key in apart]
        if broken or rewritten(path, set()):  # Whose is it? Those whose files it names, or else one of the halves.
            named = [task["id"] for task, _, files in joined if any(name in (broken or "") for name in files)]
            if not 0 < len(named) < len(ids):
                named = ids[len(ids) // 2:]
            return [[key for key in ids if key not in named], named, *([key] for key in apart)]
        shown = {}
        for task, _, _ in joined:
            clean(path)  # No proof may lean on what the check or another proof wrote.
            shown[task["id"]] = judged(task) or (take_proof(repo, task, path, "after") if task["proof"] else None)
        if failed := [key for key in ids if shown[key] and shown[key]["code"]]:
            return [[key for key in ids if key not in failed], *([key] for key in failed), *([key] for key in apart)]
        with repo.lock("main"):
            tip = git("rev-parse", repo.main, cwd=repo.home)
            if tip != base:  # Content landed meanwhile, or people committed.
                built = joined
                joined, _ = join(repo, path, ids, tip) if still_checked(repo, path, (base, None, True, {}), tip, files, {}) else ([], [])
                if [task["tip"] for task, _, _ in joined] != [task["tip"] for task, _, _ in built]:
                    return [keys]
            repo.checkout = repo.main_folder()
            with repo.book() as book:
                if any(changed(repo, book, task) for task, _, _ in joined):  # What was checked together lands together, or not at all.
                    return [keys]
                if not advance(repo, path, joined, tip):  # Someone's edits are in the way. By itself each finds out.
                    return [[key] for key in keys]
                about = find(book, ids[0]).get("unchecked", "")
                for task, _, _ in joined:
                    find(book, task["id"])["unchecked"] = about
                    finish(repo, task, path, task["finished"], shown[task["id"]], head=task["tip"])
    return [[key] for key in apart]


def join(repo, path, keys, base):
    """Merge these on top of main: [(task, commit, files)], and those that must go by themselves, where a person is told why."""
    prepare(repo, path, base, keep=False)
    joined, apart = [], []
    for key in keys:
        with repo.book() as book:
            task, repair = find(book, key), repairing(book, find(book, key))
        before = git("rev-parse", "HEAD", cwd=path)
        task["tip"] = tip = tip_of(repo, key)
        begun = task.get("brought", [])[-1:]
        files = names("diff", "--name-only", begun[0], tip, cwd=path) if begun and within(begun[0], base, path) else []  # None if main was taken back since.
        if repair or not files or checking_files(repo, files) or submodules(path) or any(in_the_way(repo, [name for name in files if name not in (task.get("handed") or {})])):
            apart.append(key)
        elif git("merge", "-q", "--no-edit", "--no-autostash", tip, cwd=path, fine=True).returncode:
            git("merge", "--abort", cwd=path, fine=True)
            apart.append(key)
        else:
            joined.append((task, git("rev-parse", "HEAD", cwd=path), names("diff", "--name-only", before, "HEAD", cwd=path)))
    return joined, apart


def changed(repo, book, task):
    """Whether this is no longer the work that was checked: dropped, corrected, or handed in anew."""
    return moved_on(book, task) or task["tip"] != tip_of(repo, task["id"])


def tip_of(repo, key):
    return git("rev-parse", f"refs/heads/agent-work/{key}", cwd=repo.home)


def advance(repo, path, joined, base):
    """Put all on main in one step, each as its own commit. Git refuses when main is no longer at `base`."""
    new = base
    for task, commit, _ in joined:
        new = git("commit-tree", f"{commit}^{{tree}}", "-p", new, "-m", f"{task['finished']}\n\nTask: {task['id']}", cwd=path)
    handed = {name for task, _, _ in joined for name in task.get("handed") or {}}
    ready = {name: saved(path, name) for name in dirty(repo.checkout) if name in handed} if handed and repo.checkout else {}
    return not forward(repo, path, new, base, ready).returncode


def clean(path):
    """As it was committed, in the builder's own copy. Ignored files such as build caches stay."""
    git("reset", "-q", "--hard", cwd=path)
    git("clean", "-qfd", cwd=path)


def by_itself(repo, key):
    """As when a worker lands its own work. What a worker would have to solve goes back to one."""
    path = repo.slot("build")
    prepare(repo, path, repo.main, keep=False)
    with repo.book() as book:
        task = find(book, key)
        if task["state"] != "queued":
            return
        task.update(state="building", slot="build", seen=now(), tip=tip_of(repo, key))
    try:
        settle(repo, task)
        git("checkout", "-q", "--detach", cwd=path)  # The branch may get a new worker meanwhile.
        shown = land(repo, task, path, task["finished"], [])
        finish(repo, task, path, task["finished"], shown)
    except Stop as why:
        if unfinished(path):  # A conflict. The next worker gets it in their own copy.
            git("merge", "--abort", cwd=path)
        with repo.book() as book:
            own = find(book, key)
            if moved_on(book, task):  # It waits for people or a repair, or the user said more.
                return
            put_back(repo, book, task, "open", finished="", sent=0, sent_back=str(why))
            if len(own["tries"]) > 1 and own["tries"][-2].get("sent_back"):  # Twice in a row is a failed try.
                own["tries"][-1]["failed"] = own["sent_back"].replace(str(path), "the copy")
            own["tries"][-1]["sent_back"] = True
            event(book, "sent back", task=key)
            first_in_line(book, own)
