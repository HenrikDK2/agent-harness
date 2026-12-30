"""What a worker does: start, prove, finish, or give back."""

import contextlib
from itertools import islice
import os
from pathlib import Path
import re
from shlex import quote
import sys

from builder import hand_in
from checks import LONG, TIMED_OUT, keep_pictures, last_proof, rewritten, same_again, stop_orphan, take_proof, tell_made, usual_seconds
from copies import ignored, last_sign, origin, own_branch, prepare, release, set_apart, settle, tidy, with_live_files
from landing import blobs, bring_in_main, commit_copy, finish, heard, land, landed, live_edits, live_files, unnamed
from problems import talked
from real import not_to_match, shown as pictures_of
from repo import FOLLOW, PAGE, research_first, beside, DEAREST, Stop, ago, dirty, event, failures, find, same_wish, git, git_file, git_in, me, model, names, new_task, now, short, unopened, waits_for, words_from
import outlive
import titles
import usage
from workflows import flow, kind, thin

IN_USE = "A command is already running for task {}. Wait until that one finishes."
SILENT = 2 * 3600       # A worker without any sign of life for this long has lost its task.
QUIET = ("Write nothing but your commands: what has to be said, such as what you did not test or are unsure about, goes into `done`, `stuck` or `ask`, "
         "and your last message is one short line at most.")
TOO_SOON = 10 * 60      # Nobody has really tried before that. Those who gave up earlier all had an excuse.


