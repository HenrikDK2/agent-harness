"""The room: what an agent of a project under `agent task` runs, runs where the computer itself says no, however the command is written.

Read-only there: the main checkout and what decides about main. Not there: the screen, and the buses that start programs outside.
`agent task` alone runs outside, for whoever made the room, as it starts the builder and writes the list of tasks.

  closed.py run GITDIR AGENT STATE COMMAND   what the guard makes of an agent's command
  closed.py only GITDIR COMMAND              a proof or a check
  closed.py door ARGS...                     `agent task` from inside"""

# This starts before every command of an agent, so only what costs next to nothing is imported here. The rest comes where it is used.
import _signal as signal
import _socket
import ctypes
import os
import select
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
CACHES = os.path.realpath(os.environ.get("XDG_CACHE_HOME") or os.path.expanduser("~/.cache"))
CACHE = f"{CACHES}/agent-harness"  # The copies are in here.
libc = ctypes.CDLL(None, use_errno=True)
RDONLY, REMOUNT, BIND, REC, PRIVATE = 1, 32, 4096, 16384, 1 << 18
# What the folder is mounted with must be kept when it is mounted again: (as statvfs says it, as mount takes it).
KEPT = ((2, 2), (4, 4), (8, 8), (1024, 1024), (2048, 2048), (4096, 1 << 21))


class quiet:
    """quiet, without what it costs to import it."""

    def __init__(self, *kinds):
        self.kinds = kinds

    def __enter__(self):
        pass

    def __exit__(self, kind, *_):
        return kind is not None and issubclass(kind, self.kinds)


def sure(done, what):
    if done < 0:
        raise OSError(ctypes.get_errno(), f"{what}: {os.strerror(ctypes.get_errno())}")
    return done


def mount(source, target, flags, kind=None):
    sure(libc.mount(source and os.fsencode(source), os.fsencode(target), kind, flags, None), f"mount {target}")


def bind(path, read_only):
    """This path on itself. It can then neither be moved nor, when read-only, written."""
    mount(path, path, BIND | REC)
    held = os.statvfs(path).f_flag
    mount(None, path, REMOUNT | BIND | (RDONLY if read_only else 0) | sum(flag for seen, flag in KEPT if held & seen))


def own_user(more=0):
    """A user namespace in which the user is still themself."""
    uid, gid = os.getuid(), os.getgid()
    sure(libc.unshare(0x10000000 | more), "no user namespace")
    for name, text in (("setgroups", "deny"), ("uid_map", f"{uid} {uid} 1"), ("gid_map", f"{gid} {gid} 1")):
        with open(f"/proc/self/{name}", "w") as out:
            out.write(text)


def read(path):
    with quiet(OSError):
        with open(path) as file:
            return file.read()
    return ""


def setting(checkout, name):
    """A short value of .agent.toml, as a list. Its parser would take longer than the rest of the room."""
    for line in read(f"{checkout}/.agent.toml").splitlines() if checkout else []:
        key, _, value = line.partition("=")
        if key.strip() == name:
            return [word for each in value.split("#")[0].strip(" []").split(",") if (word := each.strip(" '\""))]
    return []


def main_ref(gitdir, checkout):
    """The file that says where main is. A packed one is written out, as only a file of its own can be shut."""
    packed = dict(line.split(" ", 1)[::-1] for line in read(f"{gitdir}/packed-refs").splitlines() if line[:1] not in ("#", "^", ""))
    for name in (*setting(checkout, "main"), read(f"{gitdir}/agent/main"), "main", "master", read(f"{gitdir}/HEAD").strip().removeprefix("ref: refs/heads/")):
        file, full = f"{gitdir}/refs/heads/{name}", f"refs/heads/{name}"
        if name and (os.path.isfile(file) or full in packed):
            if not os.path.isfile(file):
                os.makedirs(os.path.dirname(file), exist_ok=True)
                with open(file, "w") as out:
                    out.write(packed[full] + "\n")
            return file
    raise OSError(0, "the branch that work goes to is not found")


def keep(folder):
    """A folder on the way to what is shut becomes a mount: written as before, but it cannot be moved away and another put in its place."""
    bind(folder, bool(os.statvfs(folder).f_flag & RDONLY))


