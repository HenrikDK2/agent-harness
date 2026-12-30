"""`agent task wrap-up` against losing, leaking or saying ready too early: one test for each fault that a review found."""

import os
import unittest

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


if __name__ == "__main__":
    unittest.main()
