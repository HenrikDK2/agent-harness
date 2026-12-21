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
  (default)    Add/update .agent-harness, copy AGENTS.md, link CLAUDE.md, install bin/branch and bin/agent shims, and wire hooks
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
    if [ -L .opencode ] || [ -L .opencode/compact ]; then
      echo "error: refusing to overwrite linked compact directory" >&2
      return 1
    fi
    # Compare installed files with the pre-update checkout before copying.
    if [ -n "${old_sha:-}" ] && git -C "$HARNESS_DIR" cat-file -e "$old_sha:.opencode/opencode.jsonc"; then
      for f in .opencode/compact/*; do
        [ -e "$f" ] || [ -L "$f" ] || continue
        if [ ! -L "$f" ] && [ -f "$f" ]; then
          if cmp -s "$f" "$HARNESS_DIR/$f"; then continue; fi
          # A session-start pull can advance the checkout before installer sync.
          local_blob=$(git hash-object --no-filters "$f")
          if git -C "$HARNESS_DIR" rev-list --objects "$old_sha" -- "$f" |
             grep -Fxq "$local_blob $f"; then continue; fi
        fi
        echo "error: preserved custom $f; reconcile with $HARNESS_DIR/$f before syncing" >&2
        return 1
      done
    fi
    cp -R "$HARNESS_DIR/.opencode/compact/." .opencode/compact/
    for f in .opencode/compact/*; do
      [ -f "$f" ] || continue
      base=$(basename "$f")
      if [ ! -f "$HARNESS_DIR/.opencode/compact/$base" ]; then
        rm -f "$f"
      fi
    done
    echo "updated: .opencode/compact/"
  fi
}

migrate_permissions() {
  cfg=.opencode/opencode.jsonc
  [ -f "$cfg" ] && [ -f "$HARNESS_DIR/$cfg" ] || return 0
  blob=$(git hash-object --no-filters "$cfg")
  if [ ! -L .opencode ] && [ ! -L "$cfg" ] &&
     { [ "$blob" = 360e5016e0a41f6dc00400df8842dad83d6a91ad ] ||
       [ "$blob" = 46ac3301ee1d00ae2e3996eced0911ef720ea4c9 ]; }; then
    # Only byte-exact ce10b20 and 34a16f7 consumer templates.
    tmp=$(mktemp "$cfg.XXXXXX")
    sed 's|{file:\.\./docs/agents/|{file:../.agent-harness/docs/agents/|g' "$HARNESS_DIR/$cfg" > "$tmp"
    mv "$tmp" "$cfg"
    echo "migrated: $cfg"
  elif command -v python3 >/dev/null; then
    python3 "$HARNESS_DIR/bin/check-permissions.py" "$cfg"
  else
    echo "check $cfg: global shell deny '*bin/agent run *'; runner shell ask '*bin/agent run --format cargo-test *'" >&2
  fi
}

with_shim() {
  tool="$1"
  shift
  "$@" <<EOF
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
}

install_shim() {
  dest="bin/$1"
  if [ -L bin ] || [ -e "$dest" ] || [ -L "$dest" ]; then
    echo "skip: $dest or linked bin exists"
    return 0
  fi
  mkdir -p bin
  with_shim "$1" cat > "$dest"
  chmod +x "$dest"
  echo "installed shim: $dest"
}

install_agent() {
  install_shim agent
  # Verify the generated replacement and its local target without running consumer code.
  if [ ! -L bin ] && [ ! -L bin/peek ] && [ -f bin/peek ] &&
     [ ! -L bin/agent ] && [ -f bin/agent ] && [ -x bin/agent ] &&
     [ -f "$HARNESS_DIR/bin/agent" ] && [ -x "$HARNESS_DIR/bin/agent" ]; then
    for shim in agent peek; do
      with_shim "$shim" cmp -s - "bin/$shim" || {
        rc=$?
        [ "$rc" -ne 1 ] || return 0  # customized
        echo "error: cmp failed for bin/$shim (status $rc); keeping both shims" >&2
        return "$rc"
      }
    done
    rm bin/peek
    echo "removed obsolete shim: bin/peek"
  fi
}

verify_compact_parity() {
  if [ ! -d .opencode/compact ] || [ ! -d "$HARNESS_DIR/.opencode/compact" ]; then
    echo "compact_parity: skip (not installed)"
    return 0
  fi
  drift=""
  for f in "$HARNESS_DIR/.opencode/compact"/*; do
    [ -f "$f" ] || continue
    base=$(basename "$f")
    if [ ! -f ".opencode/compact/$base" ]; then
      drift="${drift}${drift:+ }missing:$base"
    elif ! cmp -s "$f" ".opencode/compact/$base"; then
      drift="${drift}${drift:+ }diff:$base"
    fi
  done
  for f in .opencode/compact/*; do
    [ -f "$f" ] || continue
    base=$(basename "$f")
    if [ ! -f "$HARNESS_DIR/.opencode/compact/$base" ]; then
      drift="${drift}${drift:+ }extra:$base"
    fi
  done
  if [ -n "$drift" ]; then
    echo "compact_parity: FAIL ($drift)" >&2
    return 1
  fi
  echo "compact_parity: ok"
}

run_compact_tests() {
  if [ ! -d .opencode/compact ]; then
    echo "compact_tests: skip (not installed)"
    return 0
  fi
  has_tests=0
  for tf in .opencode/compact/*.test.ts; do
    if [ -f "$tf" ]; then
      has_tests=1
      break
    fi
  done
  if [ "$has_tests" -eq 0 ]; then
    echo "compact_tests: skip (no *.test.ts)"
    return 0
  fi
  if ! command -v node >/dev/null 2>&1; then
    echo "compact_tests: skip (node unavailable)"
    return 0
  fi
  if out=$(node --test --test-reporter=tap .opencode/compact/*.test.ts 2>&1); then
    pass_count=$(printf '%s\n' "$out" | awk '/^# pass / { print $3 }')
    echo "compact_tests: ok (${pass_count:-?} passed)"
  else
    echo "compact_tests: FAIL" >&2
    printf '%s\n' "$out" >&2
    return 1
  fi
}

print_reread() {
  old_s="$1"
  new_s="$2"
  if [ -z "$old_s" ] || [ -z "$new_s" ] || [ "$old_s" = "$new_s" ]; then
    echo "RE-READ: none"
    return 0
  fi
  if ! diff_out=$(git -C "$HARNESS_DIR" diff --name-only "$old_s" "$new_s" -- docs/agents/ 2>&1); then
    echo "RE-READ: unknown (git diff failed)" >&2
    printf '%s\n' "$diff_out" >&2
    return 1
  fi
  changed=$(printf '%s\n' "$diff_out" | awk -v p="$HARNESS_DIR/" 'NF { n++; if (n<=12) printf "%s%s%s", (n>1?", ":""), p, $0 } END { if (n>12) printf " (+%d more)", n-12 }')
  if [ -n "$changed" ]; then
    echo "RE-READ: $changed"
  else
    echo "RE-READ: none"
  fi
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
  old_sha=$(git -C "$HARNESS_DIR" rev-parse --short HEAD 2>/dev/null || true)
  update_checkout "$HARNESS_DIR"
  install_agent
  migrate_permissions
  new_sha=$(git -C "$HARNESS_DIR" rev-parse --short HEAD 2>/dev/null || true)
  if [ -n "$old_sha" ] && [ -n "$new_sha" ]; then
    if [ "$old_sha" = "$new_sha" ]; then
      echo "harness: $new_sha (up-to-date)"
    else
      echo "harness: $old_sha -> $new_sha"
    fi
  fi
  sync_opencode_compact
  verify_compact_parity
  run_compact_tests
  print_reread "$old_sha" "$new_sha"
  if git rev-parse --is-inside-work-tree >/dev/null 2>&1; then
    if git diff --check HEAD; then
      echo "diff_check: ok"
    else
      echo "diff_check: FAIL" >&2
      exit 1
    fi
  fi
  exit 0
fi

if [ -e "$HARNESS_DIR" ]; then
  if [ -e "$HARNESS_DIR/.git" ]; then
    old_sha=$(git -C "$HARNESS_DIR" rev-parse HEAD)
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
install_agent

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
    migrate_permissions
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
