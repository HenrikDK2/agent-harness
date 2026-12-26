"""Describe or query one local data file. Read-only: nothing is written or executed."""
from itertools import islice
import csv
import json
import math
from pathlib import Path
import re
import time

MAX_LOAD = 50_000_000
MAX_SQL_LENGTH = 16_000_000
SECONDS = 20
CELL = 200
INT = re.compile(r"[+-]?(?:0|[1-9]\d{0,17})")
FLOAT = re.compile(r"[+-]?(?:(?:0|[1-9]\d*)(?:\.\d*)?|\.\d+)(?:[eE][+-]?\d+)?")
DATE = re.compile(r"\d{4}-\d\d-\d\d(?:[T ]\d\d:\d\d(?::\d\d(?:\.\d+)?)?(?:Z|[+-]\d\d:?\d\d)?)?")


def _safe_int(raw):
    return raw if len(raw)>4000 else int(raw)


def _int_text(value):
    if isinstance(value,int) and not isinstance(value,bool):
        try:
            return str(value)
        except ValueError:
            return f"<{value.bit_length()}-bit int>"
    return str(value)


def _is_select(sql):
    i, n = 0, len(sql)
    while i<n:
        if sql[i].isspace():
            i += 1
        elif sql.startswith("--",i):
            nl = sql.find("\n",i+2)
            i = n if nl==-1 else nl+1
        elif sql.startswith("/*",i):
            end = sql.find("*/",i+2)
            if end==-1:
                return False
            i = end+2
        else:
            break
    word = re.match(r"[A-Za-z_]+",sql[i:])
    return bool(word and word[0].upper() in ("SELECT","WITH"))


def printable(text):
    """JSON may hold half of a surrogate pair, which neither SQLite nor the output can take."""
    return text if text.isascii() else text.encode(errors="backslashreplace").decode()


def encoding(path):
    with path.open("rb") as file:
        return "utf-16" if file.read(2) in (b"\xff\xfe",b"\xfe\xff") else "utf-8-sig"


def cell(value):
    """One bounded line. NULL stays distinct from the text NULL and from empty text."""
    if value is None:
        return "NULL"
    if isinstance(value,bytes):
        return f"<{len(value)} bytes>"
    text = _int_text(value)
    if text in ("","NULL"):
        return json.dumps(text)
    text = text.replace("\\","\\\\").replace("\t","\\t").replace("\r","\\r").replace("\n","\\n").replace("\0","\\0")
    text = printable(text)
    return text if len(text)<=CELL else f"{text[:CELL]}… [{len(text)} characters]"


def kind(value):
    if value is None or value=="":
        return "null"
    if isinstance(value,bool):
        return "bool"
    if isinstance(value,int):
        return "int"
    if isinstance(value,float):
        return "float"
    if isinstance(value,(dict,list)):
        return "json"
    if isinstance(value,bytes):
        return "blob"
    return "text"


_NUM_START = frozenset("+-0123456789.")


def text_kind(value):
    """CSV holds only text. A leading zero is an identifier, not a number."""
    if not value:
        return "null"
    first = value[0]
    if first.isascii():
        if first not in _NUM_START:
            return "text"
    elif not first.isdigit():
        return "text"
    if first != "." and INT.fullmatch(value):
        return "int"
    if FLOAT.fullmatch(value):
        return "float"
    return "date" if first != "." and DATE.fullmatch(value) else "text"


