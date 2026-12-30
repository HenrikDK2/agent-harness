"""What the manager does: write down the user's words, hand out work, and doubt every result."""

import contextlib
import json
import os
from pathlib import Path
import re
from shlex import quote
import signal
import subprocess
import time

from builder import start_builder, start_daily
from checks import TIMED_OUT, keep_pictures, stop_orphan, stop_running
from copies import last_sign, release, tail
from judge import evidence
from landing import in_the_way, landed, live_edits, unnamed
from real import WANT_PHOTO, given, not_to_match, wants_real
from repo import CONFIG, DAY, ONLY, PAGE, Stop, ago, event, failures, fault_task, find, first_in_line, git, git_file, me, new_task, now, repairing, research_first, short, waits_for, words_from, same_wish
from setup import init, protect
import problems
import titles
import usage
from workflows import DEEPER, flow, kind, kinds, lacking, menu, thin
from worker import SILENT, brief, landed_unseen, locked, still_unsaved

SLOW_CHECK = 10 * 60
MOST_STANDING = 1000
MOST_BRIEF = 5000
TELL_EVERY = 20 * 60
WAKE = TELL_EVERY
JUST_ASKED = 10 * 60    # A worker that was asked for this recently may still be starting.


def add(repo, args):
    wishes = [words_from(words) for words in args.words]
    if len(wishes) > 1 and any(" " not in words for words in wishes):
        raise Stop('Put quotes around each wish: agent task add "FIRST WISH" "SECOND WISH"')
    if len(wishes) > 1 and (args.proof or args.top):
        raise Stop("--proof and --top belong to one wish. Add that one by itself.")
    known_kind(args.kind, "Say what kind of work it is, with --as KIND:")
    if len(wishes) > 1 and args.brief:
        raise Stop("Each task needs a brief of its own. Add them without --brief, and then: agent task brief ID")
    deeper = in_depth(repo, args.brief) if args.brief else ""
    if not repo.known:
        init(repo, args)
    protect(repo)
    with repo.book() as book:
        not_to_match(book, " ".join([deeper, args.proof or ""]))
        for words in wishes:
            for task in book["tasks"]:
                if not args.new and task["state"] != "dropped" and same_wish(words, task["words"][0]):
                    raise Stop(f"Nothing added. This is the same as task {task['id']} ({task['state']}): {short(task['words'][0])}\n"
                               f'Another one: add --new\nThe same, and still wrong or more to say: agent task tell {task["id"]} "..."')
        parent = find(book, args.before) if args.before else None
        # Each such task measures everything again. Ten of them for one slow thing means ten times the same long run.
        if args.kind == "speed" and not args.new and (open_one := next((task for task in book["tasks"] if kind(task) == "speed" and task["state"] in ("open", "running")), None)):
            raise Stop(f"Nothing added. Task {open_one['id']} already makes things faster: {short(open_one['words'][0], 200)}\nThe same long run would show this too? Then it is one more line in that list, not a task: agent task tell {open_one['id']} \"...\"\n"
                       "Something else entirely, with a measurement of its own? The same with --new")
        added = []
        planning = next((each["id"] for each in book["tasks"] if each["state"] == "running" and each["slot"] == repo.worker_slot and kind(each) == "plan"), None) if repo.worker_slot else None
        for words in wishes:
            task = new_task(book, words, args.proof or "", args.top, kind=args.kind)
            task["reference"] = given(repo, book, task, args, words) or list((parent or {}).get("reference", []))
            task["brief"] = deeper
            if planning:
                task["planned_by"] = planning
            if args.steps and added:
                task.update(behind=[int(added[-1])], uses="the step before it")
            added.append(str(task["id"]))
            ask_for_picture(book, task)
            if parent:
                parent["needs"].append(task["id"])
                book["tasks"].remove(task)
                book["tasks"].insert(book["tasks"].index(parent), task)
    print(f"Added task {', '.join(added)}. Now run: agent task")
    if thin(task):
        print(f"It does not start before it has a brief. {DEEPER}\n  agent task brief ID - <<'EOF'")
    if not parent and len(wishes) == 1 and flow(task)["look"] != "none" and flow(task)["result"] != "words":
        print('Several results that have nothing to do with each other? Split it: agent task add "PART" "PART" --as KIND --before ID\nWhat one run finds, what is in the same files, or what needs the same build stays ONE task, with all of it as a list in the brief.')


def known_kind(name, say):
    if name not in kinds():
        raise Stop(f"{say}\n{menu()}")


def in_depth(repo, words):
    words = words_from(words)
    if len(words) > MOST_BRIEF:
        raise Stop(f"Nothing saved. This brief has {len(words)} characters, and nobody follows more than {MOST_BRIEF}. Split the task, or say less.")
    if gaps := lacking(words, lambda name: len(name) > 1 and re.search(r"\w", name) and ((repo.checkout or repo.here) / name).exists()):
        raise Stop("Nothing saved. Missing, or too short to help anyone, each on a line that begins with its name:\n  " + "\n  ".join(gaps)
                   + "\nSo simple that there is no more to say? Then it is `small`: agent task as small ID")
    return words


def planned(repo, book, task):
    """Its plan's worker may still set right a task it added: else the plan goes back to repair what one command repairs."""
    return task["state"] == "open" and any(each["id"] == task.get("planned_by") and each["state"] == "running" and each["slot"] == repo.worker_slot for each in book["tasks"])


def deepen(repo, args):
    """What the manager adds to the user's words, for the worker and the judge. The words themselves stay as they are."""
    words = in_depth(repo, args.words)
    with repo.book() as book:
        task = find(book, args.id)
        if repo.worker_slot and not planned(repo, book, task):
            raise Stop("Only the manager writes the brief.")
        if task["state"] in ("accepted", "dropped"):
            raise Stop(f"Task {task['id']} is {task['state']}.")
        not_to_match(book, words)
        task["brief"] = words
    print(f"Task {task['id']} has it" + (". Its worker is running: send them the same now." if task["state"] == "running" else ". Now run: agent task"))


