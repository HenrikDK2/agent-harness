#!/bin/sh
# Installs `agent` on an ephemeral cloud VM (Claude Code Cloud, Codex Cloud, Gemini): one program from the latest release.
# Usage: curl -fsSL https://raw.githubusercontent.com/HenrikDK2/agent-harness/main/cloud-setup.sh | sh
set -eu

from="${HARNESS_RELEASE:-https://github.com/HenrikDK2/agent-harness/releases/latest/download}"
name="agent-$(uname -m)-linux"
bin="$HOME/.local/bin"

mkdir -p "$bin"
new=$(mktemp -d "$bin/.agent.XXXXXX")
trap 'rm -f "$new/$name" "$new/$name.sha256"; rmdir "$new"' EXIT
curl -fsSL -o "$new/$name" "$from/$name"
curl -fsSL -o "$new/$name.sha256" "$from/$name.sha256"
(cd "$new" && sha256sum -c "$name.sha256" >/dev/null) || { echo "agent-harness: $name is not what was released, so nothing was installed" >&2; exit 1; }
chmod 755 "$new/$name"
mv -f "$new/$name" "$bin/agent"
if [ -d /usr/local/bin ] && [ -w /usr/local/bin ]; then
  ln -sf "$bin/agent" /usr/local/bin/agent
fi
"$bin/agent" harness hooks >/dev/null

echo "agent-harness ready: $(command -v agent || echo "$bin/agent")"
