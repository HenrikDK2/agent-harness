"""Bringing finished work to main: merged, checked, proven, and never over someone's unsaved edits."""

import contextlib
import os
from pathlib import Path
import re
import shlex
import time

from checks import Later, check, checking_files, fingerprint, remark, rewritten, rules_changed, take_proof, tell_made, wait_for_repair
from copies import behind_link, conflicts, fresh_submodules, ignored, marked, origin, put_back, release, set_apart, submodules, unfinished, unused, with_live_files, within
from repo import CONFIG, Stop, dirty, event, find, git, git_file, git_in, moved_on, names, now, parse_config, repairing, short
from results import page
from workflows import flow

SECRET = re.compile(r"(^|/)(\.env(\.(?!example|sample).*)?|credentials\.json|id_(rsa|ed25519)|.*\.(pem|p12|key))$")


# ---------------------------------------------------------------- files edited straight in the main checkout

def blobs(folder, files):
    """{name: [mode, object]} of the files as they are now, stored in git. A deleted file has no object."""
    found = {}
    for name in files:
        file = folder / name
        if behind_link(folder, name):
            found[name] = ["", ""]
            continue
        if file.is_symlink():
            found[name] = ["120000", git("hash-object", "-w", "--stdin", cwd=folder, given=os.readlink(file))]
            continue
        found[name] = ["100755" if os.access(file, os.X_OK) else "100644", git("hash-object", "-w", "--", name, cwd=folder)] if file.is_file() else ["", ""]
    return found


def live_edits(repo):
    """The unsaved edits that exist in the live folders before a task begins, so they are never taken for its work."""
    if not repo.checkout or not repo.config["direct"]:
        return {}
    return blobs(repo.checkout, [name for name in dirty(repo.checkout, *repo.config["direct"]) if not (repo.checkout / name / ".git").exists()])


def called(task):
    """The number this worker was given. After a second start it is 3.2, and then 3 alone is refused."""
    return task.get("called") or task["id"]


def live_files(repo, task, given, resumed=False):
    """The files under the live folders that this task changed, from the names the worker gave, now or before it had to wait."""
    if given and not repo.checkout:
        raise Stop(f"{repo.main} is not checked out anywhere now, and this task's live files belong there. The user must open it first: "
                   f'agent task ask {called(task)} "Please check out {repo.main} again, with your unsaved files." --only files')
    found = []
    for name in given:
        name = os.path.relpath(Path(name).absolute() if repo.here == repo.checkout else repo.checkout / name, repo.checkout)
        if not any(name == folder.rstrip("/") or name.startswith(folder.rstrip("/") + "/") for folder in repo.config["direct"]):
            if not (repo.checkout / name).exists() and not (repo.slot(task["slot"]) / name).exists():
                raise Stop(f'There is no file {name}. Is it part of the message? Put all of that in quotes: agent task done {called(task)} "WHAT CHANGED"')
            raise Stop(f"{name} belongs in your own copy, which `done` takes whole. Name only files under: "
                       + (", ".join(repo.config["direct"]) or f"nothing, as {CONFIG} lists no `direct` folders"))
        if inside := next((str(each) for each in (Path(name), *Path(name).parents) if each.name and (repo.checkout / each / ".git").exists()), ""):
            raise Stop(f"{inside} is a repository of its own, so `done` takes nothing from there. Undo your own edits there, and make them in your own copy instead, in "
                       f"{repo.slot(task['slot']) / inside}. Commit and push it there. Then run `done` without that name.")
        changed = dirty(repo.checkout, name)
        if name not in changed and (changed or (repo.checkout / name).is_dir() and not (repo.checkout / name).is_symlink()):  # Also a folder that is gone.
            raise Stop(f"{name} is a folder, and others may work in it. Name each file you changed. Changed there now:\n  "
                       + "\n  ".join(shlex.quote(each) for each in changed[:60]))
        if not changed:
            if (repo.checkout / name).is_file() and not git("check-ignore", "-q", "--", name, cwd=repo.checkout, fine=True,
                                                            env={"GIT_LITERAL_PATHSPECS": "0"}).returncode:
                raise Stop(f"Git ignores {name}, so it will not land. Part of the work? {git_in(repo.checkout)} add -f {shlex.quote(name)}\n"
                           "Then run the same `done` again. Not part of it? Leave that name out.")
            if name in landed_files(repo, landed(repo, task, since=task["tries"][-1]["at"])):
                continue  # An earlier `done` was cut off after landing.
            since = task["waited"] if task.get("finished") and task.get("waited") else task["tries"][0]["at"]
            if git("log", "-1", "--format=%h", f"--since=@{int(since)}", repo.main, "--", name, cwd=repo.checkout):
                task.setdefault("by_people", []).append(name)  # Committed since the task began, by the user or with another task.
                continue
            kept = (task.get("blobs") or {}).get(name)
            raise Stop(f"{name} has no changes in {repo.checkout}. Did you undo them yourself? Then leave that name out."
                       + (f" Someone else did? The version of this task: git show {kept[1]}\n"
                          f'Ask if it is still wanted: agent task ask {called(task)} "..."' if kept else ""))
        if resumed and (saved := (task.get("blobs") or {}).get(name)) and blobs(repo.checkout, [name])[name] != saved:
            raise Stop(f"{name} was changed again while this work waited, maybe by someone who is not done. The version of this task: git show {saved[1]}\n"
                       f"Compare. Was that you, or may all of it land? agent task done {called(task)} \"WHAT CHANGED\" {shlex.join(given)}\n"
                       f'Not sure? agent task ask {called(task)} "..."')
        if blobs(repo.checkout, [name])[name] == (task.get("live") or {}).get(name):
            raise Stop(f"{name} has not changed since this task began. Those edits are someone else's.")
        found.append(name)
    if secret := [name for name in found if SECRET.search(name)]:
        raise Stop("These look like secrets: " + ", ".join(secret) + ". Leave them out.")
    return list(dict.fromkeys(found))