class Column:
    def __init__(self):
        self.kinds, self.values = {}, set()
        self.nulls = self.count = 0
        self.low = self.high = None
        self.capped = False
        self.numeric = True

    def add(self,value,sort):
        self.count += 1
        if sort=="null":
            self.nulls += 1
            return
        first = self.low is None
        self.kinds[sort] = self.kinds.get(sort,0)+1
        if sort not in ("int","float"):
            self.numeric = False
        if isinstance(value,(dict,list)):
            value = json.dumps(value,ensure_ascii=False,sort_keys=True)
        if len(self.values)<1000:
            self.values.add(value)
        elif value not in self.values:
            self.capped = True
        numeric = self.numeric
        try:
            key = float(value) if numeric and sort=="float" else int(value) if numeric else str(value)
        except (ValueError,OverflowError):
            return
        # Ranges stay meaningful only while every value compares the same way.
        if isinstance(key,float) and math.isnan(key):
            return
        if first:
            self.low = self.high = key
        elif isinstance(key,str)!=isinstance(self.low,str):
            self.low,self.high = min(str(self.low),str(key)),max(str(self.high),str(key))
        else:
            self.low,self.high = min(self.low,key),max(self.high,key)

    @property
    def type(self):
        kinds = set(self.kinds)
        if kinds=={"int","float"}:
            return "float"
        return "/".join(sorted(kinds)) or "empty"

    def describe(self,name):
        text = f"{cell(name)} {self.type}"
        if self.nulls:
            text += f" null={self.nulls}"
        if self.kinds:
            text += f" distinct={len(self.values)}{'+' if self.capped else ''}"
            if len(self.values)<=6 and not self.capped and all(len(_int_text(v))<=30 for v in self.values):
                text += " values="+", ".join(sorted(cell(v) for v in self.values))
            elif self.low is not None:
                text += f" range={cell(self.low)[:60]} … {cell(self.high)[:60]}"
        return text


def names(header):
    """Keep every column addressable even when headers repeat or are blank."""
    used, next_suffix, result = set(), {}, []
    for i,name in enumerate(header,1):
        base = name = printable(name.replace("\0","\\0")).strip() or f"column{i}"
        key = folded = base.casefold()
        # PERF: DATA1 — each case-folded base resumes its suffix search; tests/retrieval_perf.py.
        n = next_suffix.get(key, 2)
        while folded in used:
            name = f"{base}_{n}"
            folded = name.casefold()
            n += 1
        if n>2:
            next_suffix[key] = n
        used.add(folded)
        result.append(name)
    return result


def csv_rows(path):
    csv.field_size_limit(10_000_000)
    with path.open(encoding=encoding(path),errors="replace",newline="") as file:
        first = next((line for line in iter(lambda: file.readline(1_000_000),"") if line.strip()),"")
        delimiter = "\t" if path.suffix.lower()==".tsv" else max(",;\t|",key=first.count)
        file.seek(0)
        reader = csv.reader(file,delimiter=delimiter)
        def rows():
            try:
                yield from (row for row in reader if row)
            except csv.Error as error:
                raise ValueError(f"line {reader.line_num}: {error}") from None
        source = rows()
        header = next(source,None)
        if not header:
            raise ValueError("empty file")
        # A first row with no text at all is data. One year among names is still a header.
        bare = not any(text_kind(v)=="text" for v in header)
        yield [f"column{i}" for i in range(1,len(header)+1)] if bare else names(header)
        if bare:
            yield header
        yield from source


def json_rows(path):
    with path.open(encoding=encoding(path),errors="replace") as file:
        if path.suffix.lower()==".json":
            if path.stat().st_size>MAX_LOAD:
                raise ValueError(f"over {MAX_LOAD//1_000_000} MB; convert it to JSONL")
            value = json.load(file,parse_int=_safe_int)
            if not isinstance(value,list):
                raise ValueError("JSON must be an array of objects; use read")
            yield from ((i,v) for i,v in enumerate(value,1))
            return
        for i,line in enumerate(file,1):
            if line.strip():
                try:
                    yield i,json.loads(line,parse_int=_safe_int)
                except (ValueError,RecursionError):
                    yield i,None


