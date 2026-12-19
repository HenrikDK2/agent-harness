#!/bin/sh
# One-command installer and updater for agent-harness.
set -eu

HARNESS_REPO="${HARNESS_REPO:-https://github.com/HenrikDK2/agent-harness.git}"
HARNESS_DIR=".agent-harness"
GLOBAL_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/agent-harness"

usage() {
  cat <<'EOF'
Usage: install.sh [options]

Options:
  (default)    Add/update .agent-harness, copy AGENTS.md, link CLAUDE.md, install bin/branch & bin/peek shims, and wire hooks
  --opencode   Also copy .opencode/ with rewritten .agent-harness paths
  --global     Clone or update global checkout in ${XDG_CONFIG_HOME:-~/.config}/agent-harness
  --update     Update .agent-harness (or global checkout with --global) and refresh .opencode/compact/ if present
  -h, --help   Show this help
EOF
}

is_submodule() {
  [ -f .gitmodules ] && git config -f .gitmodules --get-regexp '^submodule\..*\.path$' 2>/dev/null | grep -q '[[:space:]]\.agent-harness$'
}

sync_opencode_compact() {
  if [ -d .opencode/compact ] && [ -d "$HARNESS_DIR/.opencode/compact" ]; then
    cp -R "$HARNESS_DIR/.opencode/compact/." .opencode/compact/
    echo "updated: .opencode/compact/"
  fi
}

