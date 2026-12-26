"""Unified session sync (with local Claude compaction merge) and harness doctor."""
import os
import sys

_GIT_ENV_OVERRIDES = (
    "GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR", "GIT_CEILING_DIRECTORIES",
    "GIT_INDEX_FILE", "GIT_OBJECT_DIRECTORY", "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_DISCOVERY_ACROSS_FILESYSTEM",
)

AGENT_SHIM_SHA256 = "decaece0b68d123825531b33c0e7c06812ac64e7321c2aa6219eaef608187861"
LEGACY_BRANCH_SHIM_SHA256S = frozenset({
    "c8125737cb706e633e9d8176c6a098f3a360aca75c2e7c78cbc44388390add46",
    "2440e6695c56f7ea272f58a6cfc0588b03f8be0f91b40b589e9371b73cc110db",
})
LOCAL_COMPACTION = {
    "autoCompactWindow": 300000,
    "modelSettings": {"claude-haiku-5-5": {"autoCompactWindow": 90000}},
}
LOCAL_SETTINGS_REL = ".claude/settings.local.json"

_USAGE = """\
usage:
  bin/agent harness sync [--json|--subagent] [dir]
  bin/agent harness doctor
  bin/agent harness check-paths [FILE...]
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
                first_line = fh.readline()
            first_line = first_line.rstrip("\r\n")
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


def _read_regular_text(path):
    import stat
    flags = os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0)
    fd = os.open(path, flags)
    try:
        st = os.fstat(fd)
        if not stat.S_ISREG(st.st_mode):
            raise ValueError("not a regular file")
        with os.fdopen(fd, "r", encoding="utf-8") as fh:
            fd = -1
            return fh.read(), st
    finally:
        if fd >= 0:
            os.close(fd)


def _apply_local_compaction(target):
    """Merge local Claude compaction defaults into the main checkout's settings.local.json."""
    import json
    import secrets
    import stat
    import subprocess
    try:
        proc = subprocess.run(
            ["git", "-C", target, "rev-parse", "--git-common-dir"],
            capture_output=True,
            text=True,
            stdin=subprocess.DEVNULL,
        )
        if proc.returncode != 0:
            return False
        common_raw = proc.stdout.strip()
        if not common_raw:
            return False
        common = os.path.abspath(os.path.join(target, common_raw))
        root = os.path.dirname(common) if os.path.basename(common) == ".git" else target
        cfg_path = os.path.join(root, LOCAL_SETTINGS_REL)
        cfg_dir = os.path.dirname(cfg_path)
        if os.path.islink(cfg_dir) or os.path.islink(cfg_path):
            return False
        mode = 0o600
        if os.path.lexists(cfg_path):
            raw, st = _read_regular_text(cfg_path)
            settings = json.loads(raw)
            mode = stat.S_IMODE(st.st_mode)
        else:
            settings = {}
        if not isinstance(settings, dict) or "autoCompactWindow" in settings:
            return False

        raw_models = settings.get("modelSettings")
        models = dict(raw_models) if isinstance(raw_models, dict) else {}
        merged = {**settings, **LOCAL_COMPACTION, "modelSettings": models}
        for model, own in LOCAL_COMPACTION["modelSettings"].items():
            raw_existing = models.get(model)
            existing = raw_existing if isinstance(raw_existing, dict) else {}
            models[model] = {**own, **existing}

        ignored = subprocess.run(
            ["git", "-C", root, "check-ignore", "-q", LOCAL_SETTINGS_REL],
            capture_output=True,
            stdin=subprocess.DEVNULL,
        )
        if ignored.returncode != 0:
            info_dir = os.path.join(common, "info")
            exclude = os.path.join(info_dir, "exclude")
            if not os.path.islink(info_dir) and not os.path.islink(exclude):
                os.makedirs(info_dir, exist_ok=True)
                prior = ""
                if os.path.lexists(exclude):
                    prior, _ = _read_regular_text(exclude)
                if LOCAL_SETTINGS_REL not in prior.splitlines():
                    ex_flags = os.O_WRONLY | os.O_CREAT | os.O_APPEND | getattr(os, "O_NOFOLLOW", 0)
                    ex_fd = os.open(exclude, ex_flags, 0o644)
                    with os.fdopen(ex_fd, "a", encoding="utf-8") as exfh:
                        exfh.write(f"\n{LOCAL_SETTINGS_REL}\n")

        os.makedirs(cfg_dir, exist_ok=True)
        content = json.dumps(merged, indent=2) + "\n"
        for attempt in range(9):
            draft = f"{cfg_path}.{os.getpid()}.{secrets.token_hex(4)}.tmp"
            try:
                draft_fd = os.open(draft, os.O_CREAT | os.O_EXCL | os.O_WRONLY, mode)
            except FileExistsError:
                if attempt < 8:
                    continue
                raise
            try:
                with os.fdopen(draft_fd, "w", encoding="utf-8") as out:
                    out.write(content)
                    out.flush()
                    os.fsync(out.fileno())
                os.replace(draft, cfg_path)
                return True
            except OSError:
                if os.path.lexists(draft):
                    os.unlink(draft)
                raise
        return False
    except (OSError, ValueError, RecursionError, subprocess.SubprocessError):
        # Fail-open session hook: missing git or non-JSON local settings stay untouched.
        return False


