"""Use only the tested Rust grammar. Never download a parser on demand."""
from functools import lru_cache
from importlib.util import find_spec


def _has_grammar():
    if not find_spec("tree_sitter_rust"):
        return False
    from importlib.metadata import version, PackageNotFoundError
    try:
        return (version("tree-sitter"),version("tree-sitter-rust")) == ("0.25.2","0.24.0")
    except PackageNotFoundError:
        return False


LANGUAGE = None
available = _has_grammar()
KINDS = {"function_item":"fn", "function_signature_item":"fn", "macro_definition":"macro",
         **{k+"_item":k for k in ("struct","enum","impl","mod","trait","type","const","static","union")}}


@lru_cache(1)
def backend():
    if not available:
        return None
    try:
        from tree_sitter import Language, Parser
        import tree_sitter_rust
        global LANGUAGE
        LANGUAGE = Language(tree_sitter_rust.language())
        return Parser(LANGUAGE)
    except (ImportError, ValueError):
        return None


def __getattr__(name):
    if name == "parser":
        return backend()
    raise AttributeError(name)


@lru_cache(None)
def query():
    from tree_sitter import Query
    return Query(LANGUAGE,"[(use_declaration) (call_expression) "+" ".join(f"({name})" for name in KINDS)+"] @n")


def extract(text, item):
    """PERF: PARSE1 — the parser's own query finds the few nodes that matter; tests/retrieval_perf.py."""
    from tree_sitter import QueryCursor
    raw = text.encode()
    root = backend().parse(raw).root_node
    rows, edges = [], []
    # Outer nodes first. Each open item is (end, qualified name); None hides what an unnamed item holds.
    nodes = sorted((node.start_byte,-node.end_byte,i,node) for i,node in
                   enumerate(QueryCursor(query()).captures(root).get("n",())))
    opened = [(len(raw)+1,"")]
    for start,_,_,node in nodes:
        while start>=opened[-1][0]:
            opened.pop()
        owner = opened[-1][1]
        if owner is None:
            continue
        line = node.start_point.row+1
        field = node.child_by_field_name
        if node.type in KINDS:
            kind = KINDS[node.type]
            name_node = field("type" if kind=="impl" else "name")
            if name_node is None:
                opened.append((node.end_byte,None))
                continue
            name = name_node.text.decode()
            parent = owner
            owner = (parent+"." if parent else "")+name
            opened.append((node.end_byte,owner))
            if kind=="impl" and field("trait"):
                edges.append((owner,"base",field("trait").text.decode(),line))
            body = field("body")
            end = body.start_byte-node.start_byte if body else 300
            docs = []
            prev = node.prev_named_sibling
            while prev and prev.type in ("line_comment","block_comment","attribute_item"):
                if prev.type!="attribute_item":
                    docs.append(prev.text.decode().strip())
                prev = prev.prev_named_sibling
            rows.append(item(name,owner,kind,line,node.end_point.row+1,
                             " ".join(raw[start:min(start+end,node.end_byte)].decode(errors="ignore").split()),
                             " ".join(reversed(docs)),parent))
        elif node.type=="use_declaration" and field("argument"):
            edges.append((owner,"import",field("argument").text.decode(),line))
        elif node.type=="call_expression" and field("function"):
            fn = field("function")
            if fn.type=="generic_function":
                fn = fn.child_by_field_name("function") or fn
            edges.append((owner,"call",fn.text.decode()[:300],line))
    return rows,edges,"parse-error" if root.has_error else ""
