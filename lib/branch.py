"""Structured per-branch JSON ledger and harness telemetry (git-worktree safe)."""
# PERF: CLI2 — one Python process for every branch command and ledger list; tests/startup.py.
import json
import os
import sys

_USAGE = """\
usage:
  bin/agent branch [--branch NAME] init [--force] [--depends-on a,b] [--resource name] [--items N] [--owner name] [--solo-reason "<why>"] [--paths p1,p2] [--worktree PATH] "<claim>" "<verify_cmd>" [checklist]
  bin/agent branch [--branch NAME] contract "<signatures>" "<3_failure_modes>" "<siblings>"
  bin/agent branch [--branch NAME] round [--sha <commit>] [--receipt ID] [--clears <sha>] <agent> <verdict> "<summary>"
  bin/agent branch [--branch NAME] status
  bin/agent branch [--branch NAME] land [--base <branch>]  (accepted? merge base, fast-forward it, remove worktree and branch)
  bin/agent branch list
  bin/agent branch metrics [--sessions|--tools]
  bin/agent branch prune-remotes [--base <branch>] [--keep <glob>]... [--prefix <p>]... [--all-merged] [--apply] [--verbose]
"""

_PROTECTED_BRANCHES = frozenset(
    {"origin", "HEAD", "main", "master", "dev", "develop", "staging", "prod", "production"}
)
_GIT_ENV_OVERRIDES = (
    "GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR", "GIT_CEILING_DIRECTORIES",
    "GIT_INDEX_FILE", "GIT_OBJECT_DIRECTORY", "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_DISCOVERY_ACROSS_FILESYSTEM",
)
_SAFE_TABLE = bytes(
    b if (65 <= b <= 90 or 97 <= b <= 122 or 48 <= b <= 57 or b in (46, 95, 45)) else 95
    for b in range(256)
)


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


def _fast_ref_exists_unambiguous(git_dir, common_dir, ref_bytes):
    if not ref_bytes or b".." in ref_bytes or b"\0" in ref_bytes or not ref_bytes.startswith(b"refs/heads/"):
        return False
    short = ref_bytes[11:]
    if not short or short == b"HEAD" or short.startswith((b"heads/", b"tags/", b"remotes/", b"refs/")):
        return False
    bases = (git_dir, common_dir) if common_dir != git_dir else (git_dir,)
    short_fs = os.fsdecode(short)
    for base in bases:
        if (
            os.path.lexists(os.path.join(base, short_fs))
            or os.path.lexists(os.path.join(base, "refs", short_fs))
            or os.path.lexists(os.path.join(base, "refs", "tags", short_fs))
            or os.path.lexists(os.path.join(base, "refs", "remotes", short_fs))
            or os.path.lexists(os.path.join(base, "refs", "remotes", short_fs, "HEAD"))
        ):
            return False
    found = False
    ref_fs = os.fsdecode(ref_bytes)
    for base in bases:
        loose = os.path.join(base, ref_fs)
        if os.path.lexists(loose):
            line = _read_single_line_bytes(loose, 256)
            if line is not None and _is_hex_sha_bytes(line):
                found = True
                break
            return False
    conflicts = (
        b"refs/" + short,
        b"refs/tags/" + short,
        b"refs/remotes/" + short,
        b"refs/remotes/" + short + b"/HEAD",
    )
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
                    if len(parts) != 2 or not _is_hex_sha_bytes(parts[0]):
                        continue
                    rname = parts[1]
                    if rname in conflicts:
                        return False
                    if rname == ref_bytes:
                        found = True
        except OSError:
            return False
    return found


def _fast_git_info():
    """Fast pure-Python git worktree/common-root/branch discovery (0 subprocesses)."""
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
        try:
            st = os.lstat(dotgit)
        except OSError:
            parent = os.path.dirname(cur)
            if parent == cur:
                return None
            cur = parent
            continue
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
            git_dir = os.path.realpath(raw_dir if os.path.isabs(raw_dir) else os.path.join(cur, raw_dir))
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
        common_root = os.path.dirname(common_dir)
        return cur, common_root, git_dir, common_dir


def _fast_branch_bytes(git_dir, common_dir):
    head = _read_single_line_bytes(os.path.join(git_dir, "HEAD"), 1024)
    if head is None:
        return None
    if head.startswith(b"ref: refs/heads/"):
        ref_bytes = head[5:].strip()
        if _fast_ref_exists_unambiguous(git_dir, common_dir, ref_bytes):
            return ref_bytes[11:]
        return None
    if _is_hex_sha_bytes(head):
        return b"HEAD"
    return None


class _Exit(Exception):
    def __init__(self, code):
        super().__init__(code)
        self.code = code


def _clean_text(value):
    return value.encode("utf-8", "surrogateescape").decode("utf-8", "replace")


def _trim_lines(value):
    return " ".join(line.replace("\r", "") for line in value.split("\n")).strip()


def _norm_path(path):
    path = path.replace("\r", " ").replace("\n", " ").strip()
    while path.startswith("./") or path.startswith("/"):
        path = path[2:] if path.startswith("./") else path[1:]
    path = path.rstrip("/")
    return "" if path in ("", ".") else path