def _sync_fetch(harness_dir):
    if os.environ.get("AGENT_HARNESS_NO_SYNC") == "1" or not os.path.exists(os.path.join(harness_dir, ".git")):
        return
    import subprocess
    env_status = dict(os.environ, GIT_OPTIONAL_LOCKS="0")
    try:
        st_proc = subprocess.run(
            ["git", "-C", harness_dir, "status", "--porcelain"],
            capture_output=True,
            text=True,
            stdin=subprocess.DEVNULL,
            env=env_status,
        )
    except OSError:
        return
    if st_proc.returncode != 0 or st_proc.stdout.strip():
        return
    env_fetch = dict(os.environ, GIT_TERMINAL_PROMPT="0")
    try:
        subprocess.run(
            ["git", "-C", harness_dir, "fetch", "--quiet", "origin", "main"],
            capture_output=True,
            stdin=subprocess.DEVNULL,
            timeout=5,
            env=env_fetch,
        )
    except (subprocess.TimeoutExpired, OSError):
        # Fail-open session hook: offline or slow remotes never block startup.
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
            print("usage: bin/agent harness sync [--json|--subagent] [dir]")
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

    cwd = os.getcwd()
    script_parent = _script_root()
    project_root = ""
    if target_dir:
        harness_dir = target_dir
        project_root = cwd
    elif subagent:
        harness_dir = script_parent
    else:
        info = _fast_git_roots()
        if info is not None:
            repo_root = info[0]
        else:
            import subprocess
            repo_root = ""
            try:
                proc = subprocess.run(["git", "rev-parse", "--show-toplevel"], capture_output=True, stdin=subprocess.DEVNULL)
                if proc.returncode == 0:
                    repo_root = os.fsdecode(proc.stdout.rstrip(b"\n"))
            except OSError:
                repo_root = ""
        if repo_root and os.path.isdir(os.path.join(repo_root, ".agent-harness")):
            harness_dir = os.path.join(repo_root, ".agent-harness")
            project_root = repo_root
        elif os.path.isdir(".agent-harness"):
            harness_dir = ".agent-harness"
            project_root = cwd
        else:
            project_root = repo_root or cwd
            xdg_cfg = os.environ.get("XDG_CONFIG_HOME") or os.path.join(os.path.expanduser("~"), ".config")
            if script_parent and os.path.exists(os.path.join(script_parent, ".git")):
                harness_dir = script_parent
            elif os.path.isdir(os.path.join(xdg_cfg, "agent-harness")):
                harness_dir = os.path.join(xdg_cfg, "agent-harness")
            else:
                return exit_ok()

    if subagent:
        _emit_context("SubagentStart", _json_safe(_quiet_note(harness_dir)))
        return 0

    _sync_fetch(harness_dir)

    claude_dir = os.environ.get("CLAUDE_PROJECT_DIR", "")
    if claude_dir and os.path.isfile(os.path.join(claude_dir, ".claude", "settings.json")) and not _is_cloud():
        local_cfg = os.path.join(claude_dir, ".claude", "settings.local.json")
        if not os.path.islink(local_cfg):
            _apply_local_compaction(claude_dir)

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


def _open_regular_ro(path):
    import stat
    flags = os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0)
    fd = os.open(path, flags)
    try:
        st = os.fstat(fd)
        if not stat.S_ISREG(st.st_mode):
            raise OSError("not a regular file")
        return fd, st
    except BaseException:
        os.close(fd)
        raise


def _sha256_regular(path):
    import hashlib
    fd, _ = _open_regular_ro(path)
    digest = hashlib.sha256()
    with os.fdopen(fd, "rb") as fh:
        for chunk in iter(lambda: fh.read(65536), b""):
            digest.update(chunk)
    return digest.hexdigest()


