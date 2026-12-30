"""What the judge does: look at finished work and list every issue in one pass."""

import re
from shlex import quote

from builder import start_builder
from copies import tail
from real import shown as pictures_of
from repo import FOLLOW, PAGE, git, beside, DEAREST, Stop, event, find, first_in_line, me, model, now, short, unopened
from results import page
import titles
from workflows import flow, kind


def judge(repo, args):
    if args.id:
        verdict(repo, args)
        return
    with repo.book() as book:
        if DEAREST.search(model()) and me(book) and book.get("manager", me(book)) != me(book):
            raise Stop(f"You are {model()}, and judging needs no more than a middle model. Look at nothing. Report exactly this and stop: send the same to a new judge on a middle model (Sonnet, Terra, Sol, Neon).")
        waiting = [task for task in book["tasks"] if task["state"] == "judging" and not agreed(book, task)]
        fresh = [task for task in waiting if task.get("looked") != len(task["tries"])]  # Another judge has the others, unless that one is gone.
        waiting = (fresh or waiting)[:5]
        for task in waiting:
            task.update(looked=len(task["tries"]), looked_by=me(book))
        if waiting:
            titles.take(book, [task["id"] for task in waiting], f"#{waiting[0]['id']} judge", judge=True)
    if not waiting:
        print("Nothing to judge. Stop.")
        return
    print("You are the judge. Trust pictures, output and the running result, never the report. Judge only what is listed.")
    print("Write nothing but your commands: what has to be said goes into the list of your `judge` command, and your last message is one short line at most.\n")
    if book.get("always"):
        print("The user wants this in ALL work here. Work that goes against it is a no. What is only about managers, models or reports is not for you:\n" + "\n".join(f"  - {each}" for each in book["always"]) + "\n")
    if not git("cat-file", "-e", f"{repo.main}:{PAGE}", fine=True).returncode:
        print(f"Work that breaks the rules in {PAGE} is a no. {FOLLOW}\n")
    for task in waiting:
        print(evidence(task))
        if seen(task) and (others := beside(book, task)):
            print(f"  Accepted here before: {' '.join(others)}\n  Open these too. Ours has to look as if the same hand made it for the same place: same light, scale, materials, colours and care. Does it stand out? Then it is a no: \"wish: ...\"")
        print()
    for how in {kind(task): flow(task) for task in waiting}.values():
        if how["judge"]:
            print(f"How to judge {how['name']} work:\n" + "\n".join(f"  - {each}" for each in how["judge"]))
        if how["stages"]:
            print("  - It is made in stages, from large to small. Look only at the one named above as NOW, and at whether an earlier one broke:\n"
                  + "\n".join(f'      "{name}: ..."  {what}' for name, what in how["stages"].items())
                  + '\n      "broke: ..."  damage by this change, at any time\n'
                  "    Name the three largest issues of that one stage at most, the largest first, each with where and how much. Nothing of a later stage: `yes` means that this stage is right, and you are asked again after the next one.")
        print()
    if any(task["issues"] and not flow(task)["stages"] for task in waiting):
        print("Is there a list of issues from last time, and are there no stages? Begin each issue you still see with its number there, and new damage with `broke:`.\n")
    if not all(flow(task)["stages"] for task in waiting):
        print(f"Task {', '.join(str(task['id']) for task in waiting if not flow(task)['stages'])}, without stages: hold it against every word they said, then look for what the change could have broken. Find EVERY issue now, as one you leave out cannot be raised later.\n")
    if any(kind(task) == "plan" for task in waiting):
        print("A plan: what one command repairs, repair yourself, then say yes and name it in --checked. A missing wait: agent task after ID OTHER... --needs \"WHAT\" (name all it waits for). "
              "A brief that is wrong, repeats another task or misses a rule: agent task brief ID - <<'EOF' (the whole new brief). No is for what needs the planner: something asked for is missing, or the work is cut wrong.\n")
    print("What took long was run and written down by the computer, not by the worker. Read that, and try only single things yourself. Never run the whole check, all tests or a whole measurement again.\n")
    print("You are the last one who looks before the user does. Be their critic, and open the proof. Then, once per task:\n"
          '  agent task judge ID yes --checked "everything you looked at"\n'
          '  agent task judge ID no "issue" "issue" "issue" --checked "everything you looked at"\n'
          "Not an issue: taste, extra wishes, and problems that were there before.")
    if any(seen(task) for task in waiting):
        print('But in a finished PICTURE everything counts, whoever made it and however long it has been there, as the user sees all of it. Does anything in it go against what the user wants in ALL work, or look cheaper than the reference? '
              'Then it is a no: "wish: WHAT, WHERE". The right change in a bad picture is a no. "Better than before" is a no. When in doubt it is a no.\n'
              'A yes to a finished picture also names the weakest thing in it: --worst "what gives it away first, and why the user would still accept it"')