def leave_out_earlier(task, path, live):
    """Take what was already unsaved when the task began out of the live files in the copy, so that it stays unsaved.
    Not where the task changed the same lines. Those files keep both."""
    mixed, own = [], {}
    for name, now in blobs(path, live).items():
        old, main = (task.get("live") or {}).get(name, now), saved(path, name)
        if old in (now, main):
            continue
        merged = git("merge-file", "--object-id", now[1], old[1], main[1], cwd=path, fine=True) if now[1] and old[1] and main[1] and "120000" not in (now[0], old[0], main[0]) else None
        if merged and not merged.returncode:
            own[name] = [now[0], merged.stdout.strip()]
        else:
            mixed.append(name)
    if own:
        tree(path, "HEAD", own)
        git("checkout-index", "-f", "--", *own, cwd=path, env={"GIT_INDEX_FILE": str(git_file(path, "agent-index"))})
    return mixed


def unnamed(repo, task, live):
    """Files in the live folders that changed during this task, but that the worker did not name."""
    before = task.get("live") or {}
    with repo.book() as book:
        handed = [each["handed"] for each in book["tasks"] if each.get("handed") and each["state"] != "dropped"]
    return [name for name, blob in live_edits(repo).items() if name not in live and blob != before.get(name) and not any(each.get(name) == blob for each in handed)]


def take_live(repo, task, path, message, live):
    """Put the live files in the task's branch too, for the builder. They stay as they are in the main checkout. False if others' unsaved edits are in the same lines."""
    look_again(repo, task, live)
    with with_live_files(repo, path, live):
        if leave_out_earlier(task, path, live):
            return False
        now = blobs(path, live)
    git("reset", "-q", "--hard", git("commit-tree", tree(path, "HEAD", now), "-p", "HEAD", "-m", message, cwd=path), cwd=path)
    with repo.book() as book:
        own = find(book, task["id"])
        own["handed"] = {**(own.get("handed") or {}), **blobs(repo.checkout, live)}
    return True


# ---------------------------------------------------------------- the worker's copy

