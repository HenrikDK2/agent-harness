"""List Rust workspace packages and their integration test targets, without building anything."""
import os
import sys

MAX_LINES = 400
MAX_BYTES = 8000
MAX_METADATA_BYTES = 16*1024*1024
MAX_MANIFEST_BYTES = 1024*1024
COMMAND = ("cargo","metadata","--locked","--offline","--no-deps","--format-version","1")
USAGE = """usage: bin/agent crates [FILTER]
List workspace crates as: path -> package -> [integration test targets].
FILTER is a case-insensitive part of a crate path, package name or test target name.
Write -- before a FILTER that starts with "-". This lists packages only; it does not verify Cargo.lock."""
CUT = "... truncated at {lines} lines / {bytes} bytes: {shown} of {total} crates shown; narrow with bin/agent crates FILTER"


def _fail(message,code=1):
    print(f"agent: crates: {message}",file=sys.stderr)
    return code


def _require(holds,problem):
    if not holds:
        raise ValueError(problem)


def _is_text_list(value):
    return isinstance(value,list) and all(isinstance(item,str) for item in value)


def _is_target(value):
    return isinstance(value,dict) and isinstance(value.get("name"),str) and _is_text_list(value.get("kind"))


def _workspace_crates(metadata):
    """Check every field used, so that bad metadata never reads as a smaller workspace."""
    _require(isinstance(metadata,dict),"the top level is not an object")
    root = metadata.get("workspace_root")
    _require(isinstance(root,str) and os.path.isabs(root),"workspace_root is not an absolute path")
    members = metadata.get("workspace_members")
    _require(_is_text_list(members),"workspace_members is not a list of strings")
    packages = metadata.get("packages")
    _require(isinstance(packages,list),"packages is not a list")
    by_id = {}
    for package in packages:
        _require(isinstance(package,dict) and all(isinstance(package.get(key),str) for key in ("id","name","manifest_path")),
                 "a package lacks a string id, name or manifest_path")
        _require(os.path.isabs(package["manifest_path"]),"a package manifest_path is not absolute")
        targets = package.get("targets")
        _require(isinstance(targets,list) and all(map(_is_target,targets)),
                 "package targets must each have a string name and a list of string kinds")
        by_id[package["id"]] = package
    crates = []
    for member in dict.fromkeys(members):
        _require(member in by_id,f"workspace member {member[:200]!r} is not in packages")
        package = by_id[member]
        folder = os.path.dirname(os.path.normpath(package["manifest_path"]))
        crates.append(dict(
            path=os.path.relpath(folder,root).replace(os.sep,"/"),
            name=package["name"],
            tests=sorted(target["name"] for target in package["targets"] if "test" in target["kind"]),
            root=root,
            manifest=package["manifest_path"],
        ))
    return sorted(crates,key=lambda crate: (crate["path"],crate["name"]))


def _steps_below(root,manifest):
    """Path components from the workspace root to the manifest, or None when it is not inside."""
    base,steps = ([part for part in path.split("/") if part not in ("",".")] for path in (root,manifest))
    below = steps[len(base):]
    if steps[:len(base)]!=base or not below or ".." in below:
        return None
    return below


def _open_below(root,steps):
    """Open one folder at a time, so that no symlink under the root is followed."""
    folder = os.O_RDONLY | os.O_DIRECTORY | os.O_NONBLOCK
    opened = []
    try:
        # The root itself may be reached through a symlink, as /var is on macOS.
        opened.append(os.open(root,folder))
        for step in steps[:-1]:
            opened.append(os.open(step,folder | os.O_NOFOLLOW,dir_fd=opened[-1]))
        return os.open(steps[-1],os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK,dir_fd=opened[-1])
    finally:
        for fd in opened:
            os.close(fd)


def _scan_autotests_disabled(text):
    """Before Python 3.11 there is no tomllib: find autotests = false in [package] line by line."""
    import re
    section = ""
    quote = None
    for line in text.splitlines():
        line = line.strip()
        if quote:
            if quote in line:
                quote = None
            continue
        if line.startswith("["):
            section = line.split("#")[0].strip()[1:-1].strip().strip("\"'")
            continue
        key = {"package": "autotests", "": r"package\s*\.\s*autotests"}.get(section)
        if key and re.fullmatch(rf"[\"']?{key}[\"']?\s*=\s*false\s*(#.*)?",line):
            return True
        # Lines inside a multi-line string are text, not sections or keys.
        start = re.match(r"[^#\"']*=\s*(\"\"\"|''')",line)
        if start and start[1] not in line[start.end():]:
            quote = start[1]
    return False


def _autotests_disabled(text):
    try:
        import tomllib
    except ImportError:
        return _scan_autotests_disabled(text)
    package = tomllib.loads(text).get("package")
    return isinstance(package,dict) and package.get("autotests") is False