def _utc_now():
    from datetime import datetime, timezone
    return datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def _print_usage(stream=sys.stdout):
    stream.write(_USAGE)


def _valid_branch_name(name):
    return bool(name) and not any(ch.isspace() for ch in name)


def _valid_ref_token(value):
    import re
    return bool(value) and not value.startswith("-") and ".." not in value and bool(re.fullmatch(r"[A-Za-z0-9._:/-]+", value))


def _resolve_work_root():
    import subprocess
    try:
        proc = subprocess.run(["git", "rev-parse", "--show-toplevel"], capture_output=True)
    except OSError:
        print("branch: not inside a git repository (run from inside a git checkout)", file=sys.stderr)
        raise _Exit(2)
    top = os.fsdecode(proc.stdout.rstrip(b"\n")) if proc.returncode == 0 else ""
    if not top:
        print("branch: not inside a git repository (run from inside a git checkout)", file=sys.stderr)
        raise _Exit(2)
    return top


def _resolve_common_root(work_root):
    import subprocess
    try:
        proc = subprocess.run(["git", "-C", work_root, "rev-parse", "--git-common-dir"], capture_output=True)
    except OSError:
        return work_root
    raw = os.fsdecode(proc.stdout.rstrip(b"\n")) if proc.returncode == 0 else ""
    if not raw:
        return work_root
    abs_cdir = raw if os.path.isabs(raw) else os.path.join(work_root, raw)
    try:
        return os.path.dirname(os.path.realpath(abs_cdir))
    except OSError:
        return work_root


def _setup_ledger(work_root, branches_dir, branch_override, git_dirs=None):
    import hashlib
    if branch_override:
        branch_bytes = os.fsencode(branch_override)
    else:
        branch_bytes = _fast_branch_bytes(*git_dirs) if git_dirs else None
        if branch_bytes is None:
            import subprocess
            try:
                proc = subprocess.run(["git", "-C", work_root, "rev-parse", "--abbrev-ref", "HEAD"], capture_output=True)
                branch_bytes = proc.stdout.rstrip(b"\n") if proc.returncode == 0 else b"unknown"
            except OSError:
                branch_bytes = b"unknown"
    safe_prefix = branch_bytes.translate(_SAFE_TABLE)[:120].decode("ascii") or "unknown"
    short_hash = hashlib.sha256(branch_bytes).hexdigest()[:8]
    ledger = os.path.join(branches_dir, f"{safe_prefix}-{short_hash}.json")
    branch_name = branch_bytes.decode("utf-8", "replace")
    return branch_name, ledger


def _ledger_lock(lock_path, branches_dir):
    from contextlib import contextmanager
    import fcntl

    @contextmanager
    def _cm():
        try:
            os.makedirs(branches_dir, exist_ok=True)
            flags = os.O_CREAT | os.O_WRONLY | os.O_APPEND | getattr(os, "O_NOFOLLOW", 0)
            fd = os.open(lock_path, flags, 0o666)
        except OSError as error:
            print(f"branch: failed to acquire lock {lock_path}: {error}", file=sys.stderr)
            raise _Exit(1)
        try:
            fcntl.flock(fd, fcntl.LOCK_EX)
            yield
        finally:
            try:
                fcntl.flock(fd, fcntl.LOCK_UN)
            finally:
                os.close(fd)

    return _cm()


def _write_json_atomic(path, obj):
    import tempfile
    directory = os.path.dirname(path)
    tmp_path = None
    try:
        fd, tmp_path = tempfile.mkstemp(prefix=os.path.basename(path) + ".", dir=directory)
        with os.fdopen(fd, "w", encoding="utf-8") as out:
            out.write(json.dumps(obj, ensure_ascii=False, separators=(",", ":")) + "\n")
            out.flush()
            os.fsync(out.fileno())
        os.replace(tmp_path, path)
        tmp_path = None
    except OSError as error:
        print(f"branch: failed to write {path}: {error}", file=sys.stderr)
        raise _Exit(1)
    finally:
        if tmp_path is not None:
            try:
                os.unlink(tmp_path)
            except OSError as unlink_err:
                print(f"branch: warning: could not remove temp file {tmp_path}: {unlink_err}", file=sys.stderr)


def _damaged(ledger, why):
    print(f"branch: damaged ledger {ledger} ({why}); repair it, or start again with init --force", file=sys.stderr)
    raise _Exit(1)


def _read_ledger(ledger):
    try:
        with open(ledger, "r", encoding="utf-8", errors="replace") as fh:
            obj = json.load(fh)
    except (ValueError, RecursionError) as error:
        _damaged(ledger, error)
    except OSError as error:
        print(f"branch: {error}", file=sys.stderr)
        raise _Exit(1)
    rounds = obj.get("rounds") or [] if isinstance(obj, dict) else None
    if not isinstance(rounds, list) or not all(isinstance(r, dict) for r in rounds):
        _damaged(ledger, "not a ledger")
    return obj