def _files_equal(path_a, path_b):
    fd_a = fd_b = -1
    try:
        fd_a, st_a = _open_regular_ro(path_a)
        fd_b, st_b = _open_regular_ro(path_b)
        if st_a.st_size != st_b.st_size:
            return False
        with os.fdopen(fd_a, "rb") as fa:
            fd_a = -1
            with os.fdopen(fd_b, "rb") as fb:
                fd_b = -1
                while True:
                    ca = fa.read(65536)
                    cb = fb.read(65536)
                    if ca != cb:
                        return False
                    if not ca:
                        return True
    except OSError:
        return False
    finally:
        if fd_a >= 0:
            os.close(fd_a)
        if fd_b >= 0:
            os.close(fd_b)


def _walk_tree(root):
    import stat
    entries = {}
    has_link = False
    has_special = False
    stack = [("", root)]
    while stack:
        rel_dir, full_dir = stack.pop()
        with os.scandir(full_dir) as it:
            for entry in it:
                rel = f"{rel_dir}/{entry.name}" if rel_dir else entry.name
                st = os.lstat(entry.path)
                mode = st.st_mode
                if stat.S_ISLNK(mode):
                    has_link = True
                    entries[rel] = ("link", entry.path)
                elif stat.S_ISDIR(mode):
                    entries[rel] = ("dir", entry.path)
                    stack.append((rel, entry.path))
                elif stat.S_ISREG(mode):
                    entries[rel] = ("file", entry.path)
                else:
                    has_special = True
                    entries[rel] = ("special", entry.path)
    return entries, has_link, has_special


def _dir_drift_kind(src_dir, dst_dir):
    try:
        src_map, src_link, src_spec = _walk_tree(src_dir)
        dst_map, dst_link, dst_spec = _walk_tree(dst_dir)
    except OSError:
        return "special"
    if src_link or dst_link:
        return "link"
    if src_spec or dst_spec:
        return "special"
    if set(src_map) != set(dst_map):
        return "diff"
    for rel, (kind_s, path_s) in src_map.items():
        kind_d, path_d = dst_map[rel]
        if kind_s != kind_d:
            return "diff"
        if kind_s == "file" and not _files_equal(path_s, path_d):
            return "diff"
    return None


def _compact_drift(harness_compact, local_compact):
    import stat
    drifted = []
    try:
        src_names = sorted(os.listdir(harness_compact))
        dst_names = sorted(os.listdir(local_compact))
    except OSError:
        return ["layout"]
    for base in src_names:
        src = os.path.join(harness_compact, base)
        dst = os.path.join(local_compact, base)
        if not os.path.lexists(dst):
            drifted.append(f"missing:{base}")
            continue
        try:
            st_src = os.lstat(src)
            st_dst = os.lstat(dst)
        except OSError:
            drifted.append(f"special:{base}")
            continue
        if stat.S_ISLNK(st_dst.st_mode) or stat.S_ISLNK(st_src.st_mode):
            drifted.append(f"link:{base}")
        elif (
            (not stat.S_ISREG(st_dst.st_mode) and not stat.S_ISDIR(st_dst.st_mode))
            or (not stat.S_ISREG(st_src.st_mode) and not stat.S_ISDIR(st_src.st_mode))
        ):
            drifted.append(f"special:{base}")
        elif stat.S_ISDIR(st_dst.st_mode) or stat.S_ISDIR(st_src.st_mode):
            if not (stat.S_ISDIR(st_dst.st_mode) and stat.S_ISDIR(st_src.st_mode)):
                drifted.append(f"diff:{base}")
            else:
                kind = _dir_drift_kind(src, dst)
                if kind:
                    drifted.append(f"{kind}:{base}")
        elif not _files_equal(src, dst):
            drifted.append(f"diff:{base}")
    for base in dst_names:
        src = os.path.join(harness_compact, base)
        dst = os.path.join(local_compact, base)
        if not os.path.lexists(src):
            try:
                st_dst = os.lstat(dst)
            except OSError:
                drifted.append(f"special:{base}")
                continue
            if stat.S_ISLNK(st_dst.st_mode):
                drifted.append(f"link:{base}")
            elif not stat.S_ISREG(st_dst.st_mode) and not stat.S_ISDIR(st_dst.st_mode):
                drifted.append(f"special:{base}")
            elif stat.S_ISDIR(st_dst.st_mode):
                try:
                    _, has_link, has_special = _walk_tree(dst)
                except OSError:
                    drifted.append(f"special:{base}")
                    continue
                if has_link:
                    drifted.append(f"link:{base}")
                elif has_special:
                    drifted.append(f"special:{base}")
                else:
                    drifted.append(f"extra:{base}")
            else:
                drifted.append(f"extra:{base}")
    return drifted