def ask_for_picture(book, task):
    """Without a picture nobody can tell whether it is right. The wish is kept, and the user says what it should look like, once."""
    if flow(task)["needs"] == "picture" and not task.get("reference") and not task.get("asked_picture"):
        task.update(state="asking", asked_picture=True, only="", question=f"What should it look like? {WANT_PHOTO}" if wants_real(book) else "What should it look like? Find the picture that fits among those of the user and the project: agent task as KIND ID --like PATH. "
                    "None? Work it out from all that the user wrote and what stands beside it, and say it in detail.")
        print(f"Task {task['id']} has no picture to match, so it waits for you. Find one that fits: agent task as {kind(task)} {task['id']} " + ("--photo URL" if wants_real(book) else "--like PATH"))


def choose(repo, args):
    """The manager decides how a task is worked on. Nothing starts without that."""
    if repo.worker_slot:
        raise Stop("Only the manager chooses. Use `stuck`, and say which kind it is.")
    if not args.kind:
        print(f"The kinds of work:\n{menu()}")
        return
    known_kind(args.kind, "There is no such kind. These are the kinds of work:")
    stages = [*kinds()[args.kind]["stages"]]
    if args.begin and args.begin not in stages:
        raise Stop(f"--from takes a stage of {args.kind}: {', '.join(stages) or 'it has none'}.")
    if not args.ids:
        raise Stop("Which task? agent task as KIND ID...")
    with repo.book() as book:
        for task in [find(book, key) for key in args.ids]:
            if task["state"] not in ("open", "asking", "held"):
                raise Stop(f"Task {task['id']} is {task['state']}. Its kind can change only before someone works on it.")
            if task.get("kind") != args.kind:
                task.update(kind=args.kind, stage=0, passed=False)
            if args.begin:
                task["stage"] = stages.index(args.begin)
            task["reference"] = task.get("reference", []) + given(repo, book, task, args)
            if task["state"] == "asking" and task.get("asked_picture") and (task["reference"] or flow(task)["needs"] != "picture"):
                task.update(state="open", question="", asked_picture=False)
            elif task["state"] == "open":
                ask_for_picture(book, task)
    print(f"Task {', '.join(args.ids)}: {args.kind}. Now run: agent task")


def tell(repo, args):
    if repo.worker_slot:
        raise Stop(f'Only the manager passes on the user\'s words. You can use: agent task ask {args.id} "..."')
    words = words_from(args.words)
    with repo.book() as book:
        task = find(book, args.id)
        was = task["state"]
        if was == "asking" and task.get("about"):
            raise Stop(f"What did the user decide?\n{either(task)}")
        own = was == "asking" and not task.get("only")  # What the manager decided is no permission from the user.
        task["words"].append(f"Asked: {task['question']}\nThe {'manager decided' if own else 'user answered'}: {words}" if was == "asking" else words)
        # What the user sends with a complaint mostly shows what is wrong, so it is not what this has to look like.
        task.setdefault("sent_pictures", []).extend(keep_pictures(repo, words, Path.cwd(), f"{task['id']}-sent{len(task['words'])}"))
        if was in ("accepted", "judging"):
            task["tries"][-1]["failed"] = f"the user said: {words}"
            event(book, "user rejected", task=task["id"])
        # The next judge starts over, with the user's words. The worker still gets what the last one found.
        helped = task.get("helped", 0) if own or re.match(r"\W*the manager, not the user", words, re.I) else now()  # Else it could go on for ever.
        task.update(helped=helped, stage=0, passed=False, see="", issues=[], still=(task["issues"] or [task.get("still", [])])[-1])
        if was != "running":
            task.update(state="open", slot=None, told=False, question="", finished=task.get("finished", "") if was in ("asking", "held", "open") else "", sent=0)
            first_in_line(book, task)
        for other in book["tasks"]:
            if other["state"] == "asking" and other.get("about") == task["id"]:  # Its question was about this repair.
                other.update(state="open", question="", about=None, needs=[*(n for n in other["needs"] if n != task["id"]), task["id"]])
    print(f"Task {task['id']} has it" + (". Its worker is running: send them the same words now, and that all earlier ones still count." if was == "running"
                                         else " and is first in line. Now run: agent task"))
    if len(words) < 300 and was not in ("asking", "running") and flow(task)["look"] != "none":
        print(f"Would a worker know from this line what to do? If not, look into it and write the brief anew: agent task brief {task['id']} - <<'EOF'")


def waiting_for(book, task):
    """What the list says of a task that waits, with the manager's reason where one was given."""
    if not (waits := waits_for(book, task)):
        return ""
    why = task.get("uses") if set(waits) & set(task.get("behind", [])) else ""
    research = research_first(book, task)
    why = why or ("the research on how this project is built" if research in waits else "")
    plan = task.get("planned_by")  # The research that added it is named once, as research.
    plan = f" (plan {plan} added it and is not accepted yet)" if plan in waits and plan != research else ""
    return f" after {', '.join(map(str, waits))}" + plan + (f" (it needs: {short(why, 200)})" if why else "")


def after(repo, args):
    """Which is offered first. Each worker has its own copy, so a task waits only with a reason. Unlike parts, dropping one leaves the other."""
    why = None if args.needs is None else args.needs.strip()
    if why == "":
        raise Stop("Refused: each worker has its own copy, and the builder joins them. Give what it uses of the other, or the user's words.")
    with repo.book() as book:
        task = find(book, args.id)
        if repo.worker_slot and not planned(repo, book, task):
            raise Stop("Only the manager orders the tasks.")
        others = [find(book, each)["id"] for each in args.others]
        if task.get("fault") and others:
            raise Stop(f"Not done: task {task['id']} repairs the way of working, so it comes before all other work and waits behind none.")
        seen = list(others)
        for each in seen:
            if each == task["id"]:
                raise Stop(f"Then task {each} would wait for itself.")
            seen += [more for more in waits_for(book, find(book, each)) if more not in seen]
        # `behind` blocks, as it did in lists from before there was a reason. `order` does not.
        task.pop("behind", None), task.pop("order", None), task.pop("uses", None)
        if why:
            task.update(behind=others, uses=why)
        elif others:
            task["order"] = others
        waits, running = waiting_for(book, task), task["state"] == "running"
    said = f"Task {task['id']} " + (f"starts{waits}." if waits else "waits for no other task.")
    if others and not why:
        said = (f"Task {task['id']} is offered after {', '.join(map(str, others))}, and beside them as soon as a place is free: each worker has its own copy. "
                'Does it use something of theirs? Then it waits only with --needs "WHAT"' + (f"\nIt still starts{waits}." if waits else ""))
    print(said + (" It is running now, so this counts only if it is given back." if running and others else ""))


