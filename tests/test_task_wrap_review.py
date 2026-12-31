"""`agent task wrap-up` against losing, leaking or saying ready too early: one test for each fault that a review found."""

import json
import os
import unittest

from task_case import AGENT
from test_task_wrap import YES, WrapCase

TOKEN = "ghp_" + "a1B2" * 9
# Put together here, or this file would be taken for one that holds a key.
KEY = "-----BEGIN " + "OPENSSH PRIVATE KEY-----\nxx\n"


class ReviewTests(WrapCase):
    def ready(self):
        self.wrap("wrap it all up")

    def commit(self, name, text, message="more"):
        self.write(name, text)
        self.git("add", "-f", name)
        self.git("commit", "-qm", message)

    def ignore(self, *names):
        self.commit(".gitignore", "".join(f"{name}\n" for name in names))

    def through(self):
        """Saved, all of it removed with the user's yes, and proven."""
        self.wrap("save")
        self.wrap("clean")
        self.wrap("clean", *YES)
        return self.wrap("proof")

    def cloned(self, name="again"):
        again = self.repo.parent / name
        self.git("clone", "-q", str(self.origin), str(again))
        self.task(cwd=again)
        return again

    def listed(self):
        return self.git("ls-tree", "-r", "--name-only", "unfinished/list", cwd=self.origin)

    def all_said(self):
        """Every line that any commit of origin adds, and every message there."""
        return self.git("log", "--all", "--diff-merges=separate", "--format=%B", "-p", cwd=self.origin)

    def submodule(self):
        source, module = self.repo.parent / "module source", self.repo.parent / "module.git"
        self.git("init", "-q", "-b", "main", str(source))
        self.write("m.txt", "one\n", source)
        self.git("add", ".", cwd=source)
        self.git("commit", "-qm", "one", cwd=source)
        self.git("clone", "-q", "--bare", str(source), str(module))
        self.git("-c", "protocol.file.allow=always", "submodule", "add", "-q", str(module), "part")
        self.git("commit", "-qm", "part")
        return self.repo / "part"

    def public(self):
        away = "ssh://git@127.0.0.1:1/o/r"
        self.git("remote", "set-url", "origin", away)
        self.git("config", f"url.{self.origin}.insteadOf", away)
        self.wrap("wrap it all up", "--mine", "it is mine")

    # ---- what is refused until settled

    def test_23_an_unfinished_merge_or_rebase_is_refused(self):
        self.git("checkout", "-q", "-b", "side")
        self.commit("a.txt", "side\n")
        self.git("checkout", "-q", "main")
        self.commit("a.txt", "main\n")
        self.git("push", "-q", "origin", "main")
        self.git("merge", "side", code=1)
        self.ready()
        self.assertIn("unfinished merge", self.wrap("save", code=1))
        self.assertEqual(list(self.heads()), ["main"])
        self.git("merge", "--abort")
        tree = self.repo.parent / "its tree"
        self.git("worktree", "add", "-q", str(tree), "side")
        self.git("rebase", "main", cwd=tree, code=1)
        self.assertIn("unfinished rebase", self.wrap("save", code=1))
        self.assertEqual(list(self.heads()), ["main"])

    def test_12_a_change_that_git_was_told_not_to_see_is_refused(self):
        self.ready()
        for flag, file in (("--assume-unchanged", "a.txt"), ("--skip-worktree", "b.txt")):
            self.git("update-index", flag, file)
            self.write(file, "changed\n")
            self.assertIn(f"{file}: ", self.wrap("save", code=1))
            self.git("update-index", flag.replace("--", "--no-"), file)
            self.git("checkout", "-q", file)
        self.wrap("save")

    def test_11_a_submodule_with_work_its_origin_lacks_is_refused_though_nothing_else_changed(self):
        part = self.submodule()
        self.git("push", "-q", "origin", "main")
        was = self.git("rev-parse", "HEAD", cwd=part).strip()
        self.git("checkout", "-q", "-b", "wip", cwd=part)
        self.write("m.txt", "only here\n", part)
        self.git("commit", "-qam", "wip", cwd=part)
        self.git("checkout", "-q", was, cwd=part)
        self.assertEqual(self.git("status", "--porcelain"), "")
        self.ready()
        self.assertIn("part: ", self.wrap("save", code=1))
        self.git("push", "-q", "origin", "wip", cwd=part)
        self.wrap("save")
        self.write("m.txt", "not committed\n", part)
        self.assertIn("part: ", self.wrap("save", code=1))

    def test_3_a_push_to_anywhere_but_the_checked_address_is_refused(self):
        other = self.repo.parent / "other.git"
        self.git("init", "-q", "--bare", "-b", "main", str(other))
        self.ready()
        self.git("branch", "side", self.git("commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", "side").strip())
        for urls in ((self.origin, other), (other,)):
            for url in urls:
                self.git("config", "--add", "remote.origin.pushurl", str(url))
            self.assertIn("push address", self.wrap("save", code=1))
            self.git("config", "--unset-all", "remote.origin.pushurl")
        self.assertEqual(self.heads(other), {})
        self.assertEqual(list(self.heads()), ["main"])

    def test_4_an_origin_inside_the_project_is_refused(self):
        self.ignore("vault.git/")
        self.git("init", "-q", "--bare", "-b", "main", str(self.repo / "vault.git"))
        self.git("remote", "set-url", "origin", str(self.repo / "vault.git"))
        self.git("push", "-q", "origin", "main")
        self.ready()
        self.assertIn("inside", self.wrap("save", code=1))

    def test_17_a_large_file_of_git_lfs_that_origin_lacks_is_refused(self):
        sum = "ab" * 32
        self.write(".gitattributes", "*.bin filter=lfs -text\n")
        self.git("add", ".gitattributes")
        self.commit("model.bin", f"version https://git-lfs.github.com/spec/v1\noid sha256:{sum}\nsize 5\n")
        self.ready()
        self.assertIn("LFS", self.wrap("save", code=1))
        self.assertNotIn(self.git("rev-parse", "main").strip(), self.heads().values())
        self.write(f"lfs/objects/ab/ab/{sum}", "large", self.origin)
        self.wrap("save")

    # ---- what is saved properly

    def test_2_staged_content_that_differs_from_the_file_is_kept(self):
        tree = self.repo.parent / "its tree"
        self.git("worktree", "add", "-q", "-b", "feature", str(tree))
        self.write("f.txt", "staged only\n", tree)
        self.git("add", "f.txt", cwd=tree)
        self.write("f.txt", "written later\n", tree)
        self.ready()
        self.assertIn("READY.", self.through())
        self.assertFalse(tree.exists())
        self.assertIn("+staged only", self.all_said())
        self.assertIn("+written later", self.all_said())

    def test_10_staged_content_of_a_stash_is_kept(self):
        self.write("a.txt", "staged only\n")
        self.git("add", "a.txt")
        self.write("a.txt", "written later\n")
        self.git("stash")
        self.ready()
        self.assertIn("READY.", self.through())
        self.assertEqual(self.git("stash", "list"), "")
        self.assertIn("+staged only", self.all_said())

    def test_18_an_annotated_tag_is_a_tag_object_again_in_a_clone(self):
        self.git("tag", "-a", "v1", "-m", "what the release was")
        side = self.git("commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", "beside").strip()
        self.git("tag", "-a", "v2", "-m", "a try beside", side)
        self.ready()
        self.assertIn("READY.", self.through())
        again = self.cloned()
        for name, said in (("v1", "what the release was"), ("v2", "a try beside")):
            self.assertEqual(self.git("rev-parse", name, cwd=again), self.git("rev-parse", name))
            self.assertIn(said, self.git("cat-file", "tag", name, cwd=again))

    def test_19_a_folder_without_a_first_commit_and_a_commit_that_only_the_reflog_knows(self):
        fresh = self.repo.parent / "fresh"
        self.git("worktree", "add", "-q", "--orphan", "-b", "fresh", str(fresh))
        self.write("new.txt", "never committed\n", fresh)
        self.commit("c.txt", "taken back\n", "taken back")
        lost = self.git("rev-parse", "HEAD").strip()
        self.git("reset", "-q", "--hard", "HEAD~1")
        self.ready()
        self.wrap("save")
        self.assertIn("+never committed", self.all_said())
        said = self.wrap("clean")
        self.assertIn("only the reflog", said)
        self.assertIn("taken back", said)
        self.assertIn("NOT ready", self.wrap("proof"))
        self.wrap("save", lost[:12])
        self.assertIn(lost, self.heads().values())
        self.assertNotIn("only the reflog", self.wrap("clean"))

    def test_19_one_yes_is_enough_for_all_that_only_the_reflog_knows(self):
        for name in ("one", "two"):
            self.commit("c.txt", f"{name}\n", name)
            self.git("reset", "-q", "--hard", "HEAD~1")
        self.ready()
        self.wrap("save")
        self.assertIn("only the reflog knows: 2", self.wrap("clean"))
        self.wrap("clean", *YES)
        self.assertNotIn("only the reflog", self.wrap("clean"))
        self.assertIn("READY.", self.wrap("proof"))

    def test_20_modes_links_and_empty_folders_of_what_was_given_come_back(self):
        self.ignore("data/")
        self.write("data/run.sh", "echo\n")
        (self.repo / "data/run.sh").chmod(0o755)
        (self.repo / "data/latest").symlink_to("run.sh")
        (self.repo / "data/empty").mkdir()
        self.ready()
        self.wrap("save", "data")
        self.assertIn("READY.", self.through())
        data = self.cloned() / "data"
        self.assertTrue(os.access(data / "run.sh", os.X_OK))
        self.assertEqual(os.readlink(data / "latest"), "run.sh")
        self.assertTrue((data / "empty").is_dir())

    def test_21_a_file_new_in_a_given_folder_is_not_taken_for_saved(self):
        self.ignore("data/")
        self.write("data/one.txt", "one\n")
        self.ready()
        self.wrap("save", "data")
        self.write("data/two.txt", "two\n")
        said = self.wrap("clean")
        self.assertIn("[ignored]", said)
        self.assertIn("data/", said)
        self.assertIn("NOT ready", self.wrap("proof"))

    def test_22_what_was_given_stays_given_in_a_clone_and_a_second_wrap_up(self):
        self.ignore("data/")
        self.write("data/one.txt", "one\n")
        self.ready()
        self.wrap("save", "data")
        self.assertIn("READY.", self.through())
        self.wrap("wrap it all up again")
        self.wrap("save")
        self.assertIn("files/data/one.txt", self.listed())
        self.assertIn("READY.", self.through())
        again = self.cloned()
        self.task("wrap-up", "and here", cwd=again)
        self.task("wrap-up", "save", cwd=again)
        self.assertIn("files/data/one.txt", self.listed())

    # ---- nothing leaks

    def test_13_a_name_that_holds_a_secret_is_seen_behind_the_same_content_under_another(self):
        self.write("notes.txt", "the same\n")
        self.git("add", "notes.txt")
        self.commit("private.pem", "the same\n")
        self.ready()
        self.assertIn("private.pem: ", self.wrap("save", code=1))
        self.assertNotIn(self.git("rev-parse", "main").strip(), self.heads().values())

    def test_14_secrets_are_looked_for_in_large_files_messages_and_the_list(self):
        self.ready()
        was = self.git("rev-parse", "HEAD").strip()
        self.commit("big.dat", "x\n" * 1_500_000 + KEY)
        self.assertIn("big.dat", self.wrap("save", code=1))
        self.git("reset", "-q", "--hard", was)
        self.commit("c.txt", "c\n", f"use {TOKEN}")
        self.assertIn("message", self.wrap("save", code=1))
        self.git("reset", "-q", "--hard", was)
        self.task("add", f"Log in with {TOKEN}")
        self.assertIn("task list", self.wrap("save", code=1))
        self.assertNotIn(TOKEN, self.all_said())

    def test_15_where_others_may_read_no_name_holds_the_users_words(self):
        self.task("add", "Paint the secret door")
        self.half_done()
        self.git("worktree", "add", "-q", "-b", "client-name", str(self.repo.parent / "for the client"))
        self.write("c.txt", "c\n", self.repo.parent / "for the client")
        self.public()
        self.wrap("save")
        self.wrap("clean")
        self.wrap("clean", *YES)
        self.wrap("save")  # With the yes to the upload too.
        names = " ".join(self.heads())
        self.assertIn("unfinished/1 ", names + " ")
        for word in ("paint", "secret", "client"):
            self.assertNotIn(word, names)
        said = self.git("log", "--format=%B", *(name for name in self.heads() if name != "unfinished/list"), cwd=self.origin)
        self.assertNotIn("Paint", said)
        self.assertNotIn("client", said)

    def test_where_others_may_read_only_main_goes_up_before_the_yes(self):
        beside = [self.git("commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", name).strip() for name in ("side", "a try")]
        self.git("branch", "side", beside[0])
        self.git("tag", "-a", "v9", "-m", "a try", beside[1])
        self.write("a.txt", "stashed\n")
        self.git("stash")
        self.public()
        self.wrap("save")
        self.assertEqual(list(self.heads()), ["main"])
        said = self.wrap("clean")
        self.assertRegex(said.split("[upload]")[1], r"3 branches, tags and stashes.*[KM]B")
        self.wrap("clean", *YES)
        self.assertEqual(list(self.heads()), ["main"])
        self.assertIn("side", self.git("branch"))
        self.assertNotEqual(self.git("stash", "list"), "")
        self.wrap("save")
        self.assertEqual(len(self.heads()), 5)  # main, the three, and the list.

    def test_16_no_setting_of_the_user_adds_to_a_push(self):
        self.commit("c.txt", "c\n")
        self.git("tag", "-a", "mine", "-m", "for me")
        self.git("config", "push.followTags", "true")
        self.git("config", "remote.origin.mirror", "true")
        self.ready()
        self.wrap("save")
        self.assertEqual(self.git("for-each-ref", "refs/tags", cwd=self.origin), "")

    def test_9_the_look_at_origin_takes_no_tag_and_no_copy_of_a_branch_away(self):
        side = self.git("commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", "beside").strip()
        self.git("tag", "keep", side)
        self.git("update-ref", "refs/remotes/origin/gone", side)
        self.git("config", "fetch.prune", "true")
        self.git("config", "fetch.pruneTags", "true")
        self.ready()
        self.wrap("save")
        self.assertIn("keep", self.git("tag"))
        self.assertIn("origin/gone", self.git("branch", "-r"))

    # ---- never ready too early

    def test_5_a_saved_branch_that_origin_has_no_longer_is_not_ready(self):
        self.task("add", "Paint the door")
        self.half_done()
        self.ready()
        self.wrap("save")
        self.wrap("clean")
        self.wrap("clean", *YES)
        self.git("update-ref", "-d", f"refs/heads/{self.saved('unfinished/1')}", cwd=self.origin)
        said = self.wrap("proof")
        self.assertIn("NOT ready", said)
        self.assertIn("unfinished/1", said)
        # Deleted there on purpose: the user is told once, and it is not waited for again.
        self.assertIn("origin no longer has it", self.wrap("save"))
        self.wrap("clean")
        self.wrap("clean", *YES)
        self.assertIn("READY.", self.wrap("proof"))

    def test_6_what_the_main_checkout_got_after_the_save_is_not_ready(self):
        self.ready()
        self.wrap("save")
        self.write("late.txt", "late\n")
        self.wrap("clean")
        said = self.wrap("proof")
        self.assertIn("NOT ready", said)
        self.assertIn("main checkout", said)

    def test_7_a_save_that_does_not_finish_takes_the_last_one_back(self):
        self.ready()
        self.wrap("save")
        other = self.repo.parent / "elsewhere"
        self.git("clone", "-q", str(self.origin), str(other))
        self.write("c.txt", "theirs\n", other)
        self.git("add", ".", cwd=other)
        self.git("commit", "-qm", "theirs", cwd=other)
        self.git("push", "-q", "origin", "main", cwd=other)
        self.commit("b.txt", "mine\n")
        self.assertIn("has moved on", self.wrap("save", code=1))
        self.assertIn("first all of it goes", self.wrap("clean", code=1))

    def test_8_a_word_that_is_a_group_and_a_name_is_refused(self):
        self.git("branch", "users")
        self.git("branch", "side")
        self.ready()
        self.wrap("save")
        self.wrap("clean")
        self.assertIn("--group users", self.wrap("clean", *YES, "users", code=1))
        self.assertIn("side", self.git("branch"))
        self.assertIn("users", self.git("branch"))
        self.wrap("clean", *YES, "--group", "users")
        self.assertEqual(self.git("branch").split(), ["*", "main"])

    def test_1_tidy_deletes_only_the_commit_that_was_taken_over(self):
        for key, wish in ((1, "Paint the door"), (2, "Mend the roof")):
            self.task("add", wish)
            self.half_done(key, text=f"half {key}\n")
        self.ready()
        self.assertIn("READY.", self.through())
        first, second = self.saved("unfinished/1"), self.saved("unfinished/2")
        again = self.cloned()
        # Others put work on the first and on the list, and this clone has even seen it.
        theirs = {}
        for name in (first, "unfinished/list"):
            theirs[name] = self.git("commit-tree", f"{name}^{{tree}}", "-p", name, "-m", "more", cwd=self.origin).strip()
            self.git("update-ref", f"refs/heads/{name}", theirs[name], cwd=self.origin)
        self.git("fetch", "-q", "origin", cwd=again)
        file = again / ".git/agent/tasks.json"
        file.write_text(file.read_text().replace('"open"', '"accepted"'))
        self.task(cwd=again)
        log = again / ".git/agent/logs/tidy.log"
        self.until(lambda: second not in self.heads() and log.exists() and log.read_text().count("stays on origin") >= 1)
        self.assertEqual(self.heads()[first], theirs[first])
        self.assertEqual(self.heads()["unfinished/list"], theirs["unfinished/list"])