def _git_roots_fallback():
    import subprocess
    git_env = dict(os.environ, GIT_OPTIONAL_LOCKS="0")
    try:
        top_proc = subprocess.run(["git", "rev-parse", "--show-toplevel"], capture_output=True, text=True, env=git_env)
        if top_proc.returncode == 0 and top_proc.stdout.strip():
            work_root = top_proc.stdout.rstrip("\n")
            cdir_proc = subprocess.run(["git", "rev-parse", "--git-common-dir"], capture_output=True, text=True, env=git_env)
            if cdir_proc.returncode == 0 and cdir_proc.stdout.strip():
                cdir = cdir_proc.stdout.rstrip("\n")
                abs_cdir = cdir if os.path.isabs(cdir) else os.path.join(work_root, cdir)
                trimmed = abs_cdir.rstrip("/")
                if os.path.basename(trimmed) == ".git":
                    return work_root, os.path.realpath(os.path.dirname(trimmed))
            return work_root, work_root
    except OSError:
        pass
    cwd = os.getcwd()
    return cwd, cwd


def _cmd_doctor(args):
    if args and args[0] in ("-h", "--help"):
        print("usage: bin/agent harness doctor")
        return 0
    if args:
        print(f"harness doctor: unexpected argument '{args[0]}'", file=sys.stderr)
        return 2

    fast = _fast_git_roots()
    work_root, common_root = fast if fast is not None else _git_roots_fallback()
    harness_dir = _locate_harness(work_root, common_root)
    if not harness_dir:
        print("harness-doctor: could not locate .agent-harness", file=sys.stderr)
        return 1

    exit_code = 0
    sha = "unknown"
    if os.path.exists(os.path.join(harness_dir, ".git")):
        got = _fast_head_sha(harness_dir) or _git_head_fallback(harness_dir)
        if got:
            sha = got
        else:
            exit_code = 1
    else:
        exit_code = 1
    print(f"harness_head: {sha} ({harness_dir})")

    # 1. Check .opencode/compact/ parity
    # PERF: DOC1 — skip self-comparison in-repo and use single diff fast path in consumers.
    local_compact = os.path.join(work_root, ".opencode", "compact")
    harness_compact = os.path.join(harness_dir, ".opencode", "compact")
    cfg = os.path.join(work_root, ".opencode", "opencode.jsonc")

    if not os.path.lexists(local_compact) and not os.path.lexists(cfg):
        print("compact_parity: skip (not installed)")
    elif (
        os.path.islink(os.path.join(work_root, ".opencode"))
        or os.path.islink(local_compact)
        or not os.path.isdir(local_compact)
        or not os.path.isdir(harness_compact)
    ):
        print(f"opencode_compact: DRIFT (missing {local_compact})")
        exit_code = 1
    else:
        if not os.path.islink(harness_compact) and os.path.realpath(local_compact) == os.path.realpath(harness_compact):
            drifted = []
        else:
            drifted = _compact_drift(harness_compact, local_compact)
        if not drifted:
            print("compact_parity: ok")
            print("opencode_compact: in-sync")
        else:
            print(f"opencode_compact: DRIFT ({' '.join(drifted) or 'layout'})")
            exit_code = 1
        if os.path.isfile(os.path.join(harness_dir, ".opencode", "opencode.jsonc")):
            if not os.path.islink(cfg) and os.path.isfile(cfg):
                import permissions

                if not permissions.inspect(cfg):
                    exit_code = 1
            else:
                print(f"opencode_config: missing or non-regular {cfg}")
                exit_code = 1

    # 2. Check consumer bin/agent shim vs stale copy (and note obsolete stock bin/branch shim)
    in_harness_repo = os.path.realpath(work_root) == os.path.realpath(harness_dir)
    local_bin = os.path.join(work_root, "bin", "agent")
    harness_bin = os.path.join(harness_dir, "bin", "agent")
    if not os.path.isfile(harness_bin) or not os.access(harness_bin, os.X_OK):
        print(f"bin_agent: DRIFT (missing executable target {harness_bin})")
        exit_code = 1
    elif in_harness_repo:
        print("bin_agent: canonical")
    elif not os.path.lexists(local_bin):
        print(f"bin_agent: DRIFT (missing {local_bin})")
        exit_code = 1
    elif (
        os.path.islink(os.path.join(work_root, "bin"))
        or os.path.islink(local_bin)
        or not os.path.isfile(local_bin)
        or not os.access(local_bin, os.X_OK | os.R_OK)
    ):
        print("bin_agent: DRIFT (linked or non-executable shim)")
        exit_code = 1
    else:
        try:
            digest = _sha256_regular(local_bin)
        except OSError:
            digest = ""
        if digest == AGENT_SHIM_SHA256:
            print("bin_agent: thin-shim")
        elif _files_equal(local_bin, harness_bin):
            print("bin_agent: copy (in-sync, consider replacing with thin shim)")
        else:
            print("bin_agent: DRIFT (stale copy of bin/agent)")
            exit_code = 1

    if not in_harness_repo:
        t3_cfg = os.path.join(work_root, "t3.json")
        if not os.path.lexists(t3_cfg):
            print("t3_config: skip (not installed)")
        elif os.path.islink(t3_cfg):
            print(f"t3_config: DRIFT (linked {t3_cfg})")
            exit_code = 1
        else:
            import json
            try:
                t3_raw, _ = _read_regular_text(t3_cfg)
                t3_data = json.loads(t3_raw)
                if not isinstance(t3_data, dict):
                    raise ValueError("expected JSON object")
            except (OSError, ValueError, RecursionError):
                print(f"t3_config: DRIFT (non-regular or invalid {t3_cfg})")
                exit_code = 1
            else:
                print("t3_config: ok")
                if "worktreeSubmodules" not in t3_data:
                    print(
                        'note: t3.json missing worktreeSubmodules '
                        '(set "worktreeSubmodules": "top-level" so worktrees populate .agent-harness)'
                    )

        legacy_branch = os.path.join(work_root, "bin", "branch")
        if (
            not os.path.islink(os.path.join(work_root, "bin"))
            and not os.path.islink(legacy_branch)
            and os.path.isfile(legacy_branch)
        ):
            try:
                legacy_digest = _sha256_regular(legacy_branch)
            except OSError:
                legacy_digest = ""
            if legacy_digest in LEGACY_BRANCH_SHIM_SHA256S:
                print("note: obsolete bin/branch shim (run install.sh --update to remove; use bin/agent branch)")

    # 3. Warn on local modifications inside .agent-harness/ and report project overlays
    if not in_harness_repo:
        if os.path.exists(os.path.join(harness_dir, ".git")):
            import subprocess
            git_env = dict(os.environ, GIT_OPTIONAL_LOCKS="0")
            try:
                dirty_proc = subprocess.run(
                    ["git", "-C", harness_dir, "status", "--porcelain"],
                    capture_output=True,
                    text=True,
                    env=git_env,
                )
                if dirty_proc.returncode == 0:
                    if dirty_proc.stdout:
                        exit_code = 1
                        print(
                            f"warn: harness_dirty: local modifications in {harness_dir} "
                            "(move project rules to AGENTS.md or docs/agents/)"
                        )
                    else:
                        print("harness_dirty: clean")
                else:
                    exit_code = 1
                    print(f"warn: harness_dirty: unable to check git status in {harness_dir}")
            except OSError:
                exit_code = 1
                print(f"warn: harness_dirty: unable to check git status in {harness_dir}")
        else:
            print("harness_dirty: unknown (not a git checkout)")

        overlays = []
        project_rule = os.path.join(work_root, "docs", "agents", "rules", "project.md")
        if os.path.isfile(project_rule):
            overlays.append("docs/agents/rules/project.md")
        for sub in ("roles", "checklists"):
            sub_dir = os.path.join(work_root, "docs", "agents", sub)
            try:
                with os.scandir(sub_dir) as it:
                    names = sorted(
                        entry.name for entry in it
                        if entry.name.endswith(".md") and not entry.name.startswith(".") and entry.is_file()
                    )
                for name in names:
                    overlays.append(f"docs/agents/{sub}/{name}")
            except OSError:
                pass
        if overlays:
            print(f"project_overlays: {' '.join(overlays)}")
        else:
            print("project_overlays: none")

    # 4. Report optional search tool availability and stale harness doc paths
    import shutil
    if shutil.which("rg"):
        print("tools: rg=ok")
    else:
        print("tools: rg=missing (install ripgrep for bin/agent find and .opencode/compact lookup tests)")

    harness_docs_dir = os.path.join(harness_dir, "docs", "agents")
    if os.path.isdir(harness_docs_dir):
        doc_index = _harness_doc_index(harness_dir)
        scan_files = _doctor_path_files(work_root, in_harness_repo)
        if scan_files:
            findings = []
            for path in scan_files:
                rel = os.path.relpath(path, work_root)
                text = None
                try:
                    text, _ = _read_regular_text(path)
                except (OSError, ValueError):
                    text = None
                if text is None:
                    continue
                for lineno, raw, suggestions in _find_stale_harness_paths(
                    text, harness_dir, work_root=work_root, doc_index=doc_index
                ):
                    hint = f" -> {', '.join(suggestions)}" if suggestions else ""
                    findings.append(f"{rel}:{lineno}: {raw}{hint}")
            if findings:
                print(
                    f"warn: harness_paths: stale references ({'; '.join(findings)}; "
                    "run bin/agent harness check-paths)"
                )
            else:
                print("harness_paths: ok")

    # 5. In Rust repos only, report optional build-speed tools without failing the check
    if _is_rust_repo(work_root):
        import platform
        def tool_state(cmd, label):
            return f"{label}=ok" if shutil.which(cmd) else f"{label}=missing"

        linker = tool_state("mold", "mold") if platform.system() == "Linux" else tool_state("lld", "lld")
        rust_doc = os.path.join(harness_dir, "docs", "agents", "rules", "rust.md")
        prefix = work_root.rstrip("/") + "/"
        if rust_doc.startswith(prefix):
            rust_doc = rust_doc[len(prefix):]
        print(
            f"rust_tools: {tool_state('sccache', 'sccache')} {linker} "
            f"{tool_state('cargo-nextest', 'nextest')} (guide: {rust_doc})"
        )

    return exit_code