def _take_value(args, index, option_name, message):
    arg = args[index]
    if "=" in arg:
        return arg.split("=", 1)[1], index + 1
    if index + 1 >= len(args):
        print(message, file=sys.stderr)
        raise _Exit(2)
    return args[index + 1], index + 2


def _match_opt(arg, name):
    return arg == name or arg.startswith(name + "=")


def _branch_worktree(work_root, branch_name):
    proc = _git_run(work_root, "worktree", "list", "--porcelain")
    if proc.returncode != 0:
        return work_root
    target_ref = f"refs/heads/{branch_name}"
    for block in proc.stdout.split("\n\n"):
        wt = ""
        branch_ref = ""
        for line in block.splitlines():
            if line.startswith("worktree "):
                wt = line[len("worktree "):]
            elif line.startswith("branch "):
                branch_ref = line[len("branch "):]
        if wt and branch_ref == target_ref:
            top = _git_run(wt, "rev-parse", "--show-toplevel")
            return top.stdout.rstrip("\n") if top.returncode == 0 and top.stdout.strip() else wt
    return work_root


def _resolve_explicit_worktree(raw_wt, work_root):
    if not raw_wt or not os.path.isdir(raw_wt):
        print(f"branch: --worktree path is not an existing directory: {raw_wt}", file=sys.stderr)
        raise _Exit(2)
    top = _git_run(raw_wt, "rev-parse", "--show-toplevel")
    if top.returncode != 0 or not top.stdout.strip():
        print(f"branch: --worktree path is not inside a git worktree: {raw_wt}", file=sys.stderr)
        raise _Exit(2)
    wt_top = top.stdout.rstrip("\n")
    if os.path.realpath(_resolve_common_root(wt_top)) != os.path.realpath(_resolve_common_root(work_root)):
        print(f"branch: --worktree '{raw_wt}' belongs to a different git repository", file=sys.stderr)
        raise _Exit(2)
    return wt_top


def _cmd_init(args, work_root, branches_dir, branch_override, git_dirs=None):
    import glob
    import re
    force = False
    depends_on = ""
    raw_resources = []
    items = ""
    items_set = False
    owner = ""
    solo_reason = ""
    paths = ""
    worktree_override = ""
    worktree_set = False
    positionals = []
    options_open = True
    i = 0
    while i < len(args):
        arg = args[i]
        if options_open:
            if arg == "--":
                options_open = False
                i += 1
                continue
            if arg in ("-h", "--help"):
                _print_usage()
                return 0
            if arg == "--force":
                force = True
                i += 1
                continue
            if _match_opt(arg, "--depends-on"):
                depends_on, i = _take_value(args, i, "--depends-on", "branch: --depends-on needs a value")
                continue
            if _match_opt(arg, "--resource"):
                value, i = _take_value(args, i, "--resource", "branch: --resource needs a value")
                raw_resources.append(value)
                continue
            if _match_opt(arg, "--items"):
                items, i = _take_value(args, i, "--items", "branch: --items needs a positive integer")
                items_set = True
                continue
            if _match_opt(arg, "--owner"):
                owner, i = _take_value(args, i, "--owner", "branch: --owner needs a value")
                continue
            if _match_opt(arg, "--solo-reason"):
                solo_reason, i = _take_value(args, i, "--solo-reason", "branch: --solo-reason needs a value")
                continue
            if _match_opt(arg, "--paths"):
                paths, i = _take_value(args, i, "--paths", "branch: --paths needs a value")
                continue
            if _match_opt(arg, "--worktree"):
                worktree_override, i = _take_value(args, i, "--worktree", "branch: --worktree needs a path")
                worktree_set = True
                continue
            if arg.startswith("--"):
                print(f"branch: unknown option '{arg}'", file=sys.stderr)
                _print_usage(sys.stderr)
                return 2
        if len(positionals) >= 3:
            print(f"branch: unexpected argument '{arg}'", file=sys.stderr)
            _print_usage(sys.stderr)
            return 2
        positionals.append(arg)
        i += 1

    if len(positionals) < 2:
        _print_usage(sys.stderr)
        return 2

    claim = _clean_text(positionals[0])
    verify = _clean_text(positionals[1])
    checklist = _clean_text(positionals[2]) if len(positionals) >= 3 else "none"
    depends_on = _clean_text(depends_on)
    items = _clean_text(items)
    owner_trimmed = _trim_lines(_clean_text(owner))
    solo_trimmed = _trim_lines(_clean_text(solo_reason))
    paths = _clean_text(paths)
    res_list = [cleaned for r in raw_resources if (cleaned := _trim_lines(_clean_text(r)))]

    branch_name, ledger = _setup_ledger(work_root, branches_dir, branch_override, git_dirs)
    branch_name = _clean_text(branch_name)
    if worktree_set:
        ledger_worktree = _resolve_explicit_worktree(worktree_override, work_root)
    elif branch_override:
        ledger_worktree = _branch_worktree(work_root, branch_name)
    else:
        ledger_worktree = work_root

    with _ledger_lock(f"{ledger}.lock", branches_dir):
        if items_set:
            if not re.fullmatch(r"[1-9][0-9]*", items):
                print(f"branch: --items must be a positive integer (got '{items}')", file=sys.stderr)
                return 2
            if len(items) > 9:
                print(f"branch: --items must be <= 999999999 (got '{items}')", file=sys.stderr)
                return 2
            items_num = int(items)
            if items_num > 8:
                print(f"branch: --items must be 5-8 per worker (got '{items}'); give the rest to another worker", file=sys.stderr)
                return 2
            if items_num < 5 and not solo_trimmed:
                print(f'branch: --items {items} (<5) requires --solo-reason "<why>"', file=sys.stderr)
                return 2
        else:
            print("branch: warning: --items omitted (pass --items 5-8; 1-4 requires --solo-reason)", file=sys.stderr)

        if not owner_trimmed:
            print("branch: warning: --owner omitted (assign a persistent subsystem owner)", file=sys.stderr)

        if os.path.isfile(ledger) and not force:
            print(f"branch: ledger already exists at {ledger}; pass --force to overwrite", file=sys.stderr)
            return 1

        plist = [n for p in paths.split(",") if (n := _norm_path(p))]
        if plist and not force:
            self_abs = os.path.abspath(ledger)
            for fp in sorted(glob.glob(os.path.join(glob.escape(branches_dir), "*.json"))):
                if os.path.abspath(fp) == self_abs or not os.path.isfile(fp):
                    continue
                try:
                    with open(fp, "r", encoding="utf-8") as fh:
                        other = json.load(fh)
                except FileNotFoundError:
                    # Another process landed this ledger between glob and open.
                    continue
                except (OSError, ValueError, RecursionError) as error:
                    print(f"branch: warning: skipping unreadable ledger {fp}: {error}", file=sys.stderr)
                    continue
                if not isinstance(other, dict):
                    continue
                raw_theirs = other.get("paths")
                if not isinstance(raw_theirs, list):
                    continue
                theirs = [n for p in raw_theirs if isinstance(p, str) and (n := _norm_path(p))]
                hits = []
                for a in plist:
                    for b in theirs:
                        if a == b or a.startswith(b + "/") or b.startswith(a + "/"):
                            hits.append(f"{a}~{b}" if a != b else a)
                if hits:
                    print(
                        f"branch: warning: path overlap with {other.get('branch', '?')} ({', '.join(sorted(set(hits)))})",
                        file=sys.stderr,
                    )

        obj = {
            "branch": branch_name,
            "worktree": ledger_worktree,
            "created": _utc_now(),
            "claim": claim,
            "verify": verify,
            "checklist": checklist,
        }
        deps = [d.strip() for d in depends_on.split(",") if d.strip()]
        if deps:
            obj["depends_on"] = deps
        if len(res_list) == 1:
            obj["resource"] = res_list[0]
        elif res_list:
            obj["resource"] = ",".join(res_list)
        if items:
            obj["items"] = int(items)
        if owner_trimmed:
            obj["owner"] = owner_trimmed
        if solo_trimmed:
            obj["solo_reason"] = solo_trimmed
        if plist:
            obj["paths"] = plist
        obj["contract"] = None
        obj["rounds"] = []
        _write_json_atomic(ledger, obj)

    print(f"branch: initialized {ledger}")
    return 0


