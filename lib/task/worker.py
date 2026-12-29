"""What a worker does: start, prove, finish, or give back."""

import re

from checks import take_proof, usual_seconds
from copies import last_sign, release, settle
from landing import checking_files, commit_copy, land, landed, live_edits, live_files
from repo import Stop, ago, event, failures, find, git, me, names, now, short, words_from
from results import page

SILENT = 2 * 3600       # A worker without any sign of life for this long has lost its task.


def brief(repo, task):
    key, path, tries = task["id"], repo.slot(task["slot"]), len(failures(task))
    lines = [f"TASK {key}" + (f", try {tries + 1}" if tries else ""), "", "The user said:"]
    lines += ["  " + words.replace("\n", "\n  ") for words in task["words"]]
    if task.get("reference"):
        lines += ["Match these pictures: " + " ".join(task["reference"])]
    if task.get("finished"):
        given = " ".join(f"'{name}'" for name in task.get("files", []))
        return "\n".join(lines + ["", "The work is finished. It only could not reach main at the time. Run this and fix what it says:",
                                  f"  cd {path} && agent task done {key} \"{short(task['finished'], 80)}\" {given}".rstrip()])
    if tries:
        lines += ["", "Earlier tries failed. Do not repeat them:"] + [f"  {short(why, 400)}" for why in failures(task)[-3:]]
    if task["issues"]:
        lines += ["The judge listed these. Fix every one:"]
        lines += [f"  {number}. {issue}" for number, issue in enumerate(task["issues"][-1], 1)]
    if task["tries"][-1].get("why"):
        lines += [f"The new approach: {task['tries'][-1]['why']}"]
    lines += ["", f"1. Work in your own copy: cd {path}"]
    if repo.config["direct"] and repo.checkout:
        lines += [f"   Except {', '.join(repo.config['direct'])}: edit those in {repo.checkout}, run the proof there, and name the files in `done`."]
    if task["proof"]:
        lines += [f"2. See the problem first: agent task proof {key}      ({short(task['proof'], 120)})"]
    else:
        lines += ["2. Choose a command that shows the result where the user would see it. A test, a number or a picture:",
                  f'   agent task proof {key} "COMMAND"']
    minutes = usual_seconds(repo) / 60
    lines += ["3. Change only what the user asked for. Run the proof again after each change. Two guesses failed? Research first.",
              f'4. agent task done {key} "WHAT CHANGED"      runs the checks and puts it on {repo.main}']
    if minutes > 1.5:
        lines += [f"   It takes about {minutes:.0f} min. Allow it that long, or run it in the background."]
    lines += ["", f'Cannot solve it: agent task stuck {key} "WHY".  Only the user can decide: agent task ask {key} "QUESTION".',
              f"Do not start agents, commit to {repo.main}, or wait for the judge. After `done`, report in five lines: what works now,",
              "the proof, and everything you did not test or are unsure about. Lost? Run `agent task` in your copy."]
    return "\n".join(lines)


def start(repo, args):
    with repo.book() as book:
        task = find(book, args.id)
        key, failed, tries = task["id"], failures(task), len(task["tries"])
        if task["state"] == "running":
            quiet = now() - last_sign(repo, task)
            if not (me(book) and task["tries"][-1]["who"] == me(book) or repo.worker_slot == task["slot"]):
                if quiet < SILENT:
                    raise Stop(f"Another worker has task {key} (last sign of life {ago(now() - quiet)} ago). Report that and stop.")
                event(book, "silent", task=key)
                task["tries"][-1]["ended"] = "went silent"
                begin(book, task, args)
        else:
            may_start(repo, book, task, failed, args)
            used = {each["slot"] for each in book["tasks"] if each["slot"]}
            free = [n for n in range(1, repo.config["workers"] + 1) if n not in used]
            if not free:
                raise Stop(f"All {repo.config['workers']} places are in use. Wait until one finishes: end your turn.")
            task["slot"] = free[0]
            begin(book, task, args)
        clean = len(failed) >= 2 and len(failed) > task.get("restarted", 0) and not task.get("finished")  # Twice wrong: start over.
        task.setdefault("live", live_edits(repo))
    try:
        settle(repo, task, clean)
    except BaseException:
        with repo.book() as book:
            task = find(book, key)
            task.update(state="open", slot=None)
            del task["tries"][tries:]
        raise
    if clean:
        with repo.book() as book:
            find(book, key)["restarted"] = len(failed)
    print(brief(repo, task))


def begin(book, task, args):
    task.update(state="running", seen=now(), sent=0)
    task["tries"].append({"who": me(book), "at": now(), "why": args.why or ""})
    event(book, "start", task=task["id"])