def open_for_user(repo, args):
    """What the user asked the lead to open. It runs outside the walls as a program of theirs: in main, with the screen and systemd, and stays when all agents are gone."""
    refused = "Not opened: only the lead itself opens things, for the user, in a command that the harness's hook saw."
    # The broker says from outside who asks. A worker's copy and a subagent have their own marks, and a proof or check says "check".
    if repo.worker_slot or os.environ.get("AGENT_ID") or os.environ.get("AGENT_DOOR") != "1":
        raise Stop(refused)
    words = words_from(args.words)
    if not args.run:
        raise Stop('Open what? agent task open "THEIR WORDS" -- COMMAND...')
    # What marks it as an agent's stays, so git still keeps it off main. The screen is the one of the user's session.
    env = {name: value for name, value in os.environ.items() if not name.startswith("AGENT_")}
    if not env.get("T3CODE_THREAD_ID"):
        env["CLAUDECODE"] = "1"
    with contextlib.suppress(OSError, subprocess.SubprocessError):
        session = subprocess.run(["systemctl", "--user", "show-environment"], capture_output=True, text=True, timeout=10).stdout
        env.update(line.split("=", 1) for line in session.splitlines() if line.startswith(("DISPLAY=", "WAYLAND_DISPLAY=")))
    if not (env.get("DISPLAY") or env.get("WAYLAND_DISPLAY")):
        raise Stop("Not opened: this computer has no screen to show it on.")
    with repo.book() as book:
        if book.get("manager") != me(book):
            raise Stop(refused)
        event(book, "opened", words=words, command=" ".join(map(quote, args.run)))
    unit, scope = [], ["systemd-run", "--user", "--scope", "--quiet", "--collect"]
    with contextlib.suppress(OSError, subprocess.SubprocessError):
        if not subprocess.run([*scope, "true"], capture_output=True, timeout=10).returncode:
            unit = scope  # Closing the app's thread ends all that systemd counts to it.
    log = repo.home / "logs" / f"open-{time.time_ns()}.log"
    log.parent.mkdir(exist_ok=True)
    try:
        with open(log, "w") as out:
            process = subprocess.Popen([*unit, *args.run], cwd=repo.checkout or repo.here, env=env, stdin=subprocess.DEVNULL, stdout=out, stderr=out, start_new_session=True)
    except OSError as why:
        raise Stop(f"Not opened: {why}")
    code = None
    with contextlib.suppress(subprocess.TimeoutExpired):
        code = process.wait(3)  # A program that cannot start says so at once.
    if code:
        raise Stop(f"It ended with exit {code}. The end of its output, all of it in {log}:\n{tail(log.read_text(errors='replace'))}")
    print(("It ran and ended." if code == 0 else "Opened, and it stays until the user closes it.") + f" Its output: {log}")


def drop(repo, args):
    words = words_from(args.words)
    with repo.book() as book:
        key = find(book, args.id)["id"]
        if repo.worker_slot and not planned(repo, book, find(book, key)):
            raise Stop("Only the user drops a task. Use `stuck` or `ask`.")
        parts = only_for(book, find(book, key))
        if repo.worker_slot:  # A plan's worker takes back only what its plan added.
            parts = [each for each in parts if planned(repo, book, find(book, each))]
        alone = [each for each in (key, *parts) if find(book, each)["state"] != "queued"]  # Others may be in the same check.
    for each in alone:
        stop_running(repo, each)
    with repo.book() as book:
        task = find(book, args.id)
        task["landed"] = task["landed"] or landed(repo, task)
        live = unnamed(repo, task, []) if task["state"] == "running" else [name for name in live_edits(repo) if name in task.get("files", [])]
        release(repo, task)
        task.update(state="dropped", dropped=words)
        for part in (find(book, each) for each in parts):
            release(repo, part)
            part.update(state="dropped", dropped=words)
        left = [each["id"] for each in book["tasks"] if each.get("planned_by") == task["id"] and each["state"] == "open"]
    start_builder(repo)  # It stopped if it was busy with this one.
    if live:
        print(still_unsaved(repo, live))
    print(f"Dropped task {task['id']}. If a worker had it, stop that worker.")
    if parts:
        print(f"Dropped its parts too: {', '.join(map(str, parts))}. Stop their workers as well.")
    if left and not repo.worker_slot:
        print(f"It was a plan, and these tasks it added are still open: {', '.join(map(str, left))}. They no longer wait for it. Unwanted too? "
              + " && ".join(f'agent task drop {each} "its plan was dropped"' for each in left))
    if task["landed"]:
        print(f"Its earlier work is still on {repo.main}. Unwanted too? agent task add \"Undo {' '.join(reversed(task['landed']))}\" --as rework")


def only_for(book, whole):
    """The unfinished parts that only this task needs, and their parts."""
    gone = [whole]
    for task in gone:
        for part in (find(book, n) for n in task["needs"]):
            needed = any(part["id"] in each["needs"] for each in book["tasks"] if each not in gone and each["state"] not in ("accepted", "dropped"))
            if part not in gone and not needed and not part.get("fault") and part["state"] not in ("judging", "accepted", "dropped"):
                gone.append(part)
    return [task["id"] for task in gone[1:]]


