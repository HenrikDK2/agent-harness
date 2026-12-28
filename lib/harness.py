"""Global session sync, doctor, and doc path verification for agent-harness."""
import os
import platform
import posixpath
import re
import shutil
import stat
import subprocess
import sys

_USAGE = """\
usage:
  agent harness sync [--json|--subagent] [dir]
  agent harness guard
  agent harness doctor
  agent harness check-paths [FILE...]
"""


def _script_root():
    return os.path.dirname(os.path.dirname(os.path.realpath(__file__)))


def _join_doc(base, rel):
    clean = base.rstrip("/")
    if not clean and base.startswith("/"):
        return "/" + rel
    return f"{clean}/{rel}" if clean else rel


def _is_cloud():
    override = os.environ.get("HARNESS_CLOUD", "")
    if override == "1":
        return True
    if override == "0":
        return False
    return os.environ.get("CLAUDE_CODE_REMOTE") == "true"


def _is_t3code():
    override = os.environ.get("HARNESS_T3CODE", "")
    if override == "1":
        return True
    if override == "0":
        return False
    return bool(os.environ.get("T3CODE_THREAD_ID", "").strip())


def _is_rust_repo(project_root):
    override = os.environ.get("HARNESS_RUST", "")
    if override == "1":
        return True
    if override == "0":
        return False
    if not project_root:
        return False
    if os.path.isfile(os.path.join(project_root, "Cargo.toml")):
        return True
    try:
        with os.scandir(project_root) as entries:
            for entry in entries:
                if entry.name.startswith("."):
                    continue
                if entry.is_dir(follow_symlinks=True) and os.path.isfile(os.path.join(entry.path, "Cargo.toml")):
                    return True
    except OSError:
        return False
    return False


def _git_root():
    try:
        proc = subprocess.run(
            ["git", "rev-parse", "--show-toplevel"],
            capture_output=True,
            text=True,
            stdin=subprocess.DEVNULL,
            env=dict(os.environ, GIT_OPTIONAL_LOCKS="0"),
        )
        if proc.returncode == 0 and proc.stdout.strip():
            return proc.stdout.rstrip("\n")
    except OSError:
        pass
    return os.getcwd()


def _git_head(repo_dir):
    if not os.path.exists(os.path.join(repo_dir, ".git")):
        return None
    try:
        proc = subprocess.run(
            ["git", "-C", repo_dir, "rev-parse", "--verify", "HEAD"],
            capture_output=True,
            text=True,
            stdin=subprocess.DEVNULL,
            env=dict(os.environ, GIT_OPTIONAL_LOCKS="0"),
        )
        if proc.returncode == 0 and proc.stdout.strip():
            return proc.stdout.strip()
    except OSError:
        pass
    return None


def _read_regular_text(path):
    flags = os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0)
    fd = os.open(path, flags)
    try:
        st = os.fstat(fd)
        if not stat.S_ISREG(st.st_mode):
            raise ValueError("not a regular file")
        with os.fdopen(fd, "r", encoding="utf-8") as fh:
            fd = -1
            return fh.read()
    finally:
        if fd >= 0:
            os.close(fd)


def _format_workflows(base):
    wf_dir = _join_doc(base, "docs/agents/workflows")
    try:
        with os.scandir(wf_dir) as it:
            files = sorted(
                entry.path for entry in it
                if entry.name.endswith(".md") and not entry.name.startswith(".") and entry.is_file()
            )
    except OSError:
        return ""
    if not files:
        return ""
    lines = ["Workflows (lazy-loaded):"]
    for wf in files:
        title = ""
        try:
            with open(wf, "r", encoding="utf-8", errors="replace") as fh:
                first_line = fh.readline().rstrip("\r\n")
            if first_line.startswith("#"):
                title = first_line.lstrip("#").lstrip(" ")
        except OSError as error:
            print(f"harness sync: warning: could not read {wf}: {error}", file=sys.stderr)
        if not title:
            title = os.path.basename(wf)[:-3]
        display = wf.removeprefix("./")
        lines.append(f"- {title} ({display})")
    return "\n".join(lines) + "\n"


def _cloud_note(base):
    cloud_doc = _join_doc(base, "docs/agents/rules/cloud.md")
    if _is_cloud() and os.path.isfile(cloud_doc):
        return f"Cloud session. Lead only: read {cloud_doc.removeprefix('./')} before dispatch."
    return ""


