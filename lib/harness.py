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
    return 0 if os.path.isfile(agents_md) and os.access(agent_bin, os.X_OK) else 1


def _cmd_guard(args):
    """PreToolUse hook: redirect raw file reads/searches to `agent`, and refuse what is out of bounds."""
    if args and args[0] in ("-h", "--help"):
        print("usage: agent harness guard  (reads PreToolUse JSON from stdin)")
        return 0
    import json
    import shlex

    try:
        raw = sys.stdin.read()
        if re.search(r'"tool_name"\s*:\s*"(?:Edit|Write|NotebookEdit)"|(?:\b|\\n)(?:git|rm)\b|/agent-harness/', raw):
            sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
            import bounds

            if why := bounds.refuse(json.loads(raw)):
                print(why, file=sys.stderr)
                return 2
        if not raw or not _GUARD_FAST_RE.search(raw):
            return 0
        payload = json.loads(raw)
        if not isinstance(payload, dict) or payload.get("tool_name") != "Bash":
            return 0
        tool_input = payload.get("tool_input")
        command = tool_input.get("command") if isinstance(tool_input, dict) else None
        if not isinstance(command, str) or not command.strip():
            return 0
        if any(tok in command for tok in (">", "<", "$(", "`", "\n")):
            return 0
        if re.search(r"\bpython3?\b.*-c\b", command) and _PY_READER_RE.search(command):
            print("Use 'agent files/find/read' instead of Python file/source readers.", file=sys.stderr)
            return 2
        segments = re.split(r"\s*(?:&&|\|\||;)\s*", command)
    except (OSError, ValueError):
        return 0

    for seg in segments:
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
                print("Use 'agent find REGEX [PATH...]' instead of raw 'git grep'.", file=sys.stderr)
                return 2
            continue

        if prog in _GUARD_FIND_CMDS:
            print(f"Use 'agent find REGEX [PATH...]' instead of raw '{prog}'.", file=sys.stderr)
            return 2

        if prog in _GUARD_READ_CMDS:
            if prog == "tail" and any(
                a in ("-f", "-F", "--follow") or (a.startswith("-") and not a.startswith("--") and ("f" in a or "F" in a))
                for a in rest
            ):
                continue
            print(f"Use 'agent read FILE [START-END]' (or 'agent outline FILE') instead of raw '{prog}'.", file=sys.stderr)
            return 2

        if prog in ("python", "python3"):
            if "-c" in rest:
                c_idx = rest.index("-c")
                code = rest[c_idx + 1] if c_idx + 1 < len(rest) else ""
                if _PY_READER_RE.search(code):
                    print("Use 'agent files/find/read' instead of Python file/source readers.", file=sys.stderr)
                    return 2
            continue

        if prog in ("sed", "gsed"):
            has_n = any(
                a in ("-n", "--quiet", "--silent") or (a.startswith("-") and not a.startswith("--") and "n" in a)
                for a in rest
            )
            has_i = any(a.startswith("-i") or a.startswith("--in-place") for a in rest)
            if has_n and not has_i:
                print(f"Use 'agent read FILE START-END' instead of raw '{prog} -n'.", file=sys.stderr)
                return 2
            continue

    return 0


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
