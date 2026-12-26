"""List Rust workspace packages and their integration test targets, without building anything."""
import os
import sys

MAX_LINES = 400
MAX_BYTES = 8000
MAX_METADATA_BYTES = 16*1024*1024
MAX_MANIFEST_BYTES = 1024*1024
MAX_STDERR_BYTES = MAX_BYTES-200
MAX_OUTSIDE_PATH = 4096
MAX_TOML_DEPTH = 64
COMMAND = ("cargo","metadata","--locked","--offline","--no-deps","--format-version","1")
USAGE = """usage: bin/agent crates [FILTER]
List workspace crates as: path -> package -> [integration test targets].
FILTER is a case-insensitive part of a crate path, package name or test target name.
Write -- before a FILTER that starts with "-". This lists packages only; it does not verify Cargo.lock."""
CUT = "... truncated at {lines} lines / {bytes} bytes: {shown} of {total} crates shown; narrow with bin/agent crates FILTER"
_TOML_ESCAPES = {"b": "\b", "t": "\t", "n": "\n", "f": "\f", "r": "\r", '"': '"', "\\": "\\"}


def _fail(message,code=1):
    print(f"agent: crates: {message}",file=sys.stderr)
    return code


def _require(holds,problem):
    if not holds:
        raise ValueError(problem)


def _unique_object(pairs):
    obj = {}
    for key,value in pairs:
        if key in obj:
            raise ValueError(f"duplicate JSON key {key[:200]!r}")
        obj[key] = value
    return obj


def _is_text_list(value):
    return isinstance(value,list) and all(isinstance(item,str) for item in value)


def _is_target(value):
    return isinstance(value,dict) and isinstance(value.get("name"),str) and _is_text_list(value.get("kind"))


def _path_parts(path):
    return [part for part in path.split("/") if part not in ("",".")]


def _steps_below_parts(base,manifest):
    """Path components from a pre-split workspace root to the manifest, or None when it is not inside."""
    steps = _path_parts(manifest)
    if len(steps)<=len(base) or any(left!=right for left,right in zip(steps,base)):
        return None
    below = steps[len(base):]
    if ".." in below:
        return None
    return below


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
        package_id = package["id"]
        _require(package_id not in by_id,f"duplicate package id {package_id[:200]!r}")
        by_id[package_id] = package
    base = _path_parts(root)
    seen_members = set()
    crates = []
    for member in members:
        _require(member not in seen_members,f"duplicate workspace member {member[:200]!r}")
        seen_members.add(member)
        _require(member in by_id,f"workspace member {member[:200]!r} is not in packages")
        package = by_id[member]
        manifest = package["manifest_path"]
        steps = _steps_below_parts(base,manifest)
        if steps is not None:
            path = "/".join(steps[:-1]) or "."
        else:
            folder = os.path.dirname(os.path.normpath(manifest)).replace(os.sep,"/")
            path = folder if len(folder)<=MAX_OUTSIDE_PATH else folder[:MAX_OUTSIDE_PATH-3]+"..."
        crates.append(dict(
            path=path,
            name=package["name"],
            tests=sorted(target["name"] for target in package["targets"] if "test" in target["kind"]),
            root=root,
            steps=steps,
        ))
    return sorted(crates,key=lambda crate: (crate["path"],crate["name"]))


def _steps_below(root,manifest):
    """Path components from the workspace root to the manifest, or None when it is not inside."""
    return _steps_below_parts(_path_parts(root),manifest)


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


def _is_bare_key_char(char):
    return char.isascii() and (char.isalnum() or char in "_-")