def _git_head_fallback(harness_dir):
    import subprocess
    git_env = dict(os.environ, GIT_OPTIONAL_LOCKS="0")
    try:
        head_proc = subprocess.run(["git", "-C", harness_dir, "rev-parse", "--verify", "HEAD"], capture_output=True, text=True, env=git_env)
        got = head_proc.stdout.strip()
        return got if head_proc.returncode == 0 and got else None
    except OSError:
        return None


def _is_hex_sha_bytes(data):
    return len(data) == 40 and all(48 <= b <= 57 or 97 <= b <= 102 for b in data)


def _read_regular_bytes(path, limit=65536):
    try:
        st = os.lstat(path)
    except OSError:
        return None
    if (st.st_mode & 0o170000) != 0o100000 or st.st_size > limit:
        return None
    try:
        with open(path, "rb") as fh:
            return fh.read(limit + 1)
    except OSError:
        return None


def _read_single_line_bytes(path, limit=8192):
    raw = _read_regular_bytes(path, limit)
    if raw is None or len(raw) > limit:
        return None
    line = raw.rstrip(b"\r\n")
    if not line or b"\n" in line or b"\r" in line or b"\0" in line:
        return None
    return line


def _is_bare_git_dir(path):
    return (
        os.path.isfile(os.path.join(path, "HEAD"))
        and os.path.isdir(os.path.join(path, "objects"))
        and os.path.isdir(os.path.join(path, "refs"))
    )


