"""List Rust workspace packages and their integration test targets, without building anything."""
import os
import sys

MAX_LINES = 400
MAX_BYTES = 8000
COMMAND = ("cargo","metadata","--locked","--offline","--no-deps","--format-version","1")
USAGE = """usage: bin/agent crates [FILTER]
List workspace crates as: path -> package -> [integration test targets].
FILTER is a case-insensitive part of a crate path, package name or test target name.
This lists packages only; it does not verify Cargo.lock."""
CUT = "... truncated at {lines} lines / {bytes} bytes: {shown} of {total} crates shown; narrow with bin/agent crates FILTER"


def _fail(message,code=1):
    print(f"agent: crates: {message}",file=sys.stderr)
    return code


def _workspace_crates(metadata):
    root = metadata["workspace_root"]
    members = set(metadata["workspace_members"])
    crates = []
    for package in metadata["packages"]:
        if package["id"] not in members:
            continue
        manifest = package["manifest_path"]
        crates.append(dict(
            path=os.path.relpath(os.path.dirname(manifest),root).replace(os.sep,"/"),
            name=package["name"],
            tests=sorted(target["name"] for target in package["targets"] if "test" in target.get("kind",[])),
            manifest=manifest,
        ))
    return sorted(crates,key=lambda crate: (crate["path"],crate["name"]))


def _autotests_note(manifest):
    """Say when Cargo does not discover tests/*.rs by itself, or why that cannot be told."""
    import stat
    try:
        import tomllib
    except ImportError:
        return " (autotests unknown: needs Python 3.11+)"
    try:
        fd = os.open(manifest,os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
        if not stat.S_ISREG(os.fstat(fd).st_mode):
            os.close(fd)
            return " (autotests unknown: Cargo.toml is not a regular file)"
        with os.fdopen(fd,"rb") as stream:
            package = tomllib.load(stream).get("package")
    except OSError as error:
        return f" (autotests unknown: Cargo.toml: {error.strerror})"
    except ValueError:
        return " (autotests unknown: cannot parse Cargo.toml)"
    if isinstance(package,dict) and package.get("autotests") is False:
        return " (autotests = false)"
    return ""


def _capped(lines):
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
        # One crate with very many test targets: show as much of its row as fits.
        shown = [lines[0].encode()[:room-4].decode(errors="ignore")+"..."]
    return [*shown,CUT.format(lines=MAX_LINES,bytes=MAX_BYTES,shown=len(shown),total=total)]


def main(argv=None):
    argv = sys.argv[1:] if argv is None else argv
    if "-h" in argv or "--help" in argv:
        print(USAGE)
        return 0
    options = [arg for arg in argv if arg.startswith("-")]
    if options or len(argv)>1:
        problem = f"unknown option: {options[0]}" if options else "takes at most one FILTER"
        return _fail(f"{problem}\n{USAGE}",2)

    import json
    import subprocess
    try:
        run = subprocess.run(COMMAND,stdin=subprocess.DEVNULL,capture_output=True,text=True,
                             encoding="utf-8",errors="replace")
    except OSError as error:
        return _fail(f"cannot run cargo: {error.strerror}; install Rust or add cargo to PATH")
    if run.returncode:
        sys.stderr.write(run.stderr.encode()[:MAX_BYTES-200].decode(errors="ignore"))
        return _fail(f"cargo metadata failed (exit {run.returncode})")
    try:
        crates = _workspace_crates(json.loads(run.stdout))
    except (ValueError,KeyError,TypeError,AttributeError) as error:
        return _fail(f"unexpected cargo metadata output: {type(error).__name__}: {str(error)[:200]}")

    if argv:
        wanted = argv[0].casefold()
        crates = [crate for crate in crates
                  if any(wanted in text.casefold() for text in (crate["path"],crate["name"],*crate["tests"]))]
        if not crates:
            # An argument that is not UTF-8 must not end in a traceback.
            print(f"no crates matching {argv[0][:200]}".encode(errors="replace").decode())
            return 1
    lines = [f"{crate['path']} -> {crate['name']} -> [{', '.join(crate['tests'])}]{_autotests_note(crate['manifest'])}"
             for crate in crates]
    print("\n".join(_capped(lines)) if lines else "no workspace crates")
    return 0