def _scan_autotests_disabled(text):
    """Before Python 3.11 there is no tomllib: lex TOML to check package.autotests == false."""
    length = len(text)
    pos = 0
    found = None

    def skip_ws():
        nonlocal pos
        while pos<length and text[pos] in (" ","\t"):
            pos += 1

    def skip_ws_nl_comments():
        nonlocal pos
        while pos<length:
            char = text[pos]
            if char in (" ","\t","\r","\n"):
                pos += 1
            elif char=="#":
                pos += 1
                while pos<length and text[pos]!="\n":
                    pos += 1
            else:
                break

    def expect_eol():
        nonlocal pos
        skip_ws()
        if pos<length and text[pos]=="#":
            while pos<length and text[pos]!="\n":
                pos += 1
        if pos>=length:
            return
        if text[pos]=="\r" and pos+1<length and text[pos+1]=="\n":
            pos += 2
            return
        if text[pos]=="\n":
            pos += 1
            return
        raise ValueError(f"unexpected character {text[pos]!r} at offset {pos}")

    def read_escape(multiline):
        nonlocal pos
        if pos>=length:
            raise ValueError("unterminated escape sequence")
        char = text[pos]
        if multiline and char in (" ","\t","\r","\n"):
            while pos<length and text[pos] in (" ","\t"):
                pos += 1
            if pos<length and text[pos]=="\r" and pos+1<length and text[pos+1]=="\n":
                pos += 2
            elif pos<length and text[pos]=="\n":
                pos += 1
            else:
                raise ValueError("invalid line-ending backslash escape")
            while pos<length and text[pos] in (" ","\t","\r","\n"):
                pos += 1
            return ""
        pos += 1
        if char in _TOML_ESCAPES:
            return _TOML_ESCAPES[char]
        if char in ("u","U"):
            digits = 4 if char=="u" else 8
            hex_part = text[pos:pos+digits]
            if len(hex_part)!=digits or not all(item in "0123456789abcdefABCDEF" for item in hex_part):
                raise ValueError("invalid unicode escape")
            code = int(hex_part,16)
            if code>0x10FFFF or 0xD800<=code<=0xDFFF:
                raise ValueError("invalid unicode scalar value")
            pos += digits
            return chr(code)
        raise ValueError(f"invalid escape \\{char}")

    def read_basic_string(multiline,capture=False):
        nonlocal pos
        out = [] if capture else None
        pos += 3 if multiline else 1
        if multiline:
            if pos<length and text[pos]=="\r" and pos+1<length and text[pos+1]=="\n":
                pos += 2
            elif pos<length and text[pos]=="\n":
                pos += 1
        while pos<length:
            char = text[pos]
            if char=="\\":
                pos += 1
                escaped = read_escape(multiline)
                if capture:
                    out.append(escaped)
                continue
            if multiline:
                if text.startswith('"""',pos):
                    run = 3
                    while pos+run<length and text[pos+run]=='"':
                        run += 1
                    if run>5:
                        raise ValueError("too many quotes in multiline basic string")
                    if capture and run>3:
                        out.append('"'*(run-3))
                    pos += run
                    return "".join(out) if capture else None
                pos += 1
                if capture:
                    out.append(char)
            else:
                if char=='"':
                    pos += 1
                    return "".join(out) if capture else None
                if char in ("\n","\r"):
                    raise ValueError("unclosed basic string")
                pos += 1
                if capture:
                    out.append(char)
        raise ValueError("unclosed basic string")

    def read_literal_string(multiline,capture=False):
        nonlocal pos
        pos += 3 if multiline else 1
        if multiline:
            if pos<length and text[pos]=="\r" and pos+1<length and text[pos+1]=="\n":
                pos += 2
            elif pos<length and text[pos]=="\n":
                pos += 1
        start = pos
        while pos<length:
            if multiline:
                if text.startswith("'''",pos):
                    run = 3
                    while pos+run<length and text[pos+run]=="'":
                        run += 1
                    if run>5:
                        raise ValueError("too many quotes in multiline literal string")
                    end = pos+(run-3)
                    pos += run
                    return text[start:end] if capture else None
                pos += 1
            else:
                char = text[pos]
                if char=="'":
                    end = pos
                    pos += 1
                    return text[start:end] if capture else None
                if char in ("\n","\r"):
                    raise ValueError("unclosed literal string")
                pos += 1
        raise ValueError("unclosed literal string")

    def read_key_part():
        nonlocal pos
        if pos>=length:
            raise ValueError("expected key")
        char = text[pos]
        if char=='"':
            if text.startswith('"""',pos):
                raise ValueError("multiline string cannot be a key")
            return read_basic_string(False,capture=True)
        if char=="'":
            if text.startswith("'''",pos):
                raise ValueError("multiline string cannot be a key")
            return read_literal_string(False,capture=True)
        start = pos
        while pos<length and _is_bare_key_char(text[pos]):
            pos += 1
        if pos==start:
            raise ValueError(f"invalid key at offset {pos}")
        return text[start:pos]

    def read_dotted_key():
        nonlocal pos
        parts = [read_key_part()]
        while True:
            skip_ws()
            if pos<length and text[pos]==".":
                pos += 1
                skip_ws()
                parts.append(read_key_part())
            else:
                return tuple(parts)

    def record(full_path,value):
        nonlocal found
        if full_path==("package","autotests"):
            if found is not None:
                raise ValueError("duplicate package.autotests key")
            found = value

    def read_value(prefix,depth):
        nonlocal pos
        if depth>MAX_TOML_DEPTH:
            raise ValueError("TOML nesting too deep")
        skip_ws()
        if pos>=length:
            raise ValueError("missing value")
        if text.startswith('"""',pos):
            read_basic_string(True)
            return "other"
        if text[pos]=='"':
            read_basic_string(False)
            return "other"
        if text.startswith("'''",pos):
            read_literal_string(True)
            return "other"
        if text[pos]=="'":
            read_literal_string(False)
            return "other"
        if text[pos]=="[":
            pos += 1
            while True:
                skip_ws_nl_comments()
                if pos>=length:
                    raise ValueError("unclosed array")
                if text[pos]=="]":
                    pos += 1
                    return "other"
                read_value(None,depth+1)
                skip_ws_nl_comments()
                if pos<length and text[pos]==",":
                    pos += 1
                    continue
                if pos<length and text[pos]=="]":
                    pos += 1
                    return "other"
                raise ValueError("expected ',' or ']' in array")
        if text[pos]=="{":
            pos += 1
            skip_ws()
            if pos<length and text[pos]=="}":
                pos += 1
                return "other"
            while True:
                key = read_dotted_key()
                skip_ws()
                if pos>=length or text[pos]!="=":
                    raise ValueError("expected '=' in inline table")
                pos += 1
                full = (prefix+key) if prefix is not None else None
                value = read_value(full,depth+1)
                if full is not None:
                    record(full,value)
                skip_ws()
                if pos<length and text[pos]==",":
                    pos += 1
                    skip_ws()
                    continue
                if pos<length and text[pos]=="}":
                    pos += 1
                    return "other"
                raise ValueError("expected ',' or '}' in inline table")
        start = pos
        while pos<length and text[pos] not in ("\n","\r","#",",","]","}"):
            pos += 1
        token = text[start:pos].rstrip(" \t")
        if not token:
            raise ValueError("missing value")
        if token=="false":
            return False
        if token=="true":
            return True
        return "other"

    section = ()
    while True:
        skip_ws_nl_comments()
        if pos>=length:
            break
        if text[pos]=="[":
            if text.startswith("[[",pos):
                pos += 2
                skip_ws()
                read_dotted_key()
                skip_ws()
                if not text.startswith("]]",pos):
                    raise ValueError("unclosed array table header")
                pos += 2
                expect_eol()
                section = None
            else:
                pos += 1
                skip_ws()
                section = read_dotted_key()
                skip_ws()
                if pos>=length or text[pos]!="]":
                    raise ValueError("unclosed table header")
                pos += 1
                expect_eol()
        else:
            key = read_dotted_key()
            skip_ws()
            if pos>=length or text[pos]!="=":
                raise ValueError("expected '=' after key")
            pos += 1
            full = (section+key) if section is not None else None
            value = read_value(full,0)
            if full is not None:
                record(full,value)
            expect_eol()
    return found is False


