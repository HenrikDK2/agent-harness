"""One limit for all that the harness keeps on this computer, and each task's temporary files."""
import fcntl
import json
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import time
import unittest

from task_case import AGENT, TaskCase
from test_providers import PROVIDERS

MB = 1_000_000
OLD, NEW = "a" * 16, "b" * 16


class Disk(TaskCase):
    def setUp(self):
        super().setUp()
        self.write(".gitignore", "target/\nnotes.env\n")
        self.git("add", ".")
        self.git("commit", "-qm", "ignore")
        self.new("Change a", "Change b")
        self.slot = self.begin()
        self.slots = self.slot.parent

    def big(self, name, megabytes=4, age=0, cwd=None):
        file = (cwd or self.slot) / name
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_bytes(os.urandom(int(megabytes * MB)))
        if age:
            then = time.time() - age
            for each in (file, file.parent, file.parent.parent):
                os.utime(each, (then, then))
        return file

    def unit(self, folder, name, hash, age=0, mode="debug", layout="new", sources="", said=None, size=4, crate="pkg", **print_):
        """A unit as cargo writes it: its fingerprint, the hash beside it, and its files. Returns its large file."""
        fields = {"target": 1, "profile": 2, "features": "[]", "compile_kind": 0, "path": 3, "deps": [], "local": [], "rustc": 4, **print_}
        root = self.slot / folder / mode
        if layout == "new":
            own = root / f"build/{crate}/{hash}"
            prints, file, listed = own / "fingerprint", own / "out/lib", own / "out/x.d"
        else:
            prints = root / f".fingerprint/{crate}-{hash}"
            file, listed = root / f"deps/lib{crate}-{hash}.rlib", root / f"deps/{crate}-{hash}.d"
        prints.mkdir(parents=True, exist_ok=True)
        (root / ".cargo-lock").touch()
        if said is not False:
            (prints / f"{name}.json").write_text(json.dumps(fields))
            (prints / name).write_text(said or hash)
        self.big(file.relative_to(self.slot), size)
        listed.parent.mkdir(parents=True, exist_ok=True)
        listed.write_text(sources)
        for each in [file, listed, *prints.iterdir(), prints, file.parent, prints.parent] if age else []:
            os.utime(each, (time.time() - age,) * 2)
        return file

    def build(self, cwd=None):
        """A build folder as cargo makes it: two versions of one crate, and `incremental`."""
        self.big("target/CACHEDIR.TAG", 0, cwd=cwd)
        self.big("target/debug/.cargo-lock", 0, cwd=cwd)
        old = self.unit("target", "lib-pkg", OLD, age=9000)
        new = self.unit("target", "lib-pkg", NEW)
        warm = self.big("target/debug/incremental/pkg-1abc/s", cwd=cwd)
        return old, new, warm

    def sweep(self, limit=None, **env):
        """`limit` in bytes, as a tenth of a disk. Without it the project's own `cache_gb` = 0 counts."""
        if limit is None:
            (self.repo / ".agent.toml").write_text(f'check = ""\ncache_gb = 0\n')
        else:
            env["AGENT_TEST_DISK"] = f"{limit * 10},{limit * 10}"
        self.env.update(env)
        self.call([AGENT, "__disk"], None, None, 0)

    def finish(self):
        self.land(text="x\n")

    def test_a_limit_holds_during_a_long_task(self):
        old, new, warm = self.build()
        self.sweep(10 * MB)
        self.assertFalse(old.exists())  # The task still runs.
        self.assertTrue(new.exists() and warm.exists())
        new = self.unit("target", "lib-pkg", NEW, age=5000)
        later = self.unit("target", "lib-pkg", "c" * 16)
        self.sweep(10 * MB)
        self.assertFalse(new.exists())
        self.assertTrue(later.exists() and warm.exists())

    def test_the_newest_version_stays_in_a_held_copy_whatever_the_limit(self):
        old, new, warm = self.build()
        self.sweep()
        self.assertFalse(old.exists() or warm.exists())  # Cheap to lose, so it goes when nothing else is left.
        self.assertTrue(new.exists())

    def test_what_is_cheapest_to_lose_goes_first(self):
        old, new, warm = self.build()
        self.finish()
        self.sweep(10 * MB)
        self.assertEqual([old.exists(), new.exists(), warm.exists()], [False, True, True])
        self.sweep(6 * MB)
        self.assertEqual([new.exists(), warm.exists()], [True, False])
        # What the builder compiles in goes after all else that nobody is at, however old it is.
        warm = self.slots / "together"
        for name, size in (("CACHEDIR.TAG", 0), ("debug/.cargo-lock", 0), ("debug/incremental/pkg-1abc/s", 4)):
            kept = self.big(f"target/{name}", size, age=90000, cwd=warm)
        self.sweep(6 * MB)
        self.assertEqual([new.exists(), kept.exists()], [False, True])
        self.sweep(1 * MB)
        self.assertFalse(kept.exists())
        self.assertTrue((self.slot / "target/CACHEDIR.TAG").exists())
        self.assertEqual((self.slot / "a.txt").read_text(), "x\n")

    def test_only_the_same_unit_has_old_versions(self):
        self.big("target/CACHEDIR.TAG", 0)
        unit = lambda name, hash, **more: self.unit("target", name, hash * 16, size=0.5, **{"age": 9000, **more})
        registry = lambda version: f"x: /home/u/.cargo/registry/src/index-1/pkg-{version}/src/lib.rs\n"
        script = "0011223344556677"
        of_script = lambda hash: [[1, "build_script_build", False, int.from_bytes(bytes.fromhex(hash), "little")]]
        used = [  # All of one crate, and all in use at once, though newer ones of the crate stand beside them.
            unit("lib-pkg", "0"), unit("bin-pkg", "1"), unit("test-integration-test-x", "2", target=5), unit("lib-pkg", "3", features='["more"]'),
            unit("lib-pkg", "4", compile_kind=9),
            unit("lib-pkg", "5", sources=registry("1.0.69"), path=10), unit("lib-pkg", "6", sources=registry("2.0.1"), path=11, age=8000),
            unit("lib-pkg", "7", sources="# env-dep:CLIPPY_ARGS=\n"),
            unit("build-script-build-script-build", "8", said=script), unit("run-build-script-build-script-build", "9", target=0, profile=0, path=0, deps=of_script(script)),
            unit("run-build-script-build-script-build", "a", target=0, profile=0, path=0, deps=of_script("f" * 16)),  # Of which script is not known.
            unit("lib-pkg", "b", said=False),
        ]
        old = [unit("lib-pkg", "c", age=20000, deps=[[1, "base", False, 2]]), unit("lib-pkg", "d", sources=registry("1.0.3"), path=12, age=20000),
               unit("run-build-script-build-script-build", "e", target=0, profile=0, path=0, deps=of_script(script), age=20000)]
        self.sweep()
        self.assertEqual([each.exists() for each in old], [False] * len(old))
        self.assertEqual([str(each) for each in used if not each.exists()], [])

    def test_a_version_younger_than_an_hour_stays(self):
        self.big("target/CACHEDIR.TAG", 0)
        first = self.unit("target", "lib-pkg", OLD, age=1800)
        second = self.unit("target", "lib-pkg", NEW)
        self.sweep()
        self.assertTrue(first.exists() and second.exists())

    def test_the_old_layout_of_cargo(self):
        self.big("target/CACHEDIR.TAG", 0)
        older = self.unit("target", "lib-my_pkg", OLD, age=9000, layout="old", crate="my_pkg")
        newer = self.unit("target", "lib-my_pkg", NEW, layout="old", crate="my_pkg")
        beside = self.unit("target", "test-lib-my_pkg", "c" * 16, age=9000, layout="old", crate="my_pkg")
        unknown = self.big(f"target/debug/deps/libmy_pkg-{'d' * 16}.rlib", age=9000)  # No fingerprint has its hash.
        self.sweep()
        self.assertEqual([older.exists(), newer.exists(), beside.exists(), unknown.exists()], [False, True, True, True])

    def test_a_comparison_build_of_a_held_copy_goes_last(self):
        self.big("target/CACHEDIR.TAG", 0)
        for name in ("before", "long-ago"):
            self.big(f"target/{name}/CACHEDIR.TAG", 0)
        before = self.unit("target/before", "lib-pkg", OLD, age=9000)
        long_ago = self.unit("target/long-ago", "lib-pkg", OLD, age=2 * 86400)
        for folder, age in (("before", 9000), ("long-ago", 2 * 86400)):
            for each in [*(self.slot / "target" / folder).rglob("*"), self.slot / "target" / folder]:
                os.utime(each, (time.time() - age,) * 2)
        self.unit("target", "lib-pkg", NEW)
        self.sweep()
        self.assertEqual([before.exists(), long_ago.exists()], [True, False])
        self.finish()
        self.sweep()
        self.assertFalse(before.exists())  # Nobody holds the copy.

    def test_a_copy_with_a_running_build_is_left_alone(self):
        old, new, warm = self.build()
        with open(self.slot / "target/debug/.cargo-lock", "r+") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            self.sweep()
            self.assertTrue(old.exists() and warm.exists())
        command = subprocess.Popen(["sleep", "60"], cwd=self.slot / "target", env={**self.env, "AGENT_ROOM": "daemon"})
        self.addCleanup(command.wait)
        self.addCleanup(command.kill)
        self.sweep()
        self.assertTrue(old.exists() and warm.exists())
        command.kill()
        command.wait()
        app = subprocess.Popen(["sleep", "60"], cwd=self.slot, env=self.env)  # The worker's app stands there, idle.
        self.addCleanup(app.wait)
        self.addCleanup(app.kill)
        self.sweep()
        self.assertFalse(old.exists() or warm.exists())

    def test_what_is_saved_unsaved_named_or_seen_stays(self):
        self.build()
        tracked = self.big("target/tracked.bin", 2)
        self.git("add", "-f", "target/tracked.bin", cwd=self.slot)
        unsaved = self.big("unsaved.bin", 2)
        picture = self.big("target/evidence-1/proof.png", 2)
        named = self.big("target/evidence-1/numbers.txt", 2)
        short = self.big("target/evidence-1/named-alone.txt", 0.1)
        self.git("init", "-q", str(self.slot / "target/cloned"))
        cloned = self.big("target/cloned/work", 0.1)
        settings = self.big("notes.env", 0.001)
        kept = self.big("kept-7/notes", 2, cwd=self.slots)
        self.task("tell", "2", "See target/evidence-1/numbers.txt and named-alone.txt.", who="lead")
        self.finish()
        self.sweep()
        self.assertFalse((self.slot / "target/debug/build/pkg" / NEW / "out/lib").exists())
        for file in (tracked, unsaved, picture, named, short, cloned, settings, kept):
            self.assertTrue(file.exists(), file)

    def test_the_lead_hears_once_of_what_cannot_go(self):
        self.big("unsaved.bin", 2)
        self.sweep()
        said = self.slots / "disk-note"
        self.assertIn("over its limit", said.read_text())
        self.assertIn(said.read_text().strip(), self.task(who="lead"))
        self.sweep()
        self.assertFalse(said.exists())

    def test_leftovers_of_dead_processes_go(self):
        root = Path(self.env["AGENT_TEST_TMP"])
        gone = subprocess.Popen(["true"])
        gone.wait()
        dead, live = root / f"agent-room-{gone.pid}-0f", root / f"agent-room-{os.getpid()}-0f"
        for folder in (dead, live):
            folder.mkdir()
            (folder / "door").write_text("")
        key = self.slots.name[-8:]
        ours = root / f"agent-tmp-{os.getuid()}"
        stale = self.big("x/y", 0.1, cwd=ours / f"{key}-other")
        fresh = self.big("z", 0.1, cwd=ours / f"{key}-other")
        for each in (stale, stale.parent):
            os.utime(each, (time.time() - 2 * 86400,) * 2)
        self.sweep(1000 * MB)
        self.assertEqual([dead.exists(), live.exists(), stale.exists(), fresh.exists()], [False, True, False, True])

    def test_a_new_copy_starts_it(self):
        old, _, _ = self.build()
        (self.repo / ".agent.toml").write_text('check = ""\ncache_gb = 0\n')
        self.env["AGENT_TEST_EVERY"] = "1"
        self.begin(2, "w2")
        self.until(lambda: not old.exists())

    def test_the_ten_that_setup_once_wrote_is_no_limit(self):
        old, _, _ = self.build()
        (self.repo / ".agent.toml").write_text("# Builds that may stay in each copy of the code, in GB.\ncache_gb = 10\n")
        self.env["AGENT_TEST_DISK"] = f"{100 * MB},{100 * MB}"
        self.call([AGENT, "__disk"], None, None, 0)
        self.assertFalse(old.exists())  # A tenth of the disk counts.

    def test_a_nearly_full_disk_keeps_less(self):
        old, new, _ = self.build()
        self.env["AGENT_TEST_DISK"] = f"{1000 * MB},{47 * MB}"  # 3 MB short of the twentieth that stays free.
        self.call([AGENT, "__disk"], None, None, 0)
        self.assertFalse(old.exists())
        self.assertTrue(new.exists())
        # And a large free one more: a quarter of what is free, at most a tenth of it all.
        for disk, free, most in ((2000, 600, 150), (2000, 900, 200), (2000, 300, 100), (500, 400, 50)):
            self.env["AGENT_TEST_DISK"] = f"{disk * 10**9},{free * 10**9}"
            self.call([AGENT, "__disk"], None, None, 0)
            self.assertEqual(json.loads((self.slots.parent / "disk.json").read_text())["limit"], most * 10**9)