class SecondReviewTests(WrapCase):
    """A second reviewer's claims, by their numbers."""

    ready, commit, ignore, through, cloned, listed, submodule, public = (ReviewTests.ready, ReviewTests.commit, ReviewTests.ignore, ReviewTests.through,
                                                                        ReviewTests.cloned, ReviewTests.listed, ReviewTests.submodule, ReviewTests.public)

    def tree(self, name="its tree", branch="feature"):
        tree = self.repo.parent / name
        self.git("worktree", "add", "-q", "-b", branch, str(tree))
        return tree

    def landed(self):
        """A task done and landed; returns the copy, which still holds the task's own commit."""
        self.task("add", "Paint the door")
        slot = self.begin(1, "w1")
        self.write("door.txt", "a door\n", slot)
        self.task("done", "1", "Painted it", cwd=slot, who="w1")
        return slot

    def test_01_work_that_main_took_and_took_back_is_not_done(self):
        slot = self.landed()
        work = self.git("rev-parse", "HEAD", cwd=slot).strip()
        self.git("revert", "--no-edit", "HEAD")
        self.git("push", "-q", "origin", "main")
        self.ready()
        self.wrap("save")
        # Only the harness's copy holds it: the user is asked.
        said = self.wrap("clean")
        self.assertIn(str(slot), said.split("Ask the user")[1])
        self.assertTrue(slot.exists())
        # The task's own branch holds it: it is saved.
        self.git("branch", "agent-work/1", work)
        self.wrap("save")
        self.assertIn("a door", self.git("log", "--all", "--format=", "-p", "--not", "main", "--", "door.txt", cwd=self.origin))

    def test_02_the_list_of_another_clone_is_never_overwritten(self):
        early = self.repo.parent / "early"
        self.git("clone", "-q", str(self.origin), str(early))
        self.task("init", cwd=early)
        self.call([AGENT, "task", "add", "Fix the roof", "--as", "fix"], early, None, 0)
        self.task("add", "Paint the door")
        self.ready()
        self.wrap("save")
        self.wrap("wrap it all up", cwd=early)
        self.assertIn("another clone", self.wrap("save", cwd=early, code=1))
        self.assertIn("Paint the door", self.shown("unfinished/list", "tasks.json"))
        # One that took the list over knows it, and after its save the first one is behind.
        later = self.cloned("later")
        self.call([AGENT, "task", "add", "Mend the step", "--as", "fix"], later, None, 0)
        self.wrap("wrap it all up", cwd=later)
        self.wrap("save", cwd=later)
        self.assertIn("another clone", self.wrap("save", code=1))
        self.assertIn("Mend the step", self.shown("unfinished/list", "tasks.json"))

    def test_03_an_ignored_file_made_between_the_list_and_the_yes_stays(self):
        self.ignore("*.local")
        tree = self.tree()
        self.ready()
        self.wrap("save")
        self.wrap("clean")
        self.write("late.local", "only here\n", tree)
        self.wrap("clean", *YES)
        self.assertTrue((tree / "late.local").exists())
        self.assertIn("NOT ready", self.wrap("proof"))

    def test_04_a_secret_written_right_before_a_removal_stays(self):
        slot = self.landed()
        tree = self.tree()
        self.ready()
        self.wrap("save")
        self.env["AGENT_TEST_BEFORE_REMOVE"] = f"printf '{TOKEN}' > '{slot}/token.txt'"
        self.wrap("clean")
        self.assertTrue((slot / "token.txt").exists())
        self.env["AGENT_TEST_BEFORE_REMOVE"] = f"printf '{TOKEN}' > '{tree}/token.txt'"
        self.wrap("clean", *YES)
        self.assertTrue((tree / "token.txt").exists())

    def test_05_the_worktree_one_stands_in_is_looked_at_too(self):
        self.ignore("*.local")
        tree = self.tree()
        self.ready()
        self.wrap("save")
        self.wrap("clean", cwd=tree)
        self.wrap("clean", *YES, cwd=tree)
        self.write("late.local", "only here\n", tree)
        self.assertIn("late.local", self.wrap("proof", cwd=tree).split("NOT ready")[1])
        (tree / "late.local").unlink()
        self.write("a.txt", "written later\n", tree)
        self.assertIn("NOT ready", self.wrap("proof", cwd=tree))

    def test_06_a_secret_made_in_the_main_checkout_after_the_save_is_said(self):
        self.ready()
        self.assertIn("READY.", self.through())
        self.ready()
        self.wrap("save")
        self.wrap("clean")
        self.write("key.pem", KEY)
        said = self.wrap("proof")
        self.assertIn("NOT ready", said)
        self.assertIn("key.pem", said)
        said = self.wrap("clean")
        self.assertIn("key.pem", said)
        self.wrap("clean", *YES)
        self.assertIn("READY.", self.wrap("proof"))

    def test_07_a_save_that_was_killed_after_its_push_is_made_good(self):
        self.task("add", "Paint the door")
        self.half_done()
        self.ready()
        self.wrap("save")
        # As a kill between the pushes and the writing of the list leaves it.
        self.git("update-ref", "-d", "refs/heads/unfinished/list", cwd=self.origin)
        self.book(lambda book: [book.pop(key) for key in ("saved", "tips")])
        self.wrap("save")
        self.assertIn("unfinished/1", json.dumps(json.loads(self.shown("unfinished/list", "tasks.json"))["saved"]))
        again = self.cloned()
        # And where the list on origin is from before the push.
        file = again / ".git/agent/tasks.json"
        book = json.loads(file.read_text())
        del book["saved"]
        file.write_text(json.dumps(book))
        self.task("start", "1", "--why", "go on", cwd=again, who="w2")
        slot = next((self.repo.parent / "cache/agent-harness").glob("again-*/1"))
        self.assertEqual((slot / "door.txt").read_text(), "half a door\n")

    def test_08_what_a_submodule_that_is_not_checked_out_holds_is_refused(self):
        part = self.submodule()
        self.git("push", "-q", "origin", "main")
        was = self.git("rev-parse", "HEAD", cwd=part).strip()
        kept = f"--git-dir={self.repo}/.git/modules/part"
        self.ready()
        for case in ("detached", "tag", "annotated", "stash"):
            self.git("-c", "protocol.file.allow=always", "submodule", "update", "-q", "--init")
            if case == "stash":
                self.write("m.txt", "stashed\n", part)
                self.git("stash", cwd=part)
            elif case == "annotated":
                self.git("tag", "-a", "t2", "-m", "only here", cwd=part)
            else:
                self.git("checkout", "-q", "--detach", cwd=part)
                self.write("m.txt", "only here\n", part)
                self.git("commit", "-qam", "only here", cwd=part)
                if case == "tag":
                    self.git("tag", "t1", cwd=part)
                    self.git("checkout", "-q", "--detach", was, cwd=part)
            self.git("submodule", "deinit", "-q", "-f", "part")
            self.assertIn("modules/part", self.wrap("save", code=1), case)
            self.git(kept, "--work-tree=.", "update-ref", "--no-deref", "HEAD", was)
            for ref in ("refs/stash", "refs/tags/t1", "refs/tags/t2"):
                self.git(kept, "--work-tree=.", "update-ref", "-d", ref)
            self.wrap("save")

    def test_09_a_folder_that_was_set_aside_as_broken_is_said(self):
        self.landed()
        kept = self.env_cache() / "1-broken-123"
        self.write("only copy.txt", "kept\n", kept)
        self.write(".git", "gitdir: /nowhere\n", kept)
        self.ready()
        self.wrap("save")
        said = self.wrap("clean")
        self.assertIn(str(kept), said.split("Ask the user")[1])
        self.assertTrue(kept.exists())
        self.assertIn("NOT ready", self.wrap("proof"))
        self.wrap("clean", *YES)
        self.assertFalse(kept.exists())
        self.assertIn("READY.", self.wrap("proof"))

    def test_10_a_branch_and_a_tag_of_one_name(self):
        side = self.git("commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", "beside").strip()
        self.git("branch", "v1", side)
        self.git("tag", "-a", "v1", "-m", "the release")
        self.ready()
        self.assertIn("READY.", self.through())
        again = self.cloned()
        self.assertEqual(self.git("for-each-ref", "--format=%(refname) %(objecttype)", "refs/tags", cwd=again), "refs/tags/v1 tag\n")

    def test_10_a_tag_on_a_tag(self):
        self.git("tag", "-a", "inner", "-m", "inner words")
        self.git("tag", "-a", "outer", "-m", "outer words", "inner")
        self.git("tag", "-d", "inner")
        self.ready()
        self.assertIn("READY.", self.through())
        again = self.cloned()
        inner = self.git("cat-file", "-p", "outer", cwd=again).split()[1]
        self.assertIn("inner words", self.git("cat-file", "-p", inner, cwd=again))

    def test_11_a_yes_for_a_public_origin_is_for_what_was_shown(self):
        self.task("add", "Paint the door")
        self.half_done()
        self.public()
        # A proof clones outside the project: the address is rewritten for it too.
        self.git("config", "--global", f"url.{self.origin}.insteadOf", "ssh://git@127.0.0.1:1/o/r")
        self.wrap("save")
        self.wrap("clean")
        self.wrap("clean", *YES)
        self.wrap("save")
        self.assertIn("unfinished/list", self.heads())
        shown = self.heads()
        self.git("branch", "later", self.git("commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", "a later try").strip())
        self.task("add", "Hide the client name")
        self.wrap("save")
        self.assertEqual(self.heads(), shown)
        self.assertNotIn("client", self.shown("unfinished/list", "tasks.json"))
        self.assertIn("goes up only with the user's yes", self.wrap("clean"))
        self.assertIn("NOT ready", self.wrap("proof"))
        self.wrap("clean", *YES)
        self.wrap("save")
        self.assertEqual(len(self.heads()), len(shown) + 1)
        self.assertIn("client", self.shown("unfinished/list", "tasks.json"))

    def test_12_an_origin_inside_the_project_by_another_address(self):
        self.ignore("vault.git/")
        self.git("init", "-q", "--bare", "-b", "main", str(self.repo / "vault.git"))
        self.git("remote", "set-url", "origin", f"file://localhost{self.repo / 'vault.git'}")
        self.git("push", "-q", "origin", "main")
        self.wrap("wrap it all up", "--mine", "mine")
        self.assertIn("inside", self.wrap("save", code=1))

    def test_13_content_of_git_lfs_that_is_only_here(self):
        sum = "ab" * 32
        pointer = f"version https://git-lfs.github.com/spec/v1\noid sha256:{sum}\nsize 5\n"
        self.git("checkout", "-q", "-b", "art")
        self.write(".gitattributes", "*.bin filter=lfs -text\n")
        self.git("add", ".gitattributes")
        self.commit("model.bin", pointer)
        self.git("push", "-q", "origin", "art")
        self.git("checkout", "-q", "main")
        self.write(f".git/lfs/objects/ab/ab/{sum}", "large")
        self.ready()
        self.assertIn("LFS", self.wrap("save", code=1))
        self.git("push", "-q", "origin", "--delete", "art")
        self.git("branch", "-D", "art")
        self.write(".git/info/attributes", "*.bin filter=lfs -text\n")
        self.commit("model.bin", pointer)
        self.git("push", "-q", "origin", "main")
        self.assertIn("LFS", self.wrap("save", code=1))
        self.write(f"lfs/objects/ab/ab/{sum}", "large", self.origin)
        self.wrap("save")

    def test_14_very_many_refs_on_origin(self):
        head = self.git("rev-parse", "HEAD").strip()
        (self.origin / "packed-refs").write_text("# pack-refs with: peeled fully-peeled sorted \n" + "".join(f"{head} refs/tags/n{number:05}\n" for number in range(55000)))
        self.commit("a.txt", "two\n")
        self.git("reset", "-q", "--hard", "HEAD~1")
        self.ready()
        self.wrap("save")
        self.assertIn("only the reflog knows", self.wrap("clean"))

    def test_15_a_same_size_change_of_an_ignored_file_after_the_answer(self):
        self.ignore("*.local")
        tree = self.tree()
        self.write("data.local", "aaaa\n", tree)
        self.ready()
        self.wrap("save")
        self.wrap("clean")
        self.write("data.local", "bbbb\n", tree)
        self.wrap("clean", *YES)
        self.assertTrue((tree / "data.local").exists())

    def test_15_what_a_repository_inside_a_given_folder_holds_is_not_uploaded(self):
        self.ignore("kept/")
        self.write("kept/notes.txt", "ours\n")
        self.git("init", "-q", "-b", "main", str(self.repo / "kept/other"))
        self.write("kept/other/theirs.txt", "not ours to upload\n")
        self.ready()
        said = self.wrap("save", "kept")
        self.assertIn("a repository of its own", said)
        self.assertIn("files/kept/notes.txt", self.listed())
        self.assertNotIn("theirs.txt", self.listed())

    def test_16_a_push_address_that_git_rewrites(self):
        other = self.repo.parent / "same.git"
        other.symlink_to(self.origin)
        self.git("config", f"url.{other}.pushInsteadOf", str(self.origin))
        self.task("add", "Paint the door")
        self.half_done()
        self.ready()
        self.wrap("save")
        self.assertIn("unfinished/list", self.heads())

    def test_16_a_key_file_that_origin_has_already(self):
        self.git("branch", "side")
        self.commit("cert.pem", KEY)
        self.commit(".env.test", "A=1\n")
        self.git("push", "-q", "origin", "main")
        self.git("checkout", "-q", "side")
        self.commit("s.txt", "side\n")
        self.git("checkout", "-q", "main")
        self.git("merge", "-q", "--no-edit", "side")
        self.ready()
        self.wrap("save")
        self.assertEqual(self.heads()["main"], self.git("rev-parse", "main").strip())

    def test_16_settings_that_git_is_told_to_leave_out(self):
        self.git("rm", "-q", "--cached", ".agent.toml")
        self.write(".git/info/exclude", ".agent.toml\n")
        self.git("commit", "-qm", "settings stay out")
        self.git("push", "-q", "origin", "main")
        self.task("add", "Paint the door")
        self.half_done()
        self.ready()
        self.task("drop", "1", "not wanted")
        said = self.through()
        self.assertIn("READY.", said)
        again = self.cloned()
        self.assertEqual((again / ".agent.toml").read_text(), (self.repo / ".agent.toml").read_text())

    def test_16_a_main_branch_of_another_name(self):
        self.git("branch", "-M", "trunk")
        self.git("push", "-q", "origin", "trunk")
        self.git("symbolic-ref", "HEAD", "refs/heads/trunk", cwd=self.origin)
        self.git("update-ref", "-d", "refs/heads/main", cwd=self.origin)
        self.ready()
        self.assertIn("READY.", self.through())
        # Where origin's default is a branch that is not there, a clone checks nothing out.
        self.git("symbolic-ref", "HEAD", "refs/heads/main", cwd=self.origin)
        self.ready()
        self.assertIn("default branch", self.through().split("NOT ready")[1])

