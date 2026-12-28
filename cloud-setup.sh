#!/bin/sh
# Minimal one-liner setup for ephemeral cloud VMs (Claude Code Cloud, Codex Cloud).
# Usage: curl -fsSL https://raw.githubusercontent.com/HenrikDK2/agent-harness/main/cloud-setup.sh | sh
set -eu

HARNESS_REPO="${HARNESS_REPO:-https://github.com/HenrikDK2/agent-harness.git}"
H="${XDG_CONFIG_HOME:-$HOME/.config}/agent-harness"

if [ -d "$H/.git" ]; then
  git -C "$H" pull --ff-only --quiet origin main || true
else
  mkdir -p "$(dirname "$H")"
  git clone --depth 1 --quiet "$HARNESS_REPO" "$H"
fi

# Put `agent` on PATH
mkdir -p "$HOME/.local/bin"
ln -sf "$H/bin/agent" "$HOME/.local/bin/agent"
if [ -d /usr/local/bin ] && [ -w /usr/local/bin ]; then
  ln -sf "$H/bin/agent" /usr/local/bin/agent
fi

# Claude Code (400k cloud compaction window, 90k Haiku, lookup guard + sync hooks)
mkdir -p "$HOME/.claude/agents"
cat > "$HOME/.claude/settings.json" <<EOF
{
  "skillListingMaxDescChars": 120,
  "disableClaudeAiConnectors": true,
  "enableArtifact": false,
  "enableWorkflows": false,
  "autoCompactWindow": 400000,
  "modelSettings": { "claude-haiku-5-5": { "autoCompactWindow": 90000 } },
  "env": { "CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH": "2" },
  "hooks": {
    "PreToolUse": [{ "matcher": "Bash", "hooks": [{ "type": "command", "command": "$H/bin/agent harness guard", "timeout": 5 }] }],
    "SessionStart": [{ "matcher": "startup|clear|compact", "hooks": [{ "type": "command", "command": "$H/bin/agent harness sync", "timeout": 10 }] }],
    "SubagentStart": [{ "hooks": [{ "type": "command", "command": "$H/bin/agent harness sync --subagent", "timeout": 10 }] }]
  }
}
EOF

write_claude_agent() {
  name="$1"; desc="$2"; tools="$3"; shift 3
  refs=""
  for f in "$@"; do refs="$refs \`$H/docs/agents/$f\`"; done
  cat > "$HOME/.claude/agents/$name.md" <<EOF
---
name: $name
description: $desc
tools: $tools
---
You are the \`$name\`. Read these in full first:$refs. Then do the brief.
EOF
}

write_claude_agent reviewer "Harness reviewer that disproves one candidate diff." \
  "Read, Bash, Grep, Glob" rules/shared.md checklists/code.md roles/reviewer.md
write_claude_agent scout "Harness scout for read-only lookups and research." \
  "Read, Bash, Grep, Glob, WebSearch, WebFetch" rules/shared.md roles/scout.md
write_claude_agent runner "Harness runner that runs briefed checks verbatim." \
  "Read, Bash, Grep, Glob" rules/shared.md roles/runner.md

# Gemini / Antigravity
mkdir -p "$HOME/.gemini/config"
cat > "$HOME/.gemini/config/hooks.json" <<EOF
{
  "agent-harness-sync": {
    "SessionStart": [{ "type": "command", "command": "$H/bin/agent harness sync --json", "timeout": 10 }]
  }
}
EOF

# Codex / generic ~/.agents
mkdir -p "$HOME/.agents/skills"
ln -sfn "$H/skills/grill-me" "$HOME/.agents/skills/grill-me"
cat > "$HOME/.agents/hooks.json" <<EOF
{
  "agent-harness-sync": {
    "SessionStart": [{ "type": "command", "command": "$H/bin/agent harness sync --json", "timeout": 10 }]
  }
}
EOF

# Install before Codex opens the session. Some Cloud hosts start at a multi-repo root.
python3 -I - "$H" "${CODEX_HOME:-$HOME/.codex}" <<'PY'
import os
from pathlib import Path
import stat
import sys
import tempfile

docs = Path(sys.argv[1]) / "docs/agents"
begin = "<!-- agent-harness:begin -->"
end = "<!-- agent-harness:end -->"
lookups = "Use `agent read`, `agent find`, and `agent outline` for bounded lookups."
legacy = (f"Before starting, read in full: `{docs}/rules/shared.md`, `{docs}/roles/lead.md`, "
          f"`{docs}/rules/planning.md`, `{docs}/rules/token-quality.md`, and `{docs}/providers/openai.md`.\n{lookups}\n")
bootstrap = f"""{begin}
## Agent harness
The top-level agent defaults to lead. A delegated agent follows its assigned role only.
Before task work, run `agent harness doctor`. Read these files in full under `{docs}`:
- Everyone reads `rules/shared.md`.
- Lead reads `roles/lead.md`, `rules/planning.md`, `rules/token-quality.md`, `providers/openai.md` and `rules/cloud.md`.
- Delegated agents read their own `roles/<role>.md` and required checklists. Do not restart lead dispatch.
Then read the target project's `AGENTS.md` and applicable overlays. {lookups}

### Lead only
Coordinate. Never implement, edit code, scripts or docs, or run task tests yourself.
Use subagents. Check available providers and models, send a scout first, then group work and select bands.
Assign implementation to workers, independent review to a fresh reviewer and the final gate to a runner.
If delegation is unavailable, report `BLOCKED` instead of doing their work.
{end}"""


def install(directory):
    directory.mkdir(parents=True, exist_ok=True)
    path = directory / "AGENTS.md"
    try:
        info = path.lstat()
    except FileNotFoundError:
        info = None
    if info and not stat.S_ISREG(info.st_mode):
        print(f"Skipping {path}: expected a regular file", file=sys.stderr)
        return
    old = ""
    if info:
        with os.fdopen(os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK), "rb") as source:
            if not os.path.samestat(info, os.fstat(source.fileno())):
                raise SystemExit(f"{path} changed during setup")
            old = source.read().decode()
    if begin in old or end in old:
        lines = old.splitlines()
        if (old.count(begin) != 1 or old.count(end) != 1 or begin not in lines or end not in lines
                or old.index(begin) > old.index(end)):
            raise SystemExit(f"Repair ambiguous agent-harness markers in {path} before rerunning setup")
        new = old[:old.index(begin)] + bootstrap + old[old.index(end) + len(end):]
    else:
        new = bootstrap + "\n" + old.removeprefix(legacy)
    if old == new:
        return
    with tempfile.NamedTemporaryFile(dir=directory, delete=False) as staged:
        try:
            staged.write(new.encode())
            staged.flush()
            if info:
                os.fchmod(staged.fileno(), stat.S_IMODE(info.st_mode))
            os.fsync(staged.fileno())
            if info:
                current = path.lstat()
                if not os.path.samestat(info, current) or current.st_ctime_ns != info.st_ctime_ns:
                    raise SystemExit(f"{path} changed during setup")
                os.replace(staged.name, path)
            else:
                os.link(staged.name, path)
        finally:
            Path(staged.name).unlink(missing_ok=True)


install(Path(sys.argv[2]))
if Path.cwd() == Path("/workspace"):
    install(Path.cwd())
PY

"$H/bin/agent" harness doctor