def hold(paths):
    """Read-only, with every folder and link on the way held in place. Whoever is outside can still replace such a file."""
    folders, links, files = set(), set(), set()

    def walk(path):
        if not os.path.exists(path):  # Also links that go in a circle.
            return
        at, names = "/", path.strip("/").split("/")
        for number, name in enumerate(names):
            at = os.path.join(at, name)
            link, movable = os.path.islink(at), os.access(os.path.dirname(at), os.W_OK)
            if movable and (link or number < len(names) - 1):
                (links if link else folders).add(at)
            if link:
                return walk(os.path.normpath(os.path.join(os.path.dirname(at), os.readlink(at), *names[number + 1:])))
        files.add(at)

    for path in paths:
        walk(os.path.abspath(path))
    for at in sorted(folders):  # Each once and from the top, as a mount takes those below it along.
        keep(at)
    for at in links:  # A mount on the link itself, which only the newer calls can make.
        tree = sure(libc.syscall(428, -100, os.fsencode(at), 1 | 0x100 | os.O_CLOEXEC), f"open {at}")
        sure(libc.syscall(429, tree, b"", -100, os.fsencode(at), 4), f"mount {at}")
        os.close(tree)
    for at in files:
        bind(at, True)


def switches():
    """The files of the user that could switch the walls off: the hooks of the apps, the installed harness, git's settings for all projects, and what the harness noted.
    One that is missing in a folder that is there is made, empty, so that none inside can write it first."""
    home, env = os.path.expanduser("~"), os.environ.get
    config = env("XDG_CONFIG_HOME") or f"{home}/.config"
    apps = [f"{folder}/settings.json" for folder in (f"{home}/.claude", env("CLAUDE_CONFIG_DIR")) if folder]  # As `hooks.py` writes them.
    apps += [f"{folder}/{name}" for folder in (f"{home}/.codex", env("CODEX_HOME")) if folder for name in ("hooks.json", "config.toml")]
    apps.append(f"{home}/.gemini/config/hooks.json")
    state = f"{home}/.local/state/agent-harness"  # Problems of the harness: nobody inside hides or makes up one.
    for folder in (f"{config}/git", state):
        with quiet(OSError):
            os.makedirs(folder, exist_ok=True)
    own = [f"{home}/.gitconfig", f"{config}/git/config", env("GIT_CONFIG_GLOBAL")]
    for file in [*apps, *own]:
        if file and os.path.isdir(os.path.dirname(file)) and not os.path.lexists(file):
            with quiet(OSError), open(file, "x") as out:
                out.write("{}\n" if file.endswith(".json") else "")
    return [file for file in (*apps, *own, f"{home}/.config/agent-harness", f"{config}/agent-harness", f"{home}/.local/bin/agent", state) if file]


def slots(gitdir):
    """Where the copies of this project are, as `repo.py` names them."""
    from _sha1 import sha1
    name = os.path.basename(os.path.dirname(gitdir) if os.path.basename(gitdir) == ".git" else gitdir.removesuffix(".git"))
    return f"{CACHE}/{name}-{sha1(os.fsencode(gitdir)).hexdigest()[:8]}"


def parsed(text):
    """JSON, read by the part of `json` that is built in: the rest of it takes longer to load than the room takes."""
    import _json
    class How:
        strict, object_hook, object_pairs_hook, parse_float, parse_int, parse_constant = True, None, None, float, int, float
    return _json.make_scanner(How)(text.strip(), 0)[0]


def theirs(gitdir, copies, agent, here):
    """The copies that this command works in, each with its folder under `.git/worktrees`: the one it starts in, and those of the running tasks of this agent."""
    names = {here[len(copies) + 1:].split("/")[0]} if here.startswith(copies + "/") else set()
    said = read(f"{gitdir}/agent/tasks.json")
    if '"running"' in said:
        with quiet(ValueError, KeyError, IndexError, TypeError, StopIteration):
            book = parsed(said)
            thread = "" if book.get("shared") else os.environ.get("T3CODE_THREAD_ID", "")
            me = f"{thread}:{agent}" if agent else thread  # As `repo.py` says who someone is.
            # Where the owner cannot be told, as with `shared`, the copy stays open.
            names |= {str(task["slot"]) for task in book["tasks"] if task["state"] == "running" and (book.get("shared") or task["tries"][-1]["who"] in ("", me))}
    for name in names:
        copy = f"{copies}/{name}"
        folder = os.path.realpath(read(f"{copy}/.git").removeprefix("gitdir: ").strip() or "/")
        if os.path.dirname(folder) == f"{gitdir}/worktrees":
            yield copy, folder, f"{copies}/scratch-{name}"


def modules(folder):
    """The git folders of the submodules under this one."""
    with quiet(OSError):
        for each in os.scandir(folder):
            if each.is_dir(follow_symlinks=False):
                if os.path.isfile(f"{each.path}/config"):
                    yield each.path
                    yield from modules(f"{each.path}/modules")
                else:  # A name with a slash.
                    yield from modules(each.path)


