"""Use only the tested Rust grammar. Never download a parser on demand."""
from importlib.util import find_spec


def backend():
    if not find_spec("tree_sitter_rust"):
        return None
    from importlib.metadata import version, PackageNotFoundError
    try:
        if (version("tree-sitter"),version("tree-sitter-rust")) != ("0.25.2","0.24.0"):
            return None
        from tree_sitter import Language, Parser
        import tree_sitter_rust
        return Parser(Language(tree_sitter_rust.language()))
    except (ImportError, PackageNotFoundError, ValueError):
        return None


parser = backend()
KINDS = {"function_item":"fn", "function_signature_item":"fn", "macro_definition":"macro",
         **{k+"_item":k for k in ("struct","enum","impl","mod","trait","type","const","static","union")}}


def extract(text, item):
    root = parser.parse(text.encode()).root_node
    rows, edges = [], []
    pending = [(root,"")]
    while pending:
        node, owner = pending.pop()
        line = node.start_point.row+1
        field = node.child_by_field_name
        if node.type in KINDS:
            kind = KINDS[node.type]
            name_node = field("type" if kind=="impl" else "name")
            if name_node is None:
                continue
            name = name_node.text.decode()
            parent = owner
            owner = (parent+"." if parent else "")+name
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
                             " ".join(node.text[:end].decode(errors="ignore").split()),
                             " ".join(reversed(docs)),parent))
        elif node.type=="use_declaration" and field("argument"):
            edges.append((owner,"import",field("argument").text.decode(),line))
        elif node.type=="call_expression" and field("function"):
            fn = field("function")
            if fn.type=="generic_function":
                fn = fn.child_by_field_name("function") or fn
            edges.append((owner,"call",fn.text.decode()[:300],line))
        pending.extend((child,owner) for child in reversed(node.named_children))
    return rows,edges,"parse-error" if root.has_error else ""