def pause(repo, args):
    with repo.book() as book:
        if "init --main" in book["paused"]:
            raise Stop(f"Nothing starts already. It waits for this: {book['paused']}")
        book["paused"] = words_from(args.words)
        running = [task for task in book["tasks"] if task["state"] == "running"]
        book["stopped"] = [task["tries"][-1]["who"] for task in running if task["tries"]]  # The guard ends these at their next step.
        keys = [task["id"] for task in book["tasks"] if task["state"] in ("queued", "building")] + [task["id"] for task in running]
        spare = {book.get("manager"), me(book)}
    repo.slots.mkdir(parents=True, exist_ok=True)
    (repo.slots / "paused").touch()  # The hooks look for this before they look at anything else.
    stop_rooms(repo, spare)
    # The builder stops at once too, and so do the proofs. What it was checking keeps its place, and is checked after the pause.
    for key in keys:
        stop_running(repo, key)
        for note in (repo.home / "logs").glob(f"running-{key}-*"):
            stop_orphan(note)
    with repo.book() as book:
        for task in [task for task in book["tasks"] if task["state"] == "running"]:
            if not landed_unseen(repo, book, task):
                if task.get("slot") and (repo.slot(task["slot"]) / ".git").exists():
                    git_file(repo.slot(task["slot"]), "index.lock").unlink(missing_ok=True)  # Its owner was just stopped.
                release(repo, task)
                task["tries"][-1]["ended"] = "paused"
                task.update(state="open", sent=0)
    print("Paused. The builder, the proofs and the commands of workers are stopped, and nothing new starts. Their tasks are open again with all work kept. "
          "A worker ends at its next step, where its app runs the guard. Later: agent task resume")


def stop_rooms(repo, spare):
    """End each command that runs in a room of this project, but those of the manager, and wait until it is gone."""
    asking = os.environ.get("AGENT_ROOM_PID", "")
    stopped = []
    for note in (repo.home / "logs").glob("room-*"):
        with contextlib.suppress(OSError, ValueError, IndexError):
            pid = int(note.name[5:])
            when, _, who = note.read_text().strip().partition(" ")
            now_there = lambda pid=pid: Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()[19]
            if now_there() != when:
                note.unlink()
            elif str(pid) != asking and who not in spare:
                os.kill(pid, signal.SIGTERM)
                stopped.append((now_there, when))
    for now_there, when in stopped:
        with contextlib.suppress(OSError):
            for _ in range(150):
                if now_there() != when:
                    break
                time.sleep(0.1)


def resume(repo, args):
    with repo.book() as book:
        if "init --main" in book["paused"]:
            raise Stop(f"First: {book['paused']}")
        book["paused"], book["stopped"] = "", []
    (repo.slots / "paused").unlink(missing_ok=True)
    start_builder(repo)
    print("Resumed. Now run: agent task")


def goal(repo, args):
    """What the user wants in the end. It is kept here, so that every new manager knows it."""
    words = standing(repo, args.words)
    with repo.book() as book:
        if words or args.reached:
            book["goal"] = words
        print(f"The goal: {book.get('goal') or 'none'}")


def always(repo, args):
    """How the user wants everything done, whoever the manager is."""
    words = standing(repo, args.words)
    with repo.book() as book:
        kept = book.setdefault("always", [])
        if args.drop is not None:
            if not 0 < args.drop <= len(kept):
                raise Stop("Which one? See the numbers: agent task always")
            kept.pop(args.drop - 1)
        not_to_match(book, words)
        if words and words not in kept:
            kept.append(words)
        print("\n".join(f"{number}. {each}" for number, each in enumerate(kept, 1)) or "Nothing yet.")


def standing(repo, words):
    if words is None:
        return ""
    if repo.worker_slot:
        raise Stop("Only the manager writes down what the user wants.")
    if len(words := words_from(words)) > MOST_STANDING:
        raise Stop(f"Every manager reads this each time, so at most {MOST_STANDING} characters. Details belong in tasks.")
    if not repo.known:
        init(repo, None)
    return words


def told(repo, args):
    with repo.book() as book:
        for key in args.ids:
            task = find(book, key)
            if task["state"] != "accepted":
                raise Stop(f"Task {key} is {task['state']}, not accepted. Do not tell the user it is done.")
            task["told"] = True
        if any(flow(find(book, key))["result"] != "words" for key in args.ids) or not args.ids:
            book["reported"] = now()
    print("Noted. Now run: agent task")


def show(repo, args):
    with repo.book() as book:
        if not args.id:
            for task in book["tasks"]:
                if task["state"] not in ("accepted", "dropped"):
                    print(f"{task['id']:>4} {task['state']:8} {len(failures(task)) or ' '} {short(task['words'][0], 100)}{waiting_for(book, task)}")
            finished = [str(task["id"]) for task in book["tasks"] if task["state"] == "accepted"]
            print(f"Accepted: {', '.join(finished[-40:]) or 'none'}\nPictures and results: {repo.home / 'results.html'}")
            return
        task = find(book, args.id)
        waits = waiting_for(book, task) if task["state"] not in ("accepted", "dropped") else ""
    print(f"{task['state'].upper()}\n{evidence(task)}" + (f"\n  Starts{waits}" if waits else ""))
    for why in failures(task):
        print(f"  Failed: {why}")
    if old := git("branch", "--list", "--format=%(refname:short)", cwd=repo.home).split("\n"):
        mine = [name for name in old if name == f"agent-work/{task['id']}" or name.startswith(f"agent-work/{task['id']}-")]
        print("  Unfinished work: " + " ".join(mine) if mine else "", end="\n" if mine else "")
    if task.get("checked"):
        print(f"  The judge looked at: {task['checked']}")


# ---------------------------------------------------------------- repairing the way of working itself

# A new project: how it is built is settled before any code, when a change still costs nothing.
RESEARCH = f"""Research before any code: how this project is built so that it stays clean and quick when it is large. Go as deep as it needs: a small script gets a few lines and no trial.
- What it will be when large, going by what the user wants, and how good projects of that kind and size are divided. Look that up, not from memory.
- Its parts, what each may use of the others, and where new things go, so that a change touches one part and many workers do not meet in the same files.
- How a small change is built and tested in seconds, also at a hundred times the size: only the changed part, one cache for all copies, a quick build for tests, the optimized one for a release only.
- Tried, not believed: the two or three best ways as small skeletons in your scratch folder, filled with made-up code to that size, one changed file timed to its test in each. The numbers decide.
The result is a short {PAGE} with the parts, the rules between them, the chosen way with its numbers, and a line "Small change: N seconds". The first code task builds that skeleton with its check, so say so in `done`. Ask the user only what nobody else can decide."""
# Files that are no code. A project with any other file has code, also when in doubt.
NO_CODE = re.compile(r"(^|/)\.|\.(md|rst)$|(^|/)(README|LICEN[CS]E|COPYING|NOTICE)(\.txt)?$")


