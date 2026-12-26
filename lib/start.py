"""Run one retrieval module, keeping its bytecode in a private cache outside the checkout."""
# PERF: CLI2 — compile harness modules once, not on every command; tests/startup.py.
from importlib import import_module
from importlib.machinery import FileFinder, SourceFileLoader
import os
import sys


def private():
    """Bytecode is code: use only an absolute cache that nobody else can write."""
    base = os.environ.get("XDG_CACHE_HOME") or os.path.join(os.path.expanduser("~"),".cache")
    if not os.path.isabs(base):
        return None
    parent = os.path.join(base,"agent-peek")
    path = os.path.join(parent,"pyc")
    try:
        for folder in (parent,path):
            # PERF: CLI3 — a warm cache needs only the same ownership and mode checks; tests/startup.py.
            try:
                info = os.lstat(folder)
            except FileNotFoundError:
                os.makedirs(folder,0o700,exist_ok=True)
                info = os.lstat(folder)
            if info.st_uid!=os.geteuid() or info.st_mode & 0o170022 != 0o040000:
                return None
    except OSError:
        return None
    return path


class Loader(SourceFileLoader):
    """Redirect only our modules; the standard library keeps its own bytecode."""
    prefix = ""

    def get_code(self,fullname):
        saved = sys.pycache_prefix,sys.dont_write_bytecode
        sys.pycache_prefix,sys.dont_write_bytecode = self.prefix,False
        try:
            return super().get_code(fullname)
        finally:
            sys.pycache_prefix,sys.dont_write_bytecode = saved


if __name__=="__main__":
    here = os.path.dirname(os.path.realpath(__file__))
    sys.path.insert(0,here)
    mask = os.umask(0o077)
    Loader.prefix = private() or ""
    if Loader.prefix:
        sys.path_importer_cache[here] = FileFinder(here,(Loader,[".py"]))
    if len(sys.argv)<2:
        os.umask(mask)
        sys.exit("usage: start.py <cli|branch|harness|crates|cargo-lock> [args...]")
    target = sys.argv[1]
    if target in ("branch","harness","crates","cargo-lock"):
        module = import_module("cargo_lock" if target=="cargo-lock" else target)
        os.umask(mask)
        sys.exit(module.main(sys.argv[2:]) or 0)
    module = import_module(sys.argv.pop(1))
    os.umask(mask)
    module.main()