def brief(repo, book, task):
    key, path, tries = task["id"], repo.slot(task["slot"]), len(failures(task))
    if len(task["tries"]) > 1:  # Tells this worker's commands from those of the one before.
        key = f"{key}.{len(task['tries'])}"
    lines = [f"TASK {task['id']}", QUIET, "", "The user said:"]
    lines += ["  " + words.replace("\n", "\n  ") for words in task["words"]]
    if task.get("brief"):
        lines += ["What the manager found out for you. It says how far this goes, and the user's words count above it. Is something in it not so? Do what is right, and say it in `done`:",
                  "  " + task["brief"].replace("\n", "\n  ")]
    lines += wishes(book)
    if (path / PAGE).is_file():
        lines += [f"Read {PAGE} first and keep to it. {FOLLOW}" + ("" if repo.config["check"] else " There is no check yet: build its skeleton and its check first.")]
    if task.get("built_on"):
        lines += ["Its parts, or what it waited for. What the user said there counts here too. Do only what is still missing:"] + [f"  {part}" for part in task["built_on"]]
    if task.get("reference"):
        lines += ["What it should look like. Open it first: " + " ".join(task["reference"])]
    lines += pictures_of(task)
    how = flow(task)
    if how["stages"] and (others := beside(book, task)):
        lines += ["What the judges accepted here last. Yours has to look as if the same hand made it for the same place, so open these too: " + " ".join(others)]
    if how["work"]:
        lines += ["", f"How to do this, as it is {how['name']} work:"] + [f"  - {each}" for each in how["work"]]
    if how["name"] == "plan":
        listed = [f"  {each['id']}: {short(each['words'][0], 90)}" for each in book["tasks"] if each["id"] != task["id"] and each.get("planned_by") != task["id"] and each["state"] not in ("accepted", "dropped")]
        own = [f"  {each['id']}: {short(each['words'][0], 90)}" for each in book["tasks"] if each.get("planned_by") == task["id"] and each["state"] == "open"]
        if own:
            lines += ["Added by an earlier try of this plan. They are yours to keep, order, rewrite, or take back: agent task drop ID \"WHY\"", *own]
        lines += ['Add your tasks yourself before `done`. One that uses what another makes, or edits the same files, waits for it: agent task after ID OTHER... --needs "WHAT". A brief of yours you may rewrite: agent task brief ID.']
        if listed:
            lines += ["On the list already. None of it again, and one of yours that edits the same files waits for it:", *listed[-100:]]
    if how["stages"]:
        stage = [*how["stages"]][task.get("stage", 0)]
        lines += ["It is made in stages, from large to small:"] + [f"  {name}: {what}" for name, what in how["stages"].items()]
        lines += [f"  NOW: {stage.upper()}. Leave what belongs to a later stage alone, as it would be made on something that still changes. Hand in as soon as this stage is right. "
                  "The judge says what comes next, and sends it back if you did more than this stage."]
    direct = [folder for folder in repo.config["direct"] if repo.checkout and not any(
        each.name and (repo.checkout / each / ".git").exists() for each in (Path(folder), *Path(folder).parents))]
    live = [f"   Except {', '.join(direct)}: edit those in {repo.checkout}"] if direct else []
    end = ["", f'Blocked, or cannot solve it: agent task stuck {key} "WHY".  Must someone else decide? agent task ask {key} "QUESTION".',
           f"Do not start agents, commit to {repo.main}, use `git stash` (the user shares it), or wait for the judge. Lost? Run `agent task` in your copy."]
    if task.get("finished"):
        since = task["words"][task.get("done_for", len(task["words"])):]
        more = [f"But since then the user said this, so do it first, in {path}:", *("  " + words.replace("\n", "\n  ") for words in since),
                f"What the work changed: {git_in(path)} diff {repo.main}..." + "".join(f"   and {(repo.checkout or Path()) / name}" for name in task.get("files", []))]
        return "\n".join(lines + ["", "The work is finished. It only could not reach main at the time.", *(more if since else []), *live,
                                  "Then run this and fix what it says:", f"  cd {quote(str(path))} && agent task done {key}", *end])
    if tries:
        lines += ["", "Earlier tries failed. Do not repeat them:"] + [f"  {short(why, 400)}" for why in failures(task)[-3:]]
    if task.get("sent_back"):
        why = re.sub(rf"(agent task \w+ ){task['id']}(\.\d+)?\b", rf"\g<1>{key}", task["sent_back"].replace(str(repo.slot("build")), str(path)))
        lines += ["The work was handed in, but it could not land. Your copy has all of it. Solve this:", "  " + why.replace("\n", "\n  ")]
    if task["issues"] or task.get("still"):
        lines += ["The judge named what is most wrong now. Fix these, the first one first, and nothing smaller:" if how["stages"] else "The judge listed these. Fix every one:"]
        lines += [f"  {number}. {issue}" for number, issue in enumerate(task["issues"][-1] if task["issues"] else task["still"], 1)]
    if merging := (path / ".git").exists() and git_file(path, "MERGE_HEAD").exists():
        lines += [f"A merge of {repo.main} is half done in your copy. All that it brought belongs to others: keep it. Edit the files in conflict into one, then run `done`."]
    begun = "MERGE_HEAD" if merging else origin(task, path, repo.main)[:12] if (path / ".git").exists() else ""
    if begun and (earlier := sorted({*names("diff", "--name-only", begun, cwd=path), *names("ls-files", "--others", "--exclude-standard", cwd=path)})):
        lines += [f"Already changed in your copy, by you or by an earlier worker: {short(', '.join(earlier), 300)}",
                  f"  Look at it: {git_in(path)} diff {begun}   and new files: {git_in(path)} status. Keep only what is right and undo the rest there, as `done` takes all of it."]
    if apart := [name for name in task.get("made", []) if (repo.home / "left-out" / str(task["id"]) / name).exists()]:
        lines += [f"Written by the check or proof, so moved to {repo.home / 'left-out' / str(task['id'])}: {short(', '.join(apart), 300)}",
                  f"  Part of the work? Move them back and add them: {git_in(path)} add FILE"]
    if len(task["tries"]) > 1 and (changed := unnamed(repo, task, [])):
        lines += [f"Changed in {repo.checkout} since this task began, by an earlier worker or by someone else: {short(', '.join(changed), 300)}"]
    if saved := git("for-each-ref", "--format=%(refname:short)", f"refs/heads/agent-work/{task['id']}-*", cwd=repo.home).split():
        lines += [f"Other work saved for this task: {' '.join(saved[-6:])}"]
    if task.get("kept"):
        lines += [f"Files of an earlier try that git could not save: {task['kept']}"]
    if task["tries"][-1].get("why"):
        lines += [f"The new approach: {task['tries'][-1]['why']}"]
    lines += ["", f"1. Work in your own copy: cd {quote(str(path))}", *(f"{each}. The proof includes them.\n   Name each one: agent task done {key} \"WHAT CHANGED\" FILE...   Did others change some there too? Add --others. Edits from before your task stay out by themselves." for each in live),
              f"   Scratch files, such as a before and after: only in {repo.scratch(task['slot'])}. It is deleted when you hand in or stop. "
              "Never copy the whole project or its builds, as that fills the disk.",
              "   Test only what you changed. Quick builds only: the optimized one is for a release. Never run the check or tests of the whole project, or a measurement that keeps others from building: all of them would wait for you."]
    if task["proof"]:
        lines += [f"2. See the problem first: agent task proof {key}      ({short(task['proof'], 120)})"]
        if task["issues"] or task.get("still"):
            lines += [f'   Does it not show what the judge listed? Then give one that does: agent task proof {key} "COMMAND"']
    else:
        lines += ["2. Choose a command that shows the result where the user would see it" + (", and prints the paths of the pictures it makes:" if how["stages"] or repo.config["seen"] else ":"),
                  f'   agent task proof {key} "COMMAND"']
    minutes = (usual_seconds(repo) or 60 * repo.config["timeout_minutes"] * bool(repo.config["check"])) / 60
    lines += ["3. Do all of what the user asked for, in depth, and nothing else. " + ("Run the proof again after each change." if how["stages"] else
              "Get the complete list of what is wrong from ONE run. Then repair all of it, each thing tried alone with the smallest command that shows it. The whole runs once more at the end, not after each repair."),
              *([] if how["stages"] else ["   Before `done`, hold the result against every sentence above, as the judge will. One thing missing or not shown sends all of it back."]),
              f'4. agent task done {key} "WHAT CHANGED"      ' + ("hands it in. The judge looks before anything is built" if look_first(task) else
                                                                  f"hands it in. A builder checks it and puts it on {repo.main}" if repo.config["queue"] else
                                                                  f"runs the checks and puts it on {repo.main}")]
    if minutes > 1.5 and not repo.config["queue"] and not look_first(task):
        lines += [f"   It {'takes about' if usual_seconds(repo) else 'may take up to'} {minutes:.0f} min, and several times that while others are landing. Never stop it. Run it in the background if you can."]
    return "\n".join(lines + end)