def _valid_fast_git_config(common_dir, git_dir):
    if not (os.path.isdir(os.path.join(common_dir, "objects")) and os.path.isdir(os.path.join(common_dir, "refs"))):
        return False
    if git_dir != common_dir and os.path.lexists(os.path.join(git_dir, "config.worktree")):
        return False
    raw = _read_regular_bytes(os.path.join(common_dir, "config"), 65536)
    if raw is None or len(raw) > 65536:
        return False
    for raw_line in raw.splitlines():
        line = raw_line.strip().lower()
        if not line or line[0] in (35, 59):
            continue
        if line.startswith((b"[include", b"[extensions")):
            return False
        if b"=" in line:
            key, val = line.split(b"=", 1)
            key = key.strip()
            val = val.split(b"#", 1)[0].split(b";", 1)[0].strip()
            if key == b"bare" and val != b"false":
                return False
            if key == b"worktree":
                return False
            if key == b"repositoryformatversion" and val != b"0":
                return False
        else:
            key_only = line.split(b"#", 1)[0].split(b";", 1)[0].strip()
            if key_only == b"bare":
                return False
    return True


def _resolve_dotgit(repo_dir):
    dotgit = os.path.join(repo_dir, ".git")
    try:
        st = os.lstat(dotgit)
    except OSError:
        return None
    mode = st.st_mode & 0o170000
    if mode == 0o120000:
        return None
    if mode == 0o040000:
        if os.path.lexists(os.path.join(dotgit, "commondir")):
            return None
        git_dir = common_dir = dotgit
    elif mode == 0o100000:
        raw_ptr = _read_regular_bytes(dotgit, 8192)
        if raw_ptr is None or len(raw_ptr) > 8192:
            return None
        if raw_ptr.endswith(b"\n"):
            raw_ptr = raw_ptr[:-1]
            if raw_ptr.endswith(b"\r"):
                raw_ptr = raw_ptr[:-1]
        if not raw_ptr.startswith(b"gitdir: "):
            return None
        target_b = raw_ptr[8:]
        if (
            not target_b
            or b"\n" in target_b
            or b"\r" in target_b
            or b"\0" in target_b
            or target_b[:1].isspace()
            or target_b[-1:].isspace()
        ):
            return None
        raw_dir = os.fsdecode(target_b)
        git_dir = os.path.realpath(raw_dir if os.path.isabs(raw_dir) else os.path.join(repo_dir, raw_dir))
        if not os.path.isdir(git_dir):
            return None
        cpath = os.path.join(git_dir, "commondir")
        if os.path.lexists(cpath):
            craw_b = _read_single_line_bytes(cpath)
            if craw_b is None:
                return None
            craw = os.fsdecode(craw_b.strip())
            common_dir = os.path.realpath(craw if os.path.isabs(craw) else os.path.join(git_dir, craw))
            if not os.path.isdir(common_dir):
                return None
        else:
            common_dir = git_dir
        if os.path.basename(common_dir) != ".git":
            return None
    else:
        return None
    if not _valid_fast_git_config(common_dir, git_dir):
        return None
    head = _read_single_line_bytes(os.path.join(git_dir, "HEAD"), 1024)
    if head is None:
        return None
    if not ((head.startswith(b"ref: ") and head[5:].strip().startswith(b"refs/")) or _is_hex_sha_bytes(head)):
        return None
    return git_dir, common_dir, head


