"""`agent task wrap-up`: all goes to a bare folder as origin, is proven there, and only then removed."""

import base64
import fcntl
import functools
import http.server
import json
import pathlib
import shutil
import threading
import unittest

from task_case import TaskCase

YES = ("--yes", "yes, as listed")


class WrapCase(TaskCase):
    def setUp(self):
        super().setUp()
        self.origin = self.repo.parent / "origin.git"
        self.git("init", "-q", "--bare", "-b", "main", str(self.origin))
        # A proof checks every file, the check itself too.
        check = self.repo / "check.sh"
        check.write_text(check.read_text().replace("grep -Hn bug", "grep -Hn 'bu[g]'"))
        self.git("commit", "-qam", "check")
        self.git("remote", "add", "origin", str(self.origin))
        self.git("push", "-q", "-u", "origin", "main")

    def wrap(self, *words, **how):
        return self.task("wrap-up", *words, **how)

    def heads(self, folder=None):
        said = self.git("for-each-ref", "--format=%(refname:short) %(objectname)", "refs/heads", cwd=folder or self.origin)
        return dict(line.rsplit(" ", 1) for line in said.splitlines())

    def saved(self, start):
        return next(name for name in self.heads() if name.startswith(start))

    def shown(self, ref, name):
        return self.git("show", f"{ref}:{name}", cwd=self.origin)

    def picture(self):
        file = self.repo.parent / "like.png"
        file.write_bytes(base64.b64decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M/wHwAEBQIAX8jx0gAAAABJRU5ErkJggg=="))
        return str(file)

    def half_done(self, key=1, text="half a door\n", file="door.txt"):
        slot = self.begin(key, "w1")
        self.write(file, text, slot)
        self.task("stuck", str(key), "needs paint", cwd=slot, who="w1")

    def everything(self):
        """All that a second run must leave as it is."""
        local = self.git("for-each-ref", "--format=%(refname) %(objectname)")
        stashes = self.git("stash", "list", "--format=%H")
        return self.heads(), local, stashes, self.git("status", "--porcelain", "-uall"), [t["state"] for t in self.book()["tasks"]]


class WrapTests(WrapCase):
    def filled(self):
        self.write(".gitignore", "*.local\n.env\n")
        self.git("add", ".gitignore")
        self.git("commit", "-qm", "ignore")
        self.task("add", "Paint the door", "--like", self.picture(), "--apart")
        self.half_done()
        self.git("branch", "side")
        self.git("tag", "v1")
        self.git("worktree", "add", "-q", "-b", "feature", str(self.repo.parent / "its tree"))
        self.write("new file.txt", "not added\n", self.repo.parent / "its tree")
        self.write("in tree.local", "ignored\n", self.repo.parent / "its tree")
        for number in range(51):
            self.git("update-ref", f"refs/app/{number}", "HEAD")
        self.git("update-ref", "refs/kept/one", "HEAD")
        self.git("checkout", "-q", "side")
        self.write("side work.txt", "mine\n")
        self.git("add", ".")
        self.git("commit", "-qm", "side")
        self.git("checkout", "-q", "main")
        self.write("a.txt", "stashed\n")
        self.git("stash")
        self.write("a draft.txt", "not committed\n")
        self.write("notes.local", "remember\n")
        self.write(".env", "PASSWORD=1\n")
        self.write("key.pem", "not to be pushed\n")

    def test_all_is_saved_asked_once_removed_and_picked_up_in_a_new_clone(self):
        self.filled()
        self.assertIn("only when the user asks", self.wrap("save", code=1))
        self.assertIn("the user's", self.wrap("wrap it all up"))
        self.assertIn("first all of it goes to origin", self.wrap("clean", code=1))
        said = self.wrap("save")
        self.assertIn("key.pem: looks like a secret", said)
        task, side, mine, stash = (self.saved(name) for name in ("unfinished/1-", "unfinished/x-side", "unfinished/x-main-checkout", "unfinished/x-stash-"))
        self.assertEqual(self.shown(task, "door.txt"), "half a door\n")
        self.assertEqual(self.shown(side, "side work.txt"), "mine\n")
        self.assertEqual(self.shown(mine, "a draft.txt"), "not committed\n")
        self.assertEqual(self.shown(stash, "a.txt"), "stashed\n")
        self.assertEqual(self.shown(self.saved("unfinished/x-feature"), "new file.txt"), "not added\n")
        self.assertNotIn("key.pem", self.git("ls-tree", "-r", "--name-only", mine, cwd=self.origin))
        self.assertNotIn("unfinished/x-app", " ".join(self.heads()))
        self.assertIn("Paint the door", self.shown("unfinished/list", "tasks.json"))
        self.assertIn("needs paint", self.shown("unfinished/list", "tasks.json"))
        self.assertEqual(self.git("rev-list", "--count", f"main..{task}", cwd=self.origin).strip(), "1")  # One commit.

        said = self.wrap("clean")
        # The harness's own went by itself. All else is in one question, and stays until it is answered.
        self.assertNotIn("agent-work/1", self.git("branch"))
        self.assertIn("side", self.git("branch"))
        for listed in ("[users]", "side", "stash ", "its tree", "in tree.local", "[refs]", "refs/app (51 refs)", "[ignored]", "notes.local", ".env", "[unsaved]", "key.pem", "Ask the user this, once"):
            self.assertIn(listed, said)
        self.assertIn("NOT ready", self.wrap("proof"))
        self.assertIn("Not in the list: main", self.wrap("clean", *YES, "main", code=1))
        self.git("branch", "later", "side")  # Made after the list: the yes is not for it.
        said = self.wrap("clean", *YES)
        self.assertNotIn("side", self.git("branch"))
        self.assertIn("later", self.git("branch"))
        self.assertEqual(self.git("stash", "list"), "")
        self.assertFalse((self.repo.parent / "its tree").exists())
        self.assertIn("refs/app/1", self.git("for-each-ref"))  # Asked about, never removed.
        self.assertIn("later", said)
        self.wrap("clean", *YES)

        said = self.wrap("proof")
        self.assertIn("READY.", said)
        self.assertIn("is picked up", said)
        self.assertIn("Not saved, as the user agreed", said)
        self.assertTrue(self.repo.is_dir())
        self.assertNotIn("Wrapping up", self.task())

        again = self.repo.parent / "again"
        self.git("clone", "-q", str(self.origin), str(again))
        said = self.task(cwd=again)
        self.assertIn("Took over the list saved on origin: 1 tasks open", said)
        self.assertIn("agent task start 1", said)
        self.task("start", "1", "--why", "go on", cwd=again, who="w2")
        slot = next((self.repo.parent / "cache/agent-harness").glob("again-*/1"))
        self.assertEqual((slot / "door.txt").read_text(), "half a door\n")

        self.write("door.txt", "a whole door\n", slot)
        self.task("done", "1", "Painted it", cwd=slot, who="w2")
        self.task(cwd=again)
        self.assertIn(task, self.heads())  # Done, but not in origin's main yet.
        book = again / ".git/agent/tasks.json"
        book.write_text(book.read_text().replace('"judging"', '"accepted"'))  # The judge's yes is not what this tries.
        self.git("push", "-q", "origin", "main", cwd=again)
        self.task(cwd=again)
        self.until(lambda: task not in self.heads())
        self.assertIn(side, self.heads())  # Work without a task stays, and with it the list.
        self.assertIn("unfinished/list", self.heads())

    def test_stopped_after_each_step_and_called_again_it_loses_and_changes_nothing(self):
        self.filled()
        self.wrap("wrap it all up")
        for step in (("save",), ("clean",), ("clean", *YES)):
            self.wrap(*step)
            before = self.everything()
            self.wrap(*step)
            self.wrap("go on")
            self.assertEqual(self.everything()[:4], before[:4], step)
        self.assertIn("READY.", self.wrap("proof"))
        self.wrap("wrap it all up")
        self.wrap("save")
        self.wrap("clean")  # A new wrap-up asks again.
        self.wrap("clean", *YES)
        self.assertIn("READY.", self.wrap("proof"))
        self.assertEqual(self.everything()[:4], before[:4])

    def test_a_push_that_fails_half_way_is_said_and_nothing_is_removed_until_all_is_there(self):
        self.filled()
        self.wrap("wrap it all up")
        hook = self.origin / "hooks/pre-receive"
        self.write("hooks/pre-receive", '#!/bin/sh\nwhile read -r old new ref; do case $ref in *x-side) exit 1;; esac; done\n', self.origin)
        hook.chmod(0o755)
        said = self.wrap("save", code=1)
        self.assertIn("FAILED", said)
        self.assertIn("x-side", said)
        self.assertIn("first all of it goes", self.wrap("clean", code=1))
        hook.unlink()
        self.wrap("save")
        self.assertIn("unfinished/x-side", self.heads())

    def test_a_branch_that_is_there_gets_a_commit_on_top_and_nothing_is_forced(self):
        self.task("add", "Paint the door")
        self.half_done()
        self.git("config", "receive.denyNonFastForwards", "true", cwd=self.origin)
        self.wrap("wrap it all up")
        self.wrap("save")
        name = self.saved("unfinished/1-")
        first = self.heads()[name]
        self.wrap("save")
        self.assertEqual(self.heads()[name], first)  # Unchanged: nothing pushed.
        self.task("resume")
        self.half_done(text="most of a door\n")
        self.wrap("wrap up again")
        self.wrap("save")
        self.assertEqual(self.git("rev-parse", f"{name}~1", cwd=self.origin).strip(), first)
        self.assertEqual(self.shown(name, "door.txt"), "most of a door\n")

    def test_the_hook_by_which_git_lfs_uploads_runs_and_no_other_does(self):
        self.task("add", "Paint the door")
        self.half_done()
        hook = self.repo / ".git/hooks/pre-push"
        ran = self.repo.parent / "ran"
        for says, runs in (("tests of my own", False), ("git lfs pre-push", True)):
            self.write(".git/hooks/pre-push", f"#!/bin/sh\n# {says}\necho ran >> '{ran}'\n", self.repo)
            hook.chmod(0o755)
            ran.unlink(missing_ok=True)
            self.wrap("wrap it all up") if not runs else self.task("resume")
            if runs:
                self.half_done(text="most of a door\n")
                self.wrap("wrap up again")
            self.wrap("save")
            self.assertEqual(ran.exists(), runs, says)

    def test_only_fixes_begin_and_workers_cannot_wrap_up(self):
        self.task("add", "Paint the door")
        self.wrap("wrap it all up")
        self.assertNotIn("agent task start 1", self.task())
        self.assertIn("wrapping up", self.task("start", "1", who="w1", code=1))
        self.task("add", "Fix the hinge", "--as", "fix")
        self.assertIn("agent task start 2", self.task())
        slot = self.begin(2, "w2")
        self.assertIn("Only the lead", self.wrap("save", cwd=slot, who="w2", code=1))
        self.assertIn("work is still going on", self.wrap("save", code=1))
        self.task("resume")
        self.assertIn("agent task start 1", self.task())

    def test_one_at_a_time_and_an_origin_that_moved_on_is_not_overwritten(self):
        self.write("b.txt", "two\n")
        self.git("commit", "-qam", "mine")
        other = self.repo.parent / "elsewhere"
        self.git("clone", "-q", str(self.origin), str(other))
        self.write("c.txt", "theirs\n", other)
        self.git("add", ".", cwd=other)
        self.git("commit", "-qm", "theirs", cwd=other)
        self.git("push", "-q", "origin", "main", cwd=other)
        self.wrap("wrap it all up")
        there = self.heads()
        self.assertIn("has moved on", self.wrap("save", code=1))
        self.assertEqual(self.heads(), there)
        with open(self.repo / ".git/agent/wrapup.lock", "w") as held:
            fcntl.flock(held, fcntl.LOCK_EX)
            self.assertIn("Another wrap-up", self.wrap("save", code=1))

    def test_what_cannot_go_up_is_named_with_its_size_and_the_folder_may_not_be_deleted(self):
        with open(self.repo / "huge.bin", "wb") as huge:
            huge.truncate(101_000_000)
        module = self.repo.parent / "module"
        self.git("init", "-q", "-b", "main", str(module))
        self.write("m.txt", "one\n", module)
        self.git("add", ".", cwd=module)
        self.git("commit", "-qm", "one", cwd=module)
        self.git("-c", "protocol.file.allow=always", "submodule", "add", "-q", str(module), "part")
        self.git("commit", "-qm", "part")
        self.write("part/m.txt", "changed\n")
        self.git("commit", "-qam", "inside", cwd=self.repo / "part")
        self.wrap("wrap it all up")
        self.assertIn("part: a repository of its own", self.wrap("save", code=1))
        self.assertIn("first all of it goes", self.wrap("clean", code=1))
        self.git("push", "-q", "origin", "HEAD:refs/heads/theirs", cwd=self.repo / "part")
        said = self.wrap("save")
        self.assertIn("huge.bin: over 100 MB, which the hosts refuse (101.0 MB)", said)
        self.assertIn("huge.bin", self.wrap("clean"))
        said = self.wrap("proof")
        self.assertIn("NOT ready", said)
        self.assertNotIn("can delete", said)

    def test_a_secret_in_a_commit_of_main_is_not_pushed(self):
        self.write("id.txt", "-----BEGIN OPENSSH PRIVATE KEY-----\nxx\n")
        self.git("add", ".")
        self.git("commit", "-qm", "oops")
        self.git("rm", "-q", "id.txt")
        self.git("commit", "-qm", "gone")
        self.wrap("wrap it all up")
        there = self.heads()
        self.assertIn("id.txt: in a commit of main", self.wrap("save", code=1))
        self.assertEqual(self.heads(), there)


class OriginTests(WrapCase):
    def test_an_origin_that_nothing_can_place_is_asked_about_once(self):
        away = "ssh://git@127.0.0.1:1/o/r"
        self.git("remote", "set-url", "origin", away)
        self.git("config", f"url.{self.origin}.insteadOf", away)
        self.task("add", "Match it", "--like", self.picture(), "--apart")
        said = self.wrap("wrap it all up")
        self.assertIn("counts as public", said)
        self.assertIn("Ask the user once", said)
        self.assertIn("Ask the user once", self.wrap("save", code=1))
        self.wrap("go on", "--theirs", "it is a friend's")
        self.assertIn("is not the user's", self.wrap("save", code=1))
        self.assertEqual(list(self.heads()), ["main"])
        self.wrap("go on", "--mine", "it is mine")
        self.assertNotIn("Ask the user once", self.wrap("go on"))
        # Others may see it: the picture waits for a yes.
        said = self.wrap("save")
        self.assertIn("others can see this origin", said)
        self.assertEqual(list(self.heads()), ["main"])
        self.assertIn("[upload]", self.wrap("clean"))
        self.wrap("clean", *YES)
        self.wrap("save")
        self.assertIn("home/pictures", self.git("ls-tree", "-r", "--name-only", "unfinished/list", cwd=self.origin))

    def served(self, secret):
        """The origin over the web, which only with a password shows itself when `secret`."""
        self.git("update-server-info", cwd=self.origin)

        class Web(http.server.SimpleHTTPRequestHandler):
            def log_message(self, *args):
                pass

            def do_GET(self):
                if secret and not self.headers.get("Authorization"):
                    self.send_response(401)
                    self.send_header("WWW-Authenticate", 'Basic realm="x"')
                    self.end_headers()
                else:
                    super().do_GET()

        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Web, directory=str(self.origin)))
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        self.git("remote", "set-url", "origin", f"http://127.0.0.1:{server.server_port}/")
        self.git("config", "credential.helper", "!f() { echo username=u; echo password=p; }; f")
        return server

    def test_private_only_when_nobody_reads_it_without_signing_in(self):
        server = self.served(secret=True)
        self.assertIn("(private)", self.wrap("wrap it all up"))
        server.shutdown()
        server.server_close()
        self.assertIn("counts as public", self.wrap("go on"))  # A fault of the network proves nothing.
        self.served(secret=False)
        self.assertIn("counts as public", self.wrap("go on"))


