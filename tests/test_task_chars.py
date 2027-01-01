"""What each role reads and has to write, in characters. A number that grows fails.

`tests/test_task_chars.py --show` prints every command with what it said; `--freeze` writes the numbers of this build
to chars.json, after a change that was measured and wanted."""

from collections import Counter
from datetime import datetime, timezone
import json
import re
import shlex
import subprocess
import sys
import unittest

from task_case import AGENT, ROOT, TaskCase
from test_task_outline import PROOF, SAID

SHOW = "--show" in sys.argv
FREEZE = "--freeze" in sys.argv
NUMBERS = ROOT / "tests/chars.json"
BRIEF = """Goal: the file says fixed, which is what the people who open it are looking for there
Parts: only that one file and its one line; the other files of the project stay as they are
Now: the file says one, and a look at it shows that nothing was tried before; see a.txt and b.txt
Good:
1. It says fixed, that word and no other
2. The other files are unchanged
Keep: the check still passes and the other files stay as they are, byte for byte"""
NAMES = ("", "first", "second", "third", "fourth")
CHECKED = "I ran the proof and read the change of a.txt"
GOOD_CHECKED = "good 1: the requested word; good 2: the other files match"
WISHES = ("Make a say fixed", "Make b say fixed", "Make c say fixed")
PNG = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDRfrontIEND\xaeB`\x82"


class Characters(TaskCase):
    """Each agent has a session file, as in the apps that keep one: what was printed once need not come again."""

    def setUp(self):
        super().setUp()
        for name in [key for key in self.env if key.startswith(("T3CODE_", "CODEX_", "CLAUDE"))]:
            del self.env[name]
        self.write("c.txt", "one\n")
        # While the file `hold` is there the check does not end, so the manager always finds the work not yet on main.
        self.write("check.sh", 'while [ -e "$HOME/hold" ]; do sleep 0.02; done\n' + (self.repo / "check.sh").read_text())
        (self.repo / "front.png").write_bytes(PNG)
        self.git("add", "c.txt", "check.sh", "front.png")
        self.git("commit", "-qm", "third")
        self.steps = []
        self.started = set()

    # ---- the agents and their session files

    def session(self, who):
        return self.repo.parent / f".claude/projects/app/session-{who}-0000.jsonl"

    def did(self, who, tool, **given):
        """What the app writes down of a tool call."""
        stamp = datetime.now(timezone.utc).isoformat().replace("+00:00", "Z")
        call = {"type": "tool_use", "name": tool, "input": given}
        with open(self.session(who), "a") as notes:
            notes.write(json.dumps({"timestamp": stamp, "type": "assistant", "message": {"content": [call]}}) + "\n")

    def call(self, command, cwd, who, code, stdin=None):
        if who:
            file = self.session(who)
            file.parent.mkdir(parents=True, exist_ok=True)
            file.touch()
        self.env["CLAUDE_CODE_SESSION_ID"] = f"session-{who}-0000" if who else ""
        return super().call(command, cwd, who, code, stdin)

    # ---- counting

    def plain(self, said):
        """The same text whatever the folder, the time or the commit is called."""
        said = said.replace(str(ROOT), "/harness").replace(str(self.repo.parent), "/p")
        said = re.sub(r"\b[0-9a-f]{7,40}\b", "c0ffee0", said)
        said = re.sub(r"\b\d+(\.\d+)? ?(ms|s|min|h)\b", "1 s", said)
        said = re.sub(r"\b\d+(\.\d+)? (KB|MB)\b", "1 KB", said)
        said = re.sub(r"\b(\d+) building\b", r"\1 queued", said)  # The builder may have begun by the time the screen is read.
        return re.sub(r"\b\d\d:\d\d(:\d\d)?\b", "12:00", said)

    def note(self, role, step, read, written):
        self.steps.append((role, step, len(read), len(written)))
        if SHOW:
            print(f"\n===== {role} | {step} | reads {len(read)} writes {len(written)}\n$ {written}\n{read}")

    def rules(self, role):
        self.note(role, "AGENTS.md", (ROOT / "AGENTS.md").read_text(), "")

    def run_step(self, role, step, *args, who="lead", cwd=None, code=0):
        said = self.call([AGENT, "task", *args], cwd, who, code)
        self.note(role, step, self.plain(said), self.plain(shlex.join(["agent", "task", *args])))
        if args[:1] == ("judge",) and len(args) > 1:
            self.started = {one for one in self.started if not one.endswith("task judge")}
        return said

    def look(self, role, who, paths):
        for path in paths:
            self.note(role, "open a picture", "", self.plain(path))
            self.did(who, "Read", file_path=path)

    def slot(self, key):
        return self.env_cache() / str(self.one(key)["slot"])

    # ---- the steps of a task

    def add(self, wish, kind="fix", who="lead", role="lead", cwd=None, *more):
        said = self.run_step(role, "add", "add", wish, "--as", kind, *more, who=who, cwd=cwd)
        key = re.search(r"Added task (\d+)", said)[1]
        self.run_step(role, "brief", "brief", key, BRIEF, who=who, cwd=cwd)
        return int(key)

    def start(self, key, who, *more):
        self.rules("worker")
        return self.run_step("worker", "start", "start", str(key), *more, who=who)

    def work(self, key, who, name, text="fixed\n", said=None):
        said = said or self.start(key, who)
        slot = self.slot(key)
        self.run_step("worker", "proof before", "proof", str(key), f"grep fixed {name}", who=who, cwd=slot)
        self.write(name, text, slot)
        if "`done` runs" not in said:  # Else the worker is told that it need not.
            self.run_step("worker", "proof after", "proof", str(key), who=who, cwd=slot)
        said = self.run_step("worker", "done", "done", str(key), "Say fixed, as asked", who=who, cwd=slot)
        self.assertNotIn("Not done", said)

    def judge(self, key, who, answer="yes", *issues):
        self.rules("judge")
        said = self.run_step("judge", "brief", "judge", who=who)
        self.look("judge", who, sorted(set(re.findall(r"/[^\s|]+\.png", said))))
        if found := re.search(r"git (?:diff main\.\.\.agent-work/\d+|show [0-9a-f ]+)", said):
            self.note("judge", "open the diff", "", self.plain(found[0]))
            self.did(who, "Bash", command=found[0])
        more = ("--checked", GOOD_CHECKED) if "Check every Good line" in said else ("--checked", CHECKED) if "--checked" in said else ()
        return self.run_step("judge", "verdict", "judge", str(key), answer, *issues, *more, who=who)

    def screen(self, step):
        said = self.run_step("lead", step)
        # What the screen asks for besides the commands above, typed once or for each agent started.
        if "agent task awake THE_ID" in said:
            call = re.search(r"call the tool `schedule_task` with (\{.*?\}\})", said)[1]
            self.note("lead", "schedule the wake-up", "", call)
            self.run_step("lead", "awake", "awake", "sched-1")
        for key in re.findall(r"agent task name (\d+)", said):
            self.run_step("lead", "name", "name", key, f"Say {NAMES[int(key)]} fixed")
        for message, title in re.findall(r'(Do what this prints: [^\n`]*agent task [^\n`]*)\n\s*title[^"\n]*"([^"\n]*)"', said):
            if message not in self.started:
                self.started.add(message)
                self.note("lead", "start an agent", "", self.plain(f"{message}\n{title}"))
        if "call the tool `delete_scheduled_task`" in said:
            self.note("lead", "stop the wake-up", "", "delete_scheduled_task sched-1")
            self.run_step("lead", "awake", "awake", "off")
        # The reply to the user is retyped from the screen: one line for each result.
        for result in re.findall(r"(?:now: |^- [^:\n]+: )([^\n!]+)", said, re.M):
            self.note("lead", "reply to the user", "", f"Done and accepted: {result.strip()}.")
        if found := re.search(r"agent task told ((?:\d+ ?)+)", said):
            self.run_step("lead", "told", "told", *found[1].split())
        return said

    def hold(self):
        self.write("hold", "", self.repo.parent)

    def landed(self, key):
        """The builder brings it to main on its own; nobody reads or writes anything for that."""
        (self.repo.parent / "hold").unlink()
        self.until(lambda: self.one(key).get("state") not in ("queued", "building", "landing"))

    def pass_and_land(self, key, who):
        self.screen("screen: to judge")
        self.hold()
        self.judge(key, who)
        self.screen("screen: queued")
        self.landed(key)
        self.screen("screen: ready")

    def begin_lead(self, wish=WISHES[0], kind="fix"):
        self.rules("lead")
        self.screen("first screen")
        key = self.add(wish, kind)
        self.screen("screen: to start")
        return key

    # ---- the plays

    def accepted(self):
        key = self.begin_lead()
        self.work(key, "w1", "a.txt")
        self.pass_and_land(key, "j1")
        self.screen("screen: idle")

    def fails_once(self):
        key = self.begin_lead()
        self.work(key, "w1", "a.txt", "fixed, or so\n")
        self.screen("screen: to judge")
        self.judge(key, "j1", "no", "good 1: a.txt says more than the one word asked for")
        self.screen("screen: sent back")
        self.work(key, "w2", "a.txt")
        self.pass_and_land(key, "j2")

    def stuck(self):
        key = self.begin_lead()
        self.start(key, "w1")
        # It takes a worker that tried for a while.
        self.book(lambda book: book["tasks"][0]["tries"][-1].update(at=book["tasks"][0]["tries"][-1]["at"] - 1200))
        self.run_step("worker", "stuck","stuck", str(key), "The word is made somewhere else, and I did not find where", who="w1", cwd=self.slot(key))
        self.screen("screen: stuck")
        self.work(key, "w2", "a.txt")
        self.pass_and_land(key, "j1")

    def ask(self):
        key = self.begin_lead()
        self.start(key, "w1")
        self.run_step("worker", "ask", "ask", str(key), "Should it say fixed in small letters or with a capital?", who="w1", cwd=self.slot(key))
        self.screen("screen: a question")
        self.run_step("lead", "tell", "tell", str(key), "In small letters")
        self.screen("screen: to start")
        self.work(key, "w2", "a.txt")
        self.pass_and_land(key, "j1")

    def tell(self):
        key = self.begin_lead()
        self.work(key, "w1", "a.txt")
        self.pass_and_land(key, "j1")
        self.run_step("lead", "tell", "tell", str(key), "still wrong: it should end with a full stop")
        self.screen("screen: to start")
        self.work(key, "w2", "a.txt", "fixed.\n")
        self.pass_and_land(key, "j2")

    def plan(self):
        plan = self.begin_lead("Make all three files say fixed", "plan")
        self.start(plan, "p1")
        slot = self.slot(plan)
        keys = [self.add(wish, who="p1", role="worker", cwd=slot) for wish in WISHES]
        self.run_step("worker", "done", "done", str(plan), "Three tasks, one for each file", who="p1", cwd=slot)
        self.screen("screen: to judge")
        self.judge(plan, "pj")
        self.screen("screen: to start")
        for number, (key, name) in enumerate(zip(keys, ("a.txt", "b.txt", "c.txt"))):
            self.work(key, f"w{number}", name)
            self.pass_and_land(key, f"j{number}")
        self.screen("screen: idle")

    def outline(self):
        proof = self.repo.parent / "proof.py"
        proof.write_text(PROOF)
        self.rules("lead")
        self.screen("first screen")
        key = self.add("A knight", "art", "lead", "lead", None, "--like", "front.png")
        self.screen("screen: to start")
        for round_, (text, who, judges) in enumerate((("tool\n", "w1", ("t1",)), ("outline\n", "w2", ("a1", "b1")))):
            said = self.start(key, who)
            self.look("worker", who, self.one(key)["reference"])
            slot = self.slot(key)
            self.write("a.txt", text, slot)
            command = f"python3 {proof} good {' '.join(self.one(key)['reference'])}"
            said = self.run_step("worker", "proof", "proof", str(key), command, who=who, cwd=slot)
            self.look("worker", who, [path if path.startswith("/") else str(slot / path) for path in re.search(r"Open: (.+)", said)[1].split()])
            self.run_step("worker", "done", "done", str(key), "Draw it", who=who, cwd=slot)
            for judge in judges:
                self.screen("screen: to judge")
                self.rules("judge")
                said = self.run_step("judge", "brief", "judge", who=judge)
                self.look("judge", judge, sorted(set(re.findall(r"/[^\s|]+\.png", said))))
                self.run_step("judge", "verdict", "judge", str(key), "yes", "--checked", f"1: {SAID}; {GOOD_CHECKED}", "--worst", "Nothing that anyone would mind here", who=judge)
            self.screen("screen: stage passed")

    def wrap(self):
        origin = self.repo.parent / "origin.git"
        self.git("init", "-q", "--bare", "-b", "main", str(origin))
        check = self.repo / "check.sh"
        check.write_text(check.read_text().replace("grep -Hn bug", "grep -Hn 'bu[g]'"))
        self.git("commit", "-qam", "check")
        self.git("remote", "add", "origin", str(origin))
        self.git("push", "-q", "-u", "origin", "main")
        self.rules("lead")
        self.run_step("lead", "begin", "wrap-up", "wrap up", "--mine", "yes")
        self.note("lead", "the skill", (ROOT / "skills/wrap-up/SKILL.md").read_text(), "")
        for step in ("save", "clean", "proof"):
            self.run_step("lead", step, "wrap-up", step, code=None)

    # ---- what every agent meets besides `agent task`

    def guard(self, command):
        given = {"tool_name": "Bash", "tool_input": {"command": command}, "session_id": "w9", "cwd": str(self.repo), "permission_mode": "bypassPermissions"}
        run = subprocess.run([AGENT, "harness", "guard"], input=json.dumps(given), env={**self.env, "T3CODE_THREAD_ID": "w9"}, cwd=self.repo, capture_output=True, text=True, timeout=30)
        self.note("any", f"guard: {command}", self.plain(run.stdout + run.stderr), command)

    def tool(self, *args):
        run = subprocess.run([AGENT, *args], env=self.env, cwd=self.repo, capture_output=True, text=True, timeout=60)
        self.note("any", " ".join(args[:3]), self.plain(run.stdout + run.stderr), shlex.join(["agent", *args]))

    def tools(self):
        for command in ("cat a.txt", "grep one a.txt", "sleep 60", "git push --force", "agent task done 1 x"):
            self.guard(command)
        self.tool("files")
        self.tool("find", "one")
        self.tool("outline", "check.sh")
        self.tool("read", "a.txt:1-1")
        self.tool("harness", "check", ".")
        self.tool("usage")
        self.tool("task", "help")
        self.tool("task", "as")
        self.tool("task", "show")
        # What an agent is told when it leaves out what a command asks for.
        for args in (("add", "Say it"), ("judge", "1", "yes"), ("stuck", "1"), ("done", "1")):
            self.tool("task", *args)
        for file in sorted([*ROOT.glob("skills/*/SKILL.md"), *ROOT.glob("workflows/*.md"), ROOT / "AGENTS.md"]):
            name = file.relative_to(ROOT).as_posix()
            self.note("any", name, file.read_text(), "")

    # ----

    def numbers(self, scenario):
        read, written = Counter(), Counter()
        for role, step, one, other in self.steps:
            read[role, step] += one
            written[role, step] += other
        return {f"{scenario} | {role} | {step}": [read[role, step], written[role, step]] for role, step in read}

    def measure(self, scenario, play):
        play()
        found = self.numbers(scenario)
        for role in ("lead", "worker", "judge", "any"):
            sums = [sum(row[at] for key, row in found.items() if f"| {role} |" in key) for at in (0, 1)]
            if any(f"| {role} |" in key for key in found):
                print(f"{scenario:11} {role:6} reads {sums[0]:6}  writes {sums[1]:5}", file=sys.stderr)
        expected = json.loads(NUMBERS.read_text()) if NUMBERS.is_file() else {}
        if FREEZE:
            kept = {key: row for key, row in expected.items() if key.split(" | ")[0] != scenario}
            rows = sorted({**kept, **found}.items())
            NUMBERS.write_text("{\n" + ",\n".join(f"  {json.dumps(key)}: {row}" for key, row in rows) + "\n}\n")
            return
        grew = [f"{key}: {expected.get(key, [0, 0])} -> {row}" for key, row in found.items()
                if any(now > then for now, then in zip(row, expected.get(key, [0, 0])))]
        self.assertEqual(grew, [], "more to read or write than before")

    def test_what_every_agent_meets(self):
        self.measure("tools", self.tools)

    def test_one_task_is_accepted(self):
        self.measure("accepted", self.accepted)

    def test_one_task_fails_once(self):
        self.measure("fails once", self.fails_once)

    def test_a_worker_is_stuck(self):
        self.measure("stuck", self.stuck)

    def test_a_worker_asks(self):
        self.measure("ask", self.ask)

    def test_the_user_says_still_wrong(self):
        self.measure("tell", self.tell)

    def test_a_plan_of_three(self):
        self.measure("plan", self.plan)

    def test_an_outline_comes_first(self):
        self.measure("outline", self.outline)

    def test_a_wrap_up(self):
        self.measure("wrap", self.wrap)


def totals():
    """Characters per role over all plays, as frozen."""
    sums = Counter()
    for key, (read, written) in json.loads(NUMBERS.read_text()).items():
        role = key.split(" | ")[1]
        sums[role, "reads"] += read
        sums[role, "writes"] += written
    for role in ("lead", "worker", "judge", "any"):
        print(f"{role:6} reads {sums[role, 'reads']:7}  writes {sums[role, 'writes']:6}")


if __name__ == "__main__":
    if "--totals" in sys.argv:
        sys.exit(totals())
    unittest.main(argv=[word for word in sys.argv if word not in ("--show", "--freeze")])