def verdict(repo, args):
    with repo.book() as book:
        task = find(book, args.id)
        if task["state"] != "judging":
            raise Stop(f"Task {task['id']} is {task['state']}, not waiting for a judge.")
        refused = repo.worker_slot or me(book) and me(book) in [each["who"] for each in task["tries"]] or agreed(book, task)
        if refused:
            event(book, "judge refused", task=task["id"])
            if me(book) and task.get("looked_by") == me(book):
                task["looked"] = None  # Nobody is judging it now.
        else:
            answer(repo, book, task, args)
        left = sum(each["state"] == "judging" and not agreed(book, each) and (each.get("looked") != len(each["tries"]) or each.get("looked_by") == me(book)) for each in book["tasks"])
    start_builder(repo)  # What was only waiting for this yes.
    if refused:
        raise Stop("Someone who worked on it, or who said yes already, cannot judge it. Say that in one line and stop.")
    print(f"Task {task['id']}: {args.verdict}. " + (f"{left} still to judge. Not seen yet? agent task judge" if left else
          "None left. Stop."))


def seen(task):
    """Whether it has pictures of a finished thing. Before its last stage it may be plain, but the piece that shows what the tool can do is finished where it has to look real."""
    return bool((task.get("after") or {}).get("pictures")) and (task.get("stage", 0) + 1 >= len(flow(task)["stages"]) or not task.get("stage") and bool(task.get("photos")))


def agreed(book, task):
    """Whether this judge gave the first of the two yeses that a picture needs."""
    return bool(me(book)) and task.get("agreed") == [len(task["tries"]), me(book)]


def answer(repo, book, task, args):
    if task.get("looked") != len(task["tries"]):
        raise Stop("This work is new since you looked. See it first: agent task judge")
    if args.verdict not in ("yes", "no") or not (args.checked or "").strip():
        raise Stop('Answer yes or no, and say what you looked at: agent task judge ID no "issue" "issue" --checked "..."')
    if unseen := unopened((task.get("reference", [])[-6:] + (task.get("after") or {}).get("pictures", []) + (beside(book, task) if seen(task) else [])), task["tries"][-1]["at"]):
        raise Stop("You did not look at these. Open each one, put them beside each other, and only then answer:\n  " + "\n  ".join(unseen))
    issues = [issue.strip() for issue in args.issues if issue.strip()]
    if (args.verdict == "no") != bool(issues):
        raise Stop("`no` needs every issue, each in its own quotes. `yes` takes none: with an open issue it is a no.")
    further, stages, wished = "", [*flow(task)["stages"]], [issue for issue in issues if re.match(r"wish:", issue, re.I)]
    if wished and not seen(task):
        raise Stop("`wish:` is for finished pictures. This one is not at its last stage, or has no picture. Name what is wrong in another way.")
    if args.verdict == "yes" and seen(task) and len((args.worst or "").strip()) < 20:
        raise Stop('Look once more, as someone who wants to prove that it is not good enough. What is the weakest thing in the picture? Would the user be angry to see it? Then it is a no. '
                   'Else the same yes with: --worst "WHAT, and why the user would still accept it"')
    issues = [issue for issue in issues if issue not in wished]
    looks = seen(task)
    if args.verdict == "yes" and looks and (task.get("agreed") or [0])[0] != len(task["tries"]):  # One pair of eyes lets too much through.
        task.update(agreed=[len(task["tries"]), me(book)], looked=None, checked=args.checked.strip())
        event(book, "agreed", task=task["id"])
        print("Yours is the first yes. A second judge has to say yes too.")
        page(repo, book)
        return
    if stages:
        if issues and (stage := first_wrong(stages, issues)) is not None:
            if stage > task.get("stage", 0):
                raise Stop(f"This is only the {stages[task.get('stage', 0)]} yet. Is that right? Then answer yes, and `{stages[stage]}` gets its turn. Is it not? Then name what is wrong with it.")
            task["stage"] = stage
        elif args.verdict == "yes" and task.get("stage", 0) + 1 < len(stages):  # However sure the judge is, each stage gets a look of its own.
            task["stage"] = task.get("stage", 0) + 1
            further = stages[task["stage"]]
    elif task["issues"] and issues:
        only_known(task, issues)
        issues = [in_full(issue, task["issues"][-1]) for issue in issues]
    issues = wished + issues
    task.update(checked=args.checked.strip() + (f". The weakest: {args.worst.strip()}" if args.worst else ""), judged=len(task["landed"]))
    event(book, "judged", task=task["id"], yes=args.verdict == "yes")
    if args.verdict == "yes" and looks:
        book["standard"] = [*(each for each in book.get("standard", []) if each[0] != task["id"]), [task["id"], task["after"]["pictures"][0]]][-3:]
    if further:
        task["tries"][-1]["ended"] = f"All before {further} is right. Now {further}."
        task.update(state="open", see="", finished="", issues=[], still=[])
        first_in_line(book, task)
    elif args.verdict == "yes":
        task.update(issues=[], still=[])
        if task.get("see"):
            task.update(state="queued", passed=True, queued=now(), see="")
        else:
            task.update(state="accepted", told=False, closed=now())
    else:
        task["issues"].append(issues)
        task["tries"][-1]["failed"] = "the judge said: " + "; ".join(issues)
        task.update(state="open", see="", finished="")
        first_in_line(book, task)
    page(repo, book)