def _t3code_note(base):
    t3_doc = _join_doc(base, "docs/agents/providers/t3code.md")
    if _is_t3code() and os.path.isfile(t3_doc):
        return f"T3 Code session. Lead only: read {t3_doc.removeprefix('./')} before dispatch."
    return ""


def _rust_note(base, project_root):
    rust_doc = _join_doc(base, "docs/agents/rules/rust.md")
    if _is_rust_repo(project_root) and os.path.isfile(rust_doc):
        return f"Rust repo. Read {rust_doc.removeprefix('./')} before Rust builds or briefs."
    return ""


def _quiet_note(base):
    shared_doc = _join_doc(base, "docs/agents/rules/shared.md")
    if not os.path.isfile(shared_doc):
        return ""
    try:
        with open(shared_doc, "r", encoding="utf-8", errors="replace") as fh:
            text = fh.read()
    except OSError:
        return ""
    prefix = "- **Quiet:** "
    matches = ["Quiet: " + line[len(prefix):].replace("\r", "") for line in text.splitlines() if line.startswith(prefix)]
    return "\n".join(matches)


def _json_safe(text):
    if any(ord(ch) < 32 or ch in ('"', "\\") for ch in text):
        return ""
    return text


def _emit_context(event_name, context):
    if not context:
        print("{}")
        return
    import json
    payload = {"hookSpecificOutput": {"hookEventName": event_name, "additionalContext": context}}
    print(json.dumps(payload, ensure_ascii=False, separators=(",", ":")))


def _sync_fetch(harness_dir):
    if os.environ.get("AGENT_HARNESS_NO_SYNC") == "1" or not os.path.exists(os.path.join(harness_dir, ".git")):
        return
    if not os.access(harness_dir, os.W_OK):
        return
    try:
        st_proc = subprocess.run(
            ["git", "-C", harness_dir, "status", "--porcelain"],
            capture_output=True,
            text=True,
            stdin=subprocess.DEVNULL,
            env=dict(os.environ, GIT_OPTIONAL_LOCKS="0"),
        )
        if st_proc.returncode != 0 or st_proc.stdout.strip():
            return
        subprocess.run(
            ["git", "-C", harness_dir, "fetch", "--quiet", "origin", "main"],
            capture_output=True,
            stdin=subprocess.DEVNULL,
            timeout=5,
            env=dict(os.environ, GIT_TERMINAL_PROMPT="0"),
        )
    except (subprocess.TimeoutExpired, OSError):
        return


def _cmd_sync(args):
    json_out = False
    subagent = False
    target_dir = ""
    i = 0
    while i < len(args):
        arg = args[i]
        if arg == "--json":
            json_out = True
        elif arg == "--subagent":
            subagent = True
            json_out = True
        elif arg in ("-h", "--help"):
            print("usage: agent harness sync [--json|--subagent] [dir]")
            return 0
        elif arg == "--":
            if i + 1 < len(args) and not target_dir:
                target_dir = args[i + 1]
            break
        elif arg.startswith("-"):
            print(f"harness sync: unknown option: {arg}", file=sys.stderr)
            return 2
        elif not target_dir:
            target_dir = arg
        i += 1

    def exit_ok():
        if json_out:
            print("{}")
        return 0

    if not subagent:
        role = os.environ.get("AGENT_ROLE", "")
        if role and role != "lead":
            return exit_ok()
        if os.environ.get("CLAUDE_SUBAGENT") == "1" or os.environ.get("OPENCODE_SUBAGENT") == "1":
            return exit_ok()

    harness_dir = target_dir or _script_root()
    if subagent:
        _emit_context("SubagentStart", _json_safe(_quiet_note(harness_dir)))
        return 0

    project_root = _git_root()
    _sync_fetch(harness_dir)

    quiet = _quiet_note(harness_dir)
    cloud = _cloud_note(harness_dir)
    t3code = _t3code_note(harness_dir)
    rust = _rust_note(harness_dir, project_root)
    if not json_out:
        wf_text = _format_workflows(harness_dir)
        if wf_text:
            sys.stdout.write(wf_text)
        for line in (quiet, cloud, t3code, rust):
            if line:
                print(line)
    else:
        parts = [p for p in (_json_safe(quiet), _json_safe(cloud), _json_safe(t3code), _json_safe(rust)) if p]
        _emit_context("SessionStart", " ".join(parts))
    return 0


