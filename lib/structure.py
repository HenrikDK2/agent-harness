"""Extract relative, path-independent ranges. All line numbers are inclusive."""
import json
import re

import rust
from pages import physical

VERSION = "9-ts0.25.2-rs0.24.0" if rust.available else "9-lexical"
BINARY = {"docx","pptx","epub","pdf"}
MAX_DEPTH = 64
LANGS = {ext: lang for lang, exts in {
    "python": "py pyi", "markdown": "md mdx markdown", "rust": "rs",
    "ts": "ts tsx", "js": "js jsx mjs cjs", "go": "go", "sql": "sql",
    "rst": "rst", "asciidoc": "adoc asciidoc", "org": "org", "html": "html htm",
    "text": "txt", "shader": "wgsl", "shell": "sh bash zsh",
    "notebook": "ipynb", "json": "json", "yaml": "yaml yml",
    "xml":"xml svg xhtml", "jsonc":"jsonc", "godot":"tscn tres godot",
    "c":"c h", "cpp":"cc cpp cxx hpp", "java":"java", "kotlin":"kt kts",
    "csharp":"cs", "swift":"swift", "ruby":"rb", "php":"php", "scala":"scala"
}.items() for ext in exts.split()}
LANGS.update({lang:lang for lang in BINARY})
DOCS = {"markdown", "rst", "asciidoc", "org", "html", "text","notebook","json","yaml","xml","jsonc","godot"} | BINARY


def language(path):
    name = path.rsplit("/", 1)[-1]
    stem, dot, ext = name.rpartition(".")
    return LANGS.get(ext.lower(), "unknown") if dot and stem else "unknown"


def item(name, qualified, kind, start, end, signature="", doc="", parent=""):
    row = dict(name=name[:200], q=qualified[:400], kind=kind, start=start, end=end,
               sig=signature[:300], doc=doc[:600], parent=parent[:400])
    for key in ("name", "q", "sig", "doc", "parent"):
        if not row[key].isascii():  # an escape such as "\ud800" is legal in source but not in output
            row[key] = row[key].encode(errors="backslashreplace").decode()
    return row


def sections(lines, lang):
    # PERF: PARSE3 — select heading patterns per document and fence patterns per opener;
    # tests/retrieval_perf.py.
    stack, rows, levels = [], [], {}
    fence = None
    heading = {
        "markdown": r" {0,3}(#{1,6})[ \t]+(.+)",
        "html": r"<h([1-6])\b[^>]*>(.*?)</h\1>",
        "godot": r"^(\[)([^]]+)\]",
        "org": r"^(\*+) (.+)",
        "asciidoc": r"^(=+) (.+)",
    }.get(lang)
    if heading:
        pattern = re.compile(heading, re.I if lang=="html" else 0)
        match_heading = pattern.search if lang=="html" else pattern.match
    else:
        match_heading = None
    markdown = lang=="markdown"
    if markdown:
        fence_open = re.compile(r" {0,3}(`{3,}|~{3,})").match
    underline_pattern = (re.compile(r"([=\-])\1+").fullmatch if markdown else
                         re.compile(r"""([=\-~^":+#*])\1{2,}""").fullmatch if lang=="rst" else None)
    strip_hashes = re.compile(r"\s+#+$").sub
    for i, line in enumerate(lines, 1):
        if markdown:
            if fence:
                if fence(line):
                    fence = None
                continue
            mark = fence_open(line)
            if mark:
                chars = mark[1]
                fence = re.compile(r" {0,3}" + chars[0] + "{%d,}" % len(chars) + r"[ \t]*\r?").fullmatch
                continue
        m = match_heading(line) if match_heading else None
        if m:
            level = int(m[1]) if lang == "html" else len(m[1])
            title = strip_hashes("",m[2]).strip()
        elif underline_pattern and i < len(lines) and (title := line.strip()):
            underline = lines[i].strip()
            if not underline_pattern(underline):
                continue
            level = (1 if underline[0] == "=" else 2) if markdown else levels.setdefault(underline[0], len(levels)+1)
        else:
            continue
        while stack and stack[-1][0] >= level:
            stack.pop()[1]["end"] = i-1
        parent = stack[-1][1]["q"] if stack else ""
        row = item(title, (parent + " > " if parent else "") + title, "section", i, len(lines), parent=parent)
        stack.append((level, row))
        rows.append(row)
    if lines and (not rows or rows[0]["start"] > 1):
        rows.insert(0, item("(intro)", "(intro)", "section", 1, rows[0]["start"]-1 if rows else len(lines)))
    for n, row in enumerate(rows):
        row["body"] = rows[n+1]["start"]-1 if n+1 < len(rows) else len(lines)
    return rows, [], "unclosed fence" if fence else ("" if lang in ("markdown","text") else "heuristic")