def commit_copy(repo, task, path, message):
    """Everything in the copy belongs to the task, except files its proof wrote and conflicts nobody decided."""
    open_conflicts = conflicts(path)
    if both := marked(path, open_conflicts):
        raise Stop("Still in conflict: " + ", ".join(both) + ". Edit both versions into one, then run `done` again.")
    # Without marks: one side deleted it, or it is still as git left it, such as a picture. Also from a merge or revert of the worker's own.
    version = lambda side, name: git("rev-parse", "-q", "--verify", f":{side}:{name}", cwd=path, fine=True).stdout.strip()
    if undecided := [name for name in open_conflicts if not version(2, name) or not version(3, name) or blobs(path, [name])[name][1] in ("", version(2, name))]:
        raise Stop(pick(path, undecided) + "\nThen run the same `done` again.")
    staged = set(names("diff", "--cached", "--name-only", cwd=path))
    git("add", "-A", "--sparse", cwd=path)
    # Compare with where the task began: an earlier try may have saved such files on the branch.
    began = origin(task, path, repo.main)
    new = names("diff", "--cached", "--name-only", "--diff-filter=A", began, cwd=path)
    committed = names("diff", "--name-only", "--diff-filter=A", began, "HEAD", cwd=path)  # By the worker. The tool never saves such files.
    if wanted := staged.union(committed).intersection(task.get("made", [])):
        with repo.book() as book:
            find(book, task["id"])["made"] = task["made"] = [name for name in task["made"] if name not in wanted]
        print(f"The check or proof wrote these, but you added them, so they land too: {', '.join(sorted(wanted)[:20])}")
    if made := [name for name in task.get("made", []) if name in new]:
        git("rm", "-q", "--cached", "--", *made, cwd=path)
        if unsaid := tell_made(repo, task):  # Not `new`: the search for secrets below reads that.
            raise Stop(unsaid.strip() + "\nThen run the same `done` again.")
        folder = set_apart(repo, task, path, made)
        print(f"Left out, because the check or proof wrote them: {', '.join(made[:20])}. They are now in {folder}")
    # A sample key for a test may land once the user has answered about it. The worker and the judge see the answer.
    answer = lambda name: "".join(re.findall(rf"May I commit {re.escape(name)}\?.*?\nThe user answered:\W*([^\n]*)", "\n".join(task["words"]), re.S)[-1:])
    agreed = re.compile(r"(?!.*\b(?:no|not|never|but|don.?t|instead|except)\b)(?:yes|yeah|yep|ok|okay|sure|fine|go ahead)\b", re.I)
    denied = re.compile(r"(?:no(?! problem)|nope|never|don.?t|do not)\b", re.I)
    secret = [name for name in new if name not in made and SECRET.search(name) and not agreed.match(answer(name))]
    if ignored := [name for name in secret if not git("check-ignore", "-q", "--no-index", "--", name, cwd=path, fine=True,
                                                              env={"GIT_LITERAL_PATHSPECS": "0"}).returncode]:
        git("rm", "-q", "--cached", "--", *ignored, cwd=path)
    if secret := [name for name in secret if name not in ignored]:
        unclear = next((name for name in secret if not denied.match(answer(name))), "")
        raise Stop("These look like secrets: " + ", ".join(secret) + f". Not needed on {repo.main}? Delete them, or add them to .gitignore."
                   + "".join(f"\nAbout {name} the user said: {answer(name)}" for name in secret if answer(name))
                   + (f'\nNeeded? agent task ask {called(task)} "May I commit {unclear}? (exactly yes or no)" --only publish   and only after a yes: {git_in(path)} add -f {shlex.quote(unclear)}' if unclear else ""))
    own_repositories(task, path, began, staged)
    if names("diff", "--cached", "--name-only", cwd=path) or git_file(path, "MERGE_HEAD").exists():
        git("commit", "-q", "--no-verify", "--allow-empty", "-m", message, cwd=path)


def pick(path, files):
    return (f"Git cannot join these, so choose. Yours: {git_in(path)} checkout --ours -- FILE   The other side's: the same with --theirs. "
            f"Or write a new one. Then: {git_in(path)} add FILE\n"
            f"Did one side delete it (`does not have our version`, or `their version`)? To keep it deleted: {git_in(path)} rm FILE\n  " + "\n  ".join(files))