def pointers(copy, folder, per_worktree):
    """What in a copy that can be written tells git outside where a repository or its settings are: (the folder that stays writable, the file)."""
    yield copy, f"{copy}/.git"
    for name in ("commondir", "gitdir", *per_worktree):
        yield folder, f"{folder}/{name}"
    for module in modules(f"{folder}/modules"):
        point_here(f"{module}/commondir")
        for name in ("commondir", "config", *per_worktree):
            yield folder, f"{module}/{name}"
        if at := read(f"{module}/config").partition("worktree = ")[2].partition("\n")[0]:
            yield copy, os.path.normpath(os.path.join(module, at, ".git"))


def point_here(commondir):
    """A repository folder that has no `commondir` gets one that says: here. One that is missing cannot be shut."""
    with quiet(OSError), open(commondir, "x") as out:
        out.write(".\n")


def enter(gitdir, agent=""):
    """Make this process's world the room. All or nothing: it raises when any part cannot be had."""
    checkout = os.path.dirname(gitdir) if os.path.basename(gitdir) == ".git" else ""
    ref = main_ref(gitdir, checkout)
    os.makedirs(f"{gitdir}/hooks", exist_ok=True)
    # The note that says walls can be made, under the name it has out here: the namespace below would give it another.
    notes = [walls_note(folder) for folder in (os.environ.get("XDG_RUNTIME_DIR", ""), CACHES) if os.path.isdir(folder)]
    for note in notes:
        open(note, "a").close()
    shut_too = switches()
    # What says where a repository or its settings are: git outside runs what those name. So the folders of all copies and all
    # submodules are read-only, each with one mount however many there are, and what this command works in is opened again below.
    at = os.getcwd()
    copies = slots(gitdir)
    for folder in (copies, f"{gitdir}/worktrees", f"{gitdir}/modules"):
        os.makedirs(folder, exist_ok=True)
        shut_too.append(folder)
    point_here(f"{gitdir}/commondir")
    shut_too.append(f"{gitdir}/commondir")
    # With this on, each folder of the repository has settings of its own too.
    per_worktree = ["config.worktree"] if "worktreeconfig" in read(f"{gitdir}/config").lower() else []
    opened = list(theirs(gitdir, copies, agent, at))
    held = [each for copy, folder, _ in opened for each in pointers(copy, folder, per_worktree)]
    for file in (f"{folder}/{name}" for folder in (gitdir, *(folder for _, folder, _ in opened)) for name in per_worktree):
        open(file, "a").close()
    shut_too += [f"{gitdir}/{name}" for name in per_worktree]
    own_user(0x00020000)  # And mounts of its own.
    mount(None, "/", REC | PRIVATE)
    os.makedirs(f"{CACHES}/agent-harness-python", exist_ok=True)
    if checkout:
        bind(checkout, True)
        for name in [".git", *setting(checkout, "direct")]:
            if os.path.exists(path := os.path.join(checkout, name)):
                bind(path, False)
    else:
        bind(gitdir, False)
    # The folders down to main's file, or one could move a folder away and put another in its place.
    above = [os.path.dirname(ref)]
    while len(above[-1]) > len(gitdir) + 1:
        above.append(os.path.dirname(above[-1]))
    for folder in reversed(above):
        bind(folder, False)
    for path in (ref, f"{gitdir}/HEAD", f"{gitdir}/hooks", f"{gitdir}/agent", f"{gitdir}/config"):
        if os.path.exists(path):
            bind(path, True)
    # With the folders on the way: the user's files, the notes, and the compiled code of `agent`, which the one outside runs.
    hold([*shut_too, *notes, f"{CACHES}/agent-harness-python"])
    for folder in (folder for copy, of_git, scratch in opened for folder in (copy, of_git, scratch) if os.path.isdir(folder)):
        bind(folder, False)
    for top, file in held:
        if os.path.isfile(file):
            between = os.path.dirname(file)
            above = []
            while len(between) > len(top):
                above.append(between)
                between = os.path.dirname(between)
            for folder in reversed(above):  # Or one could move it away and put another in its place.
                keep(folder)
            bind(file, True)
    runtime = os.environ.get("XDG_RUNTIME_DIR") or f"/run/user/{os.getuid()}"
    screens = [os.path.join(runtime, os.environ.get("WAYLAND_DISPLAY", "")), *[each.split(",")[0] for each in os.environ.get("DBUS_SESSION_BUS_ADDRESS", "").split("unix:path=")[1:]]]
    with quiet(OSError):
        screens += [each.path for each in os.scandir(runtime) if each.name.startswith("wayland-") or each.name == "bus"]
    for path in set(screens):
        with quiet(OSError):
            if os.stat(path).st_mode & 0o170000 == 0o140000:  # A socket.
                mount("/dev/null", path, BIND)
    for folder in (f"{runtime}/systemd", "/tmp/.X11-unix"):
        if os.path.isdir(folder):
            mount("none", folder, RDONLY, b"tmpfs")
    os.chdir(at)  # Or it still stands in the folder under the mount, which can be written.
    own_user()  # Below the one that mounted, so nothing can be taken off again.
    # Sockets without a file, which the X server has too: Landlock keeps the room from reaching those made outside it.
    sure(libc.prctl(38, 1, 0, 0, 0), "no_new_privs")
    if landlock() < 6:
        raise OSError(0, "the kernel is too old: Landlock of Linux 6.12 or newer is needed")
    rules = (ctypes.c_uint64 * 3)(0, 0, 1)
    sure(libc.syscall(446, sure(libc.syscall(444, ctypes.byref(rules), ctypes.sizeof(rules), 0), "Landlock"), 0), "Landlock")