def _cmd_contract(args, work_root, branches_dir, branch_override, git_dirs=None):
    if args and args[0] in ("-h", "--help"):
        _print_usage()
        return 0
    if len(args) != 3:
        _print_usage(sys.stderr)
        return 2
    sigs, modes, sibs = (_clean_text(x) for x in args)
    _, ledger = _setup_ledger(work_root, branches_dir, branch_override, git_dirs)
    with _ledger_lock(f"{ledger}.lock", branches_dir):
        if not os.path.isfile(ledger):
            print(f"branch: run bin/agent branch init first (missing {ledger})", file=sys.stderr)
            return 1
        obj = _read_ledger(ledger)
        obj["contract"] = {
            "ts": _utc_now(),
            "signatures": sigs,
            "failure_modes": modes,
            "siblings": sibs,
        }
        _write_json_atomic(ledger, obj)
    print("branch: saved contract")
    return 0


def _cmd_round(args, work_root, branches_dir, metrics_dir, branch_override, git_dirs=None):
    receipt = ""
    sha = ""
    clears = ""
    positionals = []
    options_open = True
    i = 0
    while i < len(args):
        arg = args[i]
        if options_open:
            if arg == "--":
                options_open = False
                i += 1
                continue
            if arg in ("-h", "--help"):
                _print_usage()
                return 0
            if _match_opt(arg, "--receipt"):
                receipt, i = _take_value(args, i, "--receipt", "branch: --receipt needs an ID")
                if not receipt:
                    print("branch: --receipt needs an ID", file=sys.stderr)
                    return 2
                continue
            if _match_opt(arg, "--sha"):
                sha, i = _take_value(args, i, "--sha", "branch: --sha needs a commit")
                if not _valid_ref_token(sha):
                    print(
                        "branch: --sha must be a single commit/ref matching [A-Za-z0-9._:/-]+ (no leading '-' or '..')",
                        file=sys.stderr,
                    )
                    return 2
                continue
            if _match_opt(arg, "--clears"):
                clears, i = _take_value(args, i, "--clears", "branch: --clears needs a commit")
                if not _valid_ref_token(clears):
                    print(
                        "branch: --clears must be a single commit/ref matching [A-Za-z0-9._:/-]+ (no leading '-' or '..')",
                        file=sys.stderr,
                    )
                    return 2
                continue
            if arg.startswith("--"):
                print(f"branch: unknown option '{arg}'", file=sys.stderr)
                _print_usage(sys.stderr)
                return 2
        if len(positionals) >= 3:
            print(f"branch: unexpected argument '{arg}'", file=sys.stderr)
            _print_usage(sys.stderr)
            return 2
        positionals.append(arg)
        i += 1

    if len(positionals) < 3:
        _print_usage(sys.stderr)
        return 2

    agent = _clean_text(positionals[0])
    verdict = _clean_text(positionals[1])
    summary = _clean_text(positionals[2])
    sha = _clean_text(sha)
    clears = _clean_text(clears)

    branch_name, ledger = _setup_ledger(work_root, branches_dir, branch_override, git_dirs)
    branch_name = _clean_text(branch_name)
    ts = _utc_now()

    with _ledger_lock(f"{ledger}.lock", branches_dir):
        if not os.path.isfile(ledger):
            print(f"branch: run bin/agent branch init first (missing {ledger})", file=sys.stderr)
            return 1
        if agent == "reviewer" and not sha and verdict in ("ACCEPT", "REJECT"):
            print("branch: pinned review requires --sha", file=sys.stderr)
            return 1
        obj = _read_ledger(ledger)
        open_rej = obj.get("open_reject_sha")
        if agent == "reviewer" and verdict == "ACCEPT" and open_rej:
            if not clears or clears != open_rej:
                print(
                    f"branch: open reject at {open_rej}; review from <accepted>..<sha> and pass --clears {open_rej}",
                    file=sys.stderr,
                )
                return 1
            obj.pop("open_reject_sha", None)
        elif clears:
            if not open_rej:
                print("branch: --clears passed but no open reject exists", file=sys.stderr)
                return 1
            if clears != open_rej:
                print(f"branch: --clears {clears} does not match open reject {open_rej}", file=sys.stderr)
                return 1
            print("branch: --clears is only valid on reviewer ACCEPT", file=sys.stderr)
            return 2

        rounds = obj.get("rounds")
        if not isinstance(rounds, list):
            rounds = []
        entry = {"ts": ts, "agent": agent, "verdict": verdict, "summary": summary}
        success_verdicts = ("PASS", "ACCEPT", "DONE")
        success = agent == "runner" and verdict in success_verdicts
        if receipt and not success:
            if agent == "runner" and verdict not in success_verdicts and verdict.upper() in success_verdicts:
                print(f"branch: verdict must be uppercase PASS, ACCEPT, or DONE (got {verdict!r})", file=sys.stderr)
            else:
                print("branch: receipt requires runner verification", file=sys.stderr)
            return 1
        if success:
            from resume import verify as verify_evidence

            try:
                evidence = verify_evidence(obj, sha, summary, receipt)
            except (ValueError, OSError, KeyError, TypeError) as error:
                print(f"branch: verification rejected: {error}", file=sys.stderr)
                return 1
            entry.update(evidence)
            obj["verification"] = evidence
        elif agent == "reviewer" and verdict == "ACCEPT" and (
            obj.get("verified_sha") == sha
            or any(r.get("agent") == "runner" and r.get("sha") == sha for r in rounds)
        ):
            from resume import recheck as recheck_evidence

            try:
                recheck_evidence(obj, sha)
            except (ValueError, OSError, KeyError, TypeError) as error:
                print(f"branch: invalid evidence: {error}", file=sys.stderr)
                return 1

        if sha:
            entry["sha"] = sha
            if verdict == "CHECKPOINT":
                obj["checkpoint_sha"] = sha
            elif agent == "reviewer" and verdict in ("ACCEPT", "REJECT"):
                obj["reviewed_sha"] = sha
                if verdict == "ACCEPT":
                    obj["accepted_sha"] = sha
                elif verdict == "REJECT":
                    if not obj.get("open_reject_sha"):
                        obj["open_reject_sha"] = sha
                    if obj.get("verified_sha") == sha:
                        obj.pop("verified_sha", None)
                        obj.pop("verified_cmd", None)
            elif agent == "runner":
                if verdict in ("ACCEPT", "PASS", "DONE"):
                    obj["verified_sha"] = sha
                    if summary:
                        obj["verified_cmd"] = summary
                    else:
                        obj.pop("verified_cmd", None)
                elif obj.get("verified_sha") == sha:
                    obj.pop("verified_sha", None)
                    obj.pop("verified_cmd", None)

        if not obj.get("verified_sha"):
            obj.pop("verification", None)
        if clears:
            entry["clears"] = clears
        rounds.append(entry)
        obj["rounds"] = rounds
        _write_json_atomic(ledger, obj)

        rounds_log = os.path.join(metrics_dir, "rounds.jsonl")
        row = {"ts": ts, "branch": branch_name, "agent": agent, "verdict": verdict}
        if sha:
            row["sha"] = sha
        if clears:
            row["clears"] = clears
        try:
            os.makedirs(metrics_dir, exist_ok=True)
            with open(rounds_log, "a", encoding="utf-8") as rfh:
                rfh.write(json.dumps(row, ensure_ascii=False, separators=(",", ":")) + "\n")
        except OSError as error:
            print(f"branch: warning: could not append to {rounds_log}: {error}", file=sys.stderr)

    sha_note = f" @ {sha}" if sha else ""
    clears_note = f" clears {clears}" if clears else ""
    print(f"branch: logged round ({agent} -> {verdict}{sha_note}{clears_note})")
    return 0