def own_repositories(task, path, began, staged):
    """A submodule's work must be saved where others can get it, or main would point to nothing."""
    if left := names("diff", "--name-only", "--ignore-submodules=none", cwd=path):  # `git add` takes everything else.
        raise Stop(f"These are repositories of their own with unsaved work: {', '.join(left)}. Commit it inside them first.")
    for line in git("diff", "--cached", "--raw", "--abbrev=40", "--no-renames", began, cwd=path).splitlines():
        about, _, name = line.partition("\t")
        _, mode, was, commit, _ = about.split()
        if mode == "160000" and not was.strip("0") and git("config", "-f", ".gitmodules", "--get-regexp", r"\.path$", f"^{re.escape(name)}$",
                                                           cwd=path, fine=True).returncode:
            git("reset", "-q", "--", name, cwd=path)
            raise Stop(f"{name} is another git repository inside your copy. Move it out of the copy. Part of the work? Then add it with `git submodule add`.")
        if mode != "160000" or not (path / name / ".git").exists():
            continue
        merging = git("rev-parse", "-q", "--verify", f"MERGE_HEAD:{name}", cwd=path, fine=True).stdout.strip()
        theirs, inside = merging or was, git_in(path / name)
        meant = name in staged or merging and commit == git("rev-parse", "-q", "--verify", f"HEAD:{name}", cwd=path, fine=True).stdout.strip()
        if theirs.strip("0") and (theirs != was or not meant) and git("merge-base", "--is-ancestor", theirs, commit, cwd=path / name, fine=True).returncode:
            git("reset", "-q", "--", name, cwd=path)
            raise Stop(f"{name} is a repository of its own. This would take it back to an older version, or lose what main has there. First: {inside} fetch\n"
                       f"Not meant? {inside} checkout -q {theirs}\nBoth moved it? {inside} merge {theirs}   and push that.\n"
                       + ("" if merging else f"Meant? {git_in(path)} add {name} && {git_in(path)} reset -q --soft {began}\n") + "Then run the same `done` again.")
        if not git("branch", "-r", "--contains", commit, cwd=path / name, fine=True).stdout:
            raise Stop(f"{name} is a repository of its own, and its new commit exists only in your copy. It must be pushed there first. "
                       f'Not allowed to? agent task ask {called(task)} "May I push {name}?" --only publish')


def bring_in_main(repo, task, path, base):
    source, begun = base, origin(task, path, base)
    if not within(begun, base, path):  # The user removed it from main since, and a plain merge would put it back.
        tree_of = lambda commit: git("rev-parse", f"{commit}^{{tree}}", cwd=path)
        source = begun if tree_of(begun) == tree_of(base) else git("commit-tree", tree_of(base), "-p", begun, "-m", f"{repo.main} as it is now", cwd=path)
    failed = git("merge", "-q", "--no-edit", "--no-autostash", source, cwd=path, fine=True).returncode
    with repo.book() as book:
        find(book, task["id"])["brought"] = task["brought"] = [*(task.get("brought", []) if failed else []), source]
    fresh_submodules(repo, path)  # Also with a conflict, or the next `git add` takes them back to the old commit.
    if not failed:
        return
    clash = conflicts(path)
    if not clash:
        raise Stop(f"Git could not bring in {repo.main}. See why: {git_in(path)} merge {repo.main}")
    choose = [name for name in clash if name not in marked(path, clash)]
    with repo.book() as book:
        if not task.get("sent_back"):  # Else the builder has counted it.
            event(book, "conflict", task=task["id"])
    joined = [name for name in clash if name not in choose]
    raise Stop(f"{repo.main} changed the same lines or files.\n" + (f"Both versions are now in these files in {path}. Edit them into one that keeps both intentions:\n  "
               + "\n  ".join(joined) + f"\nIs one side right as a whole? Then also: {git_in(path)} add FILE\n" if joined else "") + (pick(path, choose) + "\n" if choose else "") + "Then run the same `done` again.")


# ---------------------------------------------------------------- landing

def land(repo, task, path, message, live):
    """The proof's result, once the change is on main."""
    result = attempt(repo, task, path, message, live)
    if result:
        return result[0]
    # Main moved during the check, so check again on top of it. Other tasks wait meanwhile. People do not, so a
    # commit of theirs that touches none of these files does not start the check yet again.
    with in_line(repo, task, path, live):
        for _ in range(5):
            if result := attempt(repo, task, path, message, live, locked=True):
                return result[0]
    raise Stop(f"{repo.main} kept changing. Run the same `done` again.")


def lines(repo, files):
    """Live files and all others land in two lines, so quick work on content never waits for a long check of code."""
    return {"landing-live" if any(f"{name}/".startswith(folder.rstrip("/") + "/") for folder in repo.config["direct"]) else "landing" for name in files}