def landlock():
    """The version of Landlock that this kernel has."""
    return libc.syscall(444, None, 0, 1)


def walls_note(folder):
    """Where it is kept whether the room can be made here: for this boot, and apart for each sandbox that this may run in."""
    return f"{folder}/agent-harness-walls-{os.stat('/proc/self/ns/user').st_ino}"


def walls_folder():
    """Where `walls` keeps its note here."""
    folder = os.environ.get("XDG_RUNTIME_DIR", "")
    return folder if os.path.isdir(folder) else CACHES


def walls():
    """Whether this computer can make the room at all. Some clouds allow no namespaces, and there commands run without it: never stop all agents."""
    note, boot = walls_note(walls_folder()), read("/proc/sys/kernel/random/boot_id").strip()
    if (known := read(note).split())[:1] == [boot]:
        return known[1:] == ["yes"]
    child = os.fork()
    if not child:  # Try it in a process of its own, as there is no way back out.
        try:
            own_user(0x00020000)
            mount(None, "/", REC | PRIVATE)
            own_user()
            os._exit(landlock() < 6)
        except BaseException:
            os._exit(1)
    can = os.waitpid(child, 0)[1] == 0
    with quiet(OSError):
        os.makedirs(os.path.dirname(note), exist_ok=True)
        with open(note, "w") as out:
            out.write(f"{boot} {'yes' if can else 'no'}\n")
    return can


def shut(gitdir, agent=""):
    """Enter, or end with the reason. Where the room can be made, nothing runs outside it."""
    for name in ("DISPLAY", "WAYLAND_DISPLAY", "AGENT_ROOM"):  # Also without walls, no window opens by itself.
        os.environ.pop(name, None)
    if not walls():
        return
    try:
        enter(gitdir, agent)
    except OSError as why:
        print(f"Not run: this project's commands run only in a closed room, and it cannot be made here ({why.strerror}). Tell the user.", file=sys.stderr, flush=True)
        os._exit(126)


# ---------------------------------------------------------------- processes

def below(pid):
    """All that this process started, and what those started."""
    with quiet(OSError):
        for thread in os.listdir(f"/proc/{pid}/task"):
            for child in read(f"/proc/{pid}/task/{thread}/children").split():
                yield int(child)
                yield from below(int(child))


def kill_below(pid):
    stopped = set()
    while found := set(below(pid)) - stopped:  # Stopped first, so that none starts another meanwhile.
        for each in found:
            with quiet(OSError):
                os.kill(each, signal.SIGSTOP)
        stopped |= found
    for each in stopped:
        with quiet(OSError):
            os.kill(each, signal.SIGKILL)


def plain(words, at, tops):
    """A command without the interpreters in front of it, and each file of the project named from its top."""
    import re
    first = 0
    while first < len(words) - 1 and re.fullmatch(r"(?:ba|da|z|fi)?sh|python[\d.]*|node|ruby|perl|env|nice|time|timeout|stdbuf|setsid|nohup", os.path.basename(words[first])):
        first += 1
        while first < len(words) - 1 and re.match(r"-|\w+=|\d+[smhd]?$", words[first]):
            first += 1
    found = []
    for number, word in enumerate(words[first:]):
        path = os.path.realpath(os.path.join(at, word))
        top = next((top for top in tops if path.startswith(top + "/") and os.path.isfile(path)), "")
        found.append(path[len(top) + 1:] if top else word if number else os.path.basename(word))
    return found