def wishes(book):
    """How the user wants everything done. Whoever does the work or judges it has to see that, not only the manager."""
    return ["The user wants this in ALL work here. It counts above every document of the project. What is only about managers, models or reports is not for you:"] + [f"  - {each}" for each in book["always"]] if book.get("always") else []


def look_first(task):
    """Whether the judge sees it before it is built. A look costs a minute, and a build that is then rejected costs everyone.
    What repairs the check is shown right by the check itself, and all others wait for it."""
    return flow(task)["look"] == "first" and not task.get("passed") and not task.get("fault")


def landed_unseen(repo, book, task):
    """Whether a `done` was cut off after its work was on main. Then the judge is next."""
    if not landed(repo, task, since=task["tries"][-1]["at"]):
        return False
    release(repo, task)
    task.update(state="judging", landed=landed(repo, task), message=task.get("said", ""), after=None, finished="", seen=now())
    return True


def start(repo, args):
    known = usage.left()
    with repo.book() as book:
        task = find(book, args.id)
        over = task["state"] == "running" and now() - last_sign(repo, task) > SILENT and landed_unseen(repo, book, task)
    if over:
        raise Stop(f"The work of task {task['id']} is already on {repo.main} and waits for the judge. Report that and stop.")
    with repo.book() as book:
        task = find(book, args.id)
        key, failed, tries = task["id"], failures(task), len(task["tries"])
        if me(book) and book.get("manager", me(book)) != me(book) and not os.environ.get("AGENT_DOOR"):  # Its commands run open.
            fix = "The user opens Codex once and trusts its hook with /hooks." if os.environ.get("CODEX_THREAD_ID") else "The user runs `agent harness hooks` and starts the app again."
            raise Stop(f"Not started: the harness's hook did not put this command into the closed room, so nothing would keep you out of main. {fix}")
        if other := next((each for each in book["tasks"] if each["state"] == "running" and each is not task
                          and me(book) and each["tries"][-1]["who"] == me(book)), None):
            raise Stop(f"Your ID already has task {other['id']}. Did you not start that one? Then all agents here share one ID. Say so once, and start again: "
                       "agent task init --shared\nIs it yours? Finish it first: agent task")
        same = task["state"] == "running"
        if same:
            quiet = now() - last_sign(repo, task)
            if not (repo.slot(task["slot"]) / ".git").exists() and repo.is_free(f"done-{task['slot']}"):
                quiet = SILENT  # That start was cut off before there was a copy.
            if not (me(book) and task["tries"][-1]["who"] == me(book) or repo.worker_slot == task["slot"]):
                if quiet < SILENT:
                    raise Stop(f"Another worker has task {key} (last sign of life {ago(now() - quiet)} ago). Report that and stop."
                               + ("" if me(book) and task["tries"][-1]["who"] else
                                  f"\nIs that you? Then go on in your copy: cd {quote(str(repo.slot(task['slot'])))} && agent task"))
                if book["paused"]:
                    raise Stop(f"Paused: {book['paused']}. Report that and stop.")
                event(book, "silent", task=key)
                task["tries"][-1]["ended"] = "went silent"
                begin(book, task, args)
        else:
            may_start(repo, book, task, failed, args)
            right_provider(book, task, known)
            used = {each["slot"] for each in book["tasks"] if each["slot"]}
            places = repo.config["workers"] + sum(map(repo.finishing, book["tasks"]))
            free = [n for n in range(1, places + 1) if n not in used and repo.is_free(f"done-{n}")]  # A dropped task may still run its check there.
            if not free:
                raise Stop(f"All {places} places are in use. Wait until one finishes: end your turn.")
            task["slot"] = free[0]
            begin(book, task, args)
        clean = len(failed) >= 2 and len(failed) > task.get("restarted", 0) and not task.get("finished")  # Twice wrong: start over.
        task.setdefault("live", live_edits(repo))
        if not same:
            task["live_now"] = live_edits(repo)
        stashes = git("stash", "list", "--format=%H").split()
        task["stashes"] = task.get("stashes", stashes) if same else stashes
    try:
        with repo.lock(f"done-{task['slot']}", busy=IN_USE.format(key)):
            settle(repo, task, clean, same)
            if task.get("sent_back") and not same:  # Main may be why, and then the conflict must be here to be solved.
                with contextlib.suppress(Stop):
                    bring_in_main(repo, task, repo.slot(task["slot"]), git("rev-parse", repo.main))
            repo.scratch(task["slot"]).mkdir(exist_ok=True)
            before = ignored(repo.slot(task["slot"]))
        with repo.book() as book:
            own = find(book, key)
            own["ignored"] = own.get("ignored", before) if same else before
            if own["state"] != "running":  # Dropped meanwhile.
                raise Stop(f"Task {key} is {own['state']}. Report that and stop.")
    except BaseException:
        if len(task["tries"]) == tries:  # The task was already this worker's, and still is.
            raise
        with repo.book() as book:
            task = find(book, key)
            if task["state"] != "running":
                raise Stop(f"Task {key} is {task['state']}. Report that and stop.")
            task.update(state="open", slot=None)
            del task["tries"][tries:]
        raise
    if clean:
        with repo.book() as book:
            find(book, key)["restarted"] = len(failed)
    with repo.book() as book:
        titles.take(book, [key], titles.title(find(book, key)))
    print(brief(repo, book, task))
    if os.environ.get("AGENT_DOOR"):  # The room of this command was made before the copy was given out.
        print("\nYour copy can be written from your next command on, not in the one that ran `start`.")