def _autotests_disabled(text):
    try:
        import tomllib
    except ImportError:
        return _scan_autotests_disabled(text)
    package = tomllib.loads(text).get("package")
    return isinstance(package,dict) and package.get("autotests") is False


def _autotests_note(root,steps):
    """Say when Cargo does not discover tests/*.rs by itself, or why that cannot be told."""
    import errno
    import stat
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
                note=_autotests_note(crate["root"],crate["steps"]))


def _capped(crates):
    total = len(crates)
    if total<=MAX_LINES:
        rows = [_row(crate) for crate in crates]
        lines = [row["listing"]+row["note"] for row in rows]
        if sum(len(line.encode())+1 for line in lines)<=MAX_BYTES:
            return lines
    else:
        rows = []
    room = MAX_BYTES-len(CUT.format(lines=MAX_LINES,bytes=MAX_BYTES,shown=total,total=total))-1
    shown = []
    first = None
    for index,crate in enumerate(crates[:MAX_LINES-1]):
        row = rows[index] if rows else _row(crate)
        if first is None:
            first = row
        line = row["listing"]+row["note"]
        size = len(line.encode())+1
        if size>room:
            break
        shown.append(line)
        room -= size
    if not shown:
        # One crate with very many test targets: cut the list, never the note after it.
        keep = max(0,room-len("...\n")-len(first["note"].encode()))
        shown = [first["listing"].encode()[:keep].decode(errors="ignore")+"..."+first["note"]]
    return [*shown,CUT.format(lines=MAX_LINES,bytes=MAX_BYTES,shown=len(shown),total=total)]