def _harness_doc_index(harness_dir):
    base = os.path.join(harness_dir, "docs", "agents")
    rel_set = set()
    by_basename = {}
    if not os.path.isdir(base):
        return rel_set, by_basename
    stack = [("", base)]
    while stack:
        rel_dir, full_dir = stack.pop()
        try:
            with os.scandir(full_dir) as it:
                entries = list(it)
        except OSError:
            entries = []
        for entry in entries:
            rel = f"{rel_dir}/{entry.name}" if rel_dir else entry.name
            try:
                st = os.lstat(entry.path)
            except OSError:
                continue
            if stat.S_ISLNK(st.st_mode):
                continue
            if stat.S_ISDIR(st.st_mode):
                stack.append((rel, entry.path))
            elif stat.S_ISREG(st.st_mode) and entry.name.endswith(".md"):
                rel_set.add(rel)
                by_basename.setdefault(posixpath.basename(rel), []).append(rel)
    for name in by_basename:
        by_basename[name].sort()
    return rel_set, by_basename


def _find_stale_harness_paths(text, harness_dir, *, work_root=None, doc_index=None):
    rel_set, by_basename = _harness_doc_index(harness_dir) if doc_index is None else doc_index
    pattern = re.compile(
        r"(?P<explicit>(?:\.\./|\./)*docs/agents/(?P<erel>[A-Za-z0-9_./<>{},*-]+\.md))(?![A-Za-z0-9_-])"
        r"|(?:^|(?<=[\s`'\"(\[,:]))(?P<short>(?:\.\./|\./)*(?P<srel>(?:rules|roles|checklists|workflows|providers)/[A-Za-z0-9_.<>{},*-]+\.md))(?![A-Za-z0-9_-])"
    )
    findings = []
    for lineno, line in enumerate(text.splitlines(), 1):
        for match in pattern.finditer(line):
            if match.group("explicit") is not None:
                raw = match.group("explicit")
                rel = match.group("erel")
                is_short = False
            else:
                raw = match.group("short")
                rel = match.group("srel")
                is_short = True
            if any(ch in rel for ch in "<>{}*") or ".." in rel.split("/"):
                continue
            rel = posixpath.normpath(rel)
            if rel in rel_set:
                continue
            if rel == "rules/project.md":
                continue
            if work_root:
                local_doc = os.path.join(work_root, "docs", "agents", rel)
                if not os.path.islink(local_doc) and os.path.isfile(local_doc):
                    continue
                if is_short:
                    local_short = os.path.join(work_root, rel)
                    if not os.path.islink(local_short) and os.path.isfile(local_short):
                        continue
            suggestions = by_basename.get(posixpath.basename(rel), [])
            findings.append((lineno, raw, suggestions))
    return findings


def _doctor_path_files(work_root, in_harness_repo):
    found = []
    agents_md = os.path.join(work_root, "AGENTS.md")
    if os.path.isfile(agents_md) and not os.path.islink(agents_md):
        found.append(agents_md)
    if not in_harness_repo:
        docs_root = os.path.join(work_root, "docs")
        agents_docs = os.path.join(docs_root, "agents")
        if not os.path.islink(docs_root) and not os.path.islink(agents_docs) and os.path.isdir(agents_docs):
            stack = [agents_docs]
            while stack:
                cur = stack.pop()
                try:
                    with os.scandir(cur) as it:
                        entries = sorted(it, key=lambda e: e.name)
                except OSError:
                    entries = []
                for entry in entries:
                    try:
                        st = os.lstat(entry.path)
                    except OSError:
                        continue
                    if stat.S_ISLNK(st.st_mode):
                        continue
                    if stat.S_ISDIR(st.st_mode):
                        stack.append(entry.path)
                    elif stat.S_ISREG(st.st_mode) and entry.name.endswith(".md"):
                        found.append(entry.path)
    return found


def _codex_status(home):
    directory = os.environ.get("CODEX_HOME") or os.path.join(home, ".codex")
    try:
        lines = _read_regular_text(os.path.join(directory, "AGENTS.md")).splitlines()
    except FileNotFoundError:
        return "absent"
    except (OSError, ValueError):
        return "unmanaged"
    begin, end = "<!-- agent-harness:begin -->", "<!-- agent-harness:end -->"
    if lines.count(begin) == lines.count(end) == 1 and lines.index(begin) < lines.index(end):
        return "managed"
    return "unmanaged"


