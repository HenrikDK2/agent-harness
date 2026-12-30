"""The names of the workers' threads, so the user can follow along."""

import json
import os
import subprocess
import sys

from task_case import AGENT, TaskCase

# A T3 in small: the running server, and the same file as its `t3` command. It writes down all that is asked of it.
T3 = r"""
import json, os, socket, sys
home = os.path.dirname(os.path.abspath(__file__))
def log(*words):
    with open(f"{home}/log", "a") as out:
        out.write(" ".join(words) + "\n")
def threads():
    with open(f"{home}/threads.json") as file:
        return json.load(file)
def change(key, **new):
    found = threads()
    found.setdefault(key, {}).update(new)
    with open(f"{home}/threads.json", "w") as file:
        json.dump(found, file)
if sys.argv[1] != "serve":
    words = sys.argv[1:sys.argv.index("--base-dir")]
    log(*words)
    if words[:2] == ["thread", "show"]:
        print(json.dumps({"thread": threads()[words[2]]}))
    if words[:2] == ["thread", "send"]:
        if os.path.exists(f"{home}/nosend"):
            sys.exit(1)
        change(words[2], status="running", activeRunId="next", settled=False)
    if words[:2] in (["thread", "settle"], ["thread", "unsettle"]):
        change(words[2], settled=words[1] == "settle")
    if words[:3] == ["auth", "session", "issue"]:
        print(json.dumps({"sessionId": "s1", "token": "SECRETTOKEN"}))
    sys.exit()
server = socket.create_server(("127.0.0.1", 0))
with open(f"{home}/userdata/server-runtime.json", "w") as out:
    json.dump({"origin": f"http://127.0.0.1:{server.getsockname()[1]}", "pid": os.getpid(), "serverVersion": "9"}, out)
print("up", flush=True)
while True:
    connection = server.accept()[0]
    file = connection.makefile("rb")
    if not file.readline():
        continue
    while file.readline().strip():
        pass
    if os.path.exists(f"{home}/refuses"):
        with open(f"{home}/refuses") as file:
            once = file.read()
        if once:
            os.unlink(f"{home}/refuses")
        connection.sendall(b"HTTP/1.1 403 Forbidden\r\n\r\n")
    else:
        connection.sendall(b"HTTP/1.1 101 Switching Protocols\r\n\r\n")
        head = file.read(2)
        length = head[1] & 127
        length = int.from_bytes(file.read(2), "big") if length == 126 else length
        mask, body = file.read(4), file.read(length)
        sent = json.loads(bytes(byte ^ mask[at % 4] for at, byte in enumerate(body)))["payload"]
        kind, key = sent["type"], sent["threadId"]
        if kind == "thread.create":
            model = sent["modelSelection"]
            change(key, createdBy="user", title=sent["title"], settled=False, archived=False, status="idle", activeRunId=None, pendingRequestCount=0,
                   projectId=sent["projectId"], providerInstanceId=model["instanceId"], model=model["model"])
        elif kind == "message.dispatch":
            change(key, status="preparing", activeRunId="held")
            with open(f"{home}/said", "a") as out:
                out.write(sent["text"] + "\n")
        elif kind == "run.interrupt":
            change(key, status="interrupted", activeRunId=None)
        elif key.startswith("agent-harness:"):
            change(key, title=sent["title"])
        log("socket", kind, key, sent.get("title") or sent.get("runId") or sent["dispatchMode"]["type"])
        answer = json.dumps({"_tag": "Exit", "requestId": "1", "exit": {"_tag": "Success"}}).encode()
        connection.sendall(bytes([129, len(answer)]) + answer)
    connection.close()
"""


