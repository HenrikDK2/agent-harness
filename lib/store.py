"""Local, content-addressed parse cache. No source verification by mtime."""
from collections import OrderedDict
from contextlib import closing, contextmanager
import hashlib
import json
import os
from pathlib import Path
import re
import sqlite3
import stat
import subprocess
import time
from pages import physical

LIMIT = 2_000_000
RAW_CACHE_LIMIT = 32_000_000
MAX_DIR_FDS = 256
CACHE_CHUNK = 400

# Validate the parse envelope without transferring skipped records to Python.
# CASE short-circuits before JSON accessors that throw on malformed input.
_VALID_PAYLOAD = """CASE
        WHEN typeof(payload)='text' AND instr(payload,char(0))=0 AND json_valid(payload)
        THEN json_type(payload)='array' AND json_array_length(payload)=3
             AND json_type(payload,'$[0]')='array'
             AND json_type(payload,'$[1]')='array'
             AND json_type(payload,'$[2]')='text'
        ELSE 0 END"""

CHECK_PAYLOAD = f"SELECT 1 FROM cache WHERE id=? AND {_VALID_PAYLOAD}"


def digest(value):
    return hashlib.sha256(value if isinstance(value, bytes) else value.encode()).hexdigest()


def git(*args, data=None, max_output=0):
    argv = ["git","--no-replace-objects",*args]
    env = dict(os.environ,GIT_NO_LAZY_FETCH="1",GIT_TERMINAL_PROMPT="0",GIT_LITERAL_PATHSPECS="1")
    if max_output:
        # A patch can contain much more text than the caller has room to display.
        from tempfile import TemporaryFile
        with TemporaryFile() as errors, subprocess.Popen(argv,stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE,stderr=errors,env=env) as proc:
            output = proc.stdout.read(max_output+1)
            if len(output)>max_output:
                proc.kill()
                return output
            code = proc.wait()
            errors.seek(0)
            stderr = errors.read(800)
    else:
        proc = subprocess.run(argv,input=data,capture_output=True,env=env)
        code,output,stderr = proc.returncode,proc.stdout,proc.stderr
    if code:
        raise ValueError(stderr.decode(errors="replace")[:200] or "Git object unavailable")
    return output


def commit(value):
    if not re.fullmatch(r"[a-f0-9]{40}(?:[a-f0-9]{24})?", value) or git("cat-file", "-t", value) != b"commit\n":
        raise ValueError("expected exact local commit SHA")
    return value


def safe(path):
    if not path or path.startswith("/") or set(path.split("/")) & {"", ".", "..", ".git"}:
        raise ValueError("expected repository-relative path")
    return path


def _read_regular(name, fd, limit):
    with os.fdopen(os.open(name, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=fd), "rb") as f:
        if not stat.S_ISREG(os.fstat(f.fileno()).st_mode):
            raise ValueError("not a file")
        return f.read(limit + 1)


def workfile(path, limit=LIMIT, *, dirs=None):
    parts = safe(path).split("/")
    if dirs is None:
        fd = os.open(".", os.O_DIRECTORY)
        try:
            for part in parts[:-1]:
                child = os.open(part, os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=fd)
                os.close(fd)
                fd = child
            return _read_regular(parts[-1], fd, limit)
        finally:
            os.close(fd)
    fd = dirs.get("")
    if fd is None:
        fd = dirs[""] = os.open(".", os.O_DIRECTORY)
    else:
        dirs.move_to_end("")
    prefix = ""
    for part in parts[:-1]:
        prefix = f"{prefix}/{part}" if prefix else part
        child = dirs.get(prefix)
        if child is None:
            if len(dirs) >= MAX_DIR_FDS:
                # Never evict root ("") or the active parent fd.
                for old_key, old_fd in list(dirs.items()):
                    if old_key != "" and old_fd != fd:
                        del dirs[old_key]
                        os.close(old_fd)
                        break
            child = os.open(part, os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=fd)
            dirs[prefix] = child
        else:
            dirs.move_to_end(prefix)
        fd = child
    return _read_regular(parts[-1], fd, limit)


