"""What the judge does: look at finished work and list every issue in one pass."""

import re
from shlex import quote

from copies import tail
from repo import Stop, event, find, first_in_line, me, now, short
from results import page


LEVELS = ("shape", "part", "surface")  # From large to small. What must look like a picture is made in this order.


def judge(repo, args):
    if args.id:
        verdict(repo, args)
        return
    with repo.book() as book:
        waiting = [task for task in book["tasks"] if task["state"] == "judging"]
        fresh = [task for task in waiting if task.get("looked") != len(task["tries"])]  # Another judge has the others, unless that one is gone.
        waiting = (fresh or waiting)[:5]
        for task in waiting:
            task.update(looked=len(task["tries"]), looked_by=me(book))
    if not waiting:
        print("Nothing to judge. Report your verdicts to the manager, if you gave any, and stop.")
        return
    print("You are the judge. Trust pictures, output and the running result, never the report. Judge only what is listed.\n")
    for task in waiting:
        print(evidence(task) + "\n")
    if any(task["issues"] and not task.get("reference") for task in waiting):
        print("Is there a list of issues from last time? Begin each issue you still see with its number there, and new damage with `broke:`.\n")
    if any(task.get("reference") for task in waiting):
        print("Has it a reference? Then look from large to small, and stop at the first level that is wrong. Name its three largest differences at most, the largest first, "
              "each with where and how much. Nothing smaller: it would be made on a wrong form, and made again. Each new look starts at the top, whatever was said before.\n"
              '  "shape: ..."    size and proportions of the whole and its main parts, and the pose, by eye and from every side there is a picture of.\n'
              '  "part: ..."     only once the shape fits: the form of a part. On a person the face first\n'
              '  "surface: ..."  only once the parts fit: material, colour, light, small detail. In its place in the project, from as near as people get\n'
              '  "broke: ..."    damage by this change, at any time\n'
              "Yes, when a stranger sees no difference at the level this step is about. For all others:\n")
    print("You are the last one who looks before the user does. Be their critic: open the proof and hold it against every word they said.\n"
          "Find EVERY issue before you answer: go through each thing they asked for, then what the change could have broken.\n"
          "Do not stop at the first. Issues you leave out now cannot be raised later. Then, once per task:\n"
          '  agent task judge ID yes --checked "everything you looked at"\n'
          '  agent task judge ID no "issue" "issue" "issue" --checked "everything you looked at"\n'
          "Not an issue: taste, extra wishes, and problems that were there before.")


def verdict(repo, args):
    with repo.book() as book:
        task = find(book, args.id)
        if task["state"] != "judging":
            raise Stop(f"Task {task['id']} is {task['state']}, not waiting for a judge.")
        refused = repo.worker_slot or me(book) and me(book) in [each["who"] for each in task["tries"]]
        if refused:
            event(book, "judge refused", task=task["id"])
            if me(book) and task.get("looked_by") == me(book):
                task["looked"] = None  # Nobody is judging it now.
        else:
            answer(repo, book, task, args)
        left = sum(each["state"] == "judging" and (each.get("looked") != len(each["tries"]) or each.get("looked_by") == me(book)) for each in book["tasks"])
    if refused:
        raise Stop("Someone who worked on it cannot judge it. Report that to the manager and stop.")
    print(f"Task {task['id']}: {args.verdict}. " + (f"{left} still to judge. Not seen yet? agent task judge" if left else
          "None left. Report your verdicts to the manager and stop."))


def answer(repo, book, task, args):
    if task.get("looked") != len(task["tries"]):
        raise Stop("This work is new since you looked. See it first: agent task judge")
    if args.verdict not in ("yes", "no") or not (args.checked or "").strip():
        raise Stop('Answer yes or no, and say what you looked at: agent task judge ID no "issue" "issue" --checked "..."')
    issues = [issue.strip() for issue in args.issues if issue.strip()]
    if (args.verdict == "no") != bool(issues):
        raise Stop("`no` needs every issue, each in its own quotes. `yes` takes none: with an open issue it is a no.")
    further = None  # The level that comes next, now that the larger one fits.
    if task.get("reference"):
        level = largest_first(issues)
        if level:
            further = level if LEVELS.index(level) > task.get("level", 0) else None
            task["level"] = LEVELS.index(level)
    elif task["issues"] and args.verdict == "no":
        only_known(task, issues)
        issues = [in_full(issue, task["issues"][-1]) for issue in issues]
    task.update(checked=args.checked.strip(), judged=len(task["landed"]))
    event(book, "judged", task=task["id"], yes=args.verdict == "yes" or bool(further))
    if args.verdict == "yes":
        task.update(state="accepted", told=False, closed=now(), issues=[], still=[])
    else:
        task["issues"].append(issues)
        if further:  # No failed try: more of these would ask for another approach.
            task["tries"][-1]["ended"] = f"The {LEVELS[task['level'] - 1]} fits. Now the {further}."
        else:
            task["tries"][-1]["failed"] = "the judge said: " + "; ".join(issues)
        task["state"] = "open"
        first_in_line(book, task)
    page(repo, book)