def parts(command):
    """The commands that a check is made of, each as words. What the shell does by itself is never seen as a process."""
    import re
    import shlex
    for part in re.split(r"&&|\|\||[;|\n()]", command):
        with quiet(ValueError):
            words = shlex.split(part)
            while words and re.match(r"\w+=", words[0]):
                del words[0]
            if words and words[0] not in ("cd", "export", "set", "true", "false", ":", "test", "[", "echo"):
                yield words


def whole_check(room, slots, checkout, seen):
    """The project's whole check or daily command, when a process of the room in a worker's copy runs it. The builder runs it once for all that waits."""
    import tomllib
    found = {}
    with quiet(OSError, ValueError), open(f"{checkout}/.agent.toml", "rb") as file:
        found = tomllib.load(file)
    for pid in below(room):
        with quiet(OSError):
            at = os.readlink(f"/proc/{pid}/cwd")
            number = at[len(slots) + 1:].split("/")[0] if at.startswith(slots + "/") else ""
            words = read(f"/proc/{pid}/cmdline").split("\0")[:-1]
            if not number.isdigit() or not words:
                continue
            top = f"{slots}/{number}"
            ran = plain(words, at, (top, checkout))
            for name in ("check", "daily"):
                whole, some, _ = found.get(name, "").partition("{files}")
                wanted = list(parts(whole))
                for index, part in enumerate(wanted):
                    part = plain(part, top, (top,))
                    if ran == part or (some or name == "daily") and ran[:len(part)] == part:
                        seen.add((name, index))
                if wanted and all((name, index) in seen for index in range(len(wanted))):
                    return (f"`{whole.strip()}` is the whole check. The builder runs it once for all work that waits, so never run it yourself. Try only what you changed: one test, one crate, one page. "
                            "You want its list of what is slow or wrong? The last ones are in .git/agent/logs/check-*.log of the main checkout. Your task is the check itself? Then make it your proof: agent task proof ID \"COMMAND\"")
    return ""


# ---------------------------------------------------------------- what costs too much

# An optimized build and all tests at once, as far as the own arguments of the build tool say so surely. Compiler flags are not looked
# at: many projects optimize their dependencies in the quick build. Other tools, and builds that a project's own settings make, pass.
LONG = 120  # Seconds. Where all tests take less, running them all costs little and is left alone.
OPTIMIZED = "quick builds only: the optimized one is made at a release"


def verb_of(words):
    """Which build or test a command is, as `cargo test` or `pytest`, or nothing."""
    if not words:
        return ""
    tool, args = words[0], [each for each in words[1:] if not each.startswith(("-", "+"))]
    if tool in ("pytest", "py.test", "make", "ninja"):
        return tool.replace("py.test", "pytest")
    if tool == "cmake":
        return "cmake --build" if "--build" in words else "cmake"
    verbs = {"cargo": ("build", "b", "test", "t", "run", "r", "bench", "check", "clippy", "nextest", "rustc"), "go": ("build", "test", "run"),
             "meson": ("setup", "compile", "test"), "zig": ("build", "build-exe", "build-lib", "test"), "swift": ("build", "test", "run"),
             "dotnet": ("build", "test", "run"), "npm": ("build", "test", "run"), "pnpm": ("build", "test", "run"), "yarn": ("build", "test", "run")}
    found = next((each for each in args if each in verbs.get(tool, ())), "")
    return f"{tool} {found}" if found else ""


def optimized(words):
    """Whether this command, as words with the tool first, makes an optimized build."""
    import re
    if not words:
        return False
    tool, args = words[0], words[1:]
    args = args[:args.index("--")] if "--" in args else args
    pairs = set(zip(args, args[1:]))
    said = lambda name, value: f"{name}={value}" in args or (name, value) in pairs
    verb = verb_of(words).rpartition(" ")[2]
    if tool == "cargo":
        if verb in ("check", "clippy", ""):
            return False
        return verb == "bench" or "--release" in args or "-r" in args or said("--cargo-profile" if verb == "nextest" else "--profile", "release")
    kinds = ("Release", "RelWithDebInfo", "MinSizeRel")
    if tool == "cmake":
        return any(re.search(rf"CMAKE_BUILD_TYPE(:\w+)?=({'|'.join(kinds)})$", each) for each in args) or any(("--config", kind) in pairs for kind in kinds)
    if tool == "meson":
        return "-Dbuildtype=release" in args or said("--buildtype", "release")
    if tool == "zig":
        return any(each.startswith(("-Doptimize=Release", "--release")) for each in args) or any(("-O", f"Release{kind}") in pairs for kind in ("Fast", "Safe", "Small"))
    if tool in ("swift", "dotnet") and verb:
        return any(said(name, value) for name in ("-c", "--configuration") for value in ("release", "Release"))
    return False


