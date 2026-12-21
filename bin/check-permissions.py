"""Report missing capture rules without rewriting custom JSONC."""
import json
from pathlib import Path
import re
import sys


def inspect(path: Path) -> None:
    rules = (("permissions", "*bin/agent run *", "deny"),
             ("agents.runner.permissions", "*bin/agent run --format cargo-test *", "ask"))
    try:
        text = re.sub(r'("(?:\\.|[^"\\])*")|//[^\n]*|/\*.*?\*/', r"\1", path.read_text(), flags=re.S)
        config: object = json.loads(text)
    except ValueError:
        print(f"{path}: custom JSONC could not be parsed; verify manually", file=sys.stderr)
        config = None
    for key, resource, effect in rules:
        entries: object = config
        for component in key.split("."):
            entries = entries.get(component) if isinstance(entries, dict) else None
        expected = dict(action="shell", resource=resource, effect=effect)
        if not isinstance(entries, list) or expected not in entries:
            print(f"{path}: preserved; check {key}: {json.dumps(expected)}", file=sys.stderr)


if __name__ == "__main__":
    inspect(Path(sys.argv[1]))
