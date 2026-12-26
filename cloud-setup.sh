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
mkdir -p "$HOME/.agents/skills" "$HOME/.codex"
ln -sfn "$H/skills/grill-me" "$HOME/.agents/skills/grill-me"
cat > "$HOME/.agents/hooks.json" <<EOF
{
  "agent-harness-sync": {
    "SessionStart": [{ "type": "command", "command": "$H/bin/agent harness sync --json", "timeout": 10 }]
  }
}
EOF
cat > "$HOME/.codex/AGENTS.md" <<EOF
Before starting, read in full: \`$H/docs/agents/rules/shared.md\`, \`$H/docs/agents/roles/lead.md\`, \`$H/docs/agents/checklists/code.md\`, \`$H/docs/agents/rules/planning.md\`, \`$H/docs/agents/rules/token-quality.md\`, and \`$H/docs/agents/providers/openai.md\`.
Use \`agent read\`, \`agent find\`, and \`agent outline\` for bounded lookups.
EOF

"$H/bin/agent" harness doctor