install_shim() {
  tool="$1"
  dest="bin/$tool"
  if [ -e "$dest" ] || [ -L "$dest" ]; then
    echo "skip: $dest exists"
    return 0
  fi
  mkdir -p bin
  cat > "$dest" <<EOF
#!/bin/sh
# Worktree-safe shim for .agent-harness/bin/$tool
set -eu
case \$0 in */*) here=\${0%/*} ;; *) here=. ;; esac
repo_root=\$(cd "\$here/.." && pwd)
if [ -x "\$repo_root/.agent-harness/bin/$tool" ]; then
  exec "\$repo_root/.agent-harness/bin/$tool" "\$@"
fi
if cdir=\$(git -C "\$repo_root" rev-parse --git-common-dir 2>/dev/null) && [ -n "\$cdir" ]; then
  case \$cdir in /*) abs=\$cdir ;; *) abs=\$repo_root/\$cdir ;; esac
  if [ -x "\$abs/../.agent-harness/bin/$tool" ]; then
    exec "\$abs/../.agent-harness/bin/$tool" "\$@"
  fi
fi
global_bin="\${XDG_CONFIG_HOME:-\$HOME/.config}/agent-harness/bin/$tool"
if [ -x "\$global_bin" ]; then
  exec "\$global_bin" "\$@"
fi
echo "$tool: could not locate .agent-harness/bin/$tool" >&2
exit 127
EOF
  chmod +x "$dest"
  echo "installed shim: $dest"
}

update_checkout() {
  dir="$1"
  if [ "$dir" = "$HARNESS_DIR" ] && is_submodule; then
    git submodule update --remote "$dir"
    echo "updated submodule: $dir"
  elif [ -e "$dir/.git" ]; then
    git -C "$dir" pull --ff-only origin main
    echo "updated: $dir"
  else
    echo "error: $dir is not a git checkout" >&2
    return 1
  fi
}

do_opencode=0
do_global=0
do_update=0

while [ "$#" -gt 0 ]; do
  case "$1" in
    --opencode) do_opencode=1 ;;
    --global) do_global=1 ;;
    --update) do_update=1 ;;
    -h|--help) usage; exit 0 ;;
    *) echo "error: unknown option: $1" >&2; usage >&2; exit 2 ;;
  esac
  shift
done

if [ "$do_global" -eq 1 ]; then
  if [ -e "$GLOBAL_DIR/.git" ]; then
    update_checkout "$GLOBAL_DIR"
  elif [ -e "$GLOBAL_DIR" ]; then
    echo "error: $GLOBAL_DIR exists and is not a git checkout" >&2
    exit 1
  else
    mkdir -p "$(dirname "$GLOBAL_DIR")"
    git clone "$HARNESS_REPO" "$GLOBAL_DIR"
    echo "cloned: $GLOBAL_DIR"
  fi
  global_hooks="${HOME}/.gemini/config/hooks.json"
  if [ -e "$global_hooks" ] || [ -L "$global_hooks" ]; then
    echo "skip: $global_hooks exists"
  else
    mkdir -p "$(dirname "$global_hooks")"
    cat > "$global_hooks" <<EOF
{
  "agent-harness-sync": {
    "SessionStart": [
      {
        "type": "command",
        "command": "${GLOBAL_DIR}/bin/sync-harness --json",
        "timeout": 10
      }
    ]
  }
}
EOF
    echo "created: $global_hooks"
  fi
  echo "reference: $GLOBAL_DIR/docs/agents/rules/shared.md"
  exit 0
fi

if [ "$do_update" -eq 1 ]; then
  update_checkout "$HARNESS_DIR"
  sync_opencode_compact
  exit 0
fi

if [ -e "$HARNESS_DIR" ]; then
  if [ -e "$HARNESS_DIR/.git" ]; then
    update_checkout "$HARNESS_DIR"
  else
    echo "skip: $HARNESS_DIR exists (not a git checkout)"
  fi
elif git rev-parse --is-inside-work-tree >/dev/null 2>&1; then
  git submodule add "$HARNESS_REPO" "$HARNESS_DIR"
  echo "added submodule: $HARNESS_DIR"
else
  git clone "$HARNESS_REPO" "$HARNESS_DIR"
  echo "cloned: $HARNESS_DIR"
fi

if [ -e AGENTS.md ] || [ -L AGENTS.md ]; then
  echo "skip: AGENTS.md exists"
else
  sed 's|](docs/agents/|](.agent-harness/docs/agents/|g' "$HARNESS_DIR/AGENTS.md.template" > AGENTS.md
  echo "created: AGENTS.md"
fi

if [ -e CLAUDE.md ] || [ -L CLAUDE.md ]; then
  echo "skip: CLAUDE.md exists"
else
  ln -s AGENTS.md CLAUDE.md
  echo "linked: CLAUDE.md -> AGENTS.md"
fi

install_shim branch
install_shim peek

if [ -e .agents/hooks.json ] || [ -L .agents/hooks.json ]; then
  echo "skip: .agents/hooks.json exists"
else
  mkdir -p .agents
  cat > .agents/hooks.json <<'EOF'
{
  "agent-harness-sync": {
    "SessionStart": [
      {
        "type": "command",
        "command": ".agent-harness/bin/sync-harness --json",
        "timeout": 10
      }
    ]
  }
}
EOF
  echo "created: .agents/hooks.json"
fi

if [ -e .claude/settings.json ] || [ -L .claude/settings.json ]; then
  echo "skip: .claude/settings.json exists"
else
  mkdir -p .claude
  cat > .claude/settings.json <<'EOF'
{
  "hooks": {
    "SessionStart": [
      {
        "hooks": [
          {
            "type": "command",
            "command": ".agent-harness/bin/sync-harness",
            "timeout": 10
          }
        ]
      }
    ]
  }
}
EOF
  echo "created: .claude/settings.json"
fi

if [ "$do_opencode" -eq 1 ]; then
  if [ -e .opencode/opencode.jsonc ] || [ -L .opencode/opencode.jsonc ]; then
    echo "skip: .opencode/opencode.jsonc exists"
    sync_opencode_compact
  else
    mkdir -p .opencode
    cp -R "$HARNESS_DIR/.opencode/." .opencode/
    sed -e 's|{file:\.\./docs/agents/|{file:../.agent-harness/docs/agents/|g' \
        -e 's|{file:docs/agents/|{file:.agent-harness/docs/agents/|g' \
        "$HARNESS_DIR/.opencode/opencode.jsonc" > .opencode/opencode.jsonc
    echo "created: .opencode/"
  fi
fi