def _fast_git_roots():
    for var in _GIT_ENV_OVERRIDES:
        if var in os.environ:
            return None
    try:
        cur = os.getcwd()
    except OSError:
        return None
    while True:
        if os.path.basename(cur) == ".git" or _is_bare_git_dir(cur):
            return None
        dotgit = os.path.join(cur, ".git")
        if not os.path.lexists(dotgit):
            parent = os.path.dirname(cur)
            if parent == cur:
                return None
            cur = parent
            continue
        resolved = _resolve_dotgit(cur)
        if resolved is None:
            return None
        _, common_dir, _ = resolved
        return cur, os.path.dirname(common_dir)


def _fast_head_sha(repo_dir):
    for var in _GIT_ENV_OVERRIDES:
        if var in os.environ:
            return None
    resolved = _resolve_dotgit(repo_dir)
    if resolved is None:
        return None
    git_dir, common_dir, head = resolved
    if head.startswith(b"ref: "):
        ref_bytes = head[5:].strip()
        if b".." in ref_bytes or b"\0" in ref_bytes:
            return None
        ref_fs = os.fsdecode(ref_bytes)
        bases = (git_dir, common_dir) if common_dir != git_dir else (git_dir,)
        for base in bases:
            loose = os.path.join(base, ref_fs)
            if os.path.lexists(loose):
                line = _read_single_line_bytes(loose, 256)
                if line is not None and _is_hex_sha_bytes(line):
                    return line.decode("ascii")
                return None
        for base in bases:
            packed = os.path.join(base, "packed-refs")
            if not os.path.isfile(packed):
                continue
            try:
                with open(packed, "rb") as fh:
                    for line in fh:
                        if not line or line[0] in (35, 94):
                            continue
                        parts = line.rstrip(b"\r\n").split(b" ", 1)
                        if len(parts) == 2 and parts[1] == ref_bytes and _is_hex_sha_bytes(parts[0]):
                            return parts[0].decode("ascii")
            except OSError:
                return None
        return None
    return head.decode("ascii") if _is_hex_sha_bytes(head) else None


def _locate_harness(work_root, common_root):
    script_root = _script_root()
    if os.path.isdir(os.path.join(work_root, ".agent-harness")):
        return os.path.join(work_root, ".agent-harness")
    if os.path.isdir(os.path.join(common_root, ".agent-harness")):
        return os.path.join(common_root, ".agent-harness")
    if os.path.realpath(script_root) == os.path.realpath(work_root):
        return script_root
    return ""