def _cmd_status(args, work_root, branches_dir, branch_override, git_dirs=None):
    if args and args[0] in ("-h", "--help"):
        _print_usage()
        return 0
    if args:
        _print_usage(sys.stderr)
        return 2
    _, ledger = _setup_ledger(work_root, branches_dir, branch_override, git_dirs)
    if not os.path.isfile(ledger):
        print(f'branch: no ledger at {ledger}; run bin/agent branch list or '
              'bin/agent branch init "<claim>" "<verify_cmd>"', file=sys.stderr)
        return 1
    from resume import status as resume_status

    try:
        state = resume_status(ledger)
    except (OSError, ValueError) as error:
        print(f"branch: {error}", file=sys.stderr)
        return 1
    print(json.dumps(state, ensure_ascii=False, separators=(",", ":")))
    return 0


def _cmd_land(args, work_root, branches_dir, branch_override, git_dirs=None):
    base = "main"
    if args and args[0] in ("-h", "--help"):
        _print_usage()
        return 0
    i = 0
    if i < len(args) and _match_opt(args[i], "--base"):
        base, i = _take_value(args, i, "--base", "branch: --base needs a branch name")
        if not base:
            print("branch: --base needs a branch name", file=sys.stderr)
            return 2
    if i != len(args):
        _print_usage(sys.stderr)
        return 2
    _, ledger = _setup_ledger(work_root, branches_dir, branch_override, git_dirs)
    orig_cwd = os.getcwd()
    with _ledger_lock(os.path.join(branches_dir, ".land.lock"), branches_dir):
        from land import land as land_branch

        try:
            lines = land_branch(ledger, base)
        except (OSError, ValueError, KeyError) as error:
            print(f"branch: {error}", file=sys.stderr)
            return 1
        finally:
            if os.path.isdir(orig_cwd) and os.getcwd() != orig_cwd:
                os.chdir(orig_cwd)
    print("\n".join(lines))
    return 0