def cache_home():
    """XDG ignores a relative path; following it would write inside the checkout."""
    base = os.environ.get("XDG_CACHE_HOME", "")
    if not os.path.isabs(base):
        base = os.path.join(os.path.expanduser("~"), ".cache")
    if not os.path.isabs(base):
        raise ValueError("set HOME or XDG_CACHE_HOME to an absolute path")
    return Path(base)


class Damaged(ValueError):
    """The index lost or garbled rows that the source files can replace."""
    def __init__(self, db, key=""):
        super().__init__("incomplete cache; invalidate and index")
        self.db, self.key = db, key

    def repair(self):
        self.db.db.rollback()
        bad = {self.key} if self.key else set()
        sample = {}
        for path, info in self.db.files.items():
            if "key" in info and info["key"] not in sample:
                sample[info["key"]] = (path, info)
        keys = list(sample)
        for start in range(0, len(keys), CACHE_CHUNK):
            chunk = keys[start:start + CACHE_CHUNK]
            marks = ",".join("?" * len(chunk))
            rows = dict(self.db.db.execute(f"SELECT id, payload FROM cache WHERE id IN ({marks})", chunk))
            for key in chunk:
                if key in bad:
                    continue
                if key not in rows:
                    bad.add(key)
                    continue
                try:
                    self.db._decode_record(*sample[key], rows[key])
                except Damaged:
                    bad.add(key)
        self.db.db.execute("DELETE FROM manifests WHERE id=?", (self.db.key,))
        bad_list = list(bad)
        for start in range(0, len(bad_list), CACHE_CHUNK):
            chunk = bad_list[start:start + CACHE_CHUNK]
            marks = ",".join("?" * len(chunk))
            self.db.db.execute(f"DELETE FROM cache WHERE id IN ({marks})", chunk)
            self.db.db.execute(f"DELETE FROM renditions WHERE id IN ({marks})", chunk)
        self.db.db.commit()
        self.db.db.close()