def _cargo_metadata():
    """Run cargo, concurrently draining bounded stdout (16 MiB) and stderr (<8 KiB) pipes in memory."""
    import selectors
    import subprocess
    stdout_chunks = []
    stderr_chunks = []
    stdout_size = 0
    stderr_size = 0
    stdout_exceeded = False
    finished = False
    with subprocess.Popen(COMMAND,stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.PIPE) as cargo:
        try:
            with selectors.DefaultSelector() as selector:
                selector.register(cargo.stdout,selectors.EVENT_READ,"stdout")
                selector.register(cargo.stderr,selectors.EVENT_READ,"stderr")
                while selector.get_map():
                    for key,_ in selector.select():
                        chunk = os.read(key.fd,65536)
                        if not chunk:
                            selector.unregister(key.fileobj)
                            key.fileobj.close()
                            continue
                        if key.data=="stdout":
                            remaining = MAX_METADATA_BYTES+1-stdout_size
                            if remaining>0:
                                piece = chunk[:remaining]
                                stdout_chunks.append(piece)
                                stdout_size += len(piece)
                            if stdout_size>MAX_METADATA_BYTES:
                                stdout_exceeded = True
                                break
                        else:
                            remaining = MAX_STDERR_BYTES-stderr_size
                            if remaining>0:
                                piece = chunk[:remaining]
                                stderr_chunks.append(piece)
                                stderr_size += len(piece)
                    if stdout_exceeded:
                        break
                finished = not stdout_exceeded
        finally:
            for stream in (cargo.stdout,cargo.stderr):
                if stream and not stream.closed:
                    stream.close()
            if not finished and cargo.poll() is None:
                cargo.terminate()
                try:
                    cargo.wait(timeout=2)
                except subprocess.TimeoutExpired:
                    cargo.kill()
                    cargo.wait()
        cargo.wait()
        return subprocess.CompletedProcess(COMMAND,cargo.returncode,b"".join(stdout_chunks),b"".join(stderr_chunks))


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
        diagnostic = run.stderr.decode(errors="ignore")
        if diagnostic:
            sys.stderr.write(diagnostic)
            if not diagnostic.endswith("\n"):
                sys.stderr.write("\n")
        return _fail(f"cargo metadata failed (exit {run.returncode})")
    try:
        crates = _workspace_crates(json.loads(run.stdout.decode("utf-8"),object_pairs_hook=_unique_object))
    except (ValueError,RecursionError) as error:
        return _fail(f"unexpected cargo metadata output: {str(error)[:300]}")

    if filters:
        wanted = filters[0].casefold()
        crates = [crate for crate in crates
                  if any(wanted in text.casefold() for text in (crate["path"],crate["name"],*crate["tests"]))]
        if not crates:
            print(f"no crates matching {_visible(filters[0][:200])}")
            return 1
    print("\n".join(_capped(crates)) if crates else "no workspace crates")
    return 0