def _cmd_list(args, branches_dir):
    if args and args[0] in ("-h", "--help"):
        _print_usage()
        return 0
    if args:
        _print_usage(sys.stderr)
        return 2
    try:
        with os.scandir(branches_dir) as it:
            files = sorted(
                entry.path for entry in it
                if entry.name.endswith(".json") and not entry.name.startswith(".") and entry.is_file()
            )
    except OSError:
        print(f"branch: no ledgers in {branches_dir}")
        return 0
    if not files:
        print(f"branch: no ledgers in {branches_dir}")
        return 0
    for name in files:
        try:
            with open(name, "r", encoding="utf-8", errors="replace") as fp:
                data = json.load(fp)
            if not isinstance(data, dict):
                raise ValueError("not a ledger")
            rounds = data.get("rounds") or []
            if not isinstance(rounds, list) or not all(isinstance(r, dict) for r in rounds):
                raise ValueError("not a ledger")
        except FileNotFoundError:
            # Another process landed and moved this ledger between glob and open.
            continue
        except (OSError, ValueError, RecursionError):
            print(f"branch: damaged ledger {name}, skipped", file=sys.stderr)
            continue
        last = rounds[-1].get("verdict", "-") if rounds else "-"
        parts = [
            str(data.get("branch", "?")),
            f"rounds={len(rounds)}",
            f"last={last}",
        ]
        acc = data.get("accepted_sha")
        if acc:
            parts.append(f"acc={acc}")
        rej = data.get("open_reject_sha")
        if rej:
            parts.append(f"REJ={rej}")
        rev = data.get("reviewed_sha")
        if rev:
            parts.append(f"rev={rev}")
        chk = data.get("checkpoint_sha")
        if chk:
            parts.append(f"chk={chk}")
        ver = data.get("verified_sha")
        if ver:
            parts.append(f"recorded={ver}")
        deps = data.get("depends_on") or []
        if isinstance(deps, list) and deps:
            parts.append(f"deps={','.join(str(x) for x in deps)}")
        res = data.get("resource")
        if res:
            res_str = ",".join(str(x) for x in res) if isinstance(res, list) else str(res)
            parts.append(f"res={res_str}")
        items = data.get("items")
        if type(items) is int and items > 0:
            parts.append(f"items={items}")
        owner = data.get("owner")
        if owner:
            parts.append(f"owner={owner}")
        paths = data.get("paths") or []
        if isinstance(paths, list) and paths:
            parts.append(f"paths={','.join(str(x) for x in paths)}")
        parts.append(f"claim={data.get('claim', '')}")
        print("\t".join(" ".join(part.split()) for part in parts))
    return 0