def begin(book, task, args):
    task.update(state="running", seen=now(), sent=0, proven=bool(task.get("finished") and task.get("proven")), read=len(task["words"]), shaky=bool(task.get("finished") and task.get("shaky")))
    task["tries"].append({"who": me(book), "at": now(), "why": args.why or "", "model": model()})
    brief_words = lambda words: " ".join(short(each, 200) for each in re.split(r"\n(?=The (?:user answered|manager decided): )", words))
    task["built_on"] = [f"{part['id']}: {' / '.join(brief_words(words) for words in [part['words'][0], *part['words'][1:][-4:]])} "
                        + (f"(DROPPED by the user, so leave it out: {short(part['dropped'], 200)})" if part["state"] == "dropped"
                           else f"(git show {' '.join(part['landed'][-10:])})" if part["landed"] else "(no files changed)")
                        for part in (find(book, n) for n in task["needs"][-20:]) if not part.get("fault")]
    event(book, "start", task=task["id"])


def may_start(repo, book, task, failed, args):
    key = task["id"]
    if book["paused"]:
        raise Stop(f"Paused: {book['paused']}. Report that and stop.")
    if task["state"] != "open":
        raise Stop(f"Task {key} is {task['state']}. Report that and stop.")
    if waits := waits_for(book, task):
        why = ": the research on how this project is built" if research_first(book, task) in waits else ""
        raise Stop(f"Task {key} needs {', '.join(map(str, waits))} first{why}.")
    if not kind(task):
        raise Stop(f"Nobody chose yet how task {key} is worked on. The manager does that: agent task as")
    if thin(task):
        raise Stop(f"Task {key} has no brief yet, so a worker would have to guess. The manager writes it first: agent task brief {key}")
    if too_dear(book, task):
        raise Stop(f"You are {model()}, and no middle model tried task {key} for real yet. Do not work on it. Report exactly this and stop: "
                   f"start task {key} again with a middle model (Sonnet, Terra, Sol, Neon), or a small one (Haiku, Luna, Helium) if it is simple.")
    if len(failed) < 2 or task.get("finished"):
        return
    listed = "\n".join(f"  {short(why, 300)}" for why in failed)
    if locked(book, task):
        raise Stop(f"Task {key} failed {len(failed)} times:\n{listed}\nTrying again will not help. Find what is missing and add it as "
                   f'smaller tasks: agent task add "PART" --as KIND --before {key}\nOnly the manager can say what is wanted? agent task ask {key} "..."')
    if not re.search(r"\w", args.why or ""):
        raise Stop(f"Task {key} failed {len(failed)} times:\n{listed}\nSay why, and what will be different: "
                   f'agent task start {key} --why "..."')


