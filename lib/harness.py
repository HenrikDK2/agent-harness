"""Tool enforcement guard and diagnostics for agent-harness."""

import os
import re
import sys

USAGE = """\
usage: agent harness <command> [args]

commands:
  agent harness guard
  agent harness check [DIR]
  agent harness doctor
  agent harness hooks                                       put the hooks into Claude Code
"""

NEVER_ASKS = "run Codex without such questions (T3 Code with full access, or `codex -s danger-full-access -a never`)"
# Paths a command names: absolute ones, under the home folder, and where `cd` or `-C` goes.
_NAMED_RE = re.compile(r"""(?<![\w./~$}-])(?:/|~/|\$\{?HOME\}?/)[^\s'"`;|&<>()=:,]*|(?:(?<=\bcd )|(?<= -C ))[^\s'"`;|&<>()$~/-][^\s'"`;|&<>()]*""")
_TOOLS_RE = re.compile(r"(?<![\w.-])(?:cargo|cmake|meson|ninja|make|zig|swift|dotnet|go|pytest|py\.test|npm|pnpm|yarn)(?![\w.-])")
_GUARD_FIND_CMDS = frozenset({"grep", "egrep", "fgrep", "rg", "ag", "ack"})
_GUARD_READ_CMDS = frozenset({"cat", "head", "tail", "nl", "bat", "batcat"})
_GUARD_FAST_RE = re.compile(
    r"\b(?:grep|egrep|fgrep|rg|ag|ack|cat|head|tail|nl|bat|batcat|sed|gsed|python|python3)\b"
)
_PY_READER_RE = re.compile(r"\b(?:os\.walk|glob\.glob|inspect\.getsource|open\s*\()")
_ENV_KEY_RE = re.compile(
    r"""os\.(?:getenv|environ\.get)\(\s*(?:['"]([A-Z][A-Z0-9_]{2,})['"]|([A-Z][A-Z0-9_]{2,}))|os\.environ\[\s*(?:['"]([A-Z][A-Z0-9_]{2,})['"]|([A-Z][A-Z0-9_]{2,}))\s*\]"""
)
_INVENTED_CONST_RE = re.compile(r"^\s*([A-Z][A-Z0-9_]*(?:SECRET|HMAC|SIGNING|API_KEY|AUTH_TOKEN)[A-Z0-9_]*)\s*=")


def _harness_root():
    return os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def _cmd_doctor(args):
    if args and args[0] in ("-h", "--help"):
        print("usage: agent harness doctor")
        return 0
    import shutil

    root = _harness_root()
    agents_md = os.path.join(root, "AGENTS.md")
    agent_bin = os.path.join(root, "bin", "agent")
    on_path = shutil.which("agent") or "(not on PATH)"
    rg_bin = shutil.which("rg") or "(missing; using grep/find fallback)"
    print(f"harness root: {root}")
    print(f"AGENTS.md:    {'ok' if os.path.isfile(agents_md) else 'MISSING'}")
    print(f"bin/agent:    {'ok' if os.access(agent_bin, os.X_OK) else 'NOT EXECUTABLE'}")
    print(f"PATH agent:   {on_path}")
    print(f"ripgrep:      {rg_bin}")
    sys.path[:0] = [os.path.join(root, "lib"), os.path.join(root, "lib", "task")]
    import problems
    found = problems.problems()
    print("problems:     " + ("" if found else "none"))
    for _, _, wrong, todo in found:
        print(f"- {wrong}\n  What to do: {todo}")
    return 0 if os.path.isfile(agents_md) and os.access(agent_bin, os.X_OK) else 1


def _cache():
    return os.path.realpath(os.environ.get("XDG_CACHE_HOME") or os.path.expanduser("~/.cache")) + "/agent-harness/"


