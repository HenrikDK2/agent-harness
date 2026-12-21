"""Report missing capture rules without rewriting custom JSONC."""
import json
from fnmatch import fnmatchcase
from pathlib import Path
import re
import sys


def inspect(path: Path) -> bool:
    valid = True
    rules = (("permissions", "*bin/agent run *", "deny"),
             ("agents.runner.permissions", "*bin/agent run --format cargo-test *", "ask"),
             ("agents.runner.permissions", "*bin/agent run --format check *", "ask"))
    try:
        text = re.sub(r'("(?:\\.|[^"\\])*")|//[^\n]*|/\*.*?\*/', r"\1", path.read_text(), flags=re.S)
        config: object = json.loads(text)
    except (OSError,ValueError):
        print(f"{path}: custom JSONC could not be parsed; verify manually", file=sys.stderr)
        config = None
    if not isinstance(config,dict) or not isinstance(config.get("plugins"),list) or "./compact" not in config["plugins"]:
        print(f'{path}: include "./compact" in plugins',file=sys.stderr)
        valid = False
    for key, resource, effect in rules:
        entries: object = config
        for component in key.split("."):
            entries = entries.get(component) if isinstance(entries, dict) else None
        expected = dict(action="shell", resource=resource, effect=effect)
        if not isinstance(entries, list) or expected not in entries:
            valid = False
            print(f"{path}: preserved; check {key}: {json.dumps(expected)}", file=sys.stderr)
    if isinstance(config,dict) and isinstance(config.get("agents"),dict):
        for role,agent in config["agents"].items():
            if not isinstance(agent,dict):
                return False
            shared = config.get("permissions",[])
            local = agent.get("permissions",[])
            if not isinstance(shared,list) or not isinstance(local,list):
                return False
            commands = ("git diff --check","git diff --cached --check","git diff --check HEAD",
                        "node --test","python3 -m unittest","cargo fmt --check",
                        "cargo build","cargo check","cargo clippy","cargo metadata --no-deps","cargo nextest run")
            probes = [("cargo-test",cmd) for cmd in ("cargo test","cargo test --lib","bin/run cargo test")]
            probes.extend(("check",cmd) for cmd in commands)
            probes.extend(("check","bin/run "+cmd) for cmd in commands if cmd.startswith("cargo ") and "fmt" not in cmd)
            for fmt,command in probes:
                for prefix in ("","AGENT_ROLE=runner "):
                    probe = f"{prefix}bin/agent run --format {fmt} -- {command}"
                    actual: object = None
                    for rule in shared+local:
                        if (isinstance(rule,dict) and rule.get("action") in ("shell","*")
                                and fnmatchcase(probe,str(rule.get("resource","*")))):
                            actual = rule.get("effect")
                    if actual!=("ask" if role=="runner" else "deny"):
                        print(f"{path}: check overlapping shell permissions for {role}: {probe} ({actual})",file=sys.stderr)
                        valid = False
    return valid


if __name__ == "__main__":
    sys.exit(0 if inspect(Path(sys.argv[1])) else 1)