def first_wrong(stages, issues):
    """The number of the stage these issues belong to. Later ones wait, so nobody works on details while the whole is wrong."""
    named = [(re.match(r"(\w+):", issue) or [""])[0].rstrip(":").lower() for issue in issues]
    if odd := [issue for name, issue in zip(named, issues) if name not in (*stages, "broke")]:
        raise Stop(f"Begin each issue with its stage, {', '.join(f'`{name}:`' for name in stages)} or `broke:`. Not so: {short(odd[0], 100)}")
    found = sorted({stages.index(name) for name in named if name != "broke"})
    if len(found) > 1:
        raise Stop(f"Name only the `{stages[found[0]]}:` issues now. Later ones wait until that is right. Answer again without them.")
    if len(issues) > 3:
        raise Stop("Name the three largest only, the largest first. The next look finds what is left. Answer again.")
    return found[0] if found else None


def only_known(task, issues):
    """On a second look, only earlier issues and new damage count. So the list cannot grow round after round."""
    count = len(task["issues"][-1])
    late = [issue for issue in issues if not re.match(r"broke:", issue, re.I)
            and not (re.match(r"\d+", issue) and 1 <= int(re.match(r"\d+", issue)[0]) <= count)]
    if late:
        raise Stop(f"This is a second look. An earlier issue that is still there? Begin it with its number (1 to {count}). Did the new change "
                   "cause it? Begin it with `broke:`. Then answer about this task again.\n"
                   "Only what is neither was there before. That is a task of its own. Add it, skip what that prints, and then still answer about this one:\n"
                   + "\n".join(f"  agent task add {quote(issue)} --as fix" for issue in late))


def in_full(issue, earlier):
    """`2 is still there` says nothing to the next worker, so add what 2 was."""
    if not (number := re.match(r"(\d+)[\s.:)-]*", issue)):
        return issue
    return f"{issue[number.end():] or 'still wrong'} (was: {earlier[int(number[1]) - 1]})"


