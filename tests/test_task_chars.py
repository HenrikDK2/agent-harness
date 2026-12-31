"""What each role reads and has to write, in characters. A number that grows fails.

`tests/test_task_chars.py --show` prints every command with what it said, `--numbers` the table to paste below."""

from collections import Counter
import json
import os
import re
import shlex
import subprocess
import sys
import unittest

from task_case import AGENT, ROOT, TaskCase

SHOW = "--show" in sys.argv
NUMBERS = "--numbers" in sys.argv
BRIEF = """Goal: the file says fixed, which is what the people who open it are looking for there
Parts: only that one file and its one line; the other files of the project stay as they are
Now: the file says one, and a look at it shows that nothing was tried before; see a.txt and b.txt
Good: it says fixed, that word and no other, and nothing else in the project has changed
Keep: the check still passes and the other files stay as they are, byte for byte"""
NAMES = ("", "first", "second", "third", "fourth")
CHECKED = "I ran the proof and read the change of a.txt"
WISHES = ("Make a say fixed", "Make b say fixed", "Make c say fixed")
# Filled by `--numbers`: (scenario, role, step) -> (read, written)
EXPECTED = {
    "accepted | judge | AGENTS.md": [999, 0],
    "accepted | judge | brief": [2310, 16],
    "accepted | judge | verdict": [30, 79],
    "accepted | lead | AGENTS.md": [999, 0],
    "accepted | lead | add": [1080, 42],
    "accepted | lead | awake": [54, 44],
    "accepted | lead | brief": [35, 466],
    "accepted | lead | first screen": [2901, 10],
    "accepted | lead | name": [27, 35],
    "accepted | lead | reply to the user": [0, 39],
    "accepted | lead | schedule the wake-up": [0, 146],
    "accepted | lead | screen: idle": [2795, 10],
    "accepted | lead | screen: queued": [1301, 10],
    "accepted | lead | screen: ready": [3425, 10],
    "accepted | lead | screen: to judge": [1467, 10],
    "accepted | lead | screen: to start": [2314, 10],
    "accepted | lead | start an agent": [0, 152],
    "accepted | lead | stop the wake-up": [0, 29],
    "accepted | lead | told": [27, 17],
    "accepted | worker | AGENTS.md": [999, 0],
    "accepted | worker | done": [129, 39],
    "accepted | worker | proof after": [61, 18],
    "accepted | worker | proof before": [57, 37],
    "accepted | worker | start": [2643, 18],
    "fails once | judge | AGENTS.md": [1998, 0],
    "fails once | judge | brief": [5077, 32],
    "fails once | judge | verdict": [59, 212],
    "fails once | lead | AGENTS.md": [999, 0],
    "fails once | lead | add": [1080, 42],
    "fails once | lead | awake": [54, 44],
    "fails once | lead | brief": [35, 466],
    "fails once | lead | first screen": [2901, 10],
    "fails once | lead | name": [27, 35],
    "fails once | lead | reply to the user": [0, 39],
    "fails once | lead | schedule the wake-up": [0, 146],
    "fails once | lead | screen: queued": [1301, 10],
    "fails once | lead | screen: ready": [3425, 10],
    "fails once | lead | screen: sent back": [2482, 10],
    "fails once | lead | screen: to judge": [2934, 20],
    "fails once | lead | screen: to start": [2314, 10],
    "fails once | lead | start an agent": [0, 226],
    "fails once | lead | stop the wake-up": [0, 29],
    "fails once | lead | told": [27, 17],
    "fails once | worker | AGENTS.md": [1998, 0],
    "fails once | worker | done": [258, 78],
    "fails once | worker | proof after": [129, 36],
    "fails once | worker | proof before": [162, 74],
    "fails once | worker | start": [5742, 36],
    "plan | judge | AGENTS.md": [3996, 0],
    "plan | judge | brief": [10025, 64],
    "plan | judge | verdict": [120, 316],
    "plan | lead | AGENTS.md": [999, 0],
    "plan | lead | add": [831, 57],
    "plan | lead | awake": [54, 44],
    "plan | lead | brief": [35, 466],
    "plan | lead | first screen": [2901, 10],
    "plan | lead | name": [108, 142],
    "plan | lead | reply to the user": [0, 734],
    "plan | lead | schedule the wake-up": [0, 146],
    "plan | lead | screen: idle": [2795, 10],
    "plan | lead | screen: queued": [6287, 30],
    "plan | lead | screen: ready": [9651, 30],
    "plan | lead | screen: to judge": [8622, 40],
    "plan | lead | screen: to start": [4796, 20],
    "plan | lead | start an agent": [0, 611],
    "plan | lead | stop the wake-up": [0, 29],
    "plan | lead | told": [27, 23],
    "plan | worker | AGENTS.md": [3996, 0],
    "plan | worker | add": [3240, 126],
    "plan | worker | brief": [105, 1398],
    "plan | worker | done": [459, 167],
    "plan | worker | proof after": [183, 54],
    "plan | worker | proof before": [171, 111],
    "plan | worker | start": [12819, 72],
    "tools | any | AGENTS.md": [999, 0],
    "tools | any | files": [27, 11],
    "tools | any | find one": [102, 14],
    "tools | any | guard: agent task done 1 x": [0, 19],
    "tools | any | guard: cat a.txt": [82, 9],
    "tools | any | guard: git push --force": [94, 16],
    "tools | any | guard: grep one a.txt": [56, 14],
    "tools | any | guard: sleep 60": [0, 8],
    "tools | any | harness check .": [18, 21],
    "tools | any | outline check.sh": [48, 22],
    "tools | any | read a.txt:1-1": [15, 20],
    "tools | any | skills/goal-prompt/SKILL.md": [1988, 0],
    "tools | any | skills/grill-me/SKILL.md": [4764, 0],
    "tools | any | skills/handoff/SKILL.md": [2364, 0],
    "tools | any | skills/wrap-up/SKILL.md": [3385, 0],
    "tools | any | task add Say it": [1612, 23],
    "tools | any | task as": [1574, 13],
    "tools | any | task done 1": [55, 17],
    "tools | any | task help": [1234, 15],
    "tools | any | task judge 1": [55, 22],
    "tools | any | task show": [68, 15],
    "tools | any | task stuck 1": [164, 18],
    "tools | any | usage": [35, 11],
    "tools | any | workflows/answer.md": [896, 0],
    "tools | any | workflows/art.md": [5548, 0],
    "tools | any | workflows/feature.md": [867, 0],
    "tools | any | workflows/fix.md": [564, 0],
    "tools | any | workflows/plan.md": [1359, 0],
    "tools | any | workflows/rework.md": [645, 0],
    "tools | any | workflows/screen.md": [1308, 0],
    "tools | any | workflows/small.md": [354, 0],
    "tools | any | workflows/speed.md": [2361, 0],
    "tools | any | workflows/text.md": [512, 0],
}


