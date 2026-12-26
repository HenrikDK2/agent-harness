#!/usr/bin/env python3
"""Report missing capture rules without rewriting custom JSONC."""
import json
from fnmatch import translate
import os
import re
import stat
import sys

JSONC_COMMENT = re.compile(r'("(?:\\.|[^"\\])*")|//[^\n]*|/\*.*?\*/', flags=re.S)
JSONC_COMMA = re.compile(r'("(?:\\.|[^"\\])*")|,(\s*[}\]])')
_COMMANDS = (
    "git diff --check", "git diff --cached --check", "git diff --check HEAD",
    "node --test", "python3 -m unittest", "cargo fmt --check",
    "cargo build", "cargo check", "cargo clippy", "cargo metadata --no-deps", "cargo nextest run",
)
_PROBES = tuple(
    f"{prefix}bin/agent run --format {fmt} -- {command}"
    for fmt, command in (
        *[("cargo-test", cmd) for cmd in ("cargo test", "cargo test --lib", "bin/run cargo test")],
        *[("check", cmd) for cmd in _COMMANDS],
        *[("check", "bin/run " + cmd) for cmd in _COMMANDS if cmd.startswith("cargo ") and "fmt" not in cmd],
    )
    for prefix in ("", "AGENT_ROLE=runner ")
)


def _compile_shell_rules(rules):
    compiled = []
    for rule in rules:
        if isinstance(rule, dict) and rule.get("action") in ("shell", "*"):
            pat = str(rule.get("resource", "*"))
            compiled.append((re.compile(translate(pat)).match, rule.get("effect")))
    return compiled


def strip_jsonc(raw: str) -> str:
    without_comments = JSONC_COMMENT.sub(lambda m: m.group(1) or "", raw)
    return JSONC_COMMA.sub(lambda m: m.group(1) or m.group(2), without_comments)


def inspect(path) -> bool:
    valid = True
    rules = (("permissions", "*bin/agent run *", "deny"),
             ("agents.runner.permissions", "*bin/agent run --format cargo-test *", "ask"),
             ("agents.runner.permissions", "*bin/agent run --format check *", "ask"))
    try:
        fd = os.open(path, os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0))
        try:
            if not stat.S_ISREG(os.fstat(fd).st_mode):
                raise ValueError("not a regular file")
            with os.fdopen(fd, "r", encoding="utf-8") as handle:
                fd = -1
                raw = handle.read()
        finally:
            if fd >= 0:
                os.close(fd)
        config: object = json.loads(strip_jsonc(raw))
    except (OSError, ValueError):
        print(f"{path}: custom JSONC could not be parsed; verify manually", file=sys.stderr)
        return False
    if not isinstance(config, dict) or not isinstance(config.get("plugins"), list) or "./compact" not in config["plugins"]:
        print(f'{path}: include "./compact" in plugins', file=sys.stderr)
        valid = False
    for key, resource, effect in rules:
        entries: object = config
        for component in key.split("."):
            entries = entries.get(component) if isinstance(entries, dict) else None
        expected = dict(action="shell", resource=resource, effect=effect)
        if not isinstance(entries, list) or expected not in entries:
            valid = False
            print(f"{path}: preserved; check {key}: {json.dumps(expected)}", file=sys.stderr)
    if isinstance(config, dict) and isinstance(config.get("agents"), dict):
        shared = config.get("permissions", [])
        if not isinstance(shared, list):
            print(f"{path}: top-level permissions must be a list", file=sys.stderr)
            return False
        shared_compiled = _compile_shell_rules(shared)
        for role, agent in config["agents"].items():
            if not isinstance(agent, dict):
                print(f"{path}: agent {role!r} entry must be an object", file=sys.stderr)
                return False
            local = agent.get("permissions", [])
            if not isinstance(local, list):
                print(f"{path}: agents.{role}.permissions must be a list", file=sys.stderr)
                return False
            want = "ask" if role == "runner" else "deny"
            combined = shared_compiled + _compile_shell_rules(local)
            for probe in _PROBES:
                actual: object = None
                for matcher, effect in combined:
                    if matcher(probe):
                        actual = effect
                if actual != want:
                    print(f"{path}: check overlapping shell permissions for {role}: {probe} ({actual})", file=sys.stderr)
                    valid = False
    return valid


if __name__ == "__main__":
    if len(sys.argv) != 2 or sys.argv[1] in ("-h", "--help"):
        print("usage: check-permissions.py <opencode.jsonc>", file=sys.stderr if len(sys.argv) != 2 else sys.stdout)
        sys.exit(0 if len(sys.argv) == 2 else 2)
    sys.exit(0 if inspect(sys.argv[1]) else 1)
