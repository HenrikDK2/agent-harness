"""The workers' own copies of the code, and the branches that keep unfinished work."""

import contextlib
import os
from pathlib import Path
import re
import shutil
import sys

from repo import DAY, Stop, dirty, find, git, git_file, git_in, moved_on, names, now


def tail(text, lines=12):
    kept = [line[:220] for line in text.splitlines() if line.strip()][-lines:]
    return "\n".join("  " + line for line in kept)


def unused(name, cwd):
    """The name itself, or with the first free number behind it."""
    number, free = 1, name
    while not git("rev-parse", "-q", "--verify", f"refs/heads/{free}", cwd=cwd, fine=True).returncode:
        number += 1
        free = f"{name}-{number}"
    return free


def within(commit, tip, path):
    return not git("merge-base", "--is-ancestor", commit, tip, cwd=path, fine=True).returncode


def origin(task, path, main):
    """The state of main that this copy is built on, also when the user has removed that from main since."""
    brought = next((each for each in reversed(task.get("brought", [])) if within(each, "HEAD", path)), "")
    return brought if brought and not within(brought, main, path) else git("merge-base", main, "HEAD", cwd=path)


def conflicts(path):
    return names("diff", "--name-only", "--diff-filter=U", cwd=path)


def unfinished(path):
    """The git operation that is half done in a folder, if any."""
    steps = {"MERGE_HEAD": "merge", "rebase-merge": "rebase", "rebase-apply": "rebase", "CHERRY_PICK_HEAD": "cherry-pick", "REVERT_HEAD": "revert",
             "BISECT_START": "bisect"}
    return next((name for file, name in steps.items() if git_file(path, file).exists()), "")


def undo_half(path, name, branch):
    """Keep a half-made merge on a branch of its own. The work itself goes back to before it."""
    if operation := unfinished(path):
        index = {"GIT_INDEX_FILE": str(git_file(path, "agent-index"))}
        git("read-tree", "HEAD", cwd=path, env=index)
        git("add", "-A", cwd=path, env=index)
        commit = git("commit-tree", git("write-tree", cwd=path, env=index), "-p", "HEAD", "-m", f"Half a {operation}: {name}", cwd=path)
        git("branch", unused(f"{branch}-half-merged", path), commit, cwd=path)
        git(operation, "reset" if operation == "bisect" else "--abort", cwd=path)


def save_leftovers(path, name, branch="agent-work/leftover"):
    """Commit whatever is unfinished in a copy, so nothing is ever lost."""
    undo_half(path, name, branch)
    if dirty(path):
        git("add", "-A", "--sparse", cwd=path)
        if left := names("diff", "--name-only", "--ignore-submodules=none", cwd=path):
            raise Stop(f"Unsaved work inside {', '.join(left)}, which is a repository of its own")
        git("commit", "-q", "--no-verify", "--allow-empty", "-m", f"Unfinished: {name}", cwd=path)
        if not git("branch", "--show-current", cwd=path):
            git("branch", unused(branch, path), cwd=path)
    if git_file(path, "sequencer").exists():  # Else the next task here cannot pick commits.
        git("cherry-pick", "--quit", cwd=path, fine=True)


def behind_link(folder, name):
    """Whether a folder on the way is a link, so this name is really a file somewhere else."""
    return any((folder / parent).is_symlink() for parent in Path(name).parents)


def clear(path, files):
    """Remove these files and the folders that they leave empty. A file may become a folder, or the other way round."""
    for name in sorted(files):  # A link before the names behind it.
        if behind_link(path, name):
            continue
        with contextlib.suppress(FileNotFoundError, NotADirectoryError, IsADirectoryError, PermissionError):  # The last is a folder on macOS.
            (path / name).unlink()
        with contextlib.suppress(OSError):
            for parent in list(Path(name).parents)[:-1]:
                (path / parent).rmdir()


@contextlib.contextmanager
def with_live_files(repo, path, files):
    """The worker's copy with the live files on top, as main will be once both have landed. They are noted, in case this is killed."""
    if files:
        git_file(path, "agent-live").write_text("\0".join(files), errors="surrogateescape")
    try:
        clear(path, files)
        for name in files:
            source, target = repo.checkout / name, path / name
            if not behind_link(repo.checkout, name) and (source.is_symlink() or source.is_file()):
                target.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy(source, target, follow_symlinks=False)  # With the time of now, so that builds see the change.
        yield
    finally:
        tidy(path)


