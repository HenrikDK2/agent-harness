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
# Every shell and every hook must find it: by a link on PATH, else the hooks and rules name the whole path.
found() { [ "$(command -v agent)" -ef "$bin/agent" ]; }
link() { [ -d "$1" ] && [ -w "$1" ] && { [ -L "$1/agent" ] || [ ! -e "$1/agent" ]; } && ln -sf "$bin/agent" "$1/agent"; }
if ! link /usr/local/bin; then
  set -f
  old=$IFS IFS=:
  linked=
  for folder in $PATH; do
    case $folder in "$bin" | [!/]*) continue ;; esac
    if link "$folder"; then linked=1 && break; fi
  done
  IFS=$old
  set +f
  [ -n "$linked" ] || [ -e /usr/local/bin/agent ] || sudo -n ln -s "$bin/agent" /usr/local/bin/agent 2>/dev/null || :
fi
# This machine is thrown away, so its screen is not the user's: where it cannot wall agents off, the screen alone is no
# reason to warn. The note silences that one warning. It switches no walls off and loosens nothing in the guard.
mkdir -p "$HOME/.local/state/agent-harness"
: >"$HOME/.local/state/agent-harness/throwaway"
if found; then
  "$bin/agent" harness hooks >/dev/null
  echo "agent-harness ready: \`agent\` is on PATH ($(command -v agent))"
else
  "$bin/agent" harness hooks here >/dev/null
  echo "agent-harness ready: \`agent\` is NOT on PATH, so the hooks and rules name $bin/agent"
fi