def toolchains():
    """Each cargo here by its version, with what it needs to build: the one on PATH, and those that tests/build fetched."""
    cache = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache")
    places = [{"PATH": os.pathsep.join(str(tools / each / "bin") for each in ("tool", "tool-1", "tool-2")) + os.pathsep + os.environ["PATH"],
               **{f"CARGO_TARGET_{os.uname().machine.upper()}_UNKNOWN_LINUX_MUSL_LINKER": f"{os.uname().machine}-unknown-linux-musl-gcc"}}
              for tools in sorted(cache.glob("agent-harness-build/tools-*")) if (tools / "tool/bin/cargo").exists()]
    places.append({"PATH": os.environ["PATH"]})
    found = {}
    for env in places:
        cargo, rustc = shutil.which("cargo", path=env["PATH"]), shutil.which("rustc", path=env["PATH"])
        if cargo and rustc:
            said = subprocess.run([cargo, "--version"], env={**os.environ, **env}, capture_output=True, text=True)
            if said.returncode == 0:
                found[said.stdout.strip()] = {**env, "RUSTC": rustc}
    return found


WORKSPACE = {
    "Cargo.toml": '[workspace]\nmembers = ["base", "app"]\nresolver = "2"\n',
    "base/Cargo.toml": '[package]\nname = "base"\nversion = "1.0.0"\nedition = "2021"\n',
    "base/src/lib.rs": "pub fn one() -> u32 { 1 }\n",
    "app/Cargo.toml": '[package]\nname = "app"\nversion = "1.0.0"\nedition = "2021"\n[dependencies]\nbase = { path = "../base" }\n[features]\nmore = []\n',
    "app/build.rs": 'fn main() {\n    println!("cargo:rerun-if-changed=build.rs");\n    std::fs::write(format!("{}/n.rs", std::env::var("OUT_DIR").unwrap()), "pub const N: u32 = 1;").unwrap();\n}\n',
    "app/src/lib.rs": 'include!(concat!(env!("OUT_DIR"), "/n.rs"));\npub fn two() -> u32 { base::one() + N }\n',
    **{f"app/src/bin/{name}.rs": 'fn main() { println!("{}", app::two()); }\n' for name in ("a", "b")},
    **{f"app/tests/{name}.rs": "#[test]\nfn t() { assert_eq!(app::two(), 2); }\n" for name in ("x", "y")},
}
COMMANDS = [[*command, *feature] for command in (["build", "--all-targets"], ["test"], ["check", "--all-targets"]) for feature in ([], ["--features", "app/more"])]