@contextlib.contextmanager
def in_line(repo, task, path, live):
    files = names("diff", "--name-only", origin(task, path, repo.main), "HEAD", cwd=path)
    with contextlib.ExitStack() as held:
        for name in sorted(lines(repo, files + live)):
            held.enter_context(repo.lock(name, task=task))
        yield


def still_checked(repo, path, checked, base, files, now):
    """Whether what main got since that check cannot matter here: other files, none that decide how work is checked, and either
    after a check that all others waited for, or only from the other line. The daily check sees those together."""
    if not checked or checked[3] != now:
        return False
    since = names("diff", "--name-only", checked[0], base, cwd=path)
    return not set(since).intersection(files) and not rules_changed(repo, checked[0], base, since) and (checked[2] or lines(repo, set(since) - {CONFIG}).isdisjoint(lines(repo, files)))


def look_again(repo, task, live):
    folder = repo.main_folder()
    if live and folder != repo.checkout:
        raise Stop(f"{repo.checkout} has another branch open now, but this task's live files are there. The user must go back to {repo.main} first: "
                   f'agent task ask {called(task)} "Please check out {repo.main} again in {repo.checkout}." --only files')
    repo.checkout = folder


def changed_files(repo, path, base):
    files = names("diff", "--name-only", base, "HEAD", cwd=path)
    if both := [name for name in marked(path, files) if "<<<<<<< " not in git("show", f"{base}:{name}", cwd=path, fine=True).stdout]:
        raise Stop("Still both versions of a conflict in: " + ", ".join(both) + ". Edit them into one, then run `done` again.")
    if CONFIG in files and (path / CONFIG).is_file():
        parse_config((path / CONFIG).read_text())
    return files


def attempt(repo, task, path, message, live, locked=False):
    """[proof result], or None when main moved meanwhile."""
    look_again(repo, task, live)
    repo.config = repo.settings()  # What landed since may have changed them.
    base, checked = git("rev-parse", repo.main, cwd=path), task.get("checked_on")
    bring_in_main(repo, task, path, base)
    files = changed_files(repo, path, base)
    if not files and not live:
        if landed(repo, task, since=task["tries"][-1]["at"]):  # An earlier `done` was cut off after landing.
            return [task.get("after")]
        if not task["proof"] and not task.get("by_people") and flow(task)["result"] != "words":
            raise Stop(f"Nothing changed in {path}. Did you edit somewhere else? Make the change there, and undo the other one if it was surely yours.\n"
                       f'Already fine without changes? Show it: agent task proof {called(task)} "COMMAND", then `done` again.')
    wait_for_people(repo, task, message, live, files, moving=False)
    try:
        with with_live_files(repo, path, live):
            mixed = leave_out_earlier(task, path, live)
            now = blobs(path, live)
            if locked and still_checked(repo, path, checked, base, files + live, now):
                shown = checked[1]
                remark(repo, task, f"{repo.main} got other commits during the check. They touch none of these files, and were not checked together.", also=True)
            else:
                shown = verify(repo, task, path, files + live, base)
                task["checked_on"] = (base, shown, locked, now)
    except Later as why:
        wait_for_repair(*why.args)
    with contextlib.nullcontext() if locked else in_line(repo, task, path, live), repo.lock("main", task=task):
        return [shown] if move(repo, task, path, message, base, files, now, mixed) else None


def judged(task):
    """What the judge already saw and accepted. It is not run once more for that, as the project's check covers what others changed."""
    return task.get("passed") and task["proof"] and task.get("after")


def verify(repo, task, path, files, base):
    before = set(dirty(path))
    try:
        broken = check(repo, task, files, path, base) if files else None
    except Later:  # The next `done` would take what the check rewrote for the worker's.
        set_apart(repo, task, path, rewritten(path, before))
        raise
    if broken:
        ours = ", ".join(checking_files(repo, files)[:5])
        hint = (f"\nDid your change to {ours} make the check look at more? Only then a problem there can be older than your change. Fix it too. Too many? Let the check "
                'skip exactly the older ones, which is no loosening, and add them as a task: agent task add "Fix ..."') if ours else ""
        raise Stop(f"The change breaks something that works on {repo.main}:\n{broken}{hint}\nFix it, then run the same `done` again.")
    if not task["proof"]:
        not_rewritten(repo, task, path, before)
        return None
    shown, state = judged(task) or take_proof(repo, task, path, "after"), fingerprint(path, before)
    with repo.book() as book:
        own = find(book, task["id"])
        own["shaky"] = own.get("shaky") or not shown["code"] and own.get("proof_failed") == state
        own["proof_failed"] = state if shown["code"] else ""
    if shown["code"]:
        moved = ""
        if wrote := rewritten(path, before):
            moved = f"\nThese changed meanwhile, and were put back: {', '.join(wrote[:20])}. The new versions are in {set_apart(repo, task, path, wrote)}"
        raise Stop(f"The proof fails (exit {shown['code']}): {task['proof']}\n{shown['text']}{moved}{tell_made(repo, task)}\n"
                   f'Keep working. The user wants something else since that proof was written? agent task proof {called(task)} "NEW COMMAND"   Cannot solve it? agent task stuck {called(task)} "WHY"')
    not_rewritten(repo, task, path, before)
    return shown