def structured(text,lang,lines):
    """Keep physical ranges even when a JSON document is minified."""
    if lang=="yaml":
        rows, stack, capped = [], [], False
        for i,line in enumerate(lines,1):
            m = re.match(r"^( *)([^\s#:-][^:#]*):(?:\s|$)",line)
            if not m:
                continue
            indent,name = len(m[1]),m[2].strip("'\" ")
            while stack and stack[-1][0]>=indent:
                stack.pop()[1]["end"] = i-1
            if len(stack)>=MAX_DEPTH:
                capped = True
                continue
            parent = stack[-1][1]["q"] if stack else ""
            row = item(name, (parent+" > " if parent else "")+name,"section",i,len(lines),parent=parent)
            stack.append((indent,row))
            rows.append(row)
        for n,r in enumerate(rows):
            r["body"] = rows[n+1]["start"]-1 if n+1<len(rows) else len(lines)
        return rows,[],"heuristic; depth capped" if capped else "heuristic"
    if re.search(r"\r(?!\n)",text):
        return [],[],"bare CR; text only"
    obj = json.loads(text)
    if not isinstance(obj,dict):
        return [],[],"unparsed"
    decoder = json.JSONDecoder()
    from bisect import bisect_left
    breaks = [m.start() for m in re.finditer("\n",text)]
    def line_no(offset):
        return bisect_left(breaks,offset)+1
    rows = []
    def skip(i):
        while i<len(text) and text[i] in " \t\r\n,:":
            i+=1
        return i
    pos = skip(text.index("{")+1)
    while pos<len(text) and text[pos]!="}":
        start = pos
        key,pos = decoder.raw_decode(text,start)
        if not isinstance(key,str):
            raise ValueError("invalid key")
        pos = skip(pos)
        if lang=="notebook" and key=="cells":
            if pos>=len(text) or text[pos]!="[":
                raise ValueError("invalid cells")
            cells_rows = []
            pos = skip(pos+1)
            n = 0
            while pos<len(text) and text[pos]!="]":
                cell_start = pos
                cell,pos = decoder.raw_decode(text,cell_start)
                if not isinstance(cell,dict):
                    raise ValueError("invalid cell")
                name = str(cell.get("id",n+1))+" "+str(cell.get("cell_type","cell"))
                cells_rows.append(item(name,name,"section",line_no(cell_start),line_no(pos)))
                n += 1
                pos = skip(pos)
            rows = cells_rows
            pos = skip(pos+1)
            continue
        _,pos = decoder.raw_decode(text,pos)
        if lang=="json":
            rows.append(item(key,key,"section",line_no(start),line_no(pos)))
        pos = skip(pos)
    return rows,[], "shared lines" if any(r["end"]>=s["start"] for r,s in zip(rows,rows[1:])) else ""