class WithT3(TaskCase):
    def setUp(self):
        super().setUp()
        self.t3 = self.repo.parent / ".t3"
        self.write(".t3/userdata/keep", "", self.repo.parent)
        self.write(".t3/bin.mjs", T3, self.repo.parent)
        thread = lambda by, name, settled=False: {"createdBy": by, "title": name, "settled": settled}
        self.write(".t3/threads.json", json.dumps({"worker": thread("agent", "old"), "own": thread("user", "old"), "done": thread("agent", "x", True)}), self.repo.parent)
        server = subprocess.Popen([sys.executable, self.t3 / "bin.mjs", "serve"], env=self.env, stdout=subprocess.PIPE, text=True)
        self.addCleanup(server.wait)
        self.addCleanup(server.stdout.close)
        self.addCleanup(server.kill)
        self.assertEqual(server.stdout.readline(), "up\n")

    def logged(self):
        return (self.t3 / "log").read_text() if (self.t3 / "log").exists() else ""


class T3Server(WithT3):
    def run_it(self, *words):
        (self.t3 / "log").unlink(missing_ok=True)
        done = subprocess.run([AGENT, "__titles", *words], env=self.env, capture_output=True, text=True)
        self.assertEqual((done.returncode, done.stdout, done.stderr), (0, "", ""))
        return (self.t3 / "log").read_text() if (self.t3 / "log").exists() else ""

    def test_only_an_agents_thread_is_named_and_settled(self):
        said = self.run_it("name", "worker", "[Fix] Door")
        self.assertIn("socket thread.metadata.update worker [Fix] Door", said)
        self.assertIn("--scope orchestration:operate --ttl 1m", said)
        self.assertIn("auth session revoke s1", said)
        self.assertNotIn("SECRETTOKEN", said)
        for key, name in (("own", "[Fix] Door"), ("worker", "old")):  # The user's, and one that has the name.
            self.assertNotIn("socket", self.run_it("name", key, name))
        said = self.run_it("settle", "worker", "own", "done")
        self.assertEqual([line for line in said.splitlines() if "settle" in line], ["thread settle worker"])

    def test_a_refusal_is_noted_until_t3_has_another_version(self):
        noted = self.repo.parent / "cache/agent-harness/t3-refused"
        self.write(".t3/refuses", "once", self.repo.parent)  # One slip is no fault.
        self.assertIn("socket thread.metadata.update worker new", self.run_it("name", "worker", "new"))
        self.assertFalse(noted.exists())
        self.write(".t3/refuses", "", self.repo.parent)
        self.assertEqual(self.run_it("name", "worker", "new").count("auth session revoke s1"), 2)
        self.assertEqual(self.run_it("name", "worker", "new"), "")
        self.assertIn("answers the harness otherwise", self.task(who="lead"))
        os.utime(noted, (0, 0))  # A day later.
        (self.t3 / "refuses").unlink()
        self.assertIn("socket", self.run_it("name", "worker", "new"))
        self.assertNotIn("answers the harness otherwise", self.task(who="lead"))
        self.write(".t3/refuses", "", self.repo.parent)
        self.run_it("name", "worker", "new")
        runtime = self.t3 / "userdata/server-runtime.json"
        runtime.write_text(runtime.read_text().replace('"9"', '"10"'))
        self.assertNotIn("answers the harness otherwise", self.task(who="lead"))




class Titles(TaskCase):
    def test_in_an_app_with_threads(self):
        self.task("add", 'The "door" stays open and lets the cold in, so the whole house freezes')
        self.task("add", "fix the window.")
        said = self.task(who="lead")
        self.assertIn('title of this call: "[Plain] The \'door\' stays open and lets the cold in, so…"', said)
        self.assertIn('title of this call: "[Plain] Fix the window"', said)
        self.assertIn("Where the call takes a title", said)

        self.task("start", "1", who="w1")
        slot = self.env_cache() / str(self.one(1)["slot"])
        self.write("a.txt", "fixed\n", slot)
        self.task("done", "1", "Fix it", cwd=slot, who="w1")
        self.assertIn('title of a new one: "[Judge] The \'door\' stays open and lets the cold in, so…"', self.task(who="lead"))

    def test_without_such_threads_nothing_is_said(self):
        self.task("add", "Fix the door")
        said = self.task()
        self.assertIn("agent task start 1", said)
        self.assertNotIn("title", said)
