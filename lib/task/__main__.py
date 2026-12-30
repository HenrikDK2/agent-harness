"""agent task: get work done without supervision, in any language.

One list per git repository. Each task keeps the user's words, gets its own copy of the
code, must pass the project's check, lands on main as one commit, and is judged by
someone who did not make it. Everything is on disk, so any agent can stop at any time.

  repo      the repository, its settings and the list of tasks
  outlive   proofs that go on without the worker
  usage     what each provider has left
  problems  what is wrong with the harness itself
  copies    the workers' copies of the code and their branches
  checks    the project's check and the proofs
  landing   bringing finished work to main
  worker, judge, manager    the commands of each role
  setup, results            first use, and the page with pictures
"""

import argparse
import contextlib
import signal
import sys

from judge import judge
from builder import build, daily, wait
import problems
from problems import reported
from manager import add, after, always, awake, choose, deepen, drop, goal, manage, open_for_user, pause, resume, show, tell, told
from real import feel
from repo import ONLY, Repo, Stop
from setup import init
from worker import ask, done, proof, start, stuck

USAGE = """\
agent task                                 what to do now. Always start here
agent task add "WISH" ["WISH"...] --as KIND [--brief "MORE"] [--photo URL | --like PICTURE] [--proof "CMD"] [--before ID] [--steps] [--top] [--new]   in the user's words
agent task as KIND ID... [--photo URL | --like PICTURE] [--flat] [--from STAGE]  how it is worked on and judged. Without a kind: the list of them
agent task brief ID "GOAL, PARTS, NOW, GOOD, KEEP"   what the worker needs to do it in depth. The user's words stay as they are
agent task start ID [--why "NEW APPROACH"] get a task and your own copy of the code
agent task proof ID ["CMD"]                show how it is now. Run it after every change
agent task done ID "WHAT CHANGED" [FILE...] [--others]   check it and put it on main
agent task judge [ID yes|no "ISSUE"... --checked "WHAT YOU LOOKED AT" --worst "WEAKEST THING IN THE PICTURE"]
agent task told [ID...]                    you told the user about it
agent task reported [THREAD]               you told the user of the harness's problems, in this thread
agent task stuck ID "WHY" [--ended]        give up this try. Your work is kept. --ended: its worker is gone
agent task ask ID "QUESTION" [--only WHY]  the manager decides. --only: the user must: login, money, publish, delete, files
agent task tell ID "USER'S WORDS"          an answer, a correction, or "still wrong"
agent task after ID [OTHER...] [--needs "WHAT IT USES OF THEM, OR THE USER'S WORDS"]   offer it after those. Only with --needs does it wait for them. Without others: neither
agent task drop ID "USER'S WORDS"          the user no longer wants it
agent task open "USER'S WORDS" -- COMMAND... open for the user what they asked for, with the screen. Only the lead
agent task pause "USER'S WORDS" | resume   start nothing new
agent task goal ["USER'S WORDS" | --reached] what the user wants in the end. Work goes on until then
agent task always ["USER'S WORDS" | --drop N] how the user always wants it done: models, limits, never this
agent task feel PICTURE|FOLDER...          the user wants only its mood, so nobody gets it as something to match
agent task wait                            ends when the builder has something for the manager. Run it in the background
agent task show [ID]                       the list, or everything about one task
agent task init [--shared] [--main BRANCH] set up this repository. --shared: all agents here have the same ID. --main: where work goes
Use - as the words to read them from standard input."""


class Parser(argparse.ArgumentParser):
    def error(self, message):
        name = sys.argv[1] if len(sys.argv) > 1 else ""
        if "unrecognized" in message:
            message += ". Put all the words in one pair of quotes."
        lines = [line for line in USAGE.splitlines() if name and line.startswith(f"agent task {name}")]
        raise Stop(f"{message}\n" + ("\n".join(lines) or USAGE))


