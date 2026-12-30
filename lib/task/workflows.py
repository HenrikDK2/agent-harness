"""How each kind of work is done and judged. Each kind is one file in `workflows/`, and nothing here knows any of them."""

from functools import cache
from pathlib import Path
import re

FOLDER = Path(__file__).resolve().parent.parent.parent / "workflows"
LOOKS = ("first", "after", "none")  # When the judge looks: before it is built and on main, after that, or never.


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


THIN = 300  # Characters. The least that says more than a wish does.
DEEPER = """Agents do weak work with weak directions. So first look into the project and think. Then write for the worker what a line from the user leaves out:
  - what they want to reach with it, and for whom
  - every part it covers, the most important first, also those they did not name but would miss
  - where that is in the project, how it is now, with numbers where there are any, and what was tried before
  - how one sees or measures that it is good, and how good it has to be
  - for something to look at: what is wrong with the outline of the whole, in full. Details get a line at most, as they are made after it
  - what must stay as it is, and what is likely to go wrong
Look up what you can, and call a guess a guess. Do not change what they want: their words count above yours. At most a page."""


PLAIN = read("# \nLook: after")  # Begun before work had kinds.


def kind(task):
    return task.get("kind") or ("fix" if task.get("fault") else "")


def flow(task):
    return kinds().get(kind(task), PLAIN)


def thin(task):
    """Whether a worker would get only a line to go by. What is simple needs no more, and one that was begun goes on."""
    return not (task.get("brief") or task.get("fault") or task["tries"] or flow(task)["look"] == "none") and sum(map(len, task["words"])) < THIN


def menu():
    return "\n".join(f"  {name:8} {each['for']}" for name, each in kinds().items()) + """
Think first: would anyone get it right at once? Then it is `small`, whatever it is about, and one sentence is enough. Otherwise it needs a brief, and you choose by the result, not by the words. Two kinds in one wish? Then they are two tasks.
Too large or too vague for one worker? First a `plan`: it looks at the project and gives you the tasks with their kinds. Does nobody know yet whether it can work? First an `answer`."""
