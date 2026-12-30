#!/bin/sh
# Minimal one-liner setup for ephemeral cloud VMs (Claude Code Cloud, Codex Cloud, Gemini).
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

# Put `agent` on PATH and link skills
mkdir -p "$HOME/.local/bin" "$HOME/.agents/skills" "$HOME/.claude/skills" "$HOME/.gemini/config/skills"
ln -sf "$H/bin/agent" "$HOME/.local/bin/agent"
for skill in "$H"/skills/*/; do
  skill=${skill%/}
  ln -sfn "$skill" "$HOME/.agents/skills/${skill##*/}"
  ln -sfn "$skill" "$HOME/.claude/skills/${skill##*/}"
  ln -sfn "$skill" "$HOME/.gemini/config/skills/${skill##*/}"
done
if [ -d /usr/local/bin ] && [ -w /usr/local/bin ]; then
  ln -sf "$H/bin/agent" /usr/local/bin/agent
fi

# Claude Code (400k compaction window + Bash lookup guard)
mkdir -p "$HOME/.claude"
cat > "$HOME/.claude/settings.json" <<EOF
{
  "skillListingMaxDescChars": 120,
  "disableClaudeAiConnectors": true,
  "enableArtifact": false,
  "enableWorkflows": false,
  "attribution": { "commit": "", "pr": "" },
  "autoCompactWindow": 400000,
  "env": { "CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH": "2" },
  "hooks": {
    "PreToolUse": [{ "matcher": "Bash", "hooks": [{ "type": "command", "command": "$H/bin/agent harness guard", "timeout": 5 }] }]
  }
}
EOF

# Inline AGENTS.md into Claude, Gemini, and Codex global instruction files (turn-0 loading).
python3 -I - "$H/AGENTS.md" "$HOME/.claude/CLAUDE.md" "$HOME/.gemini/GEMINI.md" "${CODEX_HOME:-$HOME/.codex}/AGENTS.md" <<'PY'
import os, stat, sys, tempfile
from pathlib import Path

rules = Path(sys.argv[1]).read_text(encoding="utf-8").strip()
begin = "<!-- agent-harness:begin -->"
end = "<!-- agent-harness:end -->"
block = f"{begin}\n{rules}\n{end}\n"

for raw in sys.argv[2:]:
    path = Path(raw)
    path.parent.mkdir(parents=True, exist_ok=True)
    try:
        info = path.lstat()
    except FileNotFoundError:
        existing = ""
    else:
        if stat.S_ISLNK(info.st_mode) or not stat.S_ISREG(info.st_mode):
            continue
        existing = path.read_text(encoding="utf-8")

    if begin in existing and end in existing:
        head, tail = existing.split(begin, 1)
        _, rest = tail.split(end, 1)
        new_text = head.rstrip() + ("\n\n" if head.strip() else "") + block + rest.lstrip("\n")
    elif existing.strip():
        new_text = existing.rstrip() + "\n\n" + block
    else:
        new_text = block

    fd, tmp = tempfile.mkstemp(dir=path.parent, prefix=".agents.", suffix=".tmp")
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as fh:
            fh.write(new_text)
            fh.flush()
            os.fsync(fh.fileno())
        os.replace(tmp, path)
    except BaseException:
        try:
            os.unlink(tmp)
        except OSError:
            pass
        raise
PY

echo "agent-harness ready: $(command -v agent || echo "$HOME/.local/bin/agent")"