def not_rewritten(repo, task, path, before):
    """A check may rewrite files, such as a lock file. The worker decides once whether that belongs to the work."""
    written = rewritten(path, before)
    if not written:
        return
    with repo.book() as book:
        current = find(book, task["id"])
        known = current.get("rewrote", [])
        # One that belongs to the work may have to change again. Ask that once, as some differ on every run.
        again = [name for name in names("diff", "--name-only", origin(task, path, repo.main), "HEAD", cwd=path) if name in written and known.count(name) == 1]
        current["rewrote"] = [*known, *again, *sorted(set(written) - set(known))]
    folder, patched = set_apart(repo, task, path, written), set(written).intersection(submodules(path))
    if again or set(written) - set(known):
        raise Stop(f"These changed while the check ran, by it or by you: {', '.join(written[:20])}. The new versions are in {folder}, and "
                   f"your copy is as before.\nDo they belong to the work (a lock file, for example)? Then move them back to {path} and run {git_in(path)} add FILE. "
                   + "".join(f"For the submodule {name}: {git_in(path / name)} apply {shlex.quote(str(folder / name))}.patch, then commit and push it there. " for name in patched)
                   + f"Either way, run the same `done` again.{tell_made(repo, task)}")


def heard(repo, task):
    """What the user said since the worker last looked, once."""
    with repo.book() as book:
        current = find(book, task["id"])
        new, current["read"] = current["words"][current.get("read", 0):], len(current["words"])
        if not new:
            current["done_for"] = current["read"]  # Whatever comes after these words is still to do.
    return "The user has said more since you began:\n  " + "\n  ".join(new) + "\nDo that too, or instead, then run `done` again." if new else ""


def move(repo, task, path, message, base, files, live, mixed=()):
    """Put one commit on main. False when main moved meanwhile."""
    if (files or live) and git("rev-parse", repo.main, cwd=path) != base:
        return False
    with repo.book() as book:
        current = find(book, task["id"])
        if current["state"] not in ("running", "building") or len(current["tries"]) != len(task["tries"]):
            raise Stop(f"Task {task['id']} is {current['state']} now, so nothing was put on {repo.main}. Report that and stop.")
    if new := heard(repo, task):
        raise Stop(new)
    if not files and not live:
        return True
    look_again(repo, task, live)
    ready = {**live, **wait_for_people(repo, task, message, list(live), files)}
    before = {name: old for name, old in (task.get("live") or {}).items() if name in mixed and old[1]
              and not git("log", "-1", "--format=%h", f"--since=@{int(task['tries'][0]['at']) + 1}", base,
                          *(f"^{commit}" for commit in task["landed"][-1:]), "--", name, cwd=path)}  # Or people saved it since.
    if early := [name for name in live if live[name] == saved(path, name)]:
        message += f" ({', '.join(early)}: already committed by the user or another task)"
    parent = base
    if before:
        parent = git("commit-tree", tree(path, base, before), "-p", base, "-m", f"Unsaved edits from before task {task['id']}", cwd=path)
    commit = git("commit-tree", tree(path, "HEAD", live), "-p", parent, "-m", f"{message}\n\nTask: {task['id']}", cwd=path)
    moved = forward(repo, path, commit, base, ready)
    if moved.returncode:
        if not repo.checkout or git("rev-parse", repo.main, cwd=path) != base:
            return False
        with repo.book() as book:
            put_back(repo, book, task, "asking", only="files", put=0, finished=find(book, task["id"]).get("said", ""), question=f"The work is finished, but git refuses to put it on {repo.main} in "
                     f"{repo.checkout}: {moved.stderr.strip()[:500]} Can you clear that up?")
        raise Stop(f"Git refuses to update {repo.main}. The user is asked. Your work is kept. Report and stop.")
    for name in files if repo.checkout else ():  # Else the user's next commit takes a submodule back.
        if (repo.checkout / name / ".git").exists() and git("submodule", "update", "-q", "--recursive", "--", name, cwd=repo.checkout, fine=True).returncode:
            print(f"The submodule {name} in {repo.checkout} is still the old one. Tell the user to run: git submodule update")
    return True


