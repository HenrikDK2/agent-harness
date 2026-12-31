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
# Calls `$1 FOLDER` for each folder of PATH until one says yes. A relative or empty entry holds in one folder only.
each() (
  set -f
  IFS=:
  for folder in $PATH; do
    case $folder in /*) "$1" "$folder" && exit ;; esac
  done
  exit 1
)
program() { [ -f "$1/agent" ] && [ -x "$1/agent" ] && echo "$1/agent"; }
# A link of ours there, or one made where nothing is: what another put there stays.
link() {
  [ "$(readlink "$1/agent")" = "$bin/agent" ] ||
    { [ -d "$1" ] && [ -w "$1" ] && [ ! -e "$1/agent" ] && [ ! -L "$1/agent" ] && ln -s "$bin/agent" "$1/agent"; }
}
elsewhere() { [ "$1" != "$bin" ] && link "$1"; }
at=$(each program) || at=
# Another program of this name that comes first stays first: no link of ours hides it.
if [ -z "$at" ] || [ "$at" -ef "$bin/agent" ]; then
  # Also where it is found already: a shell of the agent may lack the folder in the home, never this one.
  if ! link /usr/local/bin && [ -z "$at" ] && ! each elsewhere; then
    [ -e /usr/local/bin/agent ] || [ -L /usr/local/bin/agent ] || sudo -n ln -s "$bin/agent" /usr/local/bin/agent 2>/dev/null || :
  fi
  at=$(each program) || at=
fi
# This machine is thrown away and is not the user's computer. The note says so, and does three things: where the machine
# cannot wall agents off, its screen alone is no reason to warn, no cap holds workers back (neither `workers` nor the
# machine's memory and load), and the guard does not make the app ask about each command. It switches no walls off, and
# what the guard or the user's own rules refuse or ask about stays so.
mkdir -p "$HOME/.local/state/agent-harness"
: >"$HOME/.local/state/agent-harness/throwaway"
if [ "$at" -ef "$bin/agent" ]; then
  "$bin/agent" harness hooks >/dev/null
  echo "agent-harness ready: \`agent\` is on PATH ($at)"
else
  "$bin/agent" harness hooks here >/dev/null
  echo "agent-harness ready: \`agent\` is NOT on PATH${at:+ ($at is another program)}, so the hooks and rules name $bin/agent"
fi