def _harness_doc_index(harness_dir):
    import posixpath
    import stat

    base = os.path.join(harness_dir, "docs", "agents")
    rel_set = set()
    by_basename = {}
    if os.path.islink(base) or not os.path.isdir(base):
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
            st = None
            try:
                st = os.lstat(entry.path)
            except OSError:
                st = None
            if st is None or stat.S_ISLNK(st.st_mode):
                continue
            if stat.S_ISDIR(st.st_mode):
                stack.append((rel, entry.path))
            elif stat.S_ISREG(st.st_mode) and entry.name.endswith(".md"):
                rel_set.add(rel)
                name = posixpath.basename(rel)
                by_basename.setdefault(name, []).append(rel)
    for name in by_basename:
        by_basename[name].sort()
    return rel_set, by_basename


def _doctor_path_files(work_root, in_harness_repo):
    import stat

    found = []
    agents_md = os.path.join(work_root, "AGENTS.md")
    if os.path.isfile(agents_md) and not os.path.islink(agents_md):
        found.append(agents_md)
    claude_dir = os.path.join(work_root, ".claude")
    claude_agents = os.path.join(claude_dir, "agents")
    if not os.path.islink(claude_dir) and not os.path.islink(claude_agents) and os.path.isdir(claude_agents):
        try:
            with os.scandir(claude_agents) as it:
                entries = sorted(it, key=lambda e: e.name)
        except OSError:
            entries = []
        for entry in entries:
            if not entry.name.endswith(".md"):
                continue
            st = None
            try:
                st = os.lstat(entry.path)
            except OSError:
                st = None
            if st is not None and stat.S_ISREG(st.st_mode):
                found.append(entry.path)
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
                    st = None
                    try:
                        st = os.lstat(entry.path)
                    except OSError:
                        st = None
                    if st is None or stat.S_ISLNK(st.st_mode):
                        continue
                    if stat.S_ISDIR(st.st_mode):
                        stack.append(entry.path)
                    elif stat.S_ISREG(st.st_mode) and entry.name.endswith(".md"):
                        found.append(entry.path)
    return found


def _find_stale_harness_paths(text, harness_dir, *, work_root=None, doc_index=None):
    import posixpath
    import re

    rel_set, by_basename = _harness_doc_index(harness_dir) if doc_index is None else doc_index
    pattern = re.compile(
        r"(?P<explicit>(?:\.\./|\./)*(?P<bundled>\.agent-harness/)?docs/agents/(?P<erel>[A-Za-z0-9_./<>{},*-]+\.md))(?![A-Za-z0-9_-])"
        r"|(?:^|(?<=[\s`'\"(\[,:]))(?P<short>(?:\.\./|\./)*(?P<srel>(?:rules|roles|checklists|workflows|providers)/[A-Za-z0-9_.<>{},*-]+\.md))(?![A-Za-z0-9_-])"
    )
    findings = []
    for lineno, line in enumerate(text.splitlines(), 1):
        for match in pattern.finditer(line):
            if match.group("explicit") is not None:
                raw = match.group("explicit")
                bundled = bool(match.group("bundled"))
                rel = match.group("erel")
                is_short = False
            else:
                raw = match.group("short")
                bundled = False
                rel = match.group("srel")
                is_short = True
            if any(ch in rel for ch in "<>{}*") or ".." in rel.split("/"):
                continue
            rel = posixpath.normpath(rel)
            if rel in rel_set:
                continue
            if not bundled:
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


def _cmd_check_paths(args):
    files = []
    parsing_opts = True
    for arg in args:
        if parsing_opts and arg in ("-h", "--help"):
            print("usage: bin/agent harness check-paths [FILE...]")
            return 0
        if parsing_opts and arg == "--":
            parsing_opts = False
            continue
        if parsing_opts and arg.startswith("-") and arg != "-":
            print(f"harness check-paths: unknown option '{arg}'", file=sys.stderr)
            return 2
        files.append(arg)

    fast = _fast_git_roots()
    work_root, common_root = fast if fast is not None else _git_roots_fallback()
    harness_dir = _locate_harness(work_root, common_root)
    if not harness_dir:
        harness_dir = _script_root()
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
                content, _ = _read_regular_text(item)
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
    if cmd == "doctor":
        return _cmd_doctor(rest)
    if cmd == "check-paths":
        return _cmd_check_paths(rest)
    print(f"harness: unknown subcommand '{cmd}'", file=sys.stderr)
    sys.stderr.write(_USAGE)
    return 2


if __name__ == "__main__":
    sys.exit(main())