def _cmd_doctor(args):
    if args and args[0] in ("-h", "--help"):
        print("usage: agent harness doctor")
        return 0
    if args:
        print(f"harness doctor: unexpected argument '{args[0]}'", file=sys.stderr)
        return 2

    harness_dir = _script_root()
    work_root = _git_root()
    in_harness_repo = os.path.realpath(work_root) == os.path.realpath(harness_dir)

    sha = _git_head(harness_dir) or "untracked"
    print(f"harness_head: {sha} ({harness_dir})")

    agent_on_path = shutil.which("agent")
    expected_bin = os.path.realpath(os.path.join(harness_dir, "bin", "agent"))
    if agent_on_path and os.path.realpath(agent_on_path) == expected_bin:
        print(f"cli: ok ({agent_on_path})")
    elif agent_on_path:
        print(f"cli: different ({agent_on_path} != {expected_bin})")
    else:
        print(f"cli: missing from PATH (link {expected_bin} into ~/.local/bin/agent)")

    home = os.path.expanduser("~")
    xdg_cfg = os.environ.get("XDG_CONFIG_HOME") or os.path.join(home, ".config")
    host_checks = (
        ("claude", os.path.join(home, ".claude", "settings.json")),
        ("opencode", os.path.join(xdg_cfg, "opencode", "opencode.jsonc")),
        ("gemini", os.path.join(home, ".gemini", "config", "hooks.json")),
        ("agents_hooks", os.path.join(home, ".agents", "hooks.json")),
        ("grill_me", os.path.join(home, ".agents", "skills", "grill-me")),
    )
    host_status = [f"{name}={'ok' if os.path.exists(p) else 'absent'}" for name, p in host_checks]
    host_status.append(f"codex={_codex_status(home)}")
    print(f"global_hosts: {' '.join(host_status)}")

    print(f"tools: rg={'ok' if shutil.which('rg') else 'missing'}")

    harness_docs_dir = os.path.join(harness_dir, "docs", "agents")
    if os.path.isdir(harness_docs_dir):
        doc_index = _harness_doc_index(harness_dir)
        scan_files = _doctor_path_files(work_root, in_harness_repo)
        if scan_files:
            findings = []
            for path in scan_files:
                rel = os.path.relpath(path, work_root)
                try:
                    text = _read_regular_text(path)
                except (OSError, ValueError):
                    continue
                for lineno, raw, suggestions in _find_stale_harness_paths(
                    text, harness_dir, work_root=work_root, doc_index=doc_index
                ):
                    hint = f" -> {', '.join(suggestions)}" if suggestions else ""
                    findings.append(f"{rel}:{lineno}: {raw}{hint}")
            if findings:
                print(f"warn: harness_paths: stale references ({'; '.join(findings)}; run agent harness check-paths)")
            else:
                print("harness_paths: ok")

    if _is_rust_repo(work_root):
        def tool_state(cmd, label):
            return f"{label}=ok" if shutil.which(cmd) else f"{label}=missing"

        linker = tool_state("mold", "mold") if platform.system() == "Linux" else tool_state("lld", "lld")
        rust_doc = os.path.join(harness_dir, "docs", "agents", "rules", "rust.md")
        print(
            f"rust_tools: {tool_state('sccache', 'sccache')} {linker} "
            f"{tool_state('cargo-nextest', 'nextest')} (guide: {rust_doc})"
        )

    return 0


def _cmd_check_paths(args):
    files = []
    parsing_opts = True
    for arg in args:
        if parsing_opts and arg in ("-h", "--help"):
            print("usage: agent harness check-paths [FILE...]")
            return 0
        if parsing_opts and arg == "--":
            parsing_opts = False
            continue
        if parsing_opts and arg.startswith("-") and arg != "-":
            print(f"harness check-paths: unknown option '{arg}'", file=sys.stderr)
            return 2
        files.append(arg)

    harness_dir = _script_root()
    work_root = _git_root()
    if not os.path.isdir(os.path.join(harness_dir, "docs", "agents")):
        print(f"harness check-paths: could not locate docs/agents under {harness_dir}", file=sys.stderr)
        return 1

    doc_index = _harness_doc_index(harness_dir)
    sources = []
    if not files:
        sources.append(("<stdin>", sys.stdin.read()))
    else:
        for item in files:
            if item == "-":
                sources.append(("<stdin>", sys.stdin.read()))
                continue
            try:
                content = _read_regular_text(item)
            except (OSError, ValueError) as error:
                print(f"harness check-paths: {item}: {error}", file=sys.stderr)
                return 2
            sources.append((item, content))

    findings = []
    for label, content in sources:
        for lineno, raw, suggestions in _find_stale_harness_paths(
            content, harness_dir, work_root=work_root, doc_index=doc_index
        ):
            hint = f" (did you mean {', '.join(suggestions)}?)" if suggestions else ""
            findings.append(f"{label}:{lineno}: stale harness path '{raw}'{hint}")

    if findings:
        for line in findings:
            print(line, file=sys.stderr)
        return 1
    print("harness_paths: ok")
    return 0