class Characters(TaskCase):
    def setUp(self):
        super().setUp()
        for name in [key for key in self.env if key.startswith(("T3CODE_", "CODEX_", "CLAUDE"))]:
            del self.env[name]
        self.write("c.txt", "one\n")
        # While the file `hold` is there the check does not end, so the manager always finds the work not yet on main.
        self.write("check.sh", 'while [ -e "$HOME/hold" ]; do sleep 0.02; done\n' + (self.repo / "check.sh").read_text())
        self.git("add", "c.txt", "check.sh")
        self.git("commit", "-qm", "third")
        self.steps = []
        self.started = set()

    def plain(self, said):
        """The same text whatever the folder, the time or the commit is called."""
        said = said.replace(str(ROOT), "/harness").replace(str(self.repo.parent), "/p")
        said = re.sub(r"\b[0-9a-f]{7,40}\b", "c0ffee0", said)
        said = re.sub(r"\b\d+(\.\d+)? ?(ms|s|min|h)\b", "1 s", said)
        return re.sub(r"\b\d\d:\d\d(:\d\d)?\b", "12:00", said)

    def note(self, role, step, read, written):
        self.steps.append((role, step, len(read), len(written)))
        if SHOW:
            print(f"\n===== {role} | {step} | reads {len(read)} writes {len(written)}\n$ {written}\n{read}")

    def rules(self, role):
        self.note(role, "AGENTS.md", (ROOT / "AGENTS.md").read_text(), "")

    def run_step(self, role, step, *args, who=None, cwd=None, code=0):
        said = self.call([AGENT, "task", *args], cwd, who, code)
        self.note(role, step, self.plain(said), self.plain(shlex.join(["agent", "task", *args])))
        if args[:1] == ("judge",) and len(args) > 1:
            self.started = {one for one in self.started if not one.endswith("task judge")}
        return said

    def slot(self, key):
        return self.env_cache() / str(self.one(key)["slot"])

    # ---- the steps of a task

    def add(self, wish, kind="fix", who="lead", role="lead", cwd=None):
        said = self.run_step(role, "add", "add", wish, "--as", kind, who=who, cwd=cwd)
        key = re.search(r"Added task (\d+)", said)[1]
        self.run_step(role, "brief", "brief", key, BRIEF, who=who, cwd=cwd)
        return int(key)

    def work(self, key, who, name, text="fixed\n", again=False):
        self.rules("worker")
        self.run_step("worker", "start", "start", str(key), who=who)
        slot = self.slot(key)
        self.run_step("worker", "proof before", "proof", str(key), f"grep fixed {name}", who=who, cwd=slot)
        self.write(name, text, slot)
        self.run_step("worker", "proof after", "proof", str(key), who=who, cwd=slot)
        said = self.run_step("worker", "done", "done", str(key), "Say fixed, as asked", who=who, cwd=slot)
        self.assertNotIn("Not done", said)

    def judge(self, key, who, answer="yes", *issues):
        self.rules("judge")
        self.run_step("judge", "brief", "judge", who=who)
        self.run_step("judge", "verdict", "judge", str(key), answer, *issues, "--checked", CHECKED, who=who)

    def screen(self, step):
        said = self.run_step("lead", step, who="lead")
        # What the screen asks for besides the commands above, typed once or for each agent started.
        if "agent task awake THE_ID" in said:
            call = re.search(r"call the tool `schedule_task` with (\{.*?\}\})", said)[1]
            self.note("lead", "schedule the wake-up", "", call)
            self.run_step("lead", "awake", "awake", "sched-1", who="lead")
        for key in re.findall(r"agent task name (\d+)", said):
            self.run_step("lead", "name", "name", key, f"Say {NAMES[int(key)]} fixed", who="lead")
        for message, title in re.findall(r'(Do what this prints: [^\n`]*agent task [^\n`]*)\n\s*title[^"\n]*"([^"\n]*)"', said):
            if message not in self.started:
                self.started.add(message)
                self.note("lead", "start an agent", "", self.plain(f"{message}\n{title}"))
        if "call the tool `delete_scheduled_task`" in said:
            self.note("lead", "stop the wake-up", "", "delete_scheduled_task sched-1")
            self.run_step("lead", "awake", "awake", "off", who="lead")
        if "Ready, the judge accepted it" in said or "Accepted by the judge" in said:
            # The reply to the user is retyped from the screen: one line for each result.
            for result in re.findall(r"now: (.+)", said):
                self.note("lead", "reply to the user", "", f"Done and accepted: {result}.")
        return said

    def hold(self):
        self.write("hold", "", self.repo.parent)

    def landed(self, key):
        """The builder brings it to main on its own; nobody reads or writes anything for that."""
        (self.repo.parent / "hold").unlink()
        self.until(lambda: self.one(key).get("state") not in ("queued", "building", "landing"))

    # ---- the three

    def accepted(self):
        self.rules("lead")
        self.screen("first screen")
        key = self.add(WISHES[0])
        self.screen("screen: to start")
        self.work(key, "w1", "a.txt")
        self.screen("screen: to judge")
        self.hold()
        self.judge(key, "j1")
        self.screen("screen: queued")
        self.landed(key)
        self.screen("screen: ready")
        self.run_step("lead", "told", "told", str(key), who="lead")
        self.screen("screen: idle")

    def fails_once(self):
        self.rules("lead")
        self.screen("first screen")
        key = self.add(WISHES[0])
        self.screen("screen: to start")
        self.work(key, "w1", "a.txt", "fixed, or so\n")
        self.screen("screen: to judge")
        self.judge(key, "j1", "no", "a.txt says more than the one word that was asked for")
        self.screen("screen: sent back")
        self.work(key, "w2", "a.txt")
        self.screen("screen: to judge")
        self.hold()
        self.judge(key, "j2")
        self.screen("screen: queued")
        self.landed(key)
        self.screen("screen: ready")
        self.run_step("lead", "told", "told", str(key), who="lead")

    def plan(self):
        self.rules("lead")
        self.screen("first screen")
        plan = self.add("Make all three files say fixed", "plan")
        self.screen("screen: to start")
        self.rules("worker")
        self.run_step("worker", "start", "start", str(plan), who="p1")
        slot = self.slot(plan)
        keys = [self.add(wish, who="p1", role="worker", cwd=slot) for wish in WISHES]
        self.run_step("worker", "done", "done", str(plan), "Three tasks, one for each file", who="p1", cwd=slot)
        self.screen("screen: to judge")
        self.judge(plan, "pj")
        self.screen("screen: to start")
        for number, (key, name) in enumerate(zip(keys, ("a.txt", "b.txt", "c.txt"))):
            self.work(key, f"w{number}", name)
            self.screen("screen: to judge")
            self.hold()
            self.judge(key, f"j{number}")
            self.screen("screen: queued")
            self.landed(key)
            self.screen("screen: ready")
        self.run_step("lead", "told", "told", "1", *map(str, keys), who="lead")
        self.screen("screen: idle")

    # ---- what every agent meets besides `agent task`

    def guard(self, command):
        given = {"tool_name": "Bash", "tool_input": {"command": command}, "session_id": "w9", "cwd": str(self.repo), "permission_mode": "bypassPermissions"}
        run = subprocess.run([AGENT, "harness", "guard"], input=json.dumps(given), env={**self.env, "T3CODE_THREAD_ID": "w9"}, cwd=self.repo, capture_output=True, text=True, timeout=30)
        self.note("any", f"guard: {command}", self.plain(run.stdout + run.stderr), command)

    def tool(self, *args, stdin=None):
        run = subprocess.run([AGENT, *args], env=self.env, cwd=self.repo, capture_output=True, text=True, input=stdin, timeout=60)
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

    def numbers(self, scenario):
        read, written = Counter(), Counter()
        for role, step, one, other in self.steps:
            read[role, step] += one
            written[role, step] += other
        return {f"{scenario} | {role} | {step}": [read[role, step], written[role, step]] for role, step in read}

    def measure(self, scenario, play):
        play()
        found = self.numbers(scenario)
        if NUMBERS:
            print(json.dumps(found))
            return
        for role in ("lead", "worker", "judge", "any"):
            sums = [sum(row[at] for key, row in found.items() if f"| {role} |" in key) for at in (0, 1)]
            if any(f"| {role} |" in key for key in found):
                print(f"{scenario:11} {role:6} reads {sums[0]:6}  writes {sums[1]:5}", file=sys.stderr)
        grew = [f"{key}: {EXPECTED.get(key, [0, 0])} -> {row}" for key, row in found.items()
                if any(now > then for now, then in zip(row, EXPECTED.get(key, [0, 0])))]
        self.assertEqual(grew, [], "more to read or write than before")

    def test_what_every_agent_meets(self):
        self.measure("tools", self.tools)

    def test_one_task_is_accepted(self):
        self.measure("accepted", self.accepted)

    def test_one_task_fails_once(self):
        self.measure("fails once", self.fails_once)

    def test_a_plan_of_three(self):
        self.measure("plan", self.plan)


if __name__ == "__main__":
    unittest.main(argv=[word for word in sys.argv if word not in ("--show", "--numbers")])