def right_provider(book, task, known):
    """Managers start their own kind, whatever they are told. Who had the task before may go on, as another would read everything again."""
    mine, right = usage.provider(model()), usage.best(known)
    rests = mine in known and known[mine]["hours"] is not None and known[mine]["hours"] < usage.RESTS
    if not mine or mine == right or not right or not me(book) or book.get("manager", me(book)) == me(book):
        return
    if not rests and (me(book) in [each["who"] for each in task["tries"]] or mine in known and known[right]["week"] - known[mine]["week"] < 2):
        return
    raise Stop(f"You run on {mine}, and {right} has the most left ({usage.told(known)}). Do not work on it. Report exactly this and stop: start task {task['id']} again on {right}.")


def too_dear(book, task):
    """Managers take the strongest model for everything, whatever they are told. It gets a task only after a middle one was turned down, or gave up twice.
    Someone who works alone, or whose app gives no names, is not held up."""
    if not DEAREST.search(model()) or not me(book) or book.get("manager", me(book)) == me(book):
        return False
    tried = [each["failed"] for each in task["tries"] if each.get("failed") and each.get("model") and not DEAREST.search(each["model"])]
    return sum(2 if re.match("the (judge|user) said", why) else 1 for why in tried) < 2


def locked(book, task):
    """Every fourth failure stops the task, until the user has said something or a missing part is there."""
    failed = failures(task)
    if not failed or len(failed) % 4 or task.get("finished"):
        return False
    return max([task.get("helped", 0), *(find(book, n).get("closed", 0) for n in task["needs"])]) <= task["tries"][-1]["at"]


def not_yours(book, task, key):
    """Whether someone else has the task now, by the agent's ID, or else by the try it names."""
    owner, number = task["tries"][-1]["who"] if task["tries"] else "", str(key).partition(".")[2]
    if number:
        return number != str(len(task["tries"]))
    if owner and me(book):
        return owner != me(book)
    if len(task["tries"]) > 1:
        raise Stop(f"Task {task['id']} was started again. Use the number in your own instructions, behind `agent task done`. Is it {task['id']} there too? Then stop.")
    return False


def mine(repo, book, key):
    task = find(book, key)
    if task["state"] != "running":
        raise Stop(f"Task {task['id']} is {task['state']}, not running. " + (f"Start it first: agent task start {task['id']}" if task["state"] == "open" else "Report that and stop."))
    if not_yours(book, task, key):
        raise Stop(f"Another worker has task {task['id']} now. Stop here. Your work is on branch agent-work/{task['id']}.")
    if not (repo.slot(task["slot"]) / ".git").exists():
        raise Stop(f"Your copy {repo.slot(task['slot'])} is gone. Make it again: agent task start {task['id']}")
    task["seen"] = now()
    return task


def once(repo, args):
    """A long run gives the whole list at the start, and shows at the end that all of it is right. For what lies between it is a waste, and no worker keeps to that by itself."""
    with repo.book() as book:
        task = find(book, args.id)
        if task["state"] != "running" or not task["proof"] or args.command not in (None, task["proof"]) or outlive.pending(repo, task["id"]):
            return False
        mine(repo, book, args.id)
    last, path = last_proof(repo, task), repo.slot(task["slot"])
    if task["before"] is not None and (same := same_again(repo, task, path)):
        print(f"Nothing changed since the last run, so it was not run again. It took {same['seconds']:.0f} s and said:\nexit {same['shown']['code']}\n{same['shown']['text']}")
        return True
    if last and last["seconds"] >= LONG and had_its_one(task):
        raise Stop(f"Not run. The whole run takes {last['seconds'] / 60:.0f} min, and this try had its one. {work_through(repo, task, args)}")
    return False


def had_its_one(task):
    """A try gets one long run, however the command is written."""
    return bool(task["tries"][-1].get("full")) and not flow(task)["stages"]


def work_through(repo, task, args):
    return ("Work through ALL that it listed first, each thing tried alone with the smallest command that shows it (one test, one crate, one page). "
            f"Its list is still here: {repo.home / 'logs' / str(task['id'])}-now.log and -before.log. All of it right? Then agent task done {args.id} \"WHAT CHANGED\", which runs the whole once more by itself.")