def python(text):
    """PERF: PARSE1 — walk without a call per node, and never enter names, constants or operators."""
    import ast
    import warnings
    rows, edges = [], []
    leaves = {ast.Name, ast.Constant, ast.Pass, ast.Break, ast.Continue}
    plain = {"ctx", "op", "ops", "id", "attr", "name", "names", "type_comment", "level", "module", "conversion", "lineno"}
    fields = {}
    def dotted(node):
        if type(node) is ast.Name:
            return node.id
        if type(node) is ast.Attribute and (value := dotted(node.value)):
            return value+"."+node.attr
        return ""

    with warnings.catch_warnings():
        warnings.simplefilter("ignore", SyntaxWarning)    # about the reader's code, not the query
        pending = [(ast.parse(text), "")]
    while pending:
        node, owner = pending.pop()
        cls = type(node)
        if cls in (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef):
            outer = owner
            owner = (outer+"." if outer else "") + node.name
            if cls is ast.ClassDef:
                signature = "class " + node.name
                for base in node.bases:
                    edges.append((owner, "base", ast.unparse(base), node.lineno))
            else:
                signature = "def " + node.name + "(" + ast.unparse(node.args) + ")"
                if node.returns:
                    signature += " -> " + ast.unparse(node.returns)
            rows.append(item(node.name, owner, "class" if cls is ast.ClassDef else "def",
                             (node.decorator_list or [node])[0].lineno, node.end_lineno,
                             signature, ast.get_docstring(node) or "", outer))
        elif cls is ast.Call:
            if isinstance(node.func, (ast.Name, ast.Attribute)):
                edges.append((owner, "call", dotted(node.func) or ast.unparse(node.func), node.lineno))
        elif cls is ast.Import:
            edges.extend((owner, "import", alias.name, node.lineno) for alias in node.names)
            continue
        elif cls is ast.ImportFrom:
            prefix = "."*node.level + ((node.module + ".") if node.module else "")
            edges.extend((owner, "import", prefix + alias.name, node.lineno)
                         for alias in node.names)
            continue
        if cls not in fields:
            fields[cls] = [name for name in cls._fields if name not in plain]
        children = []
        for name in fields[cls]:
            value = getattr(node, name, None)
            if type(value) is list:
                children += [(child, owner) for child in value if type(child) not in leaves and isinstance(child, ast.AST)]
            elif type(value) not in leaves and isinstance(value, ast.AST):
                children.append((value, owner))
        pending += reversed(children)
    return rows, edges, ""


DECL = re.compile(r"^\s*(?:(?:pub(?:\([^)]*\))?|async|export|default|unsafe|static|abstract|extern|declare)\s+)*"
                  r"(fn|func|function|class|type|struct|interface|enum|trait|impl|const|mod|var|let|def|static)"
                  r"\b(?:<[^>]*>)?\s+(?:\([^)]*\)\s*)?([a-zA-Z_$][\w$]*)")
IMPORT = re.compile(r"^\s*(?:pub\s+)?(?:use|import|from|require)\b(.*)")
CALL = re.compile(r"(?<![\w.:])\.?(\w+(?:\.\w+)*(?:::\w+)*)\s*!?\(")


def _strip_strings(line, script):
    quotes = ('"', "'", "`") if script else ('"',)
    out = []
    dead = None
    i, n = 0, len(line)
    while i < n:
        ch = line[i]
        if ch == "/" and i + 1 < n and line[i + 1] == "/":
            break
        if ch in quotes:
            seen = dead.get(ch) if dead else None
            j = i + 1
            walked = []
            closed = False
            while j < n:
                if seen and j in seen:
                    break
                walked.append(j)
                cj = line[j]
                if cj == "\\":
                    j += 2
                    continue
                if cj == ch:
                    i = j + 1
                    closed = True
                    break
                j += 1
            if closed:
                continue
            if dead is None:
                dead = {}
            dead.setdefault(ch, set()).update(walked)
        out.append(ch)
        i += 1
    return "".join(out)