@unittest.skipUnless(toolchains(), "no cargo here")
class Cargo(TaskCase):
    """With a real cargo: what the sweep leaves is all that the next build needs."""

    def cargo(self, env, words, target=None):
        more = {"CARGO_HOME": str(self.repo.parent / "cargo-home"), "CARGO_TARGET_DIR": str(target or self.slot / "target"), **env}
        run = subprocess.run(["cargo", *words, "--offline"], cwd=self.slot, env={**self.env, **more}, capture_output=True, text=True, timeout=300)
        self.assertEqual(run.returncode, 0, run.stderr)
        return run.stderr

    def age(self, seconds):
        """All in the copy, sources and builds alike, so that cargo sees no change."""
        for each in [*self.slot.rglob("*"), self.slot]:
            about = each.lstat()
            os.utime(each, ns=(about.st_atime_ns, about.st_mtime_ns - seconds * 10**9), follow_symlinks=False)

    def units(self, target):
        debug = target / "debug"
        old_way = {each.name for each in debug.glob(".fingerprint/*")}
        # A run of doc tests leaves an empty folder without a fingerprint: nothing is known of it, so it stays.
        return old_way or {f"{each.parent.name}/{each.name}" for each in debug.glob("build/*/*") if any(each.glob("fingerprint/*.json"))}

    def test_old_versions_go_and_nothing_is_built_again(self):
        for name, text in WORKSPACE.items():
            self.write(name, text)
        self.write(".gitignore", "target/\n")
        self.git("add", ".")
        self.git("commit", "-qm", "workspace")
        for version, env in toolchains().items():
            with self.subTest(version):
                self.new(f"Change {version}")
                key = self.book()["tasks"][-1]["id"]
                self.slot = self.begin(key, f"w{key}")
                shutil.rmtree(self.slot / "target", ignore_errors=True)
                for words in COMMANDS:
                    self.cargo(env, words)
                first = self.units(self.slot / "target")
                self.age(2 * 86400)
                manifest = self.slot / "base/Cargo.toml"
                manifest.write_text(manifest.read_text().replace("1.0.0", "1.1.0"))
                for words in COMMANDS:
                    self.cargo(env, words)
                self.age(3 * 3600)
                fresh = self.repo.parent / "fresh"
                shutil.rmtree(fresh, ignore_errors=True)
                for words in COMMANDS:
                    self.cargo(env, words, fresh)
                wanted, old = self.units(fresh), first - self.units(fresh)
                self.assertGreater(len(old), 10)
                self.assertLess(wanted, self.units(self.slot / "target"))
                (self.repo / ".agent.toml").write_text(f'check = ""\nworkers = 2\ncache_gb = 0\n')
                self.call([AGENT, "__disk"], None, None, 0)
                self.assertEqual(self.units(self.slot / "target"), wanted)
                for words in COMMANDS:
                    said = self.cargo(env, words)
                    self.assertNotRegex(said, "Compiling|Checking", words)
                self.git("checkout", "-q", "HEAD", "--", ".agent.toml")