def proof(repo, args):
    if not args.here and (once(repo, args) or outlive.attend(repo, args)):
        return
    with repo.book() as book:
        task = find(book, args.id)
        running = task["state"] == "running"
        if running:
            mine(repo, book, args.id)
        not_to_match(book, args.command)
        if args.command and args.command != task["proof"]:
            if task["state"] in ("judging", "accepted"):
                raise Stop(f"Task {task['id']} is {task['state']}. Its proof cannot change now.")
            if task["proof"] and task["tries"] and task["proof"] not in task["changed_proof"]:
                task["changed_proof"].append(task["proof"])
            task.update(proof=args.command, before=None, shaky=False, proof_failed="")
        if not task["proof"]:
            raise Stop(f'Say how to see it: agent task proof {task["id"]} "COMMAND"')
        first = task["before"] is None and task["state"] in ("running", "open")
        cut = LONG if running and had_its_one(task) else 0
    # Never where people work, as a proof may write files. A worker's runs in its copy with the live edits on top, as it will be on main.
    late, live, folder = first and bool(task["landed"]), [], repo.slot(task["slot"]) if running else repo.slots / "base"
    if running:
        if repo.is_free(f"done-{folder.name}"):
            tidy(folder)
        mine_now = dirty(folder)
        late = late or first and bool(mine_now or names("diff", "--name-only", f"{repo.main}...HEAD", cwd=folder))
        live = [name for name in unnamed(repo, task, []) if name not in mine_now]
    with repo.lock(f"done-{folder.name}", busy=IN_USE.format(task["id"])) if running else repo.lock("base"):
        if not running:
            prepare(repo, folder, repo.main, keep=False)
        with with_live_files(repo, folder, live):
            before = set(dirty(folder))
            shown = {**take_proof(repo, task, folder, "before" if first else "now", cut=cut), "late": late, "live": live[:10] if first else []}
        if running and (wrote := rewritten(folder, before)):
            print(f"The proof rewrote {', '.join(wrote[:20])}. Your files are as before, the new versions are in {set_apart(repo, task, folder, wrote)}")
    if cut and shown["code"] == TIMED_OUT:
        print(f"{shown['text']}\nStopped: this try had its one long run. {work_through(repo, task, args)}")
        sys.exit(TIMED_OUT)
    with repo.book() as book:
        if running and last_proof(repo, task).get("seconds", 0) >= LONG:
            find(book, args.id)["tries"][-1]["full"] = True
        find(book, args.id).update(proven=not shown["code"], shown={"pictures": shown["pictures"], "at": now()}, **({"before": shown} if first else {}))
    print(("BEFORE" if first else "NOW") + f"  exit {shown['code']}  in {folder}\n{shown['text']}" + (tell_made(repo, task) if running else ""))
    if shown["pictures"]:
        print("Open: " + " ".join(shown["pictures"] + task.get("reference", [])))
    if late:
        print("You had already changed something, so this does not show how it was. The judge is told.")
    elif shown["live"]:
        print(f"Live files had already changed, by you or someone else: {', '.join(shown['live'])}. The judge is told.")
    elif first and not shown["code"] and not shown["pictures"]:
        print("It already succeeds, so it proves little. Prefer a command that fails until the task is done.")