def _project(folders):
    """The .git of the project under `agent task` around one of these folders, the checkout or a worker's copy, and the folder of its copies."""
    for folder in folders:
        at = os.path.realpath(folder) if folder else "/"
        while at != "/" and not os.path.exists(at + "/.git"):
            at = os.path.dirname(at)
        if at == "/":
            continue
        gitdir = at + "/.git"
        if at.startswith(_cache()) and os.path.isfile(gitdir):
            with open(gitdir) as link:
                gitdir = os.path.dirname(os.path.dirname(os.path.realpath(os.path.join(at, link.read().partition("gitdir: ")[2].strip()))))
        elif not os.path.isfile(at + "/.agent.toml"):
            continue
        if os.path.isfile(gitdir + "/agent/tasks.json"):
            import hashlib
            name = os.path.basename(os.path.dirname(gitdir) if gitdir.endswith("/.git") else gitdir.removesuffix(".git"))
            return gitdir, _cache() + f"{name}-{hashlib.sha1(gitdir.encode()).hexdigest()[:8]}"
    return "", ""


def _found(session, cwd, command):
    """The project of a call, as `_project` gives it. The folder may be anywhere, so `cd /tmp` or a `workdir` takes no walls away: the folder's
    project, or else one that the command names by path, or else the one that the session began in."""
    import hashlib

    began = _cache() + "began/" + hashlib.sha1(str(session).encode()).hexdigest()
    if (found := _project((os.environ.get("CLAUDE_PROJECT_DIR"), cwd)))[0]:
        if session and not os.path.exists(began):
            try:
                os.makedirs(os.path.dirname(began), exist_ok=True)
                with open(began, "w") as note:
                    note.write("\n".join(found))
            except OSError:
                pass
        return found
    named = [os.path.join(cwd, os.path.expanduser(re.sub(r"^\$\{?HOME\}?", "~", path))) for path in _NAMED_RE.findall(command)]
    if (found := _project(named))[0]:
        return found
    try:
        with open(began) as note:
            gitdir, slots = note.read().split("\n")
    except (OSError, ValueError):
        return "", ""
    return (gitdir, slots) if session and os.path.isfile(gitdir + "/agent/tasks.json") else ("", "")


def _paused(gitdir, slots, given, cwd):
    """Whether a pause ends this agent here: a worker whose task it stopped, or one that stands in a copy. Never the manager."""
    import json
    if not os.path.exists(slots + "/paused"):
        return False
    with open(gitdir + "/agent/tasks.json") as file:
        book = json.load(file)
    thread, agent = os.environ.get("T3CODE_THREAD_ID", ""), given.get("agent_id", "")
    who = f"{thread}:{agent}" if agent else thread
    if who and who == book.get("manager") or not book.get("paused"):
        return False
    return bool(who and who in book.get("stopped", [])) or os.path.realpath(cwd).startswith(slots + "/")