def scan(path):
    """Yield ("columns", names), then rows of (value, kind), then ("note", text) lines."""
    deadline = time.monotonic()+SECONDS
    bad = first = count = 0
    if path.suffix.lower() in (".csv",".tsv"):
        source = csv_rows(path)
        header = next(source)
        yield "columns",header
        for row in source:
            count += 1
            if count%1000==0 and time.monotonic()>deadline:
                raise ValueError(f"over {SECONDS} seconds; split the file")
            if len(row)!=len(header):
                bad += 1
                first = first or count
                row = (row+[""]*len(header))[:len(header)]
            yield "row",[(v,text_kind(v)) for v in row]
        if bad:
            yield "note",f"{bad} rows have the wrong number of fields; first is data row {first}"
        return
    header = []
    seen = set()
    for i,value in json_rows(path):
        count += 1
        if count%1000==0 and time.monotonic()>deadline:
            raise ValueError(f"over {SECONDS} seconds; split the file")
        if not isinstance(value,dict):
            bad += 1
            first = first or i
            continue
        new = [k for k in value if k not in seen]
        if new:
            seen.update(new)
            header.extend(new)
            yield "columns",list(header)
        yield "row",[(v := value.get(k), kind(v)) for k in header]
    if bad:
        yield "note",f"{bad} rows are not JSON objects; first is {'item' if path.suffix.lower()=='.json' else 'line'} {first}"


def quote(name):
    return '"'+name.replace('"','""')+'"'


def allow(action,name,extra,_database,_trigger):
    """SELECT only. ATTACH, PRAGMA, writes and extension loading are all refused."""
    import sqlite3
    if action==sqlite3.SQLITE_FUNCTION:
        return sqlite3.SQLITE_DENY if str(extra).lower()=="load_extension" else sqlite3.SQLITE_OK
    return sqlite3.SQLITE_OK if action in (sqlite3.SQLITE_SELECT,sqlite3.SQLITE_READ,
                                          getattr(sqlite3,"SQLITE_RECURSIVE",33)) else sqlite3.SQLITE_DENY


def load(path):
    """Copy the rows into memory as table data, with types taken from every value."""
    import sqlite3
    if path.stat().st_size>MAX_LOAD:
        raise ValueError(f"over {MAX_LOAD//1_000_000} MB; --sql would need too much memory")
    header, kinds, rows, notes = [], {}, [], []
    for tag,value in scan(path):
        if tag=="columns":
            header = value
        elif tag=="note":
            notes.append(value)
        else:
            rows.append([v for v,_ in value])
            for i,(_,sort) in enumerate(value):
                kinds.setdefault(i,set()).add(sort)
    if not header:
        raise ValueError("no columns")
    if len(header)>999:
        raise ValueError("over 999 columns")
    unique = names(header)
    from_text = path.suffix.lower() in (".csv",".tsv")
    def convert(i):
        sorts = kinds.get(i,set())-{"null"}
        if from_text and sorts=={"int"}:
            return lambda v: int(v) if v!="" else None
        if from_text and sorts and sorts<={"int","float"}:
            return lambda v: float(v) if v!="" else None
        if from_text:
            return lambda v: v if v!="" else None
        return lambda v: (json.dumps(v,ensure_ascii=False) if isinstance(v,(dict,list)) else
                          _int_text(v) if isinstance(v,int) and not -2**63<=v<2**63 else printable(v) if isinstance(v,str) else v)
    converters = [convert(i) for i in range(len(unique))]
    db = sqlite3.connect(":memory:")
    db.execute("CREATE TABLE data ("+",".join(map(quote,unique))+")")
    db.executemany("INSERT INTO data VALUES ("+",".join("?"*len(unique))+")",
                   ([f(row[i]) if i<len(row) else None for i,f in enumerate(converters)] for row in rows))
    return db,notes


def sqlite_uri(path):
    """The read-only address of a SQLite file, or None for any other file."""
    with path.open("rb") as file:
        head = file.read(20)
    if head[:16]!=b"SQLite format 3\0":
        return None
    # Opening a WAL database creates helper files beside it, even read-only. Without a
    # -wal file nobody has it open for writing, so it can be read as a plain file.
    real = path.resolve()
    idle = 2 in head[18:20] and not real.with_name(real.name+"-wal").exists()
    return real.as_uri()+("?immutable=1" if idle else "?mode=ro")