def done(repo, args):
    with repo.book() as book:
        task = find(book, args.id)
        resumed = not args.words and bool(task.get("finished"))
        if resumed:  # Everything was said the first time.
            args.words, args.files, args.others = task["finished"], task.get("files", []), True
            args.files = [str(repo.checkout / name) if repo.checkout else name for name in args.files]
    message = re.sub(r"(?im)^\s*co-authored-by:.*\n?", "", words_from(args.words)).strip()
    if not message:
        raise Stop("Say what changed.")
    with repo.book() as book:
        task = mine(repo, book, args.id)
    if new := heard(repo, task):
        raise Stop(new)
    if outlive.pending(repo, task["id"]):  # It takes out of the copy what was changed while it ran, and only what it said tells that.
        raise Stop(f"Your proof still runs, or you have not read what it said. This waits for it and shows it: agent task proof {args.id}   Then `done` again.")
    key, path, task["called"] = task["id"], repo.slot(task["slot"]), args.id
    if kind(task) == "plan":
        with repo.book() as book:
            there = [each["words"][0] for each in book["tasks"] if each["state"] != "dropped"]
        if missing := [wish for wish in re.findall(r'agent task add +"([^"]+)"', message) if not any(same_wish(wish, each) for each in there)]:
            raise Stop("These tasks are only written down, not added. Run their lines, then `done` again:\n" + "\n".join(f"  {short(each, 100)}" for each in missing[:10]))
    scratch = repo.scratch(task["slot"]).name
    if flow(task)["result"] == "words" and re.search(rf"\b{scratch}\b", task["proof"] or ""):  # The judge could not run it.
        raise Stop("Your proof reads your scratch folder, which is deleted when you hand in. Write what it needs into the command itself, or put it in your copy. "
                   f'Then: agent task proof {args.id} "COMMAND", and `done` again.')
    if look_first(task) and flow(task)["stages"] and not task["proof"]:
        raise Stop(f'The judge has to see it. Give a command that makes pictures of it and prints their paths: agent task proof {args.id} "COMMAND"')
    if (repo.config["queue"] and not look_first(task) or flow(task)["stages"] and look_first(task)) and task["proof"] and not task.get("proven"):  # It would stop the others in the same build.
        raise Stop(f"The proof has not succeeded in your copy yet. Run it, then `done` again: agent task proof {args.id}")
    ours = task.get("shown") or {"pictures": [], "at": 0}
    if unseen := unopened(task.get("reference", [])[-6:]) + unopened(ours["pictures"], ours["at"]):
        raise Stop("You did not look at these. Open each one, then hold yours against the picture and the user's words. Not right yet? Go on with it. Right? Run the same `done` again:\n  " + "\n  ".join(unseen))
    with repo.lock(f"done-{path.name}", busy=IN_USE.format(key)), repo.lock(f"finish-{path.name}"):
        tidy(path)
        lost_stashes(repo, task)
        live = live_files(repo, task, args.files, resumed)
        if resumed and (edits := live_edits(repo)) and (new := [name for name in unnamed(repo, task, live) if edits.get(name) != (task.get("live_now") or {}).get(name)]):
            raise Stop("These live files changed since this work was finished:\n  " + "\n  ".join(quote(name) for name in new[:40])
                       + f'\nYours? agent task done {args.id} "WHAT CHANGED" {" ".join(map(quote, [*live, *new]))} --others\n'
                         f'Someone else\'s? agent task done {args.id} "WHAT CHANGED" {" ".join(map(quote, live))} --others')
        if (left := unnamed(repo, task, live)) and not args.others:
            raise Stop("These live files changed since you began, and you did not name them:\n  " + "\n  ".join(quote(name) for name in left[:40])
                       + "\nYours? Name them behind the message. All of them someone else's? Add --others.")
        with repo.book() as book:
            find(book, key).update(said=message, files=live, blobs=blobs(repo.checkout, live) if live else {}, waited=now())  # In case it has to wait.
        if people := task.get("by_people"):
            message += f" ({', '.join(people)}: already committed by the user or another task)"
        own_branch(repo, task, path, strict=True)
        not_ignored(repo, task, path)
        commit_copy(repo, task, path, message)
        talked(repo, task)
        seen = blobs(path, [name for name in names("diff", "--name-only", f"{repo.main}...HEAD", cwd=path) if repo.people_see(name)])
        if task.get("passed") and seen != task.get("saw", seen):  # Changed after the judges said yes.
            with repo.book() as book:
                find(book, key)["passed"] = task["passed"] = False
        # No kind is a way around the judge for what people see.
        if (look_first(task) or not task.get("passed") and (seen or any(map(repo.people_see, live)))) and hand_in(repo, task, path, message, left, live, look=True):
            print(f"Task {key} is handed in, and the judge looks at it next. Stop, "
                  "but stay available: you may get the next stage, as you know the work.")
            return
        if repo.config["queue"] and hand_in(repo, task, path, message, left, live):
            print(f"Task {key} is handed in. A builder checks it together with other work and puts it on {repo.main}. "
                  "Stop, and do not wait for it.")
            return
        finish(repo, task, path, message, land(repo, task, path, message, live), left)
    print("Stop.")


def not_ignored(repo, task, path):
    """A new file that git ignores works in the copy, but never reaches main. Say so once."""
    known = {*task.get("ignored", []), *(ignored(repo.checkout) if repo.checkout else [])}
    kinds, sources = {Path(name).name for name in known}, {Path(name).suffix for name in names("ls-files", cwd=path)} - {""}

    def cache(name):
        """Another `target` or `__pycache__` is no news. A folder `build` with source files in it is."""
        folder = path / name
        return folder.name == "__pycache__" or Path(name).name in kinds and (folder.name == "node_modules" or (folder / "CACHEDIR.TAG").exists()
                                             or not any(file.suffix in sources for file in [folder, *islice(folder.rglob("*"), 2000)]))

    if new := [name for name in ignored(path) if name not in known and not cache(name)]:
        with repo.book() as book:
            own = find(book, task["id"])
            own.update(ignored=[*own.get("ignored", []), *new], skipped=[*own.get("skipped", []), *new])
        raise Stop(f"Git ignores these new files, so they will not land: {short(', '.join(new), 600)}\n"
                   f"Part of the work? {git_in(path)} add -f FILE. Either way, run the same `done` again.")


def lost_stashes(repo, task):
    """All copies share the user's stash, so `git stash pop` in one of them takes it."""
    left = git("stash", "list", "--format=%H").split()
    gone = [each for each in task.get("stashes", []) if each not in left]
    if gone:
        with repo.book() as book:
            find(book, task["id"])["stashes"] = left
        raise Stop("Something the user stashed is gone since you began. Did you run `git stash pop` or `drop`? Then take those edits out of your copy, and "
                   "give it back:\n" + "\n".join(f"  git stash store -m 'given back' {each}" for each in gone) + "\nThen, or if it was not you, run the same `done` again.")