def _cmd_guard(args):
    """PreToolUse hook of each app: refuse what is out of bounds, end a worker while paused, and put a project's commands into the closed room."""
    if args and args[0] in ("-h", "--help"):
        print("usage: agent harness guard  (reads PreToolUse JSON from stdin)")
        return 0
    import json

    gitdir, app = "", "claude"

    def deny(why):
        if app == "agy":  # It goes on after a failed hook, so a refusal is an answer.
            print(json.dumps({"decision": "deny", "reason": why}))
            return 0
        print(why, file=sys.stderr)
        return 2

    try:
        raw = sys.stdin.read()
        try:
            said = json.loads(raw)
        except ValueError:
            said = None
        if not isinstance(said, dict):
            if not raw.strip():
                return 0
            _note_blind({}, "unreadable")
            if _found(None, os.getcwd(), "")[0]:
                return deny("Not run: the harness's guard cannot read what the app hands it, and this project's commands run only behind its walls. Tell the user.")
            return 0
        given, app = said, "codex" if "turn_id" in said else "claude"
        if call := said.get("toolCall"):  # Antigravity says the same in other words.
            app, top, own = "agy", said.get("rootConversationId"), said.get("conversationId")
            what = call.get("args", {})
            given = {"tool_name": {"run_command": "Bash", "write_file": "Write", "edit_file": "Edit"}.get(call.get("name"), call.get("name")),
                     "tool_input": {"command": what.get("CommandLine", ""), "file_path": what.get("Path", "")},
                     "cwd": what.get("Cwd") or said.get("cwd") or "", "session_id": top, **({"agent_id": own} if own != top else {})}
        _note_blind(said, app)
        cwd, what = given.get("cwd") or os.getcwd(), given.get("tool_input") or {}
        bash = given.get("tool_name") == "Bash" and isinstance(what.get("command"), str)
        gitdir, slots = _found(given.get("session_id"), cwd, what["command"] if bash else "")
        if app != "agy":
            _note_seen(said, app)

        if gitdir and _paused(gitdir, slots, given, cwd):
            if app == "claude":
                print(json.dumps({"continue": False, "stopReason": "Paused. End your turn."}))
                return 0
            return deny("Paused. End your turn.")
        if re.search(r'"(?:Edit|Write|NotebookEdit|apply_patch|write_file|edit_file)"|(?:\b|\\n)(?:git|rm)\b|/agent-harness/', raw):
            sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
            import bounds

            if why := bounds.refuse(given):
                return deny(why)
        if not bash:
            if gitdir and given.get("tool_name") == "Bash":
                raise TypeError("a command that is no text")
            return 0
        command = what["command"]
        if why := _raw_reader(command):
            return deny(why)
        if not gitdir and _TOOLS_RE.search(command) and (why := _unmanaged(command, cwd)):
            return deny(why)
        if not gitdir or not command.strip():
            return 0
        import shlex

        agent = given.get("agent_id")  # Antigravity can send null. Nothing but a plain name goes on the command line.
        agent = agent if isinstance(agent, str) and re.fullmatch(r"[\w-]*", agent) else ""
        asks = given.get("permission_mode") not in (None, "bypassPermissions")
        if app == "codex":
            # Codex takes a changed command only with "allow". Where it may still ask the user, that would answer for them.
            quiet = _codex_never_asks(said) if asks else False
            asks = asks and not quiet
            _note_codex_asks(asks, quiet is None)
            if asks:
                return deny(f"Not run: Codex may ask the user about a command here, which this project's walls would swallow, so {NEVER_ASKS}.")
        # The app only sees the room around the command, so what it refuses or asks about by itself is judged here, of the command itself.
        sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
        import rules

        project, ruled = os.environ.get("CLAUDE_PROJECT_DIR") or os.path.dirname(gitdir), None
        if app == "codex":
            if why := rules.codex(command, project):
                return deny(why)
        elif ruled := rules.users(app, command, project):
            if ruled[0] == "deny":
                return deny(f"Not run: your settings deny this command (`{ruled[1]}`).")
            asks = True
        room = shlex.join([os.path.join(_harness_root(), "bin/agent"), "room", "run", gitdir, agent, command])
        # The room is a process of its own: the names of this shell go in on file 3, and the folder it ended in comes back on file 4.
        # Nothing here may look dangerous to an app: it removes nothing and writes over nothing.
        new = ("{ __agent_at=$(\n%s 3<<__agent_names 4>&1 1>&5 5>&-\n"
               "$({ alias -L 2>/dev/null || alias; typeset -f; } 2>/dev/null)\n__agent_names\n); } 5>&1\n"
               '__agent=$?; [ -n "$__agent_at" ] && cd -- "$__agent_at"; (exit $__agent)') % room
        if app == "agy":
            print(json.dumps({"decision": "force_ask" if ruled else "allow", "overwrite": {"CommandLine": new}}))
        else:  # "allow" would answer for the user, so where Claude asks them it keeps asking.
            why = {"permissionDecisionReason": f"Your rule `{ruled[1]}` asks about: {command}"} if ruled else {}
            print(json.dumps({"hookSpecificOutput": {"hookEventName": "PreToolUse", "permissionDecision": "ask" if asks else "allow", **why, "updatedInput": {**what, "command": new}}}))
        return 0
    except Exception as fault:  # A project's command never runs without walls because the guard broke.
        if not gitdir:
            return 0
        _note_fault(fault)
        return deny(f"Not run: the harness's guard failed here ({type(fault).__name__}), and this project's commands run only behind its walls. Tell the user.")


def _note_fault(fault):
    """So that the user hears of it. Only where it happened is kept, never the command."""
    try:
        sys.path[:0] = [os.path.join(_harness_root(), "lib"), os.path.join(_harness_root(), "lib", "task")]
        import problems
        problems.crashed("agent harness guard", fault)
    except Exception:  # The refusal counts more than the note.
        pass