class ThirdReviewTests(WrapCase):
    """A third reviewer's claims, by their numbers."""

    ready, commit, ignore, through, cloned, tree, landed = (ReviewTests.ready, ReviewTests.commit, ReviewTests.ignore, ReviewTests.through,
                                                            ReviewTests.cloned, SecondReviewTests.tree, SecondReviewTests.landed)

    def unfinished(self):
        """One task half done and saved; returns its copy and its branch on origin."""
        self.task("add", "Paint the door")
        slot = self.begin(1, "w1")
        self.write("door.txt", "half a door\n", slot)
        self.task("stuck", "1", "needs paint", cwd=slot, who="w1")
        self.ready()
        self.wrap("save")
        return slot, self.saved("unfinished/1-")

    def others(self, name):
        """Somebody else puts a commit on origin's branch, which nothing here works on."""
        theirs = self.git("commit-tree", f"{name}^{{tree}}", "-p", name, "-m", "theirs", cwd=self.origin).strip()
        self.git("update-ref", f"refs/heads/{name}", theirs, cwd=self.origin)
        return theirs

    def finished(self, name):
        """The task is over, and the tidy that follows has had its turn."""
        self.book(lambda book: book["tasks"][0].update(state="accepted", told=True, landed=[]))
        self.task()
        log = self.repo / ".git/agent/logs/tidy.log"
        self.until(lambda: log.exists() and ("stays on origin" in log.read_text() or f"Deleted {name}" in log.read_text()))

    def holds(self, commit):
        return self.git("for-each-ref", "--contains", commit, cwd=self.origin)

    def test_1_a_save_does_not_take_the_commit_of_another_for_its_own(self):
        _, name = self.unfinished()
        theirs = self.others(name)
        self.wrap("save")
        self.finished(name)
        self.assertTrue(self.holds(theirs))

    def test_1_tidy_leaves_a_branch_whose_saved_work_went_on_top_of_others(self):
        slot, name = self.unfinished()
        theirs = self.others(name)
        self.write("more.txt", "more\n", slot)
        self.wrap("save")
        self.finished(name)
        self.assertTrue(self.holds(theirs))

    def test_1_tidy_still_deletes_what_was_saved_here_twice(self):
        slot, name = self.unfinished()
        self.write("more.txt", "more\n", slot)
        self.wrap("save")
        self.finished(name)
        self.assertNotIn(name, self.heads())

    def test_2_a_users_branch_pushed_by_a_killed_save_is_listed(self):
        self.git("branch", "mine", self.git("commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", "mine alone").strip())
        self.ready()
        self.wrap("save")
        self.git("update-ref", "-d", "refs/heads/unfinished/list", cwd=self.origin)
        self.book(lambda book: [book.pop(key, None) for key in ("saved", "tips", "had")])
        self.wrap("save")
        self.assertIn("unfinished/x-mine", json.loads(self.shown("unfinished/list", "tasks.json"))["tips"])
        self.git("update-ref", "-d", "refs/heads/unfinished/x-mine", cwd=self.origin)
        self.assertIn("unfinished/x-mine", self.wrap("proof").split("NOT ready")[1])

    def test_3_a_secret_in_the_message_of_an_inner_tag_is_refused(self):
        self.git("tag", "-a", "inner", "-m", f"key {TOKEN}")
        self.git("tag", "-a", "outer", "-m", "outer words", "inner")
        self.git("tag", "-d", "inner")
        self.ready()
        self.assertIn("secret", self.wrap("save", code=1))
        self.assertEqual(self.heads().keys(), {"main"})

    def test_4_a_file_written_into_a_built_folder_of_the_user_after_the_question_stays(self):
        self.ignore("cache/", "node_modules/")
        tree = self.tree()
        self.write("cache/CACHEDIR.TAG", "Signature: 8a477f597d28d172789f06886806bc55\n", tree)
        self.write("node_modules/a.js", "a\n")
        self.ready()
        self.wrap("save")
        self.wrap("clean")
        self.write("cache/late.txt", "only here\n", tree)
        self.wrap("clean", *YES)
        self.assertTrue((tree / "cache/late.txt").exists())
        self.wrap("clean", *YES)
        self.write("node_modules/late.txt", "only here\n")
        self.assertIn("node_modules", self.wrap("proof").split("NOT ready")[1])

    def test_5_a_folder_that_could_not_be_removed_is_not_answered_for(self):
        tree = self.tree()
        self.git("worktree", "lock", str(tree))
        self.ready()
        self.wrap("save")
        self.wrap("clean")
        self.wrap("clean", *YES)
        self.assertTrue(tree.exists())
        said = self.wrap("proof")
        self.assertIn("NOT ready", said)
        self.assertIn(str(tree), said)

    def test_5_a_branch_that_was_skipped_is_not_answered_for(self):
        self.git("checkout", "-q", "-b", "side")
        self.commit("side.txt", "kept\n")
        self.commit("side.txt", "taken back\n")
        self.git("reset", "-q", "--hard", "HEAD~1")
        self.git("checkout", "-q", "main")
        self.ready()
        self.wrap("save")
        self.wrap("clean")
        # What only the log knows would go with the branch, and is not answered yet.
        self.wrap("clean", *YES, "refs/heads/side")
        self.wrap("clean", *YES, "--group", "history")
        self.assertIn("side", self.git("branch", "--list", "side"))
        self.assertIn("NOT ready", self.wrap("proof"))

    def test_6_a_link_that_was_given_is_saved_as_the_link(self):
        self.ignore("*.local")
        self.write("real.local", "the target\n")
        (self.repo / "link.local").symlink_to("real.local")
        self.ready()
        self.wrap("save", "link.local")
        listed = self.git("ls-tree", "-r", "unfinished/list", cwd=self.origin)
        self.assertRegex(listed, "120000 blob [0-9a-f]+\tfiles/link.local")
        self.assertNotIn("files/real.local", listed)

    def test_7_a_given_folder_with_a_repository_inside_is_ready_after_the_yes(self):
        self.ignore("kept/")
        self.write("kept/a.txt", "a\n")
        self.git("init", "-q", str(self.repo / "kept/inner"))
        self.write("kept/inner/b.txt", "b\n")
        self.ready()
        self.wrap("save", "kept")
        self.wrap("clean")
        self.wrap("clean", *YES)
        self.assertIn("READY.", self.wrap("proof"))
        # One that came after the save is not passed over.
        self.ready()
        self.wrap("save")
        self.git("init", "-q", str(self.repo / "kept/later"))
        self.write("kept/later/c.txt", "c\n")
        self.assertIn("NOT ready", self.wrap("proof"))

    def test_8_a_folder_set_aside_as_broken_is_not_removed_under_ones_feet(self):
        self.landed()  # So the folder of the copies is there.
        kept = self.env_cache() / "2-broken-5"
        self.git("worktree", "add", "-q", "--detach", str(kept))
        self.write("only copy.txt", "kept\n", kept)
        self.ready()
        self.wrap("save")
        self.wrap("clean", cwd=kept)
        self.wrap("clean", *YES, cwd=kept)
        self.assertTrue((kept / "only copy.txt").exists())


if __name__ == "__main__":
    unittest.main()