def may_start(repo, book, task, failed, args):
    key = task["id"]
    if book["paused"]:
        raise Stop(f"Paused by the user: {book['paused']}. Start nothing until `agent task resume`.")
    if task["state"] != "open":
        raise Stop(f"Task {key} is {task['state']}. Report that and stop.")
    if waits := [n for n in task["needs"] if find(book, n)["state"] not in ("accepted", "dropped")]:
        raise Stop(f"Task {key} needs {', '.join(map(str, waits))} first.")
    if len(failed) < 2 or task.get("finished"):
        return
    listed = "\n".join(f"  {short(why, 300)}" for why in failed)
    helped = max([task.get("helped", 0), *(find(book, n).get("closed", 0) for n in task["needs"])]) > task["tries"][-1]["at"]
    if len(failed) % 4 == 0 and not helped:
        raise Stop(f"Task {key} failed {len(failed)} times:\n{listed}\nTrying again will not help. Find what is missing and add it as "
                   f'smaller tasks: agent task add "PART" --before {key}\nOr let the user choose: agent task ask {key} "..."')
    if not (args.why or "").strip():
        raise Stop(f"Task {key} failed {len(failed)} times:\n{listed}\nSay why, and what will be different: "
                   f'agent task start {key} --why "..."')


def mine(repo, book, key):
    task = find(book, key)
    if task["state"] != "running":
        raise Stop(f"Task {task['id']} is {task['state']}, not running. Start it first: agent task start {task['id']}")
    owner = task["tries"][-1]["who"]
    if owner and me(book) and owner != me(book):
        raise Stop(f"Another worker has task {task['id']} now. Stop here. Your work is on branch task/{task['id']}.")
    if not (repo.slot(task["slot"]) / ".git").exists():
        raise Stop(f"Your copy {repo.slot(task['slot'])} is gone. Make it again: agent task start {task['id']}")
    task["seen"] = now()
    return task


def proof(repo, args):
    with repo.book() as book:
        task = find(book, args.id)
        running = task["state"] == "running"
        if running:
            mine(repo, book, args.id)
        if args.command and args.command != task["proof"]:
            if task["proof"] and running and task["proof"] not in task["changed_proof"]:
                task["changed_proof"].append(task["proof"])
            task.update(proof=args.command, before=None)
        if not task["proof"]:
            raise Stop(f'Say how to see it: agent task proof {task["id"]} "COMMAND"')
        first = task["before"] is None
    late = False
    if first and running:
        path = repo.slot(task["slot"])
        late = bool(names("status", "--porcelain", cwd=path) or names("diff", "--name-only", f"{repo.main}...HEAD", cwd=path)
                    or repo.checkout and live_edits(repo) != (task.get("live") or {}))
    shown = {**take_proof(repo, task, repo.here, "before" if first else "now"), "late": late}
    if first:
        with repo.book() as book:
            find(book, args.id)["before"] = shown
    print(("BEFORE" if first else "NOW") + f"  exit {shown['code']}\n{shown['text']}")
    if shown["pictures"]:
        print("Open: " + " ".join(shown["pictures"] + task.get("reference", [])))
    if late:
        print("You had already changed something, so this does not show how it was. The judge is told.")
    elif first and not shown["code"] and not shown["pictures"]:
        print("It already succeeds, so it proves little. Prefer a command that fails until the task is done.")


def done(repo, args):
    message = re.sub(r"(?im)^\s*co-authored-by:.*\n?", "", words_from(args.words)).strip()
    if not message:
        raise Stop("Say what changed.")
    with repo.book() as book:
        task = mine(repo, book, args.id)
    key, path = task["id"], repo.slot(task["slot"])
    with repo.lock(f"done-{path.name}", busy=f"`done` is already running for task {key}. Wait until that one finishes."):
        live = live_files(repo, task, args.files)
        commit_copy(repo, task, path, message)
        shown = land(repo, task, path, message, live)
        with repo.book() as book:
            task = find(book, key)
            commits = landed(repo, task)
            files = [name for commit in commits for name in names("show", "--format=", "--name-only", commit, cwd=repo.home)]
            release(repo, task)
            task.update(state="judging", after=shown, message=message, seen=now(), landed=commits, made=[], choose=[],
                        finished="", check_changed=sorted(set(checking_files(repo, files))))
            task.pop("live", None)
            page(repo, book)
        git("branch", "-D", f"task/{key}", cwd=repo.home, fine=True)
    print(f"Task {key} is on {repo.main}: {' '.join(commits) or 'no files changed'}. The judge looks at it later.")
    print("Report now in five lines: what works, the proof, and everything not tested or unsure. Then stop.")


def stuck(repo, args):
    give_back(repo, args, "open")


def ask(repo, args):
    give_back(repo, args, "asking")


def give_back(repo, args, state):
    words = words_from(args.words)
    with repo.book() as book:
        task = find(book, args.id)
        if task["state"] not in ("running", "open"):
            raise Stop(f"Task {task['id']} is {task['state']}.")
        if repo.worker_slot and task["slot"] != repo.worker_slot:
            raise Stop(f"Task {task['id']} is not yours.")
        release(repo, task)
        task.update(state=state, finished="")
        if state == "asking":
            task["question"] = words
        else:
            if not task["tries"]:
                task["tries"].append({"who": me(book), "at": now(), "why": ""})
            task["tries"][-1]["failed"] = words
            event(book, "stuck", task=task["id"])
    print(f"Saved. The work so far is on branch task/{task['id']}. "
          + ("Others continue while the user decides." if state == "asking" else "Someone will take a new approach.") + " Report and stop.")