def forward(repo, path, commit, base, ready):
    """Move main to this commit. `ready` are the files that already are in the main checkout as this makes them."""
    move = lambda folder: git("update-ref", f"refs/heads/{repo.main}", commit, base, cwd=folder, fine=True)
    if not repo.checkout:
        return move(repo.home)
    stage(repo.checkout, ready)  # Git then sees that the live files already are what main becomes.
    if git("write-tree", cwd=repo.checkout, fine=True).stdout.strip() == git("rev-parse", f"{commit}^{{tree}}", cwd=path):  # No file is left to change.
        if not (moved := move(repo.checkout)).returncode:
            return moved
    moved = git("merge", "-q", "--ff-only", "--no-autostash", "--no-overwrite-ignore", commit, cwd=repo.checkout, fine=True)
    if moved.returncode and ready:
        git("reset", "-q", "--", *ready, cwd=repo.checkout, fine=True)
    return moved


def tree(path, start, changes):
    index = {"GIT_INDEX_FILE": str(git_file(path, "agent-index"))}
    git("read-tree", start, cwd=path, env=index)
    stage(path, changes, index)
    return git("write-tree", cwd=path, env=index)


def stage(folder, changes, index=None):
    for name, (mode, blob) in changes.items():
        git("update-index", *(["--add", "--replace", "--cacheinfo", f"{mode},{blob},{name}"] if blob else ["--force-remove", "--", name]), cwd=folder, env=index)


def landed(repo, task, since=None):
    """This task's commits on main, oldest first."""
    since = task["added"] if since is None else since
    return git("log", "--reverse", "--format=%h", f"--grep=^Task: {task['id']}$", f"--since=@{int(since)}", repo.main, cwd=repo.home).split()


def landed_files(repo, commits):
    return {name for commit in commits for name in names("show", "--format=", "--name-only", commit, cwd=repo.home)}


def finish(repo, was, path, message, shown, left=None, head=""):
    """The work is on main. The judge is next."""
    key = was["id"]
    with repo.book() as book:
        if moved_on(book, was) and find(book, key)["state"] != "dropped":  # Corrected in the moment when it landed. That is still to do.
            find(book, key)["landed"] = landed(repo, was)
            return
        task = find(book, key)
        dropped = task["state"] == "dropped"  # In the moment when it landed.
        commits = landed(repo, task)
        files = landed_files(repo, commits)
        task["kept"] = ""
        left_out = sorted({each for each in [*task.get("made", []), *task.get("rewrote", [])] if (path / each).exists() and each in task.get("made", [])
                           or any((repo.home / "left-out" / str(key) / name).exists() for name in (each, each + ".patch"))})  # A submodule leaves a patch.
        left_out = [name for name in left_out if name not in files] + [name for name in task.get("skipped", []) if name in ignored(path)]
        head = head or git("rev-parse", "HEAD", cwd=path)
        release(repo, task)
        if repairing(book, task):  # What it repaired must not pass as an old problem when it comes back.
            book["known"] = {}
        changes_checks = sorted(set(checking_files(repo, files)))
        seen = task.get("passed") or flow(task)["look"] == "none" and commits and not changes_checks
        task.update(state="dropped" if dropped else "accepted" if seen else "judging", see="", left_out=left_out[:20], empty=not landed(repo, task, since=task["tries"][-1]["at"]), left=task.get("left", []) if left is None else left[:20],
                    files=[], blobs={}, rewrote=[], after=shown, message=message, seen=now(), landed=commits, made=[], told_made=[], finished="", check_changed=changes_checks)
        if seen and not dropped:
            task.update(told=False, closed=now(), issues=[], still=[])
        for name in ("live", "handed", "ignored", "skipped", "stashes"):
            task.pop(name, None)
        page(repo, book)
    tip = git("rev-parse", "-q", "--verify", f"refs/heads/agent-work/{key}", cwd=repo.home, fine=True).stdout.strip()
    if tip == head:
        git("branch", "-D", f"agent-work/{key}", cwd=repo.home, fine=True)
    elif tip:
        late = unused(f"agent-work/{key}-late", repo.home)
        git("branch", "-m", f"agent-work/{key}", late, cwd=repo.home, fine=True)
        print(f"NOT on {repo.main}: files that changed while `done` was running. They are on branch {late}: "
              + short(", ".join(names("diff", "--name-only", head, tip, cwd=repo.home)), 300))
    print(f"Task {key} is on {repo.main}: {' '.join(commits) or 'no files changed'}. "
          + (f"But the user dropped it at that moment. Say so in your report. Unwanted there too? agent task add \"Undo {' '.join(reversed(commits))}\" --as rework" if dropped
             else "It is done." if seen else "The judge looks at it later."))
    if left_out:
        print(f"Not on {repo.main}, as git ignores them, or as they were written while the check or proof ran: {short(', '.join(left_out), 300)}. "
              f"The last kind is in {repo.home / 'left-out' / str(key)}")
    if task.get("unchecked"):
        print(task["unchecked"])