def tidy(path):
    """What a killed command left in a copy: git's lock, and live files that belong to the main checkout."""
    lock = git_file(path, "index.lock")
    if lock.exists() and now() - lock.stat().st_mtime > 60:
        lock.unlink()
    note = git_file(path, "agent-live")
    if not note.exists():
        return
    files = note.read_text(errors="surrogateescape").split("\0")
    clear(path, files)
    for name in files:
        if not git("cat-file", "-e", f"HEAD:{name}", cwd=path, fine=True).returncode:
            git("checkout", "-q", "HEAD", "--", name, cwd=path)
    note.unlink()


def ignored(path):
    """What git ignores here. A folder counts as one name."""
    found, folder = [], None
    for name in sorted(names("ls-files", "--others", "--ignored", "--exclude-standard", "--directory", cwd=path)):
        if folder and name.startswith(folder):
            continue
        found.append(name)
        folder = name if name.endswith("/") else folder
    return found


def set_aside(path):
    """Keep a copy that git cannot read or save. Returns where its files are now."""
    kept = path.with_name(f"{path.name}-broken-{int(now())}")
    # Locked, so that git keeps what it knows about this copy, such as commits inside submodules.
    git("update-ref", "--no-deref", "HEAD", "HEAD", cwd=path, fine=True)  # Leaves the task's branch, also in the middle of a conflict.
    git("worktree", "lock", "--reason", "agent task kept it", path, cwd=path, fine=True)
    path.rename(kept)
    git("worktree", "repair", kept, cwd=kept, fine=True)
    print(f"agent task: git cannot save {path}. Its files are kept in {kept}", file=sys.stderr)
    return str(kept)