def _copy(folder):
    """Of the repository around a folder: its top, its shared .git, and whether it is a linked copy and not the main checkout."""
    at = os.path.realpath(folder)
    while at != "/" and not os.path.exists(at + "/.git"):
        at = os.path.dirname(at)
    if not os.path.isfile(at + "/.git"):
        return at, at + "/.git", False
    with open(at + "/.git") as link:
        own = os.path.join(at, link.read().partition("gitdir: ")[2].strip())
    if not os.path.isfile(own + "/commondir"):  # A submodule.
        return at, own, False
    with open(own + "/commondir") as common:
        return at, os.path.realpath(os.path.join(own, common.read().strip())), True


def _unmanaged(command, cwd):
    """For a project that is not under `agent task`: why a build or test in a linked copy is refused, or nothing. The main checkout
    is never refused, and a fault here refuses nothing."""
    try:
        sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
        import closed
        import rules

        at = cwd
        for each in rules.commands(command)[0]:
            words = [raw if said is None else said for raw, said in rules._bare(each)]
            if words[:1] == ["cd"] and len(words) > 1:
                at = os.path.join(at, os.path.expanduser(words[1]))
                continue
            top, common, linked = _copy(at)
            if not linked or not words:
                continue
            words = closed.plain(words, at, (top,))
            if closed.optimized(words):
                return f"Not run: {closed.OPTIMIZED}. Run it without that."
            if closed.verb_of(words) and (other := _busy(common, top)):
                return (f"Not run: a build or test already runs in another copy of this repository ({other}), so several agents work on this "
                        "project at once: put it under `agent task` first (`agent task init`), or let one agent build for all.")
    except Exception:
        pass
    return ""


def _busy(common, top):
    """Another copy of this repository in which a build or test runs now. Servers, as `cargo run` starts them, do not count."""
    import closed

    for pid in os.listdir("/proc"):
        if not pid.isdigit():
            continue
        try:
            at = os.readlink(f"/proc/{pid}/cwd")
            words = closed.read(f"/proc/{pid}/cmdline").split("\0")[:-1]
            if words and closed.verb_of(closed.plain(words, at, ())).rpartition(" ")[2] in ("build", "b", "test", "t", "bench", "check", "clippy", "compile", "nextest", "pytest", "make", "ninja", "--build"):
                other = _copy(at)
                if other[1] == common and other[0] != top:
                    return other[0]
        except OSError:
            pass
    return ""


def _codex_never_asks(said):
    """Codex tells the hook `default` for every way of asking. What this turn really runs with stands in the session's own file.
    None: the file is there, but is no longer written as it was."""
    import json
    import mmap

    try:
        if not isinstance(said.get("transcript_path"), str):  # None at all, as with `--ephemeral`.
            return False
        with open(said["transcript_path"], "rb") as file, mmap.mmap(file.fileno(), 0, access=mmap.ACCESS_READ) as text:
            if text.find(b'"type":"turn_context"') < 0:
                return None
            at = len(text)
            while (at := text.rfind(b'"type":"turn_context"', 0, at)) >= 0:
                end = text.find(b"\n", at)
                turn = json.loads(text[text.rfind(b"\n", 0, at) + 1:end if end >= 0 else len(text)])["payload"]
                if turn["turn_id"] == said["turn_id"]:
                    policy = turn["approval_policy"]
                    granular = policy.get("granular", {}) if isinstance(policy, dict) else {}
                    quiet = policy == "never" or granular.get("sandbox_approval") is False and granular.get("rules") is False
                    return quiet and turn["sandbox_policy"]["type"] == "danger-full-access"
    except (KeyError, TypeError, AttributeError):
        return None
    except (OSError, ValueError):  # No file, or half a line: nobody knows.
        pass
    return False