def _autotests_note(root,manifest):
    """Say when Cargo does not discover tests/*.rs by itself, or why that cannot be told."""
    import errno
    import stat
    steps = _steps_below(root,manifest)
    if steps is None:
        return " (autotests unknown: Cargo.toml is outside the workspace root)"
    try:
        fd = _open_below(root,steps)
        try:
            if not stat.S_ISREG(os.fstat(fd).st_mode):
                return " (autotests unknown: Cargo.toml is not a regular file)"
            with open(fd,"rb",closefd=False) as stream:
                content = stream.read(MAX_MANIFEST_BYTES+1)
        finally:
            os.close(fd)
        if len(content)>MAX_MANIFEST_BYTES:
            return " (autotests unknown: Cargo.toml is over 1 MiB)"
        disabled = _autotests_disabled(content.decode("utf-8-sig"))
    except OSError as error:
        reason = "symlinks are not followed" if error.errno in (errno.ELOOP,errno.ENOTDIR) else error.strerror
        return f" (autotests unknown: cannot open Cargo.toml: {reason})"
    except UnicodeDecodeError:
        return " (autotests unknown: Cargo.toml is not UTF-8)"
    except (ValueError,RecursionError):
        return " (autotests unknown: cannot parse Cargo.toml)"
    return " (autotests = false)" if disabled else ""


def _visible(text):
    """Keep a name on one line: control characters, line separators and lone surrogates become escapes."""
    return "".join(char if char.isprintable() else char.encode("unicode_escape").decode() for char in text)


def _row(crate):
    tests = ", ".join(map(_visible,crate["tests"]))
    return dict(listing=f"{_visible(crate['path'])} -> {_visible(crate['name'])} -> [{tests}]",
                note=_autotests_note(crate["root"],crate["manifest"]))


def _capped(rows):
    lines = [row["listing"]+row["note"] for row in rows]
    if len(lines)<=MAX_LINES and sum(len(line.encode())+1 for line in lines)<=MAX_BYTES:
        return lines
    total = len(lines)
    room = MAX_BYTES-len(CUT.format(lines=MAX_LINES,bytes=MAX_BYTES,shown=total,total=total))-1
    shown = []
    for line in lines[:MAX_LINES-1]:
        size = len(line.encode())+1
        if size>room:
            break
        shown.append(line)
        room -= size
    if not shown:
        # One crate with very many test targets: cut the list, never the note after it.
        keep = room-len("...\n")-len(rows[0]["note"].encode())
        shown = [rows[0]["listing"].encode()[:keep].decode(errors="ignore")+"..."+rows[0]["note"]]
    return [*shown,CUT.format(lines=MAX_LINES,bytes=MAX_BYTES,shown=len(shown),total=total)]


def _cargo_metadata():
    """Run cargo, keeping at most one byte more than the limit of what it prints."""
    import subprocess
    import tempfile
    with tempfile.TemporaryFile() as errors:
        with subprocess.Popen(COMMAND,stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=errors) as cargo:
            output = cargo.stdout.read(MAX_METADATA_BYTES+1)
            if len(output)>MAX_METADATA_BYTES:
                cargo.kill()
        errors.seek(0)
        return subprocess.CompletedProcess(COMMAND,cargo.returncode,output,errors.read(MAX_BYTES-200))


def main(argv=None):
    argv = sys.argv[1:] if argv is None else argv
    if argv in (["-h"],["--help"]):
        print(USAGE)
        return 0
    end = argv.index("--") if "--" in argv else len(argv)
    options = [arg for arg in argv[:end] if arg.startswith("-")]
    filters = [arg for arg in argv[:end] if not arg.startswith("-")]+argv[end+1:]
    if options:
        known = options[0] in ("-h","--help")
        problem = f"{options[0]} takes no other arguments" if known else f"unknown option: {options[0]}"
        return _fail(f"{problem}\n{USAGE}",2)
    if len(filters)>1:
        return _fail(f"takes at most one FILTER\n{USAGE}",2)

    import json
    try:
        run = _cargo_metadata()
    except OSError as error:
        return _fail(f"cannot run cargo: {error.strerror}; install Rust or add cargo to PATH")
    if len(run.stdout)>MAX_METADATA_BYTES:
        return _fail("cargo metadata printed more than 16 MiB")
    if run.returncode:
        sys.stderr.write(run.stderr.decode(errors="ignore"))
        return _fail(f"cargo metadata failed (exit {run.returncode})")
    try:
        crates = _workspace_crates(json.loads(run.stdout.decode("utf-8")))
    except (ValueError,RecursionError) as error:
        return _fail(f"unexpected cargo metadata output: {str(error)[:300]}")

    if filters:
        wanted = filters[0].casefold()
        crates = [crate for crate in crates
                  if any(wanted in text.casefold() for text in (crate["path"],crate["name"],*crate["tests"]))]
        if not crates:
            print(f"no crates matching {_visible(filters[0][:200])}")
            return 1
    print("\n".join(_capped([_row(crate) for crate in crates])) if crates else "no workspace crates")
    return 0