# ---------------------------------------------------------------- waiting for people

def in_the_way(repo, files):
    """What in the main checkout must be saved or finished first: file names, and what git is still busy with."""
    if not repo.checkout:
        return [], ""
    unsaved = set(dirty(repo.checkout))
    tracked = set(names("ls-files", cwd=repo.checkout)) if files else set()
    busy = f"a {operation} is half done" if (operation := unfinished(repo.checkout)) else ""
    if not busy and (lock := git_file(repo.checkout, "index.lock")).exists():
        busy = f"git is busy there, or was cut off and left {lock}"
    if tracked and git("config", "core.ignorecase", cwd=repo.checkout, fine=True).stdout.strip() == "true":
        tracked = tracked.union(name for name in files if name.lower() in {each.lower() for each in tracked})
    replaced = lambda name: any(str(each) in tracked and (repo.checkout / each).is_symlink() for each in Path(name).parents)  # A link becomes a folder.
    return [name for name in files if name in unsaved or name not in tracked and not replaced(name) and in_use(repo.checkout, name)], busy


def in_use(folder, name):
    """Whether something git does not know is where a new file must go."""
    file = folder / name
    if file.is_dir() and not file.is_symlink():
        return bool(names("ls-files", "--others", "--", name, cwd=folder))
    return os.path.lexists(file)


def wait_for_people(repo, task, message, live, files, moving=True):
    """The files that are unsaved in the main checkout, but already exactly what this task makes of them. Nothing else may be in the way."""
    path, same = repo.slot(task["slot"]), {}
    for _ in range(20):  # Another git command usually needs only a moment.
        waits, busy = in_the_way(repo, files)
        if waits:
            here = blobs(repo.checkout, waits)
            same = {name: saved(path, name) for name in waits if name in (task.get("handed") or {}) or here[name] == saved(path, name)}
            waits = [name for name in waits if name not in same]
        if waits or not busy.startswith("git is busy"):
            break
        time.sleep(0.25)
    if (waits or busy) and not moving:  # Maybe it is another task that is landing right now.
        with repo.lock("main", task=task):
            return wait_for_people(repo, task, message, live, files)
    if waits or busy:
        hold(repo, task, message, live, waits, busy)
    return same


def saved(path, name):
    """[mode, object] of a file in the copy's last commit, like `blobs`."""
    line = git("ls-tree", "HEAD", "--", name, cwd=path).split()
    return [line[0], line[2]] if line else ["", ""]


def hold(repo, task, message, live, waits, why):
    """Keep finished work until people have saved theirs. It continues by itself after that."""
    reason = f"{repo.checkout} has unsaved edits in: {', '.join(waits[:10])}" if waits else f"{repo.checkout} is not ready: {why}"
    with repo.book() as book:
        event(book, "main has edits", task=task["id"])
        put_back(repo, book, task, "held", finished=message, files=live, waits=waits, reason=reason)
    raise Stop(f"{reason}\nThat is someone else's work: do not touch it. Yours is finished and kept, and lands when that is committed or put back. Report and stop.")