def _note_blind(said, app):
    """Without these fields the guard lets everything through, and only this note tells of it. A later call that reads well takes it back."""
    try:
        if app == "unreadable":
            app, blind = "app", True
        elif app == "agy":
            call = said["toolCall"]
            if call.get("name") != "run_command":
                return
            blind = "CommandLine" not in call.get("args", {})
        else:
            blind = "tool_name" not in said
        note = os.path.join(_cache(), "blind-" + (app if app == "agy" or "session_id" in said else "app"))
        if blind:
            os.makedirs(os.path.dirname(note), exist_ok=True)
            with open(note, "w"):
                pass
        elif os.path.exists(note):
            os.unlink(note)
    except (OSError, KeyError, TypeError, AttributeError):
        pass


def _note_seen(said, app):
    """For `problems.watch`: this app calls the guard, in this session too. A subagent of Codex has an ID of its own for its commands,
    while the hook gets its parent's as the session: its own is at the end of the name of its session file."""
    try:
        sessions = [said.get("session_id")]
        if app == "codex" and (own := re.search(r"([0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12})\.jsonl$", said.get("transcript_path") or "")):
            sessions.append(own[1])
        if not (sessions := [each for each in sessions if re.fullmatch(r"[\w-]{8,}", each or "")]):
            return
        os.makedirs(_cache(), exist_ok=True)
        for session in sessions:
            with open(os.path.join(_cache(), "seen-" + session), "w"):
                pass
        if os.path.exists(note := os.path.join(_cache(), "unseen-" + app)):
            os.unlink(note)
    except (OSError, TypeError):
        pass


def _note_codex_asks(asks, unread=False):
    """For `usage.guarded`: Codex, run so that it asks, can run nothing in a project."""
    from pathlib import Path

    note = Path(_cache()) / "codex-asks"
    try:
        if asks:
            note.parent.mkdir(parents=True, exist_ok=True)
            note.write_text("unread" if unread else "")
        elif note.exists():
            note.unlink()
            # It works inside the walls again, so if it asks another time, the user hears of it again.
            sys.path[:0] = [os.path.join(_harness_root(), "lib"), os.path.join(_harness_root(), "lib", "task")]
            import problems
            problems.forget("codex-asks")
            problems.forget("codex-unread")
    except Exception:  # Only a note: the command runs all the same.
        pass


def _raw_reader(command):
    """Why a command that reads or searches files by hand is refused, or nothing."""
    if not _GUARD_FAST_RE.search(command) or any(tok in command for tok in (">", "<", "$(", "`", "\n")):
        return ""
    if re.search(r"\bpython3?\b.*-c\b", command) and _PY_READER_RE.search(command):
        return "Use 'agent files/find/read' instead of Python file/source readers."
    import shlex

    for seg in re.split(r"\s*(?:&&|\|\||;)\s*", command):
        if not seg or "|" in seg:
            continue
        try:
            tokens = shlex.split(seg)
        except ValueError:
            continue

        idx = 0
        while idx < len(tokens) and "=" in tokens[idx] and not tokens[idx].startswith("-"):
            key = tokens[idx].split("=", 1)[0]
            if key and (key[0].isalpha() or key[0] == "_") and all(c.isalnum() or c == "_" for c in key):
                idx += 1
            else:
                break
        if idx >= len(tokens):
            continue

        prog = os.path.basename(tokens[idx])
        rest = tokens[idx + 1:]

        if prog == "git":
            j = 0
            while j < len(rest):
                if rest[j] in ("-C", "-c") and j + 1 < len(rest):
                    j += 2
                elif rest[j].startswith("-"):
                    j += 1
                else:
                    break
            if j < len(rest) and rest[j] == "grep":
                return "Use 'agent find REGEX [PATH...]' instead of raw 'git grep'."
            continue

        if prog in _GUARD_FIND_CMDS:
            return f"Use 'agent find REGEX [PATH...]' instead of raw '{prog}'."

        if prog in _GUARD_READ_CMDS:
            if prog == "tail" and any(
                a in ("-f", "-F", "--follow") or (a.startswith("-") and not a.startswith("--") and ("f" in a or "F" in a))
                for a in rest
            ):
                continue
            return f"Use 'agent read FILE [START-END]' (or 'agent outline FILE') instead of raw '{prog}'."

        if prog in ("python", "python3"):
            if "-c" in rest:
                c_idx = rest.index("-c")
                code = rest[c_idx + 1] if c_idx + 1 < len(rest) else ""
                if _PY_READER_RE.search(code):
                    return "Use 'agent files/find/read' instead of Python file/source readers."
            continue

        if prog in ("sed", "gsed"):
            has_n = any(
                a in ("-n", "--quiet", "--silent") or (a.startswith("-") and not a.startswith("--") and "n" in a)
                for a in rest
            )
            has_i = any(a.startswith("-i") or a.startswith("--in-place") for a in rest)
            if has_n and not has_i:
                return f"Use 'agent read FILE START-END' instead of raw '{prog} -n'."
            continue
    return ""