def set_aside(error):
    """Move an unreadable database away once, so the next open starts a new one. Says whether to retry."""
    if getattr(error, "sqlite_errorcode", 0) & 255 not in (sqlite3.SQLITE_CORRUPT, sqlite3.SQLITE_NOTADB):
        return False
    import fcntl
    path = cache_home()/"agent-peek"/"index.sqlite"
    with path.with_suffix(".lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        try:
            with closing(sqlite3.connect(path, timeout=10)) as db:
                if db.execute("PRAGMA quick_check(1)").fetchone() == ("ok",):
                    return True    # another process already replaced it
        except sqlite3.DatabaseError as cause:
            if isinstance(cause, sqlite3.OperationalError):
                return False
        # A journal belongs to the old file. Next to a new one it would be replayed into it.
        for suffix in ("-journal", "-wal", "-shm"):
            path.with_name(path.name+suffix).unlink(missing_ok=True)
        try:
            path.replace(path.with_suffix(".damaged"))
        except FileNotFoundError:
            pass
    return True


def shown(raw):
    """A path as text. A name that is not UTF-8 is listed with escapes; it cannot be opened by that text."""
    return raw.decode(errors="backslashreplace")


def readable(raw):
    try:
        raw.decode()
        return True
    except UnicodeDecodeError:
        return False


def repo_root():
    return Path(os.fsdecode(git("rev-parse","--show-toplevel").removesuffix(b"\n"))).resolve()


def inventory(sha, scope, *, root=None):
    paths = [safe(scope)] if scope else []
    if sha:
        for entry in git("ls-tree", "-rlz", sha, "--", *paths).split(b"\0"):
            if entry:
                info, name = entry.split(b"\t", 1)
                mode, _kind, oid, size = info.split()
                yield shown(name), ("?" if not readable(name) else
                                    oid.decode() if mode.startswith(b"100") and int(size) <= LIMIT else "-")
    else:
        root = root or repo_root()
        excluded = []
        try:
            cache = cache_home().resolve()
        except ValueError:
            cache = None
        if cache is not None:
            for directory in ("agent-peek","agent-logs"):
                folder = (cache/directory).resolve()
                if folder != root and folder.is_relative_to(root):
                    excluded.append(os.fsencode(folder.relative_to(root))+b"/")
        prefixes = tuple(excluded)
        names = git("ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", *paths)
        for name in sorted(set(names.split(b"\0")) - {b""}):
            if not name.startswith(prefixes):
                yield shown(name), "" if readable(name) else "?"


def blobs(entries):
    """Batch read only bounded regular Git blobs; never checkout a ref."""
    if not entries:
        return
    env = dict(os.environ, GIT_NO_LAZY_FETCH="1", GIT_TERMINAL_PROMPT="0")
    with subprocess.Popen(["git", "--no-replace-objects", "cat-file", "--batch"], stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, env=env) as proc:
        try:
            for path, oid in entries:
                proc.stdin.write(oid.encode()+b"\n")
                proc.stdin.flush()
                header = proc.stdout.readline().split()
                if len(header) != 3 or header[:2] != [oid.encode(), b"blob"]:
                    raise ValueError("unavailable blob")
                size = int(header[2])
                if not 0 <= size <= LIMIT:
                    raise ValueError("unavailable blob")
                content = proc.stdout.read(size)
                if proc.stdout.read(1) != b"\n":
                    raise ValueError("short Git read")
                yield path, content
        finally:
            proc.stdin.close()


class Row(dict):
    """A declaration. PERF: ID1 — hash its ID only when something asks for it; tests/retrieval_perf.py."""
    __slots__ = ()

    def __missing__(self, key):
        if key != "id":
            raise KeyError(key)
        value = self["id"] = digest(json.dumps([[self["path"], self["kind"], self["q"]], self["nth"]]))[:16]
        return value


BATCH = 32_000_000      # source bytes held before parsing
PARALLEL = 1_000_000    # below this, starting workers costs more than it saves


def parse_one(key, raw, lang):
    from structure import parse, BINARY
    body = ""
    try:
        if lang in BINARY:
            from extract import extract
            text, issue = extract(raw, lang)
            rows, edges, warning = parse(text, "markdown")
            payload = rows, edges, issue+("; "+warning if warning else "")
            body = digest(text)+"\n"+text
        else:
            payload = parse(raw.decode(), lang)
    except UnicodeDecodeError:
        payload = [], [], "encoding"
    return key, json.dumps(payload), body, payload[2]


def parse_all(jobs, load):
    """Parse on every core. PERF: PARSE2 — tests/retrieval_perf.py.

    Each worker owns one pipe and a fixed share, so a worker whose parent was killed fails its next write and ends.
    Whatever a lost worker did not deliver is parsed here."""
    import sys
    cores = min(8, len(os.sched_getaffinity(0))) if sys.platform == "linux" else 1
    left = {job[0]: job for job in jobs}
    if load >= PARALLEL and cores > 1 and len(jobs) > 1:
        for done in workers(jobs, min(cores, len(jobs))):
            del left[done[0]]
            yield done
    for job in left.values():
        yield parse_one(*job)


def workers(jobs, count):
    import pickle
    import selectors
    shares = [[] for _ in range(count)]
    # Largest first and dealt back and forth, so the shares end up about equal.
    for i, job in enumerate(sorted(jobs, key=lambda job: -len(job[1]))):
        turn, place = divmod(i, count)
        shares[place if turn % 2 == 0 else count-1-place].append(job)
    parse_one("", b"", "rust")    # load the parsers once, before the split
    pipes = {}
    try:
        for share in shares:
            read, write = os.pipe()
            try:
                pid = os.fork()
            except OSError:    # no room for another process
                os.close(read)
                os.close(write)
                break
            if not pid:
                try:
                    for other in (read, *pipes):
                        os.close(other)
                    with os.fdopen(write, "wb") as out:
                        for job in share:
                            frame = pickle.dumps(parse_one(*job))
                            out.write(len(frame).to_bytes(8, "big")+frame)
                            out.flush()
                finally:
                    os._exit(0)
            os.close(write)
            pipes[read] = pid
        with selectors.DefaultSelector() as selector:
            for read in pipes:
                selector.register(read, selectors.EVENT_READ, bytearray())
            while selector.get_map():
                for slot, _ in selector.select():
                    chunk, held = os.read(slot.fd, 1 << 20), slot.data
                    if not chunk:
                        selector.unregister(slot.fd)
                    held += chunk
                    while len(held) >= 8 and len(held) >= (end := 8+int.from_bytes(held[:8], "big")):
                        yield pickle.loads(held[8:end])
                        del held[:end]
    finally:
        for read in list(pipes):
            try:
                os.close(read)
            except OSError:
                pass
        for pid in pipes.values():
            try:
                os.waitpid(pid, 0)
            except ChildProcessError:
                pass


def _valid_manifest(files):
    if not isinstance(files, dict):
        return False
    for path, entry in files.items():
        if not isinstance(path, str) or not isinstance(entry, dict):
            return False
        issue = entry.get("issue")
        if not isinstance(issue, str):
            return False
        if "key" in entry:
            if not all(isinstance(entry.get(k), str) for k in ("key", "lang", "hash", "oid")):
                return False
        elif not issue:
            return False
    return True


class Store:
    def __init__(self, sha="", scope=""):
        self.root = repo_root()
        os.chdir(self.root)
        self.sha = commit(sha) if sha else ""
        self.scope = safe(scope) if scope else ""
        self.key = json.dumps([str(self.root), sha, scope])
        directory = cache_home()/"agent-peek"
        directory.mkdir(mode=0o700, parents=True, exist_ok=True)
        self.db = sqlite3.connect(directory/"index.sqlite", timeout=30)
        # PERF: RET2 — one schema lookup on warm opens; tests/retrieval_perf.py.
        if self.db.execute("""SELECT count(*) FROM sqlite_master WHERE type IN ('table','view')
            AND name COLLATE NOCASE IN ('cache','manifests','sessions','renditions')""").fetchone()[0] != 4:
            self.db.executescript("""
                CREATE TABLE IF NOT EXISTS cache(id TEXT PRIMARY KEY, payload TEXT);
                CREATE TABLE IF NOT EXISTS manifests(id TEXT PRIMARY KEY, files TEXT);
                CREATE TABLE IF NOT EXISTS sessions(id TEXT PRIMARY KEY, state TEXT);
                CREATE TABLE IF NOT EXISTS renditions(id TEXT PRIMARY KEY, body TEXT);
            """)
        self._data_version = self.db.execute("PRAGMA data_version").fetchone()[0]
        row = self.db.execute("SELECT files FROM manifests WHERE id=?", (self.key,)).fetchone()
        try:
            self.files = json.loads(row[0]) if row else {}
            if not _valid_manifest(self.files):
                raise ValueError
        except (ValueError, TypeError):
            row, self.files = None, {}    # the source files replace it
        self.exists = bool(row)
        self.data = {}
        self._raw = {}
        self._raw_bytes = 0
        self.parsed = 0
        self.waiting, self.load = {}, 0

    def _drop_raw(self, path):
        old = self._raw.pop(path, None)
        if old is not None:
            self._raw_bytes -= len(old[1])

    def _cache_raw(self, path, h, raw):
        old = self._raw.get(path)
        if old is not None and old[0] == h:
            return
        if old is not None:
            self._raw_bytes -= len(old[1])
            del self._raw[path]
        if self._raw_bytes + len(raw) <= RAW_CACHE_LIMIT:
            self._raw[path] = (h, raw)
            self._raw_bytes += len(raw)

    def refresh(self, check=False, single=""):
        if single and (not self.exists or self.sha or self.scope and not within(single, self.scope)):
            raise ValueError("refresh one file in an existing worktree scope")
        new = dict(self.files) if single else {}
        if single:
            new.pop(safe(single), None)
        pending = []
        invalid = []
        dirs = OrderedDict() if not self.sha else None
        try:
            for path, oid in inventory(self.sha, single or self.scope, root=self.root):
                if single and path != single:
                    raise ValueError("expected a single file")
                if oid == "?":
                    invalid.append(path)
                elif oid == "-":
                    self._drop_raw(path)
                    new[path] = {"issue": "oversize or non-file"}
                elif oid:
                    pending.append((path, oid))
                else:
                    try:
                        raw = workfile(path, dirs=dirs)
                    except FileNotFoundError:
                        self._drop_raw(path)
                        continue
                    except (OSError, ValueError):
                        self._drop_raw(path)
                        new[path] = {"issue": "unreadable"}
                        continue
                    self.add(new, path, raw, "", check, force=bool(single))
        finally:
            if dirs:
                for fd in dirs.values():
                    os.close(fd)
        oids = dict(pending)
        for path, raw in blobs(pending):
            self.add(new, path, raw, oids[path], check, force=bool(single))
        for path in sorted(invalid):
            if path not in new:
                self._drop_raw(path)
                new[path] = {"issue": "name is not UTF-8"}
            else:
                key_name = f"{path} (non-UTF-8)"
                n = 2
                while key_name in new:
                    key_name = f"{path} (non-UTF-8 #{n})"
                    n += 1
                new[key_name] = {"issue": "name is not UTF-8"}
        # PERF: RET2 — unchanged manifests need no set of all paths or empty parsing batch;
        # tests/retrieval_perf.py.
        changed = [] if new == self.files else sorted(
            p for p in new.keys() | self.files.keys() if new.get(p) != self.files.get(p)
        )
        if check:
            for path in changed:
                self._drop_raw(path)
            return changed
        for path in self.files:
            if path not in new:
                self._drop_raw(path)
        if self.waiting:
            self.settle()
        same_keys = self.exists and not changed and len(new) == len(self.files) and list(new) == list(self.files)
        self.files = new
        if same_keys and self.db.execute("PRAGMA data_version").fetchone()[0] == self._data_version:
            return changed
        # PERF: RET1 compare ordered JSON against the live row, not the
        # pre-scan snapshot. Empty first indexes still need a manifest.
        self.db.execute("""INSERT INTO manifests VALUES (?,?)
            ON CONFLICT(id) DO UPDATE SET files=excluded.files
            WHERE manifests.files IS NOT excluded.files""", (self.key, json.dumps(new)))
        self.db.commit()
        self._data_version = self.db.execute("PRAGMA data_version").fetchone()[0]
        self.exists = True
        return changed

    def add(self, files, path, raw, oid, check, *, force=False):
        from structure import VERSION, language, BINARY
        lang = language(path)
        if len(raw) > LIMIT:
            self._drop_raw(path)
            files[path] = {"issue": "binary or oversize"}
            return
        h = digest(raw)
        key = f"{VERSION}:{lang}:{h}"
        if lang in BINARY:
            key += ":checked"
        old = self.files.get(path, {})
        if not force and old.get("key") == key:
            files[path] = old
            if not check and not self.sha and lang not in BINARY:
                self._cache_raw(path, h, raw)
            return
        if b"\0" in raw and lang not in BINARY:
            self._drop_raw(path)
            files[path] = {"issue": "binary or oversize"}
            return
        info = files[path] = dict(key=key, hash=h, oid=oid, lang=lang)
        if check:
            return
        if not self.sha and lang not in BINARY:
            self._cache_raw(path, h, raw)
        if key in self.waiting:
            self.waiting[key][2].append(info)
            return
        cached = self.db.execute(
            f"SELECT json_extract(payload, '$[2]') FROM cache WHERE id=? AND {_VALID_PAYLOAD}",
            (key,),
        ).fetchone()
        if cached and (lang not in BINARY or self.db.execute("SELECT 1 FROM renditions WHERE id=?", (key,)).fetchone()):
            info["issue"] = cached[0]
            return
        self.waiting[key] = raw, lang, [info]
        self.load += len(raw)
        if self.load > BATCH:
            self.settle()

    def settle(self):
        """Parse what waits. Writes go in short transactions: others can work meanwhile, and a stopped run keeps its progress."""
        waiting, self.waiting, load, self.load = self.waiting, {}, self.load, 0
        jobs = [(key, raw, lang) for key, (raw, lang, _) in waiting.items()]
        fresh, weight, flushed = [], 0, time.monotonic()
        def flush():
            self.db.executemany("INSERT OR REPLACE INTO cache VALUES (?,?)", [row[:2] for row in fresh])
            self.db.executemany("INSERT OR REPLACE INTO renditions VALUES (?,?)", [(k, body) for k, _, body in fresh if body])
            self.db.commit()
        for key, payload, body, issue in parse_all(jobs, load):
            for info in waiting[key][2]:
                info["issue"] = issue
            fresh.append((key, payload, body))
            weight += len(payload)+len(body)
            self.parsed += 1
            if weight > 8_000_000 or time.monotonic()-flushed > 2:
                flush()
                fresh, weight, flushed = [], 0, time.monotonic()
        if fresh:
            flush()

    def source(self, path, *, read_blob=None):
        if path not in self.data:
            info = self.files[path]
            if "hash" not in info or info["issue"] == "encoding":
                raise ValueError("unavailable: "+path)
            if not self.sha:
                cached = self._raw.get(path)
                if cached is not None and cached[0] == info["hash"]:
                    self.decode(path, cached[1])
                    return self.data[path]
                raw = workfile(path)
            elif read_blob is not None:
                raw = read_blob(path, info["oid"])
            else:
                raw = dict(blobs([(path, info["oid"])]))[path]
            if digest(raw) != info["hash"]:
                raise ValueError(f"stale: {path}; run bin/agent index refresh")
            self.decode(path,raw)
        return self.data[path]

    def decode(self,path,raw):
        from structure import BINARY
        info = self.files[path]
        if info["lang"] in BINARY:
            row = self.db.execute("SELECT body FROM renditions WHERE id=?",(info["key"],)).fetchone()
            if not row:
                raise ValueError("missing rendition; invalidate and refresh")
            if not isinstance(row[0],str):
                raise ValueError("changed rendition; invalidate and refresh")
            checksum,sep,text = row[0].partition("\n")
            if not sep or checksum!=digest(text):
                raise ValueError("changed rendition; invalidate and refresh")
            self.data[path] = physical(text)
        else:
            self.data[path] = physical(raw.decode())

    @contextmanager
    def source_batch(self):
        if not self.sha:
            yield self.source
            return
        # PERF: BATCH2 feed one miss at a time; a capped range never queues later paths.
        pending = []
        def entries():
            while pending:
                yield pending.pop()

        with closing(blobs(entries())) as batch:
            def read_blob(path, oid):
                pending.append((path, oid))
                return next(batch)[1]

            yield lambda path: self.source(path, read_blob=read_blob)

    @contextmanager
    def scan(self):
        """Reuse one Git batch and release each scanned body after its last adjacent use."""
        previous = None
        with self.source_batch() as source:
            def read(path):
                nonlocal previous
                if previous != path:
                    self.data.pop(previous, None)
                    previous = path if path not in self.data else None
                return source(path)
            try:
                yield read
            finally:
                self.data.pop(previous, None)

    def prefetch(self, paths):
        if self.sha:
            batch = [(p,self.files[p]["oid"]) for p in paths if p not in self.data
                     and self.files[p].get("oid") and self.files[p]["issue"]!="encoding"]
            for path,raw in blobs(batch):
                if digest(raw)!=self.files[path]["hash"]:
                    raise ValueError(f"stale: {path}; run bin/agent index refresh")
                self.decode(path,raw)

    def _decode_record(self, path, info, payload):
        if type(payload) is not str:
            raise Damaged(self, info["key"])
        try:
            parsed = json.loads(payload)
            if type(parsed) is not list or len(parsed) != 3:
                raise ValueError
            items, edges, issue = parsed
            if type(items) is not list or type(edges) is not list or type(issue) is not str:
                raise ValueError
            counts = {}
            lang = info["lang"]
            for i, r in enumerate(items):
                if type(r) is not dict:
                    raise ValueError
                kind, q = r["kind"], r["q"]
                if (type(kind) is not str or type(q) is not str or type(r["name"]) is not str
                        or type(r["start"]) is not int or type(r["end"]) is not int
                        or type(r["sig"]) is not str or type(r["doc"]) is not str or type(r["parent"]) is not str
                        or ("body" in r and type(r["body"]) is not int)):
                    raise ValueError
                key = (kind, q)
                counts[key] = nth = counts.get(key, 0) + 1
                items[i] = Row(r, path=path, lang=lang, nth=nth)
            for edge in edges:
                if (type(edge) is not list or len(edge) != 4
                        or type(edge[0]) is not str or type(edge[1]) is not str
                        or type(edge[2]) is not str or type(edge[3]) is not int):
                    raise ValueError
        except (ValueError, TypeError, KeyError, AttributeError, IndexError):
            raise Damaged(self, info["key"]) from None
        return path, items, edges

    def records(self, prefix="", *, include=None):
        skipped_keys, load_entries = [], []
        for path, info in sorted(self.files.items()):
            if "key" not in info or not within(path, prefix):
                continue
            # PERF: RET1 skipped payloads still participate in coverage checks.
            if include is None or include(path, info["lang"]):
                load_entries.append((path, info))
            else:
                skipped_keys.append(info["key"])
        if skipped_keys:
            unique_skipped = list(dict.fromkeys(skipped_keys))
            for start in range(0, len(unique_skipped), CACHE_CHUNK):
                chunk = unique_skipped[start:start + CACHE_CHUNK]
                marks = ",".join("?" * len(chunk))
                valid = {row[0] for row in self.db.execute(
                    f"SELECT id FROM cache WHERE id IN ({marks}) AND {_VALID_PAYLOAD}", chunk
                )}
                if len(valid) < len(chunk):
                    for key in chunk:
                        if key not in valid:
                            raise Damaged(self, key)
        if not load_entries:
            return
        unique_load = list(dict.fromkeys(info["key"] for _, info in load_entries))
        # Point lookups for tiny batches keep exact per-key RET1 trace counts in tests/retrieval_perf.py;
        # larger batches fetch in chunks of 400 to eliminate N+1 SQLite round trips.
        if len(unique_load) <= 4:
            for path, info in load_entries:
                row = self.db.execute("SELECT payload FROM cache WHERE id=?", (info["key"],)).fetchone()
                if not row:
                    raise Damaged(self, info["key"])
                yield self._decode_record(path, info, row[0])
            return
        pos = 0
        while pos < len(load_entries):
            chunk_entries, chunk_keys, seen_keys = [], [], set()
            while pos < len(load_entries):
                entry = load_entries[pos]
                key = entry[1]["key"]
                if key not in seen_keys and len(chunk_keys) >= CACHE_CHUNK:
                    break
                if key not in seen_keys:
                    seen_keys.add(key)
                    chunk_keys.append(key)
                chunk_entries.append(entry)
                pos += 1
            marks = ",".join("?" * len(chunk_keys))
            payloads = dict(self.db.execute(f"SELECT id, payload FROM cache WHERE id IN ({marks})", chunk_keys))
            for path, info in chunk_entries:
                if info["key"] not in payloads:
                    raise Damaged(self, info["key"])
                yield self._decode_record(path, info, payloads[info["key"]])


def within(path, scope):
    return not scope or path == scope or path.startswith(scope+"/")