def all_tests(words, at="."):
    """Whether this command, run at the top of a project, runs all its tests: it chooses no package, file or name."""
    verb = verb_of(words)
    if verb in ("cargo test", "cargo t", "cargo nextest"):
        args = words[words.index(verb.split()[1]) + 1:]
        if verb == "cargo nextest":
            if args[:1] != ["run"]:
                return False
            args = args[1:]
        chosen = ("-p", "--package", "--lib", "--bin", "--bins", "--test", "--example", "--doc", "--no-run", "--list", "--help", "-h", "-E")
        with_value = ("-j", "--jobs", "-F", "--features", "--target", "--target-dir", "--color", "--message-format", "--profile", "--test-threads")
    elif verb == "pytest":
        args, chosen = words[1:], ("-k", "-m", "--lf", "--last-failed", "--co", "--collect-only", "--help", "-h", "--version", "--pyargs")
        with_value = ("-n", "-p", "-c", "-o", "-W", "--tb", "--maxfail", "--timeout", "--durations")
    else:
        return verb == "go test" and "./..." in words and not any(each.startswith(("-run", "-list", "-bench")) for each in words)
    value = ""
    for each in args:
        name, _, given = each.partition("=")
        if value == "--manifest-path" or name == "--manifest-path" and given:  # Only a member's manifest chooses a package.
            if "[workspace]" not in read(os.path.join(at, given or each)):
                return False
            value = ""
        elif value:
            value = ""
        elif each.split("=")[0] in chosen or each.startswith("-p") and verb != "pytest" or not each.startswith("-"):
            return False
        else:
            value = each if each in (*with_value, "--manifest-path") else ""
    return True