def _cmd_metrics(args, metrics_dir, branches_dir):
    if args and args[0] in ("-h", "--help"):
        _print_usage()
        return 0
    if not (not args or (len(args) == 1 and args[0] in ("--sessions", "--tools"))):
        print(f"branch: unexpected metrics argument '{args[0]}'", file=sys.stderr)
        _print_usage(sys.stderr)
        return 2
    import metrics

    saved = sys.argv
    sys.argv = ["metrics", metrics_dir, branches_dir, *args]
    try:
        metrics.main()
    finally:
        sys.argv = saved
    return 0


def _git_run(work_root, *git_args, no_prompt=False):
    import subprocess
    env = dict(os.environ, GIT_TERMINAL_PROMPT="0") if no_prompt else None
    return subprocess.run(["git", "-C", work_root, *git_args], capture_output=True, text=True, env=env)


def _dump_stderr(proc):
    if proc.stderr:
        sys.stderr.write(proc.stderr)


def _cmd_prune_remotes(args, work_root):
    import fnmatch
    base = "main"
    apply = False
    all_merged = False
    verbose = False
    keep_patterns = []
    prefixes = []
    i = 0
    while i < len(args):
        arg = args[i]
        if _match_opt(arg, "--base"):
            base, i = _take_value(args, i, "--base", "branch: --base needs a branch name")
        elif _match_opt(arg, "--keep"):
            pat, i = _take_value(args, i, "--keep", "branch: --keep needs a pattern")
            if not pat:
                print("branch: --keep pattern must be non-empty", file=sys.stderr)
                return 2
            keep_patterns.append(pat)
        elif _match_opt(arg, "--prefix"):
            pref, i = _take_value(args, i, "--prefix", "branch: --prefix needs a prefix")
            if not pref:
                print("branch: --prefix must be non-empty", file=sys.stderr)
                return 2
            prefixes.append(pref)
        elif arg == "--all-merged":
            all_merged = True
            i += 1
        elif arg == "--apply":
            apply = True
            i += 1
        elif arg == "--verbose":
            verbose = True
            i += 1
        elif arg in ("-h", "--help"):
            _print_usage()
            return 0
        else:
            print(f"branch: unknown option '{arg}'", file=sys.stderr)
            _print_usage(sys.stderr)
            return 2

    if not base or base.startswith("-") or ".." in base or any(ch.isspace() for ch in base):
        print(f"branch: invalid --base '{base}'", file=sys.stderr)
        return 2

    proc = _git_run(work_root, "remote", "get-url", "origin")
    if proc.returncode != 0:
        print("branch: remote 'origin' not found", file=sys.stderr)
        _dump_stderr(proc)
        return 1

    proc = _git_run(work_root, "fetch", "--prune", "origin", no_prompt=True)
    if proc.returncode != 0:
        print("branch: git fetch --prune origin failed", file=sys.stderr)
        _dump_stderr(proc)
        return 1

    base_ref = f"refs/remotes/origin/{base}"
    proc = _git_run(work_root, "rev-parse", "--verify", base_ref)
    if proc.returncode != 0:
        print(f"branch: remote base ref 'origin/{base}' not found", file=sys.stderr)
        _dump_stderr(proc)
        return 1

    for key, target in (("harness.keepBranch", keep_patterns), ("harness.prunePrefix", prefixes)):
        proc = _git_run(work_root, "config", "--get-all", key)
        if proc.returncode > 1:
            print(f"branch: failed reading git config {key} (exit {proc.returncode})", file=sys.stderr)
            _dump_stderr(proc)
            return 1
        if proc.returncode == 0:
            target.extend(line for line in proc.stdout.splitlines() if line)

    proc = _git_run(work_root, "worktree", "list", "--porcelain")
    if proc.returncode != 0:
        print("branch: git worktree list failed", file=sys.stderr)
        _dump_stderr(proc)
        return 1
    active = {
        line.removeprefix("branch refs/heads/")
        for line in proc.stdout.splitlines()
        if line.startswith("branch refs/heads/")
    }

    proc_unmerged = _git_run(
        work_root, "for-each-ref", f"--no-merged={base_ref}", "--format=%(refname:short)", "refs/remotes/origin/"
    )
    if proc_unmerged.returncode != 0:
        print("branch: git for-each-ref --no-merged failed", file=sys.stderr)
        _dump_stderr(proc_unmerged)
        return 1

    proc_merged = _git_run(
        work_root, "for-each-ref", f"--merged={base_ref}", "--format=%(refname:short)", "refs/remotes/origin/"
    )
    if proc_merged.returncode != 0:
        print("branch: git for-each-ref --merged failed", file=sys.stderr)
        _dump_stderr(proc_merged)
        return 1

    if apply and not prefixes and not all_merged:
        print(
            "branch: prune-remotes --apply requires --prefix <p> (or git config harness.prunePrefix) or --all-merged",
            file=sys.stderr,
        )
        return 2

    unmerged = 0
    for ref in proc_unmerged.stdout.splitlines():
        if not ref:
            continue
        name = ref.removeprefix("origin/")
        if name in ("origin", "HEAD"):
            continue
        unmerged += 1

    protected = _PROTECTED_BRANCHES | {base}
    candidates = []
    skipped_active = 0
    skipped_keep = 0
    skipped_prefix = 0
    for ref in proc_merged.stdout.splitlines():
        if not ref:
            continue
        name = ref.removeprefix("origin/")
        if name in protected or name.startswith("release/"):
            continue
        if name in active:
            skipped_active += 1
            continue
        if any(fnmatch.fnmatchcase(name, pat) for pat in keep_patterns):
            skipped_keep += 1
            continue
        if prefixes and not any(name.startswith(pref) for pref in prefixes):
            skipped_prefix += 1
            continue
        candidates.append(name)
        if verbose:
            print(name)

    if not apply:
        print(
            f"branch: prune-remotes dry-run base={base} candidates={len(candidates)} "
            f"skipped_active={skipped_active} skipped_keep={skipped_keep} "
            f"skipped_prefix={skipped_prefix} unmerged={unmerged}"
        )
        return 0

    deleted_remote = 0
    deleted_local = 0
    skipped_local = 0
    for start in range(0, len(candidates), 50):
        batch = candidates[start : start + 50]
        proc = _git_run(work_root, "push", "origin", "--delete", "--", *batch, no_prompt=True)
        if proc.returncode != 0:
            print(
                f"branch: batched remote delete failed (deleted_remote={deleted_remote} "
                f"deleted_local={deleted_local} skipped_local={skipped_local})",
                file=sys.stderr,
            )
            _dump_stderr(proc)
            return 1
        if verbose:
            _dump_stderr(proc)
        deleted_remote += len(batch)
        for name in batch:
            exists = _git_run(work_root, "show-ref", "--verify", "--quiet", f"refs/heads/{name}")
            if exists.returncode == 0:
                removed = _git_run(work_root, "branch", "-d", name)
                if removed.returncode == 0:
                    deleted_local += 1
                else:
                    skipped_local += 1
                    if verbose:
                        _dump_stderr(removed)

    print(
        f"branch: prune-remotes deleted_remote={deleted_remote} deleted_local={deleted_local} "
        f"skipped_local={skipped_local} skipped_active={skipped_active} "
        f"skipped_keep={skipped_keep} skipped_prefix={skipped_prefix} unmerged={unmerged}"
    )
    return 0