_GUARD_READ_CMDS = frozenset({"cat", "head", "tail", "nl", "bat", "batcat", "less", "more"})
_GUARD_FIND_CMDS = frozenset({"grep", "egrep", "fgrep", "rg", "ripgrep", "ag", "ack"})
_GUARD_FAST_RE = re.compile(
    r"\b(?:cat|head|tail|nl|bat(?:cat)?|less|more|g?sed|grep|egrep|fgrep|rg|ripgrep|ag|ack)\b"
)


def _cmd_guard(args):
    """Claude Code PreToolUse Bash hook: redirect raw file reads/searches to `agent`."""
    if args and args[0] in ("-h", "--help"):
        print("usage: agent harness guard  (reads PreToolUse JSON from stdin)")
        return 0
    import json
    import shlex

    try:
        raw = sys.stdin.read()
        if not raw or not _GUARD_FAST_RE.search(raw):
            return 0
        payload = json.loads(raw)
        if not isinstance(payload, dict) or payload.get("tool_name") != "Bash":
            return 0
        tool_input = payload.get("tool_input")
        command = tool_input.get("command") if isinstance(tool_input, dict) else None
        if not isinstance(command, str) or not command.strip():
            return 0
        # Leave pipelines, redirects, heredocs, subshells, and compound commands alone.
        if any(tok in command for tok in ("|", ">", "<", "$(", "`", "&&", "||", ";", "\n")):
            return 0
        tokens = shlex.split(command)
    except (OSError, ValueError):
        return 0

    # Skip leading env assignments (e.g. LC_ALL=C grep ...)
    idx = 0
    while idx < len(tokens) and "=" in tokens[idx] and not tokens[idx].startswith("-"):
        key = tokens[idx].split("=", 1)[0]
        if key and (key[0].isalpha() or key[0] == "_") and all(c.isalnum() or c == "_" for c in key):
            idx += 1
        else:
            break
    if idx >= len(tokens):
        return 0

    prog = os.path.basename(tokens[idx])
    rest = tokens[idx + 1:]

    if prog == "git":
        # Only intercept plain `git grep` (leave `git show`, `git diff`, etc. alone).
        j = 0
        while j < len(rest):
            if rest[j] in ("-C", "-c") and j + 1 < len(rest):
                j += 2
            elif rest[j].startswith("-"):
                j += 1
            else:
                break
        if j < len(rest) and rest[j] == "grep":
            print("Use 'agent find REGEX [PATH...]' instead of raw 'git grep'.", file=sys.stderr)
            return 2
        return 0

    if prog in _GUARD_FIND_CMDS:
        print(f"Use 'agent find REGEX [PATH...]' instead of raw '{prog}'.", file=sys.stderr)
        return 2

    if prog in _GUARD_READ_CMDS:
        if prog == "tail" and any(a in ("-f", "-F", "--follow") or (a.startswith("-") and not a.startswith("--") and ("f" in a or "F" in a)) for a in rest):
            return 0
        print(f"Use 'agent read FILE [START-END]' (or 'agent outline FILE') instead of raw '{prog}'.", file=sys.stderr)
        return 2

    if prog in ("sed", "gsed"):
        # Only intercept read-only `-n` line printing; never block in-place `-i` edits.
        has_n = any(a in ("-n", "--quiet", "--silent") or (a.startswith("-") and not a.startswith("--") and "n" in a) for a in rest)
        has_i = any(a.startswith("-i") or a.startswith("--in-place") for a in rest)
        if has_n and not has_i:
            print(f"Use 'agent read FILE START-END' instead of raw '{prog} -n'.", file=sys.stderr)
            return 2
        return 0

    return 0


def main(argv=None):
    args = list(sys.argv[1:] if argv is None else argv)
    if not args:
        sys.stderr.write(_USAGE)
        return 2
    cmd, rest = args[0], args[1:]
    if cmd in ("-h", "--help"):
        sys.stdout.write(_USAGE)
        return 0
    if cmd == "sync":
        return _cmd_sync(rest)
    if cmd == "guard":
        return _cmd_guard(rest)
    if cmd == "doctor":
        return _cmd_doctor(rest)
    if cmd == "check-paths":
        return _cmd_check_paths(rest)
    print(f"harness: unknown subcommand '{cmd}'", file=sys.stderr)
    sys.stderr.write(_USAGE)
    return 2


if __name__ == "__main__":
    sys.exit(main())