def still_unsaved(repo, live):
    return (f"Not saved, and still in {repo.checkout}, from this task or from someone else: {short(', '.join(live), 600)}. "
            "Say so in your report. Undo only what you surely changed yourself.")


def stuck(repo, args):
    if args.ended:
        ended(repo, args)
    else:
        give_back(repo, args, "open")


def ended(repo, args):
    """The manager frees a task whose worker is gone. That is not a failed try."""
    with repo.book() as book:
        task = find(book, args.id)
        if task["state"] != "running" or repo.worker_slot:
            raise Stop(f"Task {task['id']} is {task['state']}. Only the manager frees a running task, and not from a worker's copy.")
        outlive.leave(repo, task["id"])
        for note in (notes := list((repo.home / "logs").glob(f"running-{task['id']}-*"))):
            stop_orphan(note)
        if any(note.exists() and (note.stat().st_size or now() - note.stat().st_mtime < 10) for note in notes):
            raise Stop(f"Task {task['id']} still runs a check or proof, so its worker is there.")
        over = landed_unseen(repo, book, task)
        if not over:
            release(repo, task)
            task["tries"][-1]["ended"] = args.words
            task.update(state="open", sent=0)
            event(book, "silent", task=task["id"])
    print((f"Its work is already on {repo.main} and waits for the judge." if over else "Freed. Its work is kept for the next worker.") + " Now run: agent task")


def ask(repo, args):
    if args.only == "wish" and repo.worker_slot:
        raise Stop("The manager knows what the user wants. Ask without --only.")
    give_back(repo, args, "asking")


def give_back(repo, args, state):
    words = words_from(args.words)
    with repo.book() as book:
        task = find(book, args.id)
        if task["state"] not in ("running", "open", *(["asking"] if state == "asking" and args.only else [])):
            raise Stop(f"Task {task['id']} is {task['state']}.")
        if repo.worker_slot and task["slot"] != repo.worker_slot or task["state"] == "running" and not_yours(book, task, args.id):
            raise Stop(f"Task {task['id']} is not yours.")
        ran = task["state"] == "running"
        if state == "open" and ran and not re.match(r"\W*tool missing\b", words, re.I) and book.get("manager") not in (None, "", me(book)) and (tried := now() - task["tries"][-1]["at"]) < TOO_SOON:
            raise Stop(f"Not accepted. You had task {task['id']} for {tried / 60:.0f} min, and nobody has really tried before {TOO_SOON // 60}. Go on with it now:\n"
                       "  Something is slow or was cut off? Run it with `agent task proof`. It goes on without you, and the same command again shows the result.\n"
                       "  Others build or measure? Do the parts that need no quiet computer first.\n"
                       "  A document asks for the Editor, a window or a live connection? Leave that out, and say so in `done`.\n"
                       "  Too large? Do the most important part completely, hand it in, and say what is left.\n"
                       "  The project's tools cannot do it: `stuck` with \"TOOL MISSING: ...\". Someone else must decide: agent task ask")
        task["kept"] = ""
        live = unnamed(repo, task, []) if ran else []
        release(repo, task)
        saved = task["kept"] or f"branch agent-work/{task['id']}"
        task.update(state=state, finished="")
        if state == "asking":
            shown = keep_pictures(repo, words, repo.here, f"{task['id']}-question")
            task.update(question=words + (f"  Open: {' '.join(shown)}" if shown else ""), only=args.only, put=0)
        elif re.match(r"\W*tool missing\b", words, re.I):  # No failed try: the tool comes first, and then this goes on.
            tool = new_task(book, f"Task {task['id']} cannot be made well with what the project has. Make the tool for it, or improve the closest one, so that it is good and cheap for all work of this sort. {words}", kind="feature", asked_by=task["id"])
            book["tasks"].remove(tool)
            book["tasks"].insert(book["tasks"].index(task), tool)
            task["needs"].append(tool["id"])
            if task["tries"]:
                task["tries"][-1]["ended"] = f"Waits for the tool of task {tool['id']}."
            event(book, "tool missing", task=task["id"])
        else:
            if not task["tries"]:
                task["tries"].append({"who": me(book), "at": now(), "why": ""})
            task["tries"][-1]["failed"] = "; ".join(filter(None, (task["tries"][-1].get("failed"), words)))
            event(book, "stuck", task=task["id"])
    if live:
        print(still_unsaved(repo, live))
    if not ran:
        print("Saved. Were you told to start this task? Then stop. The manager runs: agent task")
        return
    talked(repo, task)
    print(f"Saved. The work so far is in {saved}. "
          + ("Others continue while that is decided." if state == "asking" else "Someone will take a new approach.") + " Stop.")