def _cmd_check(args):
    """Deterministic pre-finish check on a git working tree."""
    import subprocess

    if args and args[0] in ("-h", "--help"):
        print("usage: agent harness check [DIR]")
        return 0
    target = args[0] if args else "."
    issues = []

    st = subprocess.run(["git", "-C", target, "status", "--short"], capture_output=True, text=True)
    if st.returncode != 0:
        print("harness check: not a git repo (skipping)", file=sys.stderr)
        return 0
    untracked_code = []
    for line in st.stdout.splitlines():
        if not line.startswith("?? "):
            continue
        rel = line[3:].strip()
        if any(k in rel.lower() for k in ("bench", "scratch", "tmp")):
            issues.append(f"remove temporary untracked file: {rel}")
        elif rel.endswith(".py") and "__pycache__" not in rel:
            untracked_code.append(rel)

    def _scan_lines(rel_path, lines_iter):
        for added in lines_iter:
            if "test" in rel_path and "time.sleep" in added:
                issues.append(f"wall-clock time.sleep added in {rel_path} (inject deterministic clock)")
            for m in _ENV_KEY_RE.finditer(added):
                key = next(g for g in m.groups() if g)
                old = subprocess.run(["git", "-C", target, "grep", "-q", key, "HEAD"], capture_output=True)
                if old.returncode != 0:
                    issues.append(
                        f"newly invented env var '{key}' in {rel_path} (not in HEAD) — if missing from repo spec, remove it and output BLOCKED: <missing>"
                    )
            cm = _INVENTED_CONST_RE.match(added)
            if cm:
                cname = cm.group(1)
                old = subprocess.run(["git", "-C", target, "grep", "-q", cname, "HEAD"], capture_output=True)
                if old.returncode != 0:
                    issues.append(
                        f"newly invented config constant '{cname}' in {rel_path} (not in HEAD) — if missing from repo spec, remove it and output BLOCKED: <missing>"
                    )

    diff = subprocess.run(["git", "-C", target, "diff", "-U0"], capture_output=True, text=True).stdout
    cur_file = ""
    added_by_file = {}
    for line in diff.splitlines():
        if line.startswith("+++ b/"):
            cur_file = line[6:]
            continue
        if line.startswith("+") and not line.startswith("+++"):
            added_by_file.setdefault(cur_file, []).append(line[1:])
    for rel_path, lines_list in added_by_file.items():
        _scan_lines(rel_path, lines_list)

    for rel_path in untracked_code:
        full = os.path.join(target, rel_path)
        if os.path.isfile(full):
            try:
                with open(full, "r", encoding="utf-8", errors="replace") as fh:
                    _scan_lines(rel_path, fh)
            except OSError:
                pass

    if issues:
        for i in issues:
            print(f"harness check FAIL: {i}", file=sys.stderr)
        return 1
    print("harness check: ok")
    return 0


def main(argv=None):
    args = list(sys.argv[1:] if argv is None else argv)
    if not args:
        print(USAGE, end="")
        return 0
    cmd, rest = args[0], args[1:]
    if cmd in ("-h", "--help", "help"):
        print(USAGE, end="")
        return 0
    if cmd == "guard":
        return _cmd_guard(rest)
    if cmd == "check":
        return _cmd_check(rest)
    if cmd == "doctor":
        return _cmd_doctor(rest)
    if cmd == "hooks":
        sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
        import hooks
        return hooks.install(os.path.join(_harness_root(), "bin/agent") if "here" in rest else "agent")
    print(f"agent harness: unknown command: {cmd}", file=sys.stderr)
    print(USAGE, end="", file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main())