def check_seconds(gitdir):
    """How long the project's check usually takes, as the harness has seen it. Nothing when it never ran."""
    import json
    events = json.loads(read(f"{gitdir}/agent/tasks.json") or "{}").get("events", [])
    times = sorted(each["seconds"] for each in events if each["kind"] == "check" and each["code"] not in (126, 127))[-9:]
    return times[len(times) // 2] if times else 0


def wasted(pids, inside, gitdir, tests=True):
    """One sentence when one of these processes makes an optimized build or, with `tests`, runs all tests of a long project.
    `inside` says of a folder which top of the project's copies it counts for, or nothing."""
    with quiet(Exception):  # A fault here never stops a command.
        for pid in pids:
            with quiet(OSError):
                at = os.readlink(f"/proc/{pid}/cwd")
                words = read(f"/proc/{pid}/cmdline").split("\0")[:-1]
                if not words or not (top := inside(at)):
                    continue
                words = plain(words, at, (top,))
                if optimized(words):
                    return f"`{' '.join(words)[:80]}` makes an optimized build, and there are {OPTIMIZED}. Run it without that."
                if tests and at == top and all_tests(words, at) and (took := check_seconds(gitdir)) >= LONG:
                    return f"`{' '.join(words)[:80]}` runs all tests, which takes about {took / 60:.0f} min here. Test only what you changed: name a package, a file or a test."
    return ""


# ---------------------------------------------------------------- outside the room

def ours(folder, gitdir, slots):
    """Whether `agent task` in this folder is about this project: in its checkout or a copy, and not in another repository that lies there."""
    checkout = os.path.dirname(gitdir)
    if not any(os.path.join(folder, "").startswith(top + "/") for top in (checkout, slots)):
        return False
    import subprocess
    found = subprocess.run(["git", "-C", folder, "rev-parse", "--path-format=absolute", "--git-common-dir"], capture_output=True, text=True).stdout.strip()
    return os.path.realpath(found) == gitdir


class Room:
    """The process that stays outside: it runs `agent task` for those inside, watches them, and ends all when it is ended."""

    def __init__(self, gitdir, agent, command):
        self.gitdir, self.agent, self.command = gitdir, agent, command
        self.asked = {}  # Of each `agent task` that runs: its pidfd -> the process and the one who asked.
        self.waits, self.heard = select.poll(), {}

    def hear(self, what, then):
        self.heard[what] = then
        self.waits.register(what, select.POLLIN)

    def forget(self, what):
        if self.heard.pop(what, None):
            self.waits.unregister(what)

    def inside(self, door, outside):
        """The first process of the room. It dies with the one outside, and all in the room with it."""
        def end(*_):
            kill_below(os.getpid())
            os._exit(128 + signal.SIGTERM)
        signal.signal(signal.SIGTERM, end)
        libc.prctl(36, 1, 0, 0, 0)  # What loses its parent stays below this one.
        shut(self.gitdir, self.agent)
        libc.prctl(1, signal.SIGTERM, 0, 0, 0)  # Told again, as a new user namespace forgets it.
        if os.getppid() != outside:
            os._exit(128)
        checkout = os.path.dirname(self.gitdir)
        os.environ.update(AGENT_ROOM=door, AGENT_ROOM_PATHS=f"{checkout}:{CACHE}")
        # The names that the app's shell has (file 3), then the command, then the folder where it ended. That goes through a pipe of
        # this process, so that nothing the command leaves running holds the app's end of it (file 4).
        script = ('[ -n "$BASH_VERSION" ] && shopt -s expand_aliases; . /dev/fd/3 2>/dev/null; exec 3<&-; eval "set --; $1" 4>&-\n'
                  '__code=$?; printf \'%s\\n\' "$PWD" >&4; exit $__code')
        ended_in, says = os.pipe()
        child = os.posix_spawnp(self.shell, [self.shell, "-c", script, self.called, self.command], os.environ, file_actions=[(os.POSIX_SPAWN_DUP2, says, 4)],
                                setsigdef=[signal.SIGPIPE, signal.SIGXFSZ, signal.SIGINT])
        while True:
            ended, status = os.waitpid(-1, 0)
            if ended == child:
                os.set_blocking(ended_in, False)
                with quiet(OSError):  # It ended without saying where.
                    os.write(4, os.read(ended_in, 1 << 16))
                code = os.waitstatus_to_exitcode(status)
                os._exit(code if code >= 0 else 128 - code)

    def note(self):
        """Where `agent task pause` finds this room, with whose it is."""
        folder = f"{self.gitdir}/agent/logs"
        with quiet(OSError):
            os.makedirs(folder, exist_ok=True)
            when = read(f"/proc/{os.getpid()}/stat").rsplit(")", 1)[1].split()[19]
            thread = os.environ.get("T3CODE_THREAD_ID", "")
            with open(f"{folder}/room-{os.getpid()}", "w") as out:
                out.write(f"{when} {thread}:{self.agent}\n" if self.agent else f"{when} {thread}\n")
        return f"{folder}/room-{os.getpid()}"

    def serve(self, listener):
        """One `agent task` from inside. It runs with what is known outside: nobody becomes another by setting a variable."""
        import json
        import socket
        import subprocess
        with socket.socket(fileno=os.dup(listener)) as at:
            conn = at.accept()[0]
        said, fds, _, _ = socket.recv_fds(conn, 1 << 20, 3)
        asker = int.from_bytes(conn.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12)[:4], sys.byteorder)
        try:
            args, folder = json.loads(said)
            folder = os.path.realpath(folder)
            if asker not in set(below(self.room)) or len(fds) != 3 or not ours(folder, self.gitdir, slots(self.gitdir)):
                conn.send(b"local")
                conn.close()
                return
            env = {name: value for name, value in os.environ.items() if not name.startswith(("AGENT_ID", "AGENT_ROOM"))}
            env.update(AGENT_DOOR="1", AGENT_ROOM_PID=str(os.getpid()), PWD=folder, **({"AGENT_ID": self.agent} if self.agent else {}))
            child = subprocess.Popen([os.path.join(HERE, "../bin/agent"), "task", *args], cwd=folder, env=env, stdin=fds[0], stdout=fds[1], stderr=fds[2])
            pidfd = os.pidfd_open(child.pid)
            self.asked[pidfd] = (child, conn)
            self.hear(pidfd, self.done)
            self.hear(conn.fileno(), lambda _: self.gone(conn, pidfd))
        finally:
            for fd in fds:
                os.close(fd)

    def done(self, pidfd):
        child, conn = self.asked.pop(pidfd)
        self.forget(pidfd)
        os.close(pidfd)
        code = child.wait()
        with quiet(OSError):
            self.forget(conn.fileno())
            conn.send(str(code if code >= 0 else 128 - code).encode())
            conn.close()

    def gone(self, conn, pidfd):
        """The command that asked was stopped, so what it asked for stops too."""
        self.forget(conn.fileno())
        conn.close()
        if pidfd in self.asked:
            self.asked[pidfd][0].terminate()

    def end(self, why="", code=128 + signal.SIGTERM):
        """Stop all. `agent task` cleans up behind itself, so it is only asked to stop. What is in the room is killed."""
        for child, _ in self.asked.values():
            child.terminate()
        kill_below(self.room)
        with quiet(OSError):
            os.kill(self.room, signal.SIGKILL)
        for child, _ in self.asked.values():
            with quiet(Exception):  # subprocess.TimeoutExpired
                child.wait(10)
        if why:
            print(why, file=sys.stderr, flush=True)
        self.clean()
        os._exit(code)

    def clean(self):
        for file in (self.noted, self.door):
            with quiet(OSError):
                os.unlink(file)
        with quiet(OSError):
            os.rmdir(os.path.dirname(self.door))

    def run(self):
        for tried in range(100):
            folder = f"/tmp/agent-room-{os.getpid()}-{os.urandom(8).hex()}"
            with quiet(FileExistsError):
                os.mkdir(folder, 0o700)
                break
        self.door = f"{folder}/door"
        listener = _socket.socket(_socket.AF_UNIX, _socket.SOCK_SEQPACKET)
        listener.bind(self.door)
        listener.listen()
        outside = os.getpid()
        self.shell = self.called = "bash"  # The one that wrote the command, when it is one that can run it here, and its `$0`.
        with quiet(OSError):
            if os.path.basename(shell := os.readlink(f"/proc/{os.getppid()}/exe")) in ("bash", "zsh"):
                self.shell, self.called = shell, read(f"/proc/{os.getppid()}/cmdline").split("\0")[0] or shell
        self.room = os.fork()
        if not self.room:
            listener.close()
            self.inside(self.door, outside)

        def stopped(*_):
            paused = os.path.exists(f"{slots(self.gitdir)}/paused")
            self.end("agent task: paused. Your work is kept. End your turn." if paused else "")
        for each in (signal.SIGTERM, signal.SIGHUP, signal.SIGINT):
            signal.signal(each, stopped)
        self.noted = self.note()
        room = os.pidfd_open(self.room)
        self.hear(room, None)
        self.hear(listener.fileno(), self.serve)
        seen, look = set(), time.monotonic() + 0.2
        while True:
            for what, _ in self.waits.poll(max(0, look - time.monotonic()) * 1000):
                if what == room:
                    code = os.waitstatus_to_exitcode(os.waitpid(self.room, 0)[1])
                    self.clean()
                    return code if code >= 0 else 128 - code
                if then := self.heard.get(what):
                    with quiet(OSError, ValueError, KeyError):
                        then(what)
            if time.monotonic() >= look:
                look = time.monotonic() + 1
                checkout, copies = os.path.dirname(self.gitdir), slots(self.gitdir)
                if why := whole_check(self.room, copies, checkout, seen):
                    self.end(why, 2)

                def inside(at):  # A worker's copy, and for a subagent also the checkout.
                    number = at[len(copies) + 1:].split("/")[0] if at.startswith(copies + "/") else ""
                    if number.isdigit():
                        return f"{copies}/{number}"
                    return checkout if self.agent and (at + "/").startswith(checkout + "/") else ""
                if why := wasted(below(self.room), inside, self.gitdir):
                    self.end(why, 2)