def lexical(lines, lang):
    rows, edges, stack, depth, unbalanced = [], [], [], 0, False
    script = lang in ("ts","js")
    # Open ( and [ in the current declaration. Only JS and TS need them: their
    # parameters and initializers span lines and often have no closing semicolon.
    nest = 0
    for i, line in enumerate(lines, 1):
        code = _strip_strings(line, script)
        owner = stack[-1][1]["q"] if stack else ""
        imp = IMPORT.match(line)
        if imp:
            edges.append((owner, "import", imp[1].strip(" ;"), i))
        m = DECL.match(code)
        if not m and lang in ("c","cpp","java","csharp","kotlin","swift","php","scala"):
            m = re.match(r"^\s*(?:(?:public|private|protected|static|final|open|inline|internal|virtual)\s+)*(class|interface|enum|struct|fun|func|function|def|[\w:<>*]+)\s+(\w+)\s*(?=\(|[:{])",code)
        if m and m[1] in ("let", "var", "const") and (depth>0 or stack):
            m = None
        if m and script and not line[0].isspace() and depth==0:
            # A new top-level declaration ends an unclosed one and any miscount in it.
            nest = 0
            while stack:
                stack.pop()[1]["end"] = i-1
            owner = ""
        if m:
            kind, name = m.groups()
            base = re.search(r"\b(?:for|extends|implements)\s+([\w.]+)", code)
            if kind == "impl" and base:
                name = base[1]
            owner = (owner+"." if owner else "") + name
            signature = line.strip()
            if kind in ("fn","func","function"):
                for extra in lines[i:i+16]:
                    if "{" in signature or signature.endswith(";"):
                        break
                    signature += " "+extra.strip()
            row = item(name, owner, kind, i, i, signature.split("{")[0].strip(),
                       lines[i-2].strip() if i > 1 and lines[i-2].lstrip().startswith("//") else "")
            rows.append(row)
            if base:
                edges.append((owner, "base", m[2] if kind == "impl" else base[1], i))
            if script and kind in ("var","let","const","type","function") or "{" in code or kind not in ("var","let","const","static","type") and not code.rstrip().endswith((";", ",")):
                stack.append((depth, row))
        start = m.end() if m else 0
        if "(" in code[start:]:
            for call in CALL.finditer(code, start):
                if call[1] not in ("if", "for", "while", "match", "pub"):
                    edges.append((owner, "call", call[1], i))
        depth += code.count("{") - code.count("}")
        if depth < 0:
            unbalanced = True
            depth = 0
        if script:
            nest = max(0,nest+code.count("(")+code.count("[")-code.count(")")-code.count("]"))
            following = lines[i] if i<len(lines) else ""
            # An indented next line continues an expression or a parameter list.
            done = nest==0 and not (following[:1].isspace() and following.strip() and depth==0 and stack
                                    and stack[-1][0]==0 and not code.rstrip().endswith(";"))
        else:
            done = "}" in code or ";" in code
        if done:
            while stack and depth <= stack[-1][0]:
                stack.pop()[1]["end"] = i
    return rows, edges, "heuristic" if depth == 0 and not stack and not unbalanced else "unbalanced"


def parse(text, lang):
    if text.startswith("\ufeff"):
        text = text[1:]
    try:
        lines = physical(text)
        if any(len(line)>32_768 for line in lines):
            return [], [], "long lines; text only"
        if lang == "python":
            if re.search(r"\r(?!\n)",text):
                return [], [], "bare CR; text only"
            del lines
            return python(text)
        if lang == "rust" and rust.parser:
            del lines
            return rust.extract(text,item)
        if lang=="jsonc":
            cleaned = re.sub(r'("(?:\\.|[^"\\])*")|//[^\n]*|/\*.*?\*/',
                             lambda m:m[1] or re.sub("[^\n]"," ",m[0]),text,flags=re.S)
            cleaned = re.sub(r'("(?:\\.|[^"\\])*")|,(\s*[}\]])',lambda m:m[1] or (" "+m[2]),cleaned)
            return structured(cleaned,"json",lines)
        if lang=="xml":
            from xml.parsers import expat
            parser = expat.ParserCreate()
            rows,stack,depth,capped = [],[],0,False
            def start(name,attrs):
                nonlocal depth,capped
                depth += 1
                if depth>MAX_DEPTH:
                    capped = True
                    return
                parent = stack[-1]["q"] if stack else ""
                label = attrs.get("id") or attrs.get("name") or name
                row = item(label,(parent+" > " if parent else "")+label,"section",
                           parser.CurrentLineNumber,len(lines),name,parent=parent)
                stack.append(row)
                rows.append(row)
            def end(name):
                nonlocal depth
                if depth<=MAX_DEPTH:
                    stack.pop()["end"] = min(parser.CurrentLineNumber,len(lines))
                depth -= 1
            if "<!ENTITY" in text:
                return [],[],"unsupported entities"
            parser.StartElementHandler,parser.EndElementHandler = start,end
            try:
                parser.Parse(text,True)
            except expat.ExpatError:
                return [],[],"parse-error"
            issue = "element ranges; shared lines possible"+("; depth capped" if capped else "")
            return rows,[],issue
        if lang in ("notebook","json","yaml"):
            return structured(text,lang,lines)
        if lang in DOCS:
            return sections(lines, lang)
        if lang == "unknown":
            return [], [], "unparsed"
        return lexical(lines, lang)
    except Exception:  # deep nesting raises MemoryError; one odd file must never stop the index
        return [], [], "parse-error"
