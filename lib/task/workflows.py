"""How each kind of work is done and judged. Each kind is one file in `workflows/`, and nothing here knows any of them."""

from functools import cache
from pathlib import Path
import re

FOLDER = Path(__file__).resolve().parent.parent.parent / "workflows"
LOOKS = ("first", "after", "none")  # When the judge looks: before it is built and on main, after that (only what began before work had kinds), or never.


def read(text):
    flow, at = {"stages": {}, "work": [], "judge": [], "needs": "", "result": "", "name": text.split("\n", 1)[0].lstrip("# ")}, None
    for line in text.splitlines()[1:]:
        if line.startswith("- "):
            flow[at].append(line[2:])
        elif stage := re.match(r"Stage (\w+): (.+)", line):
            flow["stages"][stage[1]] = stage[2]
        elif found := re.match(r"(\w+):\s*(.*)", line):
            at = found[1].lower()
            if found[2]:
                flow[at] = found[2]
    return flow


@cache
def kinds():
    return {file.stem: read(file.read_text()) for file in sorted(FOLDER.glob("*.md"))}


PART = 40  # Characters. Less than this says nothing.
PARTS = {  # A computer checks that each is there, as a lead in a hurry writes one line and calls it a brief.
    "Goal": "what they want to reach with it, and for whom",
    "Parts": "everything it covers, the most important first, also what they did not name but would miss. Something to look at? What is wrong with the outline of the whole comes first, in full, and details get a line",
    "Now": "how it is today and what was tried, with numbers. Look first, and name the files or folders it is about",
    "Good": "how one sees or measures that it is good, and how good it has to be",
    "Keep": "what must stay as it is, and what is likely to go wrong",
}
DEEPER = "A worker knows only what it is given. So look into the project, think, and write a brief with these parts, each on a line that begins with its name. Call a guess a guess. The user's words count above yours.\n" + "\n".join(f"  {name}: {what}" for name, what in PARTS.items())


def lacking(words, there):
    """The parts of a brief that are missing, too short, or not looked up. `there` says whether a name is a file of the project."""
    found = dict(zip((parts := re.split(rf"(?m)^\W*({'|'.join(PARTS)})\W*:", words))[1::2], map(str.strip, parts[2::2])))
    short = [f"{name}: {what}" for name, what in PARTS.items() if len(found.get(name, "")) < PART]
    if not short and not any(there(name.rstrip(".:")) for name in re.findall(r"[\w./@+-]+", found["Now"])):
        short = ["Now: names no file or folder that is in this project. Look where it really is"]
    return short


PLAIN = read("# \nLook: after")  # Begun before work had kinds.


def kind(task):
    return task.get("kind") or ("fix" if task.get("fault") else "")


def flow(task):
    return kinds().get(kind(task), PLAIN)


def thin(task):
    """Whether nobody went deeper into it yet. What is simple needs no more, and one that was begun goes on."""
    return not (task.get("brief") or task.get("fault") or task["tries"] or flow(task)["look"] == "none")


def menu():
    return "\n".join(f"  {name:8} {each['for']}" for name, each in kinds().items()) + """
Think first: would anyone get it right at once? Then it is `small`, whatever it is about, and one sentence is enough. Otherwise it needs a brief, and you choose by the result, not by the words. Two kinds in one wish? Then they are two tasks.
Too large or too vague for one worker? First a `plan`: it looks at the project and gives you the tasks with their kinds. Does nobody know yet whether it can work? First an `answer`."""