def evidence(task):
    lines = [f"TASK {task['id']} ({kind(task) or 'no kind'}). The user said:"] + ["  " + words.replace("\n", "\n  ") for words in task["words"]]
    if task.get("brief"):
        lines += ["  What the manager added for the worker. A part of it that is missing without a good reason is an issue, unless the user's words say otherwise" + (", or it belongs to a later stage:" if flow(task)["stages"] else ":"),
                  "    " + task["brief"].replace("\n", "\n    ")]
    if stages := flow(task)["stages"]:
        name = [*stages][task.get("stage", 0)]
        lines += [f"  NOW, and only this: {name.upper()}. {stages[name]}"]
    if task["landed"]:
        lines += [f"  On main, oldest first. See all of it: git show {' '.join(task['landed'][-10:])}"]
    if task.get("see"):
        lines += [f"  Not built and not on main yet. See all of it: {task['see']}",
                  f"  To run it: F=$(mktemp -d) && git archive agent-work/{task['id']} | tar -x -C $F   and delete that folder after"]
    if 0 < task.get("judged", 0) < len(task["landed"]):
        lines += [f"  New since the last verdict: git show {' '.join(task['landed'][task['judged']:])}"]
    if task.get("built_on"):
        lines += ["  Its parts, or what it waited for. What the user said there counts here too:"] + [f"    {part}" for part in task["built_on"]]
    lines += [f"  Claimed: {short(task.get('message', ''), 4000 if flow(task)['result'] == 'words' else 1000)}"]
    if task.get("reference"):
        lines += ["  Reference: " + " ".join(task["reference"]),
                  "  Put ours beside it, from the same side and size. No such picture? That is an issue."]
    lines += [f"  {line}" for line in pictures_of(task)]
    if task.get("photos"):
        lines += ["  First: is that really a photo of such a thing? A drawing or a render is a `tool:` issue. Then ours beside it for ONE second: would a stranger know which of the two is not real? Then it is a no, and say what gave it away."]
    if task["proof"]:
        lines += [f"  Proof: {task['proof']}"]
    for label in ("before", "after"):
        if shown := task.get(label):
            lines += [f"  {label.title()}: exit {shown['code']} {' '.join(shown['pictures'])}", tail(shown["text"], 12)]
    if task["proof"] and not task.get("before"):
        lines += ["  Nobody showed how it was before. Is this proof really about what the user said?"]
    elif task["proof"] and (task.get("after") or {}).get("pictures") and not task["before"]["pictures"]:
        lines += ["  No picture shows how it was before. Changed in place? Save the old one and look at it: git show COMMIT~1:FILE > /tmp/before.png (or its own ending)"]
    if (task.get("before") or {}).get("late"):
        lines += ["  `Before` was taken after the work had begun, so it proves nothing. Look at how it was yourself: git show COMMIT~1:FILE"]
    if (task.get("before") or {}).get("live"):
        lines += [f"  `Before` already had live edits, by this worker or by others: {', '.join(task['before']['live'])}"]
    if task.get("shaky"):
        lines += ["  The proof failed first, and then passed on the same files. Run it several times."]
    if task.get("mixed"):
        lines += ["  It may hold commits from before the task began. Did the user ask for those?"]
    if task["changed_proof"]:
        lines += [f"  The proof was changed during the work. It was: {'; '.join(task['changed_proof'][-3:])}"]
    if task.get("empty"):
        lines += ["  NO FILE WAS CHANGED in this round. Was it already right, or was the work done in the wrong place?"]
    if task.get("left_out"):
        lines += [f"  Not on main, as git ignores them or the check or proof wrote them: {', '.join(task['left_out'])}. Does anything need them?"]
    if task.get("unchecked"):
        lines += [f"  {task['unchecked']}"]
    if task.get("left"):
        lines += [f"  The worker says these unsaved files are not part of it: {', '.join(task['left'])}. Is something missing?"]
    if not task["proof"]:
        lines += ["  No proof was given. Look at the change itself, and run it if you can."]
    if task.get("check_changed"):
        lines += [f"  It changes how all work is checked: {', '.join(task['check_changed'])}. Reject it if checking became weaker."]
    if task["issues"]:
        lines += ["  Issues last time:" if flow(task)["stages"] else "  Issues last time. Check that each is gone:"] + [f"    {n}. {issue}" for n, issue in enumerate(task["issues"][-1], 1)]
    elif task.get("still"):
        lines += ["  Issues before the user's last words. Check these too:"] + [f"    - {issue}" for issue in task["still"]]
    return "\n".join(line for line in lines if line)