def main(argv=None):
    args = list(sys.argv[1:] if argv is None else argv)
    try:
        branch_override = ""
        i = 0
        while i < len(args):
            arg = args[i]
            if _match_opt(arg, "--branch"):
                branch_override, i = _take_value(args, i, "--branch", "branch: --branch needs a name")
                if not _valid_branch_name(branch_override):
                    print("branch: --branch must be non-empty without whitespace", file=sys.stderr)
                    return 2
            elif arg in ("-h", "--help"):
                _print_usage()
                return 0
            else:
                break

        if i >= len(args):
            _print_usage(sys.stderr)
            return 2
        cmd = args[i]
        rest = args[i + 1 :]

        # Also allow --branch NAME immediately after the subcommand for convenience.
        if rest and _match_opt(rest[0], "--branch"):
            branch_override, next_idx = _take_value(rest, 0, "--branch", "branch: --branch needs a name")
            if not _valid_branch_name(branch_override):
                print("branch: --branch must be non-empty without whitespace", file=sys.stderr)
                return 2
            rest = rest[next_idx:]

        if cmd in ("-h", "--help"):
            _print_usage()
            return 0
        info = _fast_git_info()
        if info is not None:
            work_root, common_root, git_dir, common_dir = info
            git_dirs = (git_dir, common_dir)
        else:
            work_root = _resolve_work_root()
            common_root = _resolve_common_root(work_root)
            git_dirs = None
        branches_dir = os.path.join(common_root, "target", "agent", "branches")
        metrics_dir = os.path.join(common_root, "target", "agent-metrics")

        if cmd == "init":
            return _cmd_init(rest, work_root, branches_dir, branch_override, git_dirs)
        if cmd == "contract":
            return _cmd_contract(rest, work_root, branches_dir, branch_override, git_dirs)
        if cmd == "round":
            return _cmd_round(rest, work_root, branches_dir, metrics_dir, branch_override, git_dirs)
        if cmd == "status":
            return _cmd_status(rest, work_root, branches_dir, branch_override, git_dirs)
        if cmd == "land":
            return _cmd_land(rest, work_root, branches_dir, branch_override, git_dirs)
        if cmd == "list":
            return _cmd_list(rest, branches_dir)
        if cmd == "metrics":
            return _cmd_metrics(rest, metrics_dir, branches_dir)
        if cmd == "prune-remotes":
            return _cmd_prune_remotes(rest, work_root)
        _print_usage(sys.stderr)
        return 2
    except _Exit as exit_exc:
        return exit_exc.code


if __name__ == "__main__":
    sys.exit(main())