def parser():
    top = Parser(prog="agent task", add_help=False)
    commands = top.add_subparsers(dest="name", parser_class=Parser)

    def command(name, action, *words):
        made = commands.add_parser(name, prog=f"agent task {name}", add_help=False)
        made.set_defaults(action=action)
        for word in words:
            made.add_argument(word)
        return made

    def pictures(made):
        made.add_argument("--like", nargs="+", default=[])
        made.add_argument("--photo", nargs="+", default=[])
        made.add_argument("--flat", action="store_true")

    made = command("add", add)
    made.add_argument("words", nargs="+")
    made.add_argument("--as", dest="kind")
    pictures(made)
    made.add_argument("--brief")
    made.add_argument("--proof")
    made.add_argument("--before")
    made.add_argument("--steps", action="store_true")
    made.add_argument("--top", action="store_true")
    made.add_argument("--new", action="store_true")
    made = command("as", choose)
    made.add_argument("kind", nargs="?")
    made.add_argument("ids", nargs="*")
    pictures(made)
    made.add_argument("--from", dest="begin")
    command("brief", deepen, "id", "words")
    command("start", start, "id").add_argument("--why")
    made = command("proof", proof, "id")
    made.add_argument("command", nargs="?")
    made.add_argument("--here", action="store_true")  # Only `outlive` says this.
    made = command("done", done, "id")
    made.add_argument("words", nargs="?")
    made.add_argument("files", nargs="*")
    made.add_argument("--others", action="store_true")
    made = command("judge", judge)
    made.add_argument("id", nargs="?")
    made.add_argument("verdict", nargs="?")
    made.add_argument("issues", nargs="*")
    made.add_argument("--checked")
    made.add_argument("--worst")
    command("told", told).add_argument("ids", nargs="*")
    command("stuck", stuck, "id", "words").add_argument("--ended", action="store_true")
    command("ask", ask, "id", "words").add_argument("--only", choices=ONLY, default="")
    command("tell", tell, "id", "words")
    made = command("after", after, "id")
    made.add_argument("others", nargs="*")
    made.add_argument("--needs")
    command("drop", drop, "id", "words")
    command("open", open_for_user, "words").add_argument("run", nargs="*")
    command("pause", pause, "words")
    command("resume", resume)
    command("awake", awake, "key")
    command("reported", reported).add_argument("thread", nargs="?")
    made = command("goal", goal)
    made.add_argument("words", nargs="?")
    made.add_argument("--reached", action="store_true")
    made = command("always", always)
    made.add_argument("words", nargs="?")
    made.add_argument("--drop", type=int)
    command("feel", feel).add_argument("pictures", nargs="+")
    command("build", build)
    command("daily", daily)
    command("wait", wait)
    command("show", show).add_argument("id", nargs="?")
    made = command("init", init)
    made.add_argument("--shared", action="store_true")
    made.add_argument("--main")
    return top


def stopped(number, frame):
    print("agent task: stopped from outside. Your work is kept. Run `agent task` in your copy: it says whether the task is still yours.", file=sys.stderr)
    sys.exit(128 + number)


def main(argv):
    sys.stdout.reconfigure(errors="backslashreplace")
    for each in (signal.SIGTERM, signal.SIGHUP):  # Clean up, and stop what was started, when the caller gives up.
        signal.signal(each, stopped)
    if argv and argv[0] in ("-h", "--help", "help"):
        print(USAGE)
        return 0
    try:
        args = parser().parse_args(argv)
        repo = Repo()
        if repo.known:
            problems.watch()
        getattr(args, "action", manage)(repo, args)
        return 0
    except Stop as why:
        print(f"agent task: {why}", file=sys.stderr)
        return 1
    except OSError as why:
        print(f"agent task: {why}\nThe computer refuses this: no permission, or a full disk. Nothing you can fix with another command. Tell the user.", file=sys.stderr)
        return 1
    except Exception as why:
        with contextlib.suppress(Exception):
            problems.crashed(f"agent task {argv[0]}" if argv and argv[0].isalpha() else "agent task", why)
        raise


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