class WrapLossTests(WrapCase):
    """What could go unsaid with a folder, a branch or a picture."""

    def ignoring(self):
        self.write(".gitignore", "out/\nbuilt/\n")
        self.git("add", ".gitignore")
        self.git("commit", "-qm", "ignore")

    def test_what_a_copy_has_ignored_is_named_once_and_asked_before_it_goes(self):
        self.ignoring()
        slots = []
        for key, wish in ((1, "Paint the door"), (2, "Mend the roof")):
            self.task("add", wish)
            slot = self.begin(key, f"w{key}")
            self.write(f"part {key}.txt", "half\n", slot)
            self.write("out/result.txt", "measured\n", slot)
            self.write("built/CACHEDIR.TAG", "Signature: 8a477f597d28d172789f06886806bc55\n", slot)
            slots.append(slot)
        for key, slot in enumerate(slots, 1):  # Both begun first, or the second takes the first one's copy.
            self.task("stuck", str(key), "needs paint", cwd=slot, who=f"w{key}")
        self.wrap("wrap it all up")
        self.wrap("save")
        said = self.wrap("clean")
        self.assertEqual(said.count("out/ in the harness's copies"), 1, said)
        self.assertIn("in 2 copies", said)
        self.assertNotIn("built/", said)  # A build makes it again.
        self.assertTrue(all((slot / "out/result.txt").exists() for slot in slots))
        self.assertIn("NOT ready", self.wrap("proof"))
        self.wrap("clean", *YES)
        self.assertFalse(any(slot.exists() for slot in slots))
        said = self.wrap("proof")
        self.assertIn("READY.", said)
        self.assertIn("out/ in the harness's copies", said.split("Not saved, as the user agreed")[1])

    def test_a_file_saved_into_a_folder_after_the_look_survives(self):
        self.task("add", "Paint the door")
        slot = self.begin(1, "w1")
        self.write("door.txt", "half a door\n", slot)
        self.task("stuck", "1", "needs paint", cwd=slot, who="w1")
        tree = self.repo.parent / "its tree"
        self.git("worktree", "add", "-q", "-b", "feature", str(tree))
        self.git("branch", "side")
        self.wrap("wrap it all up")
        self.wrap("save")
        self.env["AGENT_TEST_BEFORE_REMOVE"] = f"echo late > '{slot}/late.txt'"
        said = self.wrap("clean")
        self.assertIn("something in it changed since the look", said)
        self.assertEqual((slot / "late.txt").read_text(), "late\n")
        newer = self.git("commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", "one more").strip()
        self.env["AGENT_TEST_BEFORE_REMOVE"] = f"echo late > '{tree}/late.txt'; git -C '{self.repo}' update-ref refs/heads/side {newer}"
        said = self.wrap("clean", *YES)
        self.assertEqual((tree / "late.txt").read_text(), "late\n")
        self.assertIn("feature", self.git("branch"))  # The folder that stays has it open.
        self.assertEqual(self.git("rev-parse", "side").strip(), newer)
        del self.env["AGENT_TEST_BEFORE_REMOVE"]
        self.wrap("save")
        self.wrap("clean")
        self.wrap("clean", *YES)
        self.assertFalse(tree.exists() or slot.exists())
        self.assertIn("+late", self.git("log", "--all", "--format=", "-p", "--", "late.txt", cwd=self.origin))

    def test_only_what_origin_lacks_goes_up_and_no_secret_that_was_never_committed(self):
        self.task("add", "Paint the door")
        slot = self.begin(1, "w1")
        self.write("door.txt", "a whole door\n", slot)
        self.task("done", "1", "Painted it", cwd=slot, who="w1")  # Landed as one new commit: the copy keeps its own.
        tree = self.repo.parent / "its tree"
        self.git("worktree", "add", "-q", "-b", "feature", str(tree))
        self.write("work.txt", "mine\n", tree)
        self.write("key.pem", "not to be pushed\n", tree)
        # A tag of somebody else, whose object is not here.
        other = self.repo.parent / "elsewhere"
        self.git("clone", "-q", str(self.origin), str(other))
        self.git("tag", "-a", "theirs", "-m", "theirs", cwd=other)
        self.git("push", "-q", "origin", "theirs", cwd=other)
        self.wrap("wrap it all up")
        self.assertIn("its tree: key.pem: looks like a secret", self.wrap("save"))
        self.assertEqual(sorted(self.heads()), ["main", "unfinished/list", "unfinished/x-feature"])
        self.assertNotIn("key.pem", self.git("ls-tree", "-r", "--name-only", "unfinished/x-feature", cwd=self.origin))
        said = self.wrap("clean")
        self.assertIn("its tree", said.split("[lost]")[1])
        self.assertFalse(slot.exists())
        self.assertEqual((tree / "key.pem").read_text(), "not to be pushed\n")

    def test_every_tag_of_a_tree_and_every_secret_in_a_tag_message_is_refused(self):
        self.git("tag", "-a", "a1", "-m", "fine\n\nin two parts")
        self.git("tag", "b-tree", "HEAD^{tree}")
        self.git("tag", "-a", "c-tree", "-m", "a tree", "HEAD^{tree}")
        self.git("tag", "-a", "d-key", "-m", "use ghp_" + "a1B2" * 9)
        self.wrap("wrap it all up")
        said = self.wrap("save", code=1)
        for name in ("refs/tags/b-tree: a tag of a tree", "refs/tags/c-tree: a tag of a tree", "refs/tags/d-key: its message looks like a secret"):
            self.assertIn(name, said)
        self.assertNotIn("a1: ", said)

    def test_a_commit_that_only_a_copy_of_the_harness_holds_is_never_dropped_unsaid(self):
        self.task("add", "Paint the door")
        slot = self.begin(1, "w1")
        self.write("door.txt", "a whole door\n", slot)
        self.task("done", "1", "Painted it", cwd=slot, who="w1")
        # A branch of the user's whose change main has under another commit.
        self.git("checkout", "-q", "-b", "merged")
        self.write("same.txt", "both\n")
        self.git("add", "same.txt")
        self.git("commit", "-qm", "there")
        self.git("checkout", "-q", "main")
        self.write("same.txt", "both\n")
        self.git("add", "same.txt")
        self.git("commit", "-qm", "here")
        # Left on no branch by somebody, in a copy that holds no task.
        self.git("checkout", "-q", "--detach", cwd=slot)
        self.write("stray.txt", "only here\n", slot)
        self.git("add", "stray.txt", cwd=slot)
        self.git("commit", "-qm", "a stray try", cwd=slot)
        self.wrap("wrap it all up")
        self.wrap("save")
        self.assertNotIn("unfinished/x-1", self.heads())
        said = self.wrap("clean")
        self.assertRegex(said.split("[lost]")[1], r"a stray try.*, 1 files")
        self.assertIn("merged: main has all of it", said)
        self.assertEqual((slot / "stray.txt").read_text(), "only here\n")
        # Also once the copy has moved on from it, and only its log of what was where still has it.
        self.git("checkout", "-q", "--detach", "main", cwd=slot)
        self.assertIn("a stray try", self.wrap("clean"))
        self.assertTrue(slot.exists())
        self.wrap("clean", *YES)
        self.assertFalse(slot.exists())
        self.assertIn("READY.", self.wrap("proof"))

    def test_the_proof_builds_beside_the_caches_and_clears_what_a_killed_one_left(self):
        where = self.repo.parent / "built in"
        check = self.repo / "check.sh"
        check.write_text(f"pwd >> '{where}'\necho built > made.out\n" + check.read_text())
        self.git("commit", "-qam", "check")
        def proof():
            self.wrap("wrap it all up")
            self.wrap("save")
            self.wrap("clean")
            self.assertIn("READY.", self.wrap("proof"))

        proof()
        left = self.repo.parent / "cache/agent-harness"
        self.assertRegex(where.read_text(), r"cache/agent-harness/app-\w+/wrap-proof\n")
        clone = where.read_text().splitlines()[0]
        self.write("half a clone", "killed\n", pathlib.Path(clone))
        proof()
        self.assertEqual([str(each) for each in left.rglob("wrap-proof*")], [])

    def test_only_what_the_user_gave_and_how_it_was_before_goes_up(self):
        self.task("add", "Paint the door", "--like", self.picture(), "--apart")
        self.half_done()
        pictures = self.repo / ".git/agent/pictures"
        for name in ("1-before.png", "1-after.png"):
            self.write(name, name, pictures)

        def shown(book):
            book["tasks"][0].update(before={"pictures": [str(pictures / "1-before.png")]}, after={"pictures": [str(pictures / "1-after.png")]})
            book["tasks"][0]["state"] = "queued"  # Cut off before it landed.

        self.book(shown)
        self.wrap("wrap it all up")
        self.assertIn("1 other pictures and files that the task list names", self.wrap("save"))
        listed = self.git("ls-tree", "-r", "--name-only", "unfinished/list", cwd=self.origin)
        self.assertIn("1-before.png", listed)
        self.assertIn("1-reference", listed)
        self.assertNotIn("1-after.png", listed)
        self.wrap("save", str(pictures / "1-after.png"))
        self.assertIn("1-after.png", self.git("ls-tree", "-r", "--name-only", "unfinished/list", cwd=self.origin))
        self.wrap("clean")
        self.wrap("clean", *YES)
        self.assertIn("READY.", self.wrap("proof"))
        again = self.repo.parent / "again"
        self.git("clone", "-q", str(self.origin), str(again))
        self.task(cwd=again)
        self.assertEqual(json.loads((again / ".git/agent/tasks.json").read_text())["tasks"][0]["state"], "open")

    def test_the_users_branches_go_up_with_their_history_and_one_that_held_a_secret_is_refused(self):
        for branch in ("feature", "leaky", "standing"):
            self.git("checkout", "-q", "-b", branch, "main")
            for step in ("one", "two"):
                self.write(f"{branch}.txt", f"{step}\n")
                self.git("add", ".")
                self.git("commit", "-qm", step)
        self.git("checkout", "-q", "leaky")
        self.write("key.pem", "once\n")
        self.git("add", "-f", "key.pem")
        self.git("commit", "-qm", "key")
        self.git("rm", "-q", "key.pem")
        self.git("commit", "-qm", "no key")
        self.git("checkout", "-q", "standing")
        tip = self.git("rev-parse", "feature").strip()
        self.wrap("wrap it all up")
        said = self.wrap("save")
        self.assertRegex(said, r"leaky: key\.pem: in commit \w{8}: looks like a secret")
        self.assertEqual(self.heads()["unfinished/x-feature"], tip)
        self.assertIn("unfinished/x-standing", self.heads())
        self.assertNotIn("unfinished/x-leaky", self.heads())
        said = self.wrap("clean")
        self.assertNotIn("[history]", said)
        self.assertIn("leaky: ", said.split("[lost]")[1])
        # More on the branch, and then other history: each time on top, nothing forced.
        self.git("config", "receive.denyNonFastForwards", "true", cwd=self.origin)
        self.git("branch", "-f", "feature", "main")
        other = self.git("commit-tree", "main^{tree}", "-p", "main", "-m", "other").strip()
        self.git("branch", "-f", "feature", other)
        self.wrap("save")
        self.git("merge-base", "--is-ancestor", tip, "unfinished/x-feature", cwd=self.origin)
        self.git("merge-base", "--is-ancestor", other, "unfinished/x-feature", cwd=self.origin)

    def test_a_branch_that_others_put_work_on_is_not_deleted(self):
        self.task("add", "Paint the door")
        self.half_done()
        self.wrap("wrap it all up")
        self.wrap("save")
        self.wrap("clean")
        self.wrap("clean", *YES)
        self.wrap("proof")
        name = self.saved("unfinished/1-")
        again = self.repo.parent / "again"
        self.git("clone", "-q", str(self.origin), str(again))
        self.task(cwd=again)
        theirs = self.git("commit-tree", f"{name}^{{tree}}", "-p", name, "-m", "more", cwd=self.origin).strip()
        self.git("update-ref", f"refs/heads/{name}", theirs, cwd=self.origin)

        def done(book):
            book["tasks"][0].update(state="accepted", told=True, landed=[])

        file = again / ".git/agent/tasks.json"
        book = json.loads(file.read_text())
        done(book)
        file.write_text(json.dumps(book))
        self.task(cwd=again)
        log = again / ".git/agent/logs/tidy.log"
        self.until(lambda: log.exists() and "stays on origin" in log.read_text())
        self.assertEqual(self.heads()[name], theirs)
        self.assertIn("unfinished/list", self.heads())


if __name__ == "__main__":
    unittest.main()
