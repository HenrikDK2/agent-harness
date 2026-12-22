"""Extract relative, path-independent ranges. All line numbers are inclusive."""
import json
import re
from pathlib import Path

import rust
from pages import physical

VERSION = "9-ts0.25.2-rs0.24.0" if rust.parser else "9-lexical"
BINARY = {"docx","pptx","epub","pdf"}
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
    return LANGS.get(Path(path).suffix.lower()[1:], "unknown")


def item(name, qualified, kind, start, end, signature="", doc="", parent=""):
    row = dict(name=name, q=qualified, kind=kind, start=start, end=end,
               sig=signature[:300], doc=doc[:600], parent=parent)
    for key in ("name", "q", "sig", "doc", "parent"):
        if not row[key].isascii():  # an escape such as "\ud800" is legal in source but not in output
            row[key] = row[key].encode(errors="backslashreplace").decode()
    return row


def sections(lines, lang):
    stack, rows, fence, levels = [], [], "", {}
    for i, line in enumerate(lines, 1):
        if lang == "markdown":
            if fence:
                if re.fullmatch(r" {0,3}" + fence[0] + "{%d,}" % len(fence) + r"[ \t]*", line):
                    fence = ""
                continue
            mark = re.match(r" {0,3}(`{3,}|~{3,})", line)
            if mark:
                fence = mark[1]
                continue
            m = re.match(r" {0,3}(#{1,6})[ \t]+(.+)", line)
        elif lang == "html":
            m = re.search(r"<h([1-6])\b[^>]*>(.*?)</h\1>", line, re.I)
        elif lang=="godot":
            m = re.match(r"^(\[)([^]]+)\]",line)
        else:
            m = re.match({"org": r"^(\*+) (.+)", "asciidoc": r"^(=+) (.+)"}.get(lang, r"(?!)"), line)
        if m:
            level = int(m[1]) if lang == "html" else len(m[1])
            title = re.sub(r"\s+#+$", "", m[2]).strip()
        elif i < len(lines) and line.strip() and lang in ("markdown", "rst"):
            underline = lines[i].strip()
            if not re.fullmatch(r"([=\-])\1*" if lang == "markdown" else r"""([=\-~^":+#*])\1{2,}""", underline):
                continue
            level = (1 if underline[0] == "=" else 2) if lang == "markdown" else levels.setdefault(underline[0], len(levels)+1)
            title = line.strip()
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
        rows, stack = [], []
        for i,line in enumerate(lines,1):
            m = re.match(r"^( *)([^\s#:-][^:#]*):(?:\s|$)",line)
            if not m:
                continue
            indent,name = len(m[1]),m[2].strip("'\" ")
            while stack and stack[-1][0]>=indent:
                stack.pop()[1]["end"] = i-1
            parent = stack[-1][1]["q"] if stack else ""
            row = item(name, (parent+" > " if parent else "")+name,"section",i,len(lines),parent=parent)
            stack.append((indent,row))
            rows.append(row)
        for n,r in enumerate(rows):
            r["body"] = rows[n+1]["start"]-1 if n+1<len(rows) else len(lines)
        return rows,[],"heuristic"
    obj = json.loads(text)
    if not isinstance(obj,dict):
        return [],[],"unparsed"
    decoder = json.JSONDecoder()
    from bisect import bisect_left
    breaks = [m.start() for m in re.finditer("\n",text)]
    def line_no(offset):
        return bisect_left(breaks,offset)+1
    pos = text.index("{")+1
    rows = []
    def skip(i):
        while i<len(text) and text[i] in " \t\r\n,:":
            i+=1
        return i
    for key in obj:
        start = skip(pos)
        _,pos = decoder.raw_decode(text,start)
        pos = skip(pos)
        if lang=="notebook" and key=="cells":
            if not isinstance(obj[key],list):
                raise ValueError("invalid cells")
            pos+=1
            for n in range(len(obj[key])):
                cell_start = skip(pos)
                cell,pos = decoder.raw_decode(text,cell_start)
                if not isinstance(cell,dict):
                    raise ValueError("invalid cell")
                name = str(cell.get("id",n+1))+" "+str(cell.get("cell_type","cell"))
                rows.append(item(name,name,"section",line_no(cell_start),line_no(pos)))
            break
        _,pos = decoder.raw_decode(text,pos)
        if lang=="json":
            rows.append(item(key,key,"section",line_no(start),line_no(pos)))
    return rows,[], "shared lines" if any(r["end"]>=s["start"] for r,s in zip(rows,rows[1:])) else ""