class Temporary(TaskCase):
    def wrapped(self, app, command, cwd):
        """The command as the guard of this app makes it: run in a room."""
        if app == "Google":
            hook = {"conversationId": "c", "cwd": str(cwd), "modelName": "gemini-4-neon", "toolCall": {"name": "run_command", "args": {"CommandLine": command, "Cwd": str(cwd)}}}
        else:
            hook = {"session_id": f"session-of-{app}", "cwd": str(cwd), "tool_name": "Bash", "tool_input": {"command": command}, **({"turn_id": "t"} if app == "Codex" else {})}
        said = json.loads(self.call([AGENT, "harness", "guard"], cwd, None, 0, json.dumps(hook)))
        return said["overwrite"]["CommandLine"] if app == "Google" else said["hookSpecificOutput"]["updatedInput"]["command"]

    def temporary(self, app, cwd):
        command = self.wrapped(app, f"echo x > \"$TMPDIR/{app}\" && printf %s \"$TMPDIR/{app}\" > {shlex.quote(str(self.repo.parent / app))}", cwd)
        self.call(["bash", "-c", command], cwd, None, 0)
        return Path((self.repo.parent / app).read_text())

    def test_they_go_with_the_task_for_each(self):
        self.new("Change a")
        slot = self.begin()
        made = {app: self.temporary(app, slot) for app in PROVIDERS}
        lead = self.temporary(PROVIDERS[0], self.repo)
        for file in made.values():
            self.assertTrue(file.exists())
            self.assertTrue(file.parent.name.endswith("-1"), file)
        self.assertTrue(lead.parent.name.endswith("-other"), lead)
        self.assertLess(len(str(lead.parent)) - len(self.env["AGENT_TEST_TMP"]), 40)  # A socket's path holds about 100.
        self.land(text="x\n")
        self.assertFalse(any(file.exists() for file in made.values()))
        self.assertTrue(lead.exists())

    def test_a_check_has_a_folder_of_its_own(self):
        seen = self.repo.parent / "seen"
        self.write("check.sh", f"printf %s \"$TMPDIR\" > {shlex.quote(str(seen))}\n")
        self.git("commit", "-qam", "check")
        self.new("Change a")
        slot = self.begin()
        self.land(text="x\n")
        self.assertRegex(Path(seen.read_text()).name, r"-c\d+$")


if __name__ == "__main__":
    unittest.main()