def largest_first(issues):
    """The level of these issues. A picture is matched from large to small, so nobody works on fingertips while the whole has the wrong shape."""
    levels = [(re.match(r"(\w+):", issue) or [""])[0].rstrip(":").lower() for issue in issues]
    if odd := [issue for level, issue in zip(levels, issues) if level not in (*LEVELS, "broke")]:
        raise Stop(f"Begin each issue with its level, {', '.join(f'`{level}:`' for level in LEVELS)} or `broke:`. Not so: {short(odd[0], 100)}")
    if len(found := set(levels) - {"broke"}) > 1:
        first = min(found, key=LEVELS.index)
        raise Stop(f"Name only the `{first}:` issues now. Smaller ones wait until that fits. Answer again without them.")
    if len(issues) > 3:
        raise Stop("Name the three largest only, the largest first. The next look finds what is left. Answer again.")
    return next(iter(found), None)


def only_known(task, issues):
    """On a second look, only earlier issues and new damage count. So the list cannot grow round after round."""
    count = len(task["issues"][-1])
    late = [issue for issue in issues if not re.match(r"broke:", issue, re.I)
            and not (re.match(r"\d+", issue) and 1 <= int(re.match(r"\d+", issue)[0]) <= count)]
    if late:
        raise Stop(f"This is a second look. An earlier issue that is still there? Begin it with its number (1 to {count}). Did the new change "
                   "cause it? Begin it with `broke:`. Then answer about this task again.\n"
                   "Only what is neither was there before. That is a task of its own. Add it, skip what that prints, and then still answer about this one:\n"
                   + "\n".join(f"  agent task add {quote(issue)}" for issue in late))


def in_full(issue, earlier):
    """`2 is still there` says nothing to the next worker, so add what 2 was."""
    if not (number := re.match(r"(\d+)[\s.:)-]*", issue)):
        return issue
    return f"{issue[number.end():] or 'still wrong'} (was: {earlier[int(number[1]) - 1]})"


def evidence(task):
    lines = [f"TASK {task['id']}. The user said:"] + ["  " + words.replace("\n", "\n  ") for words in task["words"]]
    if task["landed"]:
        lines += [f"  On main, oldest first. See all of it: git show {' '.join(task['landed'][-10:])}"]
    if 0 < task.get("judged", 0) < len(task["landed"]):
        lines += [f"  New since the last verdict: git show {' '.join(task['landed'][task['judged']:])}"]
    if task.get("built_on"):
        lines += ["  Its parts, or what it waited for. What the user said there counts here too:"] + [f"    {part}" for part in task["built_on"]]
    lines += [f"  Claimed: {short(task.get('message', ''), 300)}"]
    if task.get("reference"):
        lines += ["  Reference: " + " ".join(task["reference"]),
                  "  Put ours beside it, from the same side and size. No such picture? That is an issue. "
                  "Judge only the step they asked for, as a stranger would: does it look right?"]
    if task["proof"]:
        lines += [f"  Proof: {task['proof']}"]
    for label in ("before", "after"):
        if shown := task.get(label):
            lines += [f"  {label.title()}: exit {shown['code']} {' '.join(shown['pictures'])}", tail(shown["text"], 5)]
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
        lines += ["  Issues last time:" if task.get("reference") else "  Issues last time. Check that each is gone:"] + [f"    {n}. {issue}" for n, issue in enumerate(task["issues"][-1], 1)]
    elif task.get("still"):
        lines += ["  Issues before the user's last words. Check these too:"] + [f"    - {issue}" for issue in task["still"]]
    return "\n".join(line for line in lines if line)