def python(text):
    import ast
    rows, edges = [], []

    class Visitor(ast.NodeVisitor):
        owner = ""

        def declaration(self, node):
            outer = self.owner
            self.owner = (outer+"." if outer else "") + node.name
            cls = isinstance(node, ast.ClassDef)
            signature = ("class " + node.name if cls else "def " + node.name + "(" + ast.unparse(node.args) + ")")
            if cls:
                for base in node.bases:
                    edges.append((self.owner, "base", ast.unparse(base), node.lineno))
            elif node.returns:
                signature += " -> " + ast.unparse(node.returns)
            rows.append(item(node.name, self.owner, "class" if cls else "def",
                             (node.decorator_list or [node])[0].lineno, node.end_lineno,
                             signature, ast.get_docstring(node) or "", outer))
            self.generic_visit(node)
            self.owner = outer

        visit_FunctionDef = visit_AsyncFunctionDef = visit_ClassDef = declaration

        def visit_Call(self, node):
            if isinstance(node.func, (ast.Name, ast.Attribute)):
                edges.append((self.owner, "call", ast.unparse(node.func), node.lineno))
            self.generic_visit(node)

        def visit_Import(self, node):
            for alias in node.names:
                edges.append((self.owner, "import", alias.name, node.lineno))

        def visit_ImportFrom(self, node):
            for alias in node.names:
                edges.append((self.owner, "import", "."*node.level + (node.module or "") + "." + alias.name, node.lineno))

    Visitor().visit(ast.parse(text))
    return rows, edges, ""


DECL = re.compile(r"^\s*(?:(?:pub(?:\([^)]*\))?|async|export|default|unsafe|static|abstract|extern|declare)\s+)*"
                  r"(fn|func|function|class|type|struct|interface|enum|trait|impl|const|mod|var|let|def|static)"
                  r"\b(?:<[^>]*>)?\s+(?:\([^)]*\)\s*)?([a-zA-Z_$][\w$]*)")
IMPORT = re.compile(r"^\s*(?:pub\s+)?(?:use|import|from|require)\b(.*)")
CALL = re.compile(r"(\b[\w.]+(?:::\w+)*)\s*!?\(")


def lexical(lines, lang):
    rows, edges, stack, depth = [], [], [], 0
    script = lang in ("ts","js")
    strings = re.compile(r'"(?:\\.|[^"\\])*"'+(r"|'(?:\\.|[^'\\])*'|`(?:\\.|[^`\\])*`" if script else "")+"|//.*")
    # Open ( and [ in the current declaration. Only JS and TS need them: their
    # parameters and initializers span lines and often have no closing semicolon.
    nest = 0
    for i, line in enumerate(lines, 1):
        code = strings.sub('', line)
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
        for call in CALL.finditer(code, m.end() if m else 0):
            if call[1] not in ("if", "for", "while", "match", "pub"):
                edges.append((owner, "call", call[1], i))
        depth += code.count("{") - code.count("}")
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
    return rows, edges, "heuristic" if depth == 0 and not stack else "unbalanced"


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
            return structured(re.sub(r",(?=\s*[}\]])"," ",cleaned),"json",lines)
        if lang=="xml":
            from xml.parsers import expat
            parser = expat.ParserCreate()
            rows,stack = [],[]
            def start(name,attrs):
                parent = stack[-1]["q"] if stack else ""
                label = attrs.get("id") or attrs.get("name") or name
                row = item(label,(parent+" > " if parent else "")+label,"section",
                           parser.CurrentLineNumber,len(lines),name,parent=parent)
                stack.append(row)
                rows.append(row)
            def end(name):
                stack.pop()["end"] = min(parser.CurrentLineNumber,len(lines))
            if "<!ENTITY" in text:
                return [],[],"unsupported entities"
            parser.StartElementHandler,parser.EndElementHandler = start,end
            try:
                parser.Parse(text,True)
            except expat.ExpatError:
                return [],[],"parse-error"
            return rows,[],"element ranges; shared lines possible"
        if lang in ("notebook","json","yaml"):
            return structured(text,lang,lines)
        if lang in DOCS:
            return sections(lines, lang)
        if lang == "unknown":
            return [], [], "unparsed"
        return lexical(lines, lang)
    except Exception:  # deep nesting raises MemoryError; one odd file must never stop the index
        return [], [], "parse-error"