def ask(args):
    """`agent task` in the room: hand it to the one outside. Exit code 125 when that one says it is not about its project."""
    import json
    import socket
    signal.signal(signal.SIGINT, signal.SIG_DFL)
    with socket.socket(socket.AF_UNIX, socket.SOCK_SEQPACKET) as conn:
        try:
            conn.connect(os.environ["AGENT_ROOM"])
            socket.send_fds(conn, [json.dumps([args, os.getcwd()]).encode()], [0, 1, 2])
            said = conn.recv(16).decode()
        except OSError:
            print("agent task: the command that could run this has ended. Run it as a command of its own.", file=sys.stderr)
            return 1
    return 125 if said == "local" else int(said or 1)


def main(argv):
    mode, rest = argv[0], argv[1:]
    if mode == "door":
        return ask(rest)
    if mode == "only":
        shut(rest[0])
        for name in ("AGENT_ID", "AGENT_ROOM_PID", "AGENT_ROOM_PATHS"):  # Or the tests of a project that uses the harness take these for theirs.
            os.environ.pop(name, None)
        if "AGENT_DOOR" in os.environ:
            os.environ["AGENT_DOOR"] = "check"  # No proof or check is the lead.
        for each in (signal.SIGPIPE, signal.SIGXFSZ):
            signal.signal(each, signal.SIG_DFL)
        os.execv("/bin/sh", ["sh", "-c", rest[1]])
    return Room(*rest).run()


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