def query(db,sql,limit):
    import sqlite3
    if not _is_select(sql):
        raise ValueError("read-only: --sql takes one SELECT")
    db.set_authorizer(allow)
    db.setlimit(sqlite3.SQLITE_LIMIT_LENGTH,MAX_SQL_LENGTH)
    deadline = time.monotonic()+SECONDS
    db.set_progress_handler(lambda: time.monotonic()>deadline,10000)
    try:
        cursor = db.execute(sql)
        if cursor.description is None:
            raise ValueError("--sql takes one SELECT")
        yield "\t".join(cell(c[0]) for c in cursor.description)
        formatted = []
        more = False
        for i,row in enumerate(islice(cursor,limit+1)):
            if i==limit:
                more = True
                break
            formatted.append("\t".join(map(cell,row)))
    except sqlite3.Warning as error:
        raise ValueError(str(error)) from None
    except sqlite3.DatabaseError as error:
        text = str(error)
        if "not authorized" in text or "prohibited" in text:
            text = "read-only: --sql takes one SELECT"
        elif text=="interrupted":
            text = f"query stopped after {SECONDS} seconds"
        elif "no such table:" in text:
            names = db.execute("SELECT name FROM sqlite_master WHERE type IN ('table','view') "
                               "AND name NOT LIKE 'sqlite_%' ORDER BY name")
            text += "; available tables: "+(", ".join(cell(name) for name, in names) or "(none)")
        raise ValueError(text) from None
    yield from formatted
    if more:
        yield f"more rows: --limit up to 400, or LIMIT/OFFSET ({limit} shown)"
    elif not formatted:
        yield "no rows"


def describe(path,db=None):
    if db is None:
        columns, header, rows = {}, [], 0
        notes = []
        for tag,value in scan(path):
            if tag=="columns":
                header = value
            elif tag=="note":
                notes.append(value)
            else:
                rows += 1
                for i,(v,sort) in enumerate(value):
                    if i not in columns:
                        columns[i] = Column()
                        columns[i].nulls = columns[i].count = rows-1
                    columns[i].add(v,sort)
        yield f"{rows} rows, {len(header)} columns; table name for --sql: data"
        yield from notes
        for i,name in enumerate(header):
            yield columns.get(i,Column()).describe(name)
        return
    import sqlite3

    def allow_describe(action,name,extra,database,trigger):
        if action==sqlite3.SQLITE_PRAGMA and str(name).lower()=="table_info":
            return sqlite3.SQLITE_OK
        return allow(action,name,extra,database,trigger)
    db.set_authorizer(allow_describe)
    db.setlimit(sqlite3.SQLITE_LIMIT_LENGTH,1_000_000)
    deadline = time.monotonic()+SECONDS
    db.set_progress_handler(lambda: time.monotonic()>deadline,10000)
    for name,sort in db.execute("SELECT name,type FROM sqlite_master WHERE type IN ('table','view') "
                                "AND name NOT LIKE 'sqlite_%' ORDER BY name").fetchall():
        if sort=="view":
            count = "view"
        else:
            try:
                count = f"{db.execute('SELECT count(*) FROM '+quote(name)).fetchone()[0]} rows"
            except sqlite3.DatabaseError as error:
                count = f"rows unknown ({error})"
        yield f"{sort} {cell(name)}: {count}"
        try:
            columns = db.execute("SELECT * FROM pragma_table_info(?)",(name,)).fetchall()
        except sqlite3.DatabaseError as error:    # a view of a missing table, or a damaged page
            yield f"  columns unknown ({error})"
            continue
        for _,column,declared,required,_,key in columns:
            yield f"  {cell(column)} {declared or 'untyped'}"+(" key" if key else "")+(" not null" if required else "")


def run(args):
    path = Path(args.file)
    if not path.is_file():
        raise ValueError(f"file not found: {args.file}")
    if uri := sqlite_uri(path):
        import sqlite3
        db = sqlite3.connect(uri,uri=True)
        try:
            db.text_factory = lambda raw: raw.decode(errors="replace")
            yield from query(db,args.sql,args.limit) if args.sql else describe(path,db)
        finally:
            db.close()
    elif path.suffix.lower() in (".csv",".tsv",".jsonl",".ndjson",".json"):
        if args.sql:
            db,notes = load(path)
            try:
                yield from notes
                yield from query(db,args.sql,args.limit)
            finally:
                db.close()
        else:
            yield from describe(path)
    else:
        raise ValueError("supported: .csv .tsv .jsonl .ndjson .json (array) and SQLite; use read")