def prepare(repo, path, revision, keep=True):
    """A clean copy at `revision`. Ignored files such as build caches stay, which keeps builds fast."""
    if (path / ".git").exists():
        try:
            tidy(path)
            if keep:
                save_leftovers(path, "found in a copy nobody was using")
            else:
                git("add", "-A", "--sparse", cwd=path)
            git("checkout", "-q", *([] if keep else ["--force"]), "--detach", revision, cwd=path)
            fresh_submodules(repo, path)
            trim(path, repo.config["cache_gb"] * 1e9)
            return
        except Stop:
            set_aside(path)
    elif path.exists():
        set_aside(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    git("worktree", "prune", cwd=repo.home)
    git("worktree", "add", "-q", "--force", "--detach", path, revision, cwd=repo.home)
    fresh_submodules(repo, path)


def trim(path, limit):
    """Old builds and test output, the largest first, until the rest fits. Else every copy grows until the disk is full."""
    sizes = sorted(((size(path / name), name) for name in ignored(path) if not (path / name / ".git").exists()), reverse=True)
    total = sum(each for each, _ in sizes)
    for each, name in sizes:
        if total <= limit:
            return
        remove(path / name)
        total -= each


def size(file):
    """What it takes on the disk."""
    found = 0
    for each in [file, *(Path(folder, name) for folder, _, inside in os.walk(file) for name in inside)] if not file.is_symlink() else []:
        with contextlib.suppress(OSError):
            found += each.lstat().st_blocks * 512
    return found


def remove(file):
    if file.is_dir() and not file.is_symlink():
        shutil.rmtree(file, ignore_errors=True)
    else:
        file.unlink(missing_ok=True)


def submodules(path):
    """The submodules that are there, also those of submodules."""
    if not (path / ".gitmodules").is_file():
        return []
    listed = git("config", "-z", "-f", ".gitmodules", "--get-regexp", r"\.path$", cwd=path, fine=True).stdout  # Fails when the last one was removed.
    found = [entry.partition("\n")[2] for entry in listed.split("\0") if entry]
    return [name for module in found if (path / module / ".git").exists() for name in (module, *(f"{module}/{inner}" for inner in submodules(path / module)))]


def inside_submodules(path):
    """The new files in each submodule: (submodule, name)."""
    return {(module, name) for module in submodules(path) for name in names("ls-files", "--others", "--exclude-standard", cwd=path / module)}


def hide(path, files):
    """Let git ignore these new files inside submodules, in this copy only. What was built there can be used again."""
    for module, name in sorted(files):
        exclude = git_file(path / module, "info/exclude")
        exclude.parent.mkdir(parents=True, exist_ok=True)
        with exclude.open("a", errors="surrogateescape") as file:
            file.write("\n/" + re.sub(r"([\\*?\[\] ])", r"\\\1", name))


def set_apart(repo, task, path, files):
    """Take files that a check or proof wrote out of the copy, so the check sees what main will have. Where they are now."""
    folder = repo.home / "left-out" / str(task["id"])
    modules = submodules(path)
    for name in files:
        if name in modules:  # It stays where it is, and its changes become a patch.
            commit = git("rev-parse", f"HEAD:{name}", cwd=path)
            (folder / name).parent.mkdir(parents=True, exist_ok=True)
            git("diff-index", "-p", "--binary", "--submodule=diff", f"--output={folder / name}.patch", commit, cwd=path / name)
            git("submodule", "update", "-q", "--force", "--recursive", "--", name, cwd=path)
            continue
        if os.path.lexists(path / name):
            (folder / name).parent.mkdir(parents=True, exist_ok=True)
            shutil.move(path / name, folder / name)
        if not git("cat-file", "-e", f"HEAD:{name}", cwd=path, fine=True).returncode:
            git("checkout", "-q", "HEAD", "--", name, cwd=path)
    return folder


def fresh_submodules(repo, path, must=False):
    """The submodules in use, at the commits this copy names. Only for a copy with nothing unsaved."""
    if (path / ".gitmodules").is_file():  # Also those that only an earlier worker fetched here.
        used = [line[1:].split()[1] for folder in (repo.checkout, path) if folder
                for line in git("submodule", "status", cwd=folder, fine=True).stdout.splitlines() if line[:1] != "-"]
        for name in dict.fromkeys(used):
            update = lambda: git("submodule", "update", "-q", "--init", "--recursive", "--", name, cwd=path, fine=True)
            if not update().returncode:
                continue
            # A commit that nobody pushed yet is still in the copy where it was made.
            commit = git("rev-parse", "-q", "--verify", f":{name}", cwd=path, fine=True).stdout.strip()
            for other in [*repo.slots.glob(f"*/{name}/.git"), *([repo.checkout / name / ".git"] if repo.checkout else [])]:
                if other.exists() and other.parent != path / name and not git("cat-file", "-e", commit, cwd=other.parent, fine=True).returncode:
                    git("fetch", "-q", other.parent, commit, cwd=path / name, fine=True)
                    break
            if (failed := update()).returncode:
                if must and (path / name / ".git").exists():  # Else `done` would take the submodule back to where it is now.
                    raise Stop(f"Could not get the right commit of submodule {name}: {failed.stderr.strip()[-300:]}\nTell the user.")
                print(f"agent task: could not get submodule {name}", file=sys.stderr)


def settle(repo, task, clean=False, same=False):
    """Put the task's own branch in its copy. Safe to repeat after a crash at any point."""
    path, branch = repo.slot(task["slot"]), f"agent-work/{task['id']}"
    if same and (path / ".git").exists():
        with contextlib.suppress(Stop):
            tidy(path)
            own_branch(repo, task, path)
    if (path / ".git").exists() and git("branch", "--show-current", cwd=path, fine=True).stdout.strip() == branch:
        return
    prepare(repo, path, repo.main)
    exists = not git("rev-parse", "-q", "--verify", f"refs/heads/{branch}", cwd=path, fine=True).returncode
    if exists and clean:  # Keep the old try to look at.
        git("branch", "-m", branch, unused(f"{branch}-try", path), cwd=path)
        exists = False
    if not exists:
        with repo.book() as book:
            find(book, task["id"])["brought"] = [git("rev-parse", "HEAD", cwd=path)]
    git("checkout", "-q", "--ignore-other-worktrees", *([] if exists else ["-b"]), branch, cwd=path)
    git("clean", "-qfd", cwd=path)  # All work is saved. What is left was ignored for the task before, such as packages, and is not for this one.
    fresh_submodules(repo, path, must=True)


def own_branch(repo, task, path, strict=False):
    """Agents like to make branches. What they made there moves to the task's branch. What was not made for this task
    never does: `done` refuses it (strict), and otherwise it is kept on a branch of its own."""
    branch, showing = f"agent-work/{task['id']}", lambda: git("branch", "--show-current", cwd=path)
    if not strict and showing() != branch:  # Else the half-made merge hides the branch that it is made on.
        undo_half(path, f"task {task['id']}", branch)
    current = showing()
    operation, steps = unfinished(path), git_file(path, "sequencer/todo")
    if strict and (operation in ("rebase", "bisect") or steps.exists()):  # Only some of the commits are there now.
        operation = operation or ("revert" if steps.read_text().startswith("revert") else "cherry-pick")
        go_on = "" if operation == "bisect" else (f"Solve what is in conflict, then: {git_in(path)} add -A && {git_in(path)} -c core.editor=true {operation} --continue\n"
                                                  "Repeat that until it is finished. Or ")
        raise Stop(f"A {operation} is half done in your copy, so part of your work is missing there.\n{go_on}undo it: "
                   f"{git_in(path)} {operation} {'reset' if operation == 'bisect' else '--abort'}\nThen run the same `done` again.")
    if operation or current == branch and not strict:
        return
    exists = not git("rev-parse", "-q", "--verify", f"refs/heads/{branch}", cwd=path, fine=True).returncode
    behind = exists and git("merge-base", "--is-ancestor", branch, "HEAD", cwd=path, fine=True).returncode
    made = git("log", "--format=%ct", "HEAD", f"^{repo.main}", f"^{origin(task, path, repo.main)}", *([f"^{branch}"] if exists and not strict else []), cwd=path).split()
    foreign = any(int(when) < int(task["tries"][0]["at"]) for when in made) and not task.get("mixed")
    if not behind and not foreign:
        if current != branch:
            git("checkout", "-q", "--ignore-other-worktrees", "-B", branch, cwd=path)
    elif strict:
        if behind:
            raise Stop(f"Your copy has {current or 'an older commit'} checked out, which lacks work that you saved on {branch}.\n"
                       f"Go back: {git_in(path)} checkout {branch}\nThen run the same `done` again. Need something from the other place? {git_in(path)} cherry-pick COMMIT")
        with repo.book() as book:
            find(book, task["id"])["mixed"] = True
        raise Stop(f"Your copy holds commits from before this task, so someone else's: {git_in(path)} log {repo.main}..HEAD\n"
                   f"Leave them out: {git_in(path)} checkout -B {branch} {repo.main}, then {git_in(path)} cherry-pick only your own commits, then run the same `done` again.\n"
                   "Did the user ask for exactly those commits? Then only run `done` again. The judge is told.")
    elif foreign or dirty(path) or made:
        git("checkout", "-q", "-b", unused(f"{branch}-other", path), cwd=path)


def release(repo, task):
    """Free the copy. The unfinished work stays on the task's branch."""
    path = repo.slot(task["slot"]) if task.get("slot") else None
    task["slot"] = None
    if path:
        remove(repo.scratch(path.name))
    if path and (path / ".git").exists():
        try:
            tidy(path)
            own_branch(repo, task, path)
            set_apart(repo, task, path, [name for name in task.get("made", []) if not names("ls-files", "--", name, cwd=path)])
            save_leftovers(path, f"task {task['id']}", f"agent-work/{task['id']}")
            git("checkout", "-q", "--detach", cwd=path)
        except Stop:
            task["kept"] = set_aside(path)


def put_back(repo, book, was, state, needs=None, **more):
    """Finished work that cannot land yet. It is not a failed try. Never takes a copy from someone who began anew."""
    task = find(book, was["id"])
    if moved_on(book, was):
        raise Stop(f"Task {task['id']} is {task['state']} now. Report that and stop.")
    release(repo, task)
    task.update(state=state, **more)
    if needs and needs not in task["needs"]:
        task["needs"].append(needs)


def last_sign(repo, task):
    """When this task last showed life: a command, a running check or proof, or an edit in its copy or the live folders."""
    seen, path = task.get("seen", 0), repo.slot(task["slot"])
    files = list((repo.home / "logs").glob(f"running-{task['id']}-*"))
    with contextlib.suppress(OSError, Stop):
        files += [path / name for name in dirty(path)]
    if repo.checkout and repo.config["direct"] and now() - seen < DAY / 3:  # Others edit there too, so not for ever.
        files += [repo.checkout / name for name in dirty(repo.checkout, *repo.config["direct"])]
    latest = seen
    for file in files:
        with contextlib.suppress(OSError):
            latest = max(latest, file.stat().st_mtime)
    return latest


def marked(path, files):
    """Files that still hold both versions of a conflict."""
    found = []
    for name in files:
        with contextlib.suppress(OSError):
            text = (path / name).read_text(errors="replace")
            if re.search(r"^<{7} ", text, re.M) and re.search(r"^>{7} ", text, re.M):
                found.append(name)
    return found