def small_change(repo):
    """The seconds that the project's own page allows a small change, or 0."""
    said = git("show", f"{repo.main}:{PAGE}", fine=True).stdout
    found = re.search(r"(?im)^\W*small change\D{0,40}?(\d+) *(s|min)", said)
    return int(found[1]) * (60 if found[2].lower() == "min" else 1) if found else 0


def too_slow(repo):
    """The seconds from which a check is late. It may cover many files of several tasks, so the page's time for one small change counts twice, never under a minute."""
    said = small_change(repo)
    return max(2 * said, 60) if said else SLOW_CHECK


def slowness(book, kinds=("check", "proof")):
    """The usual seconds of a check that passes, or of a proof, the longer of the two. 0 while fewer than three of each are known."""
    usual = lambda some: sorted(some)[len(some) // 2] if len(some) >= 3 else 0
    recent = [each for each in book["events"] if each["at"] > now() - DAY]
    return max(usual([each["seconds"] for each in recent if each["kind"] == kind and not each.get("code")][-5:]) for kind in kinds)


def faults(repo, book):
    """What is wrong with the way of working, from the record alone: (name, what to do about it)."""
    recent = [each for each in book["events"] if each["at"] > now() - DAY]
    of = lambda kind: [each for each in recent if each["kind"] == kind]
    check, judged = slowness(book, ("check",)), of("judged")[-10:]
    late = check > too_slow(repo)
    usual = check if late else slowness(book, ("proof",))
    if all(NO_CODE.search(name) for name in git("ls-tree", "-r", "--name-only", repo.main).splitlines()):  # Its first code brings the check.
        if git("cat-file", "-e", f"{repo.main}:{PAGE}", fine=True).returncode:
            yield "new project", RESEARCH
    elif not repo.config["check"]:
        yield "no check", f"This project has no check, so nothing is tested. Find how it is tested, and put that command in {CONFIG}."
    if of("main fails"):
        yield "main fails", f"{repo.main} fails its own check, so every worker meets problems they did not cause. First: {of('main fails')[-1]['text']}"
    if late or usual > SLOW_CHECK or sum(each["code"] == TIMED_OUT for each in of("check")) >= 2:
        yield "slow check", (f"{'The check' if usual == check else 'A proof'} takes {f'{usual:.0f} seconds' if usual < 120 else f'{usual / 60:.0f} minutes'}" if usual else "The check runs out of time") + (
            ", which slows every task. Find the slow part, and build and test only what {files} can affect.")
    if len(of("flaky")) >= 2:
        yield "flaky check", "The check failed and then passed on the same code. Find the test that does this and make it reliable."
    if len(of("conflict")) >= 4:
        yield "conflicts", f"Workers keep changing the same lines ({len(of('conflict'))} conflicts in a day). Split the shared file."
    if len(of("silent")) >= 3:
        yield "silent workers", f"{len(of('silent'))} workers disappeared in a day. Find out why: allowance used up, crashes, or tasks that are too large."
    if len(judged) >= 6 and sum(not each["yes"] for each in judged) * 2 > len(judged):
        yield "often rejected", "More than half of the finished work is rejected. Read the issues, and add the rule or proof that would have caught them earlier."


def improve(repo, book):
    """Turn the worst fault into a task. One at a time, so improving never crowds out the work itself.
    A main that fails its own check does not wait its turn, as all work meets that until it is repaired."""
    flows = [task for task in book["tasks"] if task.get("fault") not in (None, "daily")]
    unfinished = [task["fault"] for task in flows if task["state"] not in ("accepted", "dropped")]
    for name, text in faults(repo, book):
        if name in unfinished or unfinished and name != "main fails":
            continue
        last = next((task for task in reversed(flows) if task["fault"] == name), None)
        if last and (last["state"] == "dropped" or name == "new project") or name == "no check" and repo.unsaved:
            continue
        slow = slowness(book) if name == "slow check" else 0
        if last and name == "slow check" and slow < 1.5 * max(last.get("usual", 0), too_slow(repo)):  # It was said once. Again only when it got much slower.
            continue
        if last:
            again = any(each["kind"] == name and each["at"] > last["closed"] for each in book["events"])
            if now() - last["closed"] < DAY and not again:
                continue
        if name == "new project":
            new_task(book, text, top=True, fault=name, kind="answer")
        else:
            fault_task(book, name, text).update(usual=slow)
        return


# ---------------------------------------------------------------- the manager's screen

def manage(repo, args):
    protect(repo)
    known = usage.left()
    with repo.book() as book:
        own = next((task for task in book["tasks"] if task["state"] == "running" and (
            task["slot"] == repo.worker_slot if repo.worker_slot else me(book) and task["tries"][-1]["who"] == me(book))), None)
        if own and me(book) and own["tries"][-1]["who"] not in ("", me(book)):
            print(f"Another worker has task {own['id']} now. Stop here, and change nothing more in this folder.")
            return
        if own:
            own["read"] = len(own["words"])
        if own or repo.worker_slot:
            print(brief(repo, book, own) if own else "Your task is finished or was given back. Stop.")
            if own and not repo.worker_slot:
                print("\nYou did not start this task, but a helper of yours did? Then all of you share one ID. Say so once: agent task init --shared")
            return
        book["manager"] = me(book)
        book["sessions"] = [key for name in ("CLAUDE_CODE_SESSION_ID", "CODEX_THREAD_ID") if (key := os.environ.get(name))]  # The hooks know it by these.
        if repo.known:
            improve(repo, book)
        titles.put_away(book)
        for task in [each for each in book["tasks"] if each["state"] == "held"]:
            if not any(in_the_way(repo, task["waits"])):
                queue = repo.config["queue"] and not task.get("files")  # Then it needs no worker any more.
                task.update(state="queued" if queue else "open", sent=0, queued=now())
                first_in_line(book, task)
        put = [task for task in book["tasks"] if task["state"] == "asking" and task.get("only") and now() - task.get("put", 0) < DAY]
        steps = next_steps(repo, book, known) + stay_awake(book)
        running = [f"{task['id']} (" + ("in its last check" if repo.finishing(task) else f"active {ago(last_sign(repo, task))} ago") + ")" for task in book["tasks"] if task["state"] == "running"]
        states = [task["state"] for task in book["tasks"] if not task.get("told")]
    print("Told to start or judge a task? Run only that. Otherwise YOU ARE THE MANAGER: turn the user's words into what agents can work with, and doubt every result. "
          "Read all you need for that, but never edit, build or test.\n\n"
          "Did the user write? First save it in their words, then run `agent task` again:\n"
          '  new:  agent task add "..." "..." --as KIND     (one per result. KIND: agent task as)\n'
          '  about a task, an answer, "still wrong":  agent task tell ID "..."\n'
          '  no longer wanted:  agent task drop ID "..."\n'
          '  stop everything:  agent task pause "..."\n'
          '  the end goal, or /goal:  agent task goal "..."   how they always want it:  agent task always "..."\n'
          '  a picture only for the feel:  agent task feel PICTURE\n'
          '  "you are the manager":  save nothing, just begin\n'
          '  "open the editor":  agent task open "THEIR WORDS" -- COMMAND\n'
          "  Words with $, quotes or backticks: agent task tell ID - <<'EOF'   or: agent task add - --as KIND <<'EOF'")
    start_daily(repo)
    if cut_off := start_builder(repo):
        steps += [f"The builder stopped in the middle, and was started again. It said:\n{cut_off}"]
    if not running and not steps and {"queued", "building"}.intersection(states):
        steps += ["Nobody works now, but the builder does. Run this in the background, as it ends when there is something for you: agent task wait"]
    try:  # No work stops because of it.
        if not os.environ.get("AGENT_ID"):
            steps += problems.step(repo, me(book).partition(":")[0])
    except Exception as why:
        with contextlib.suppress(Exception):  # Also the note of it may fail, as on a full disk.
            problems.crashed("agent task", why)
    counts = [f"{states.count(state)} {state}" for state in ("running", "queued", "building", "judging", "open", "asking", "held", "accepted") if state in states]
    if not any(state not in ("accepted", "dropped") for state in states):
        print(f"\nHow each kind of work is done differs, so you choose the KIND:\n{menu()}")
    print("\nNow: " + (", ".join(counts) or ("nothing open" if book["tasks"] else "no tasks yet")))
    if book.get("goal"):
        print(f"GOAL: {book['goal']}")
    if book.get("always"):
        print("ALWAYS, for you and everyone you start:\n" + "\n".join(f"  - {each}" for each in book["always"]))
    if repo.unsaved:
        print(f"{CONFIG} has edits that are not on {repo.main}, so they do not count yet. Ask the user to commit them.")
    if book["paused"]:
        print("PAUSED until step 1 is done. Start no workers." if "init --main" in book["paused"] else
              f"PAUSED: {book['paused']}\nStart no workers. Finish the steps below, then stop. They want to go on? agent task resume")
    if put:
        print("The user was asked this already, so do not repeat it. All else goes on without the answer. When it comes: agent task tell ID \"ANSWER\"\n"
              + "\n".join(f"  {task['id']}: {short(task['question'], 200)}" for task in put))
    if running:
        if overloaded(len(running)):
            print("The computer's memory is full, so no new workers now. Those that run finish sooner.")
        print(f"Running: {', '.join(running)}\n  One stopped without `done`, `stuck` or `ask`? Tell it to run one. Is it gone? agent task stuck ID \"WHY\" --ended")
    for number, step in enumerate(steps, 1):
        print(f"\n{number}. {step}")
    print("\n" + ("Do all steps now, then" if steps else "Nothing for you to do. So")
          + " end your turn. Never poll or wait. Write no text between tool calls. Nothing to tell the user, and they wrote nothing? Then reply only `Working`. Run `agent task` again when a worker, the judge or the user writes.")


def next_steps(repo, book, known):
    """What the manager does now. `known` is what each provider has left."""
    tasks, folder = book["tasks"], quote(str(repo.checkout or repo.here))
    by = lambda state: [task for task in tasks if task["state"] == state]
    steps = [book["paused"]] if "init --main" in book["paused"] else []
    if by("judging") and all(task.get("looked") == len(task["tries"]) for task in by("judging")):
        steps += [f"The judge is looking at {', '.join(str(task['id']) for task in by('judging'))}. Only if that judge is gone, start a new one:\n"
                  f"     Do what this prints: cd {folder} && agent task judge"]
    elif by("judging"):
        other = usage.best(known, {usage.provider(task["tries"][-1].get("model", "")) for task in by("judging")})
        many = len(by("judging")) > 5  # A judge gets five at a time.
        if second := [str(task["id"]) for task in by("judging") if (task.get("agreed") or [0])[0] == len(task["tries"])]:
            steps += [f"One judge said yes to {', '.join(second)}, but a picture needs two. The second is a NEW agent that has not judged it. Do not say that the first one agreed."]
        steps += [f"{len(by('judging'))} waiting for the judge. Send this to {'two judges, the one you have and' if many else 'the judge you have, or to'} a new one (a middle model such as Sonnet or Terra, medium effort, "
                  f"{'on ' + other if other else 'another provider than the workers'}, new after 20 tasks):\n     Do what this prints: cd {folder} && agent task judge"
                  + (f'\n     title of a new one: "#{by("judging")[0]["id"]} judge"' if titles.listed() else "")]
    fresh = [task for task in by("accepted") if not task.get("told")]
    found = [task for task in fresh if flow(task)["result"] == "words"]
    if found:
        steps += ["Accepted by the judge, results in words. They say what to make next? Add those not on the list yet, each with its kind. Did the user ask this themselves? Then give them the answer in a line or two. After that: agent task told ID...\n"
                  + "\n".join(told_line(task, short(task.get("message", ""), 2000)) for task in found[:5])]
    if news := summary(repo, book):
        lines, ready = news
        steps += ["The user wants to see every 20 minutes how it goes. Your reply at the end of this turn is that summary, made from this. At most 10 short lines in plain words, for someone who does not program: what each thing is now, and what is still wrong with it. "
                  "Open each picture first, and say so when it does not look good yet. Show the pictures as they stand here. No task numbers, and nothing about how. Then: agent task told " + " ".join(map(str, ready)) + "\n" + "\n".join(lines)]
    refused = [(find(book, each["task"]), each["at"]) for each in book["events"] if each["kind"] == "judge refused"]
    if not book.get("shared") and any(task["state"] == "judging" and task.get("looked") != len(task["tries"]) and at > task["tries"][-1]["at"] for task, at in refused):
        steps += ["A judge was refused, as it had the same ID as the worker. Was it a separate agent that did none of the work? Then all of you share one ID. "
                  "Say so once, and send it again: agent task init --shared\n     Otherwise let another agent judge."]
    if yours := [task for task in by("asking") if not task.get("only")]:
        steps += ["These questions are for YOU, not for the user. Look at what they rest on, then decide each: agent task tell ID \"DECISION\"\n"
                  "     Choose what gives the user their whole wish: known faults are repaired before it counts as done, no part is put off, nothing gets simpler.\n"
                  "     Only these go to the user: " + ", ".join(f"{name} ({why})" for name, why in ONLY.items()) + ". Then: agent task ask ID \"QUESTION\" --only NAME\n"
                  + "\n".join(f"     {task['id']}: {task['question']}" for task in yours)]
    if by("held"):
        steps += ["Tell the user once: finished work waits until this is committed or cleared up. Ask them to write to you then. Then only run `agent task`, without `tell`.\n"
                  + "\n".join(f"     {task['id']}: {task['reason']}" for task in by("held"))]
    unknown, bare, stuck, starting, more = what_can_begin(repo, book)
    if unknown:
        steps += ["Choose how each of these is worked on. They start only then: agent task as KIND ID [ID...]\n" + "\n".join(f"     {task['id']}: {short(task['words'][0], 110)}" for task in unknown[:20])
                  + (f"\n     and {len(unknown) - 20} more after that" if len(unknown) > 20 else "") + "\n   The kinds:\n" + menu()]
    if bare:
        steps += [f"Go deeper into these. They start only then. {DEEPER}\n     agent task brief ID - <<'EOF'\n" + "\n".join(f"     {task['id']}: {short(task['words'][0], 300)}" for task in bare[:10])
                  + (f"\n     and {len(bare) - 10} more after that" if len(bare) > 10 else "")]
    for task in stuck:
        steps += [f"Task {task['id']} failed {len(failures(task))} times, so another try will not help: {short(task['words'][0], 110)}\n"
                  f"     Read why: agent task show {task['id']}\n     Then add what is missing as smaller tasks: agent task add \"PART\" --as KIND --before {task['id']}\n"
                  f"     Or change what is wanted, within the user's words: agent task brief {task['id']}"]
    if starting:
        steps += ["Start a new worker for each task. Its whole message: `Do what this prints: ...` Workers and judges only run commands: pass on results, never their words.\n"
                  "     " + (f"On {right}, others are refused. Left of the week: {usage.told(known)}. " if (right := usage.best(known)) else "")
                  + ("Where the call takes a title or description, give the one shown. " if titles.listed() else "")
                  + "Choose model and effort by how hard this one task is, never by its kind. Deleting, moving, running, a simple edit: the cheapest, low effort. "
                  "Normal code: one step up. It failed? First remove the cause. Opus and Astra are refused until a middle model failed for real.\n" + "\n".join(start_line(task, folder) for task in starting)
                  + (f"\n     {more} more wait for a free place." if more else "")
                  + ("\n     Start them yourself. A large system without small tasks? Then let a lead split it: an agent that adds the tasks and ends. None stays to pass "
                     "messages on, as that can cost more than the work, and two agents never start workers from the same list." if repo.config["workers"] > 6 else "")
                  + "\n     (No agents? Run it yourself, and let another judge.)"]
    if not book["paused"] and book.get("goal") and all(task["state"] == "dropped" or task["state"] == "accepted" and task.get("told") for task in tasks):
        steps += ['The list is empty, but the goal may not be reached. See what is missing: agent task add "Compare the project with the goal, and give the next tasks: ..." --as plan --new\n'
                  "     The last such plan found nothing missing? Tell the user, then: agent task goal --reached"]
    elif not tasks:
        steps += ["Nothing is asked for yet. The user said nothing either? Ask them once what they want to have in the end."]
    if theirs := [task for task in by("asking") if task.get("only") and now() - task.get("put", 0) >= DAY]:
        steps += ["Only the user can decide these. Put them into one message, last of all, and go on with everything else: nothing waits for it but the task itself. The answer comes later: agent task tell ID \"ANSWER\"\n"
                  + "\n".join(f"     {task['id']}: {task['question']}" + (f"\n{either(task)}" if task.get("about") else "") for task in theirs)]
        for task in theirs:
            task["put"] = now()
    return steps


def told_line(task, now_so="", pictures=()):
    return (f"     {task['id']}: {short(task['words'][0], 110)}" + (f"\n        and later: {short(task['words'][-1], 110)}" if len(task["words"]) > 1 else "")
            + (f"\n        now: {now_so}" if now_so else "") + "".join(f" ![]({each})" for each in pictures))


def summary(repo, book):
    """What changed since the user last heard of it, also work on its way: (lines, accepted tasks). Nothing when it is too early or nothing changed."""
    since = max(book.get("reported") or min((task["added"] for task in book["tasks"]), default=0), now() - DAY)
    ready = [task for task in book["tasks"] if task["state"] == "accepted" and not task.get("told") and flow(task)["result"] != "words"]
    works = any(task["state"] in ("running", "queued", "building", "judging") for task in book["tasks"])
    if works and now() - since < TELL_EVERY:
        return None
    made = [task for task in book["tasks"] if task["state"] in ("queued", "building", "judging") and task.get("queued", 0) > since]
    back = {each["task"] for each in book["events"] if each["kind"] == "judged" and not each["yes"] and each["at"] > since}
    lines, shown = [], []

    def add(title, tasks, says, pictures):
        if tasks:
            lines.append(f"   {title}:")
        for task in tasks[:10]:
            some = [each for each in pictures(task) if len(shown) < 8][:2]
            shown.extend(some)
            lines.append(told_line(task, says(task), some))
    drawn = {task["id"]: found for task in book["tasks"] if task["state"] == "running" and task not in made
             and (found := [str(file) for file in sorted((repo.home / "pictures").glob(f"{task['id']}-now-*")) if file.stat().st_mtime > since])}
    proven = lambda task: (task.get("after") or {}).get("pictures", [])
    add("Ready, the judge accepted it", ready, lambda task: short(task.get("message", ""), 200), proven)
    add("Made, and still being checked", made, lambda task: short(task.get("finished") or task.get("message", ""), 200), proven)
    add("Sent back by the judge", [task for task in book["tasks"] if task["id"] in back and task["issues"] and task["state"] in ("open", "running")], lambda task: short("; ".join(task["issues"][-1]), 300), proven)
    add("Being worked on", [task for task in book["tasks"] if task["id"] in drawn and task["id"] not in back], lambda task: "not finished", lambda task: drawn[task["id"]])
    return (lines, [task["id"] for task in ready[:10]]) if lines else None


def what_can_begin(repo, book):
    """Open tasks without a kind, without a brief, failed too often, those to start now, and how many wait for a free place."""
    ready = [task for task in book["tasks"] if task["state"] == "open" and not waits_for(book, task)]
    running = [task for task in book["tasks"] if task["state"] == "running"]
    unknown = [task for task in ready if not kind(task)]
    bare = [task for task in ready if kind(task) and thin(task)]
    stuck = [task for task in ready if kind(task) and not thin(task) and locked(book, task)]
    ready = [task for task in ready if task not in unknown + bare + stuck]
    silent = [] if book["paused"] else [task for task in running if now() - last_sign(repo, task) > SILENT]
    # A repair of the way of working is first until a worker has it: all other work meets its fault until then.
    # Of the others, those just asked for keep their place. One that nobody started after that waits behind the rest, or it would block them.
    # One that only is to come after others goes behind the rest, and takes a place that none of them wants.
    later = lambda task: any(find(book, key)["state"] not in ("accepted", "dropped") for key in task.get("order", []))
    ready.sort(key=lambda task: () if repairing(book, task) else (old := now() - task.get("sent", 0) >= JUST_ASKED, old and bool(task.get("sent")), later(task), old and task.get("sent", 0)))
    free = 0 if book["paused"] or overloaded(len(running)) else max(0, repo.config["workers"] - sum(not repo.finishing(task) for task in running))
    if len(running) >= 3:
        free = min(free, 8)  # What they need shows only after a while. So some at a time, until the memory is full.
    return unknown, bare, stuck, sorted(silent + ready[:free], key=lambda task: not repairing(book, task)), max(0, len(ready) - free)


def stay_awake(book):
    """The user may be away for hours, and an app tells an agent only of its own workers. So the app writes to the manager now and then."""
    mine, has = me(book).partition(":")[0], book.get("awake") or {}  # The app wakes a thread.
    idle = all(task["state"] in ("accepted", "dropped") for task in book["tasks"]) and not book.get("goal")
    if idle and has.get("id"):
        return [f"All is done, so stop what wakes you: call the tool `delete_scheduled_task` with {has['id']}, then: agent task awake off"]
    if idle or not mine or book["paused"] or has.get("who") == mine:
        return []
    return ["The user may be away for many hours, and the work goes on all that time. So let the app wake you. Once, call the tool `schedule_task` with "
            + json.dumps({"title": "Go on", "prompt": "agent task", "bindToCurrentThread": True, "sendMode": "queue", "schedule": {"type": "interval", "everyMs": WAKE * 1000}})
            + (f"\n     and `delete_scheduled_task` with {has['id']}, which woke the manager before you" if has.get("id") else "")
            + "\n     Then: agent task awake THE_ID_IT_GAVE   (no such tool? agent task awake none)"]


def awake(repo, args):
    with repo.book() as book:
        book["awake"] = None if args.key == "off" else {"who": me(book).partition(":")[0], "id": "" if args.key == "none" else args.key}
    print("Noted. Now run: agent task")


def overloaded(running):
    """Little memory left makes everything crawl. A busy processor does not: workers mostly think, and builds have a line of their own."""
    if running < 3:
        return False
    with contextlib.suppress(OSError, KeyError, ValueError, IndexError):
        memory = {line.split(":")[0]: int(line.split()[1]) for line in Path("/proc/meminfo").read_text().splitlines()}
        if memory["MemAvailable"] < 0.33 * memory["MemTotal"]:
            return True
    return os.getloadavg()[0] > 6 * os.cpu_count()


def either(task):
    return (f"     Repair it: agent task tell {task['about']} \"THEIR WORDS\"\n"
            f"     Drop it:   agent task drop {task['id']} \"THEIR WORDS\"")


def start_line(task, folder):
    tries = 0 if task.get("finished") else len(failures(task))
    hard = tries >= 2
    knows = task["issues"] and not hard and not task.get("sent_back")
    again = now() - task.get("sent", 0) < JUST_ASKED
    task["sent"] = task["sent"] if again else now()
    return ((f"     Task {task['id']} failed {tries} times. Work out why first: agent task show {task['id']}\n" if hard else "")
            + f"     Task {task['id']} ({kind(task)})"
            + (", first: code waits for it" if task.get("fault") == "new project" else ", first: all work meets this fault until then" if task.get("fault") else "")
            + (". The worker that made it is still there? Send it to that one, as it knows the work" if knows else "")
            + (", asked for before, so skip it if already started" if again else "") + f": {short(task['words'][0], 80)}\n"
            f"       Do what this prints: cd {folder} && agent task start {task['id']}" + (' --why "..."' if hard else "")
            + (f'\n       title of this call: "{titles.title(task)}"' if titles.listed() else ""))
