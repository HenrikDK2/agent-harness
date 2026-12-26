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
  (default)    Add/update .agent-harness, copy AGENTS.md, link CLAUDE.md, install bin/agent shim, create .agents/hooks.json, t3.json, and .agents/skills/grill-me, and wire Claude Code hooks, settings, and subagents
  --opencode   Also copy .opencode/ with rewritten .agent-harness paths and install /grill-me
  --global     Clone or update global checkout in ${XDG_CONFIG_HOME:-~/.config}/agent-harness and wire ~/.gemini/config/hooks.json (standalone)
  --update     Update .agent-harness, wire Claude hooks/settings/subagents, scaffold t3.json and .agents/skills/grill-me, migrate .opencode/, and refresh .opencode/compact/ if present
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
    for f in .opencode/compact/* .opencode/compact/.[!.]* .opencode/compact/..?*; do
        [ -e "$f" ] || [ -L "$f" ] || continue
        if [ ! -L "$f" ] && [ -f "$f" ]; then
          if cmp -s "$f" "$HARNESS_DIR/$f"; then continue; fi
          # A session-start pull can advance the checkout before installer sync.
          local_blob=$(git hash-object --no-filters "$f")
          if [ -n "${old_sha:-}" ] && git -C "$HARNESS_DIR" rev-list --objects "$old_sha" -- "$f" |
             grep -Fxq "$local_blob $f"; then continue; fi
        fi
        echo "error: preserved custom $f; reconcile with $HARNESS_DIR/$f before syncing" >&2
        return 1
    done
    cp -R "$HARNESS_DIR/.opencode/compact/." .opencode/compact/
    for f in .opencode/compact/* .opencode/compact/.[!.]* .opencode/compact/..?*; do
      [ -e "$f" ] || [ -L "$f" ] || continue
      base=${f##*/}
      if [ ! -e "$HARNESS_DIR/.opencode/compact/$base" ] && [ ! -L "$HARNESS_DIR/.opencode/compact/$base" ]; then
        rm -rf "$f"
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
        [ "$blob" = 7d8c3c7e169aa32ccd185b9b5097c62bf4be859f ] ||
        [ "$blob" = 46ac3301ee1d00ae2e3996eced0911ef720ea4c9 ] ||
        [ "$blob" = 1c1336ce120fbd65732de4f13e9dc0c071613674 ] ||
        [ "$blob" = 30fd957d87a59d018b758f7d276f6b007c3e6416 ] ||
        [ "$blob" = 9225bb3235290e824ae1c657d7065a87cb557bf7 ]; }; then
    tmp=$(mktemp "$cfg.XXXXXX")
    if sed 's|{file:\.\./docs/agents/|{file:../.agent-harness/docs/agents/|g' "$HARNESS_DIR/$cfg" > "$tmp" && mv "$tmp" "$cfg"; then
      echo "migrated: $cfg"
    else
      rm -f "$tmp"
      return 1
    fi
  fi
}

# Text search only, as sh has no JSON parser. A key that is set to another value is the owner's choice.
missing_settings() {
  flat=$(tr '\r\n' '  ' 2>/dev/null < "$1") || flat=''
  denied=$(printf '%s\n' "$flat" | awk '{
    while (match($0, /"deny"[ \t]*:[ \t]*\[/)) {
      $0 = substr($0, RSTART + RLENGTH)
      while (match($0, /^[ \t,]*"([^"\\]|\\.)*"/)) { print substr($0, 1, RLENGTH); $0 = substr($0, RLENGTH + 1) }
    }
  }')
  list=''
  case $flat in *'git submodule update --init -- .agent-harness'*)
    case $flat in *'agent harness sync'*) ;; *) list="$list, SessionStart hook" ;; esac ;;
    *) list="$list, SessionStart hook" ;;
  esac
  case $flat in *'agent harness sync --subagent'*) ;; *) list="$list, SubagentStart hook" ;; esac
  case $flat in *claude-lookups*) ;; *) list="$list, PreToolUse hook" ;; esac
  for key in skillListingMaxDescChars disableClaudeAiConnectors enableArtifact enableWorkflows autoCompactWindow modelSettings \
             CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH; do
    printf '%s\n' "$flat" | grep -q "\"$key\"[[:space:]]*:" || list="$list, $key"
  done
  remote=mcp__claude-code-remote__
  for rule in mcp__claude-artifacts mcp__plugin_claude-platform_docs mcp__easel NotebookEdit WrapUp \
              ${remote}create_trigger ${remote}update_trigger ${remote}delete_trigger ${remote}fire_trigger \
              ${remote}get_trigger ${remote}list_triggers ${remote}list_computer_folders ${remote}request_computer_folder; do
    case $denied in *"\"$rule\""*) ;; *) list="$list, permissions.deny $rule" ;; esac
  done
  printf '%s' "${list#, }"
}

# A fresh clone (every cloud VM) has an empty submodule folder, so the hook must fetch it before running from it.
wire_claude_hook() {
  cfg=.claude/settings.json
  if [ -L .claude ] || [ -L "$cfg" ] || [ -d "$cfg" ]; then
    echo "skip: linked or non-file $cfg"
    return 0
  fi
  verb=created
  if [ -f "$cfg" ]; then
    # Replace only the settings files that earlier installers generated.
    case $(git hash-object --no-filters "$cfg") in
      c81d615cc67ed9c6f4dc0dfab9fdfb493d045ad4 | 9f84fd99e496dec8313b8089db7edce175cece6a | \
      00dce40ba93c2ae238733152641b3c073f1a3cab | 7798ff6a0e11715993cbba37b769da9a57eaac4d | \
      bf501670059f7344e6350ec588cac4834f3ed8f2 | a878799053fa5de88e229c2fc601d049644277fb | \
      4c7c362f14f6899a28e645f1789d13ac6a978633 | 090248931533c57e431857bcea199d7fc5736107 | \
      f49524dde072cc3c1259597d60a91f52393fcfa1 | b43d8cf961e8b9c7eacfc741cb0511f155149846) verb=migrated ;;
      *)
        # The owner's file is kept: only the lookup hook is added to it.
        ! _n=$(command -v node) || node "$HARNESS_DIR/lib/claude-lookups.mjs" --merge "$cfg" ||
          echo "note: lookup hook not added to $cfg" >&2
        missing=$(missing_settings "$cfg")
        [ -z "$missing" ] ||
          echo "note: custom $cfg kept; missing: $missing; copy them from $HARNESS_DIR/install.sh" >&2
        echo "skip: $cfg exists"
        return 0
        ;;
    esac
  fi
  mkdir -p .claude
  cat > "$cfg" <<'EOF'
{
  "skillListingMaxDescChars": 120,
  "disableClaudeAiConnectors": true,
  "enableArtifact": false,
  "enableWorkflows": false,
  "autoCompactWindow": 400000,
  "modelSettings": { "claude-haiku-5-5": { "autoCompactWindow": 90000 } },
  "env": { "CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH": "2" },
  "permissions": {
    "deny": ["mcp__claude-artifacts", "mcp__plugin_claude-platform_docs", "mcp__easel", "NotebookEdit", "WrapUp",
      "mcp__claude-code-remote__create_trigger", "mcp__claude-code-remote__update_trigger", "mcp__claude-code-remote__delete_trigger",
      "mcp__claude-code-remote__fire_trigger", "mcp__claude-code-remote__get_trigger", "mcp__claude-code-remote__list_triggers",
      "mcp__claude-code-remote__list_computer_folders", "mcp__claude-code-remote__request_computer_folder"]
  },
  "hooks": {
    "PreToolUse": [
      {
        "matcher": "Bash",
        "hooks": [
          {
            "type": "command",
            "command": "h=\"$CLAUDE_PROJECT_DIR\"/.agent-harness/lib/claude-lookups.mjs; [ ! -f \"$h\" ] || ! command -v node >/dev/null || node \"$h\"",
            "timeout": 10
          }
        ]
      }
    ],
    "SessionStart": [
      {
        "matcher": "startup|clear|compact",
        "hooks": [
          {
            "type": "command",
            "command": "[ -x .agent-harness/bin/agent ] || GIT_TERMINAL_PROMPT=0 git submodule update --init -- .agent-harness >/dev/null 2>&1; .agent-harness/bin/agent harness sync",
            "timeout": 60
          }
        ]
      }
    ],
    "SubagentStart": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "\"$CLAUDE_PROJECT_DIR\"/.agent-harness/bin/agent harness sync --subagent",
            "timeout": 10
          }
        ]
      }
    ]
  }
}
EOF
  echo "$verb: $cfg"
}

# Claude Code sub-agents with few tools start smaller; their rules stay in the harness.
install_claude_agent() {
  dest=.claude/agents/$1.md
  if [ -L .claude ] || [ -L .claude/agents ] || [ -L "$dest" ] || [ -e "$dest" ]; then
    echo "skip: $dest or linked .claude exists"
    return 0
  fi
  mkdir -p .claude/agents
  files=
  for f in $4; do
    files="$files \`.agent-harness/docs/agents/$f\`"
  done
  cat > "$dest" <<EOF
---
name: $1
description: $2
tools: $3
---
You are the \`$1\`. Read these in full first:$files. Then do the brief.
EOF
  echo "created: $dest"
}

install_claude_agents() {
  install_claude_agent reviewer "Harness reviewer that disproves one candidate diff." \
    "Read, Bash, Grep, Glob" "rules/shared.md checklists/code.md roles/reviewer.md"
  install_claude_agent scout "Harness scout for read-only lookups and research." \
    "Read, Bash, Grep, Glob, WebSearch, WebFetch" "rules/shared.md roles/scout.md"
  install_claude_agent runner "Harness runner that runs briefed checks verbatim." \
    "Read, Bash, Grep, Glob" "rules/shared.md roles/runner.md"
}

install_t3_config() {
  cfg=t3.json
  if [ -L "$cfg" ] || [ -d "$cfg" ]; then
    echo "skip: linked or non-file $cfg"
    return 0
  fi
  if [ -f "$cfg" ]; then
    if ! tr '\r\n' '  ' < "$cfg" | grep -q '"worktreeSubmodules"[[:space:]]*:'; then
      echo "note: custom $cfg kept; missing: worktreeSubmodules (set \"worktreeSubmodules\": \"top-level\" so worktrees populate .agent-harness)" >&2
    fi
    echo "skip: $cfg exists"
    return 0
  fi
  cat > "$cfg" <<'EOF'
{
  "$schema": "https://t3.codes/schema/t3.json",
  "worktreeSubmodules": "top-level"
}
EOF
  echo "created: $cfg"
}

install_agents_skills() {
  skill=.agents/skills/grill-me
  link=../../.agent-harness/skills/grill-me
  [ -d "$HARNESS_DIR/skills/grill-me" ] || return 0
  if [ -L .agents ] || [ -L .agents/skills ]; then
    echo "skip: .agents/skills/grill-me (linked folder in .agents)"
    return 0
  fi
  if [ ! -e "$skill" ] && [ ! -L "$skill" ]; then
    mkdir -p .agents/skills
    ln -s "$link" "$skill"
    echo "linked: $skill"
  elif [ ! -L "$skill" ] || [ "$(readlink "$skill")" != "$link" ]; then
    echo "kept: your own $skill"
  fi
}

# /grill-me: a thin command, and the skill through a link, so opencode.jsonc needs no line.
install_grill_me() {
  cmd=.opencode/commands/grill-me.md
  skill=.opencode/skills/grill-me
  link=../../.agent-harness/skills/grill-me
  [ -f "$HARNESS_DIR/$cmd" ] || return 0
  if [ -L .opencode ] || [ -L .opencode/commands ] || [ -L .opencode/skills ]; then
    echo "skip: /grill-me (linked folder in .opencode)"
    return 0
  fi
  if [ ! -e "$cmd" ] && [ ! -L "$cmd" ]; then
    mkdir -p .opencode/commands
    cp "$HARNESS_DIR/$cmd" "$cmd"
    echo "created: $cmd"
  elif [ -L "$cmd" ] || ! cmp -s "$cmd" "$HARNESS_DIR/$cmd"; then
    # Only an unchanged earlier harness version is replaced. Without .git, git would search the project.
    if [ ! -L "$cmd" ] && [ -f "$cmd" ] && [ -e "$HARNESS_DIR/.git" ] &&
       git -C "$HARNESS_DIR" rev-list --objects HEAD -- "$cmd" |
       grep -Fxq "$(git hash-object --no-filters "$cmd") $cmd"; then
      cp "$HARNESS_DIR/$cmd" "$cmd"
      echo "updated: $cmd"
    else
      echo "kept: your own $cmd (harness version: $HARNESS_DIR/$cmd)"
    fi
  fi
  if [ ! -e "$skill" ] && [ ! -L "$skill" ]; then
    mkdir -p .opencode/skills
    ln -s "$link" "$skill"
    echo "linked: $skill"
  elif [ "$(readlink "$skill")" != "$link" ]; then
    echo "kept: your own $skill"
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

remove_legacy_branch_shim() {
  [ ! -L bin ] && [ ! -L bin/branch ] && [ -f bin/branch ] || return 0
  if _h=$(command -v sha256sum); then
    sum=$(sha256sum < bin/branch | awk '{print $1}')
  elif _h=$(command -v shasum); then
    sum=$(shasum -a 256 < bin/branch | awk '{print $1}')
  else
    return 0
  fi
  case "$sum" in
    c8125737cb706e633e9d8176c6a098f3a360aca75c2e7c78cbc44388390add46 | \
    2440e6695c56f7ea272f58a6cfc0588b03f8be0f91b40b589e9371b73cc110db)
      rm bin/branch
      echo "removed: obsolete bin/branch shim (use bin/agent branch)"
      ;;
  esac
}

write_agents_hooks() {
  mkdir -p .agents
  cat > .agents/hooks.json <<'EOF'
{
  "agent-harness-sync": {
    "SessionStart": [
      {
        "type": "command",
        "command": ".agent-harness/bin/agent harness sync --json",
        "timeout": 10
      }
    ]
  }
}
EOF
  echo "$1: .agents/hooks.json"
}

migrate_agents_hooks() {
  cfg=.agents/hooks.json
  [ ! -L .agents ] && [ ! -L "$cfg" ] && [ -f "$cfg" ] || return 1
  got=$(git hash-object --no-filters "$cfg" 2>&1) || got=""
  [ "$got" = dfca9e97e8970bc0652b13cda2df07b4861bcf37 ] || return 1
  write_agents_hooks migrated
}

retire_peek() {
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
    [ -e "$HARNESS_DIR/.git" ] || return 0
    rm bin/peek
    echo "removed obsolete shim: bin/peek"
  fi
}

finish_install() {
  if [ -e "$HARNESS_DIR/.git" ]; then
    "$HARNESS_DIR/bin/agent" harness doctor
  else
    echo "unverified source archive: no harness SHA; preserving any Peek shim" >&2
  fi
  retire_peek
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

if [ "$do_global" -eq 1 ] && { [ "$do_update" -eq 1 ] || [ "$do_opencode" -eq 1 ]; }; then
  echo "error: --global cannot be combined with --update or --opencode" >&2
  usage >&2
  exit 2
fi

install_opencode() {
  if [ -L .opencode ] || [ -L .opencode/opencode.jsonc ]; then
    echo "skip: linked .opencode"
    return 0
  fi
  if [ -e .opencode/opencode.jsonc ]; then
    echo "skip: .opencode/opencode.jsonc exists"
    if [ "$do_update" -eq 0 ]; then
      migrate_permissions
      sync_opencode_compact
    fi
  else
    mkdir -p .opencode
    for item in "$HARNESS_DIR"/.opencode/*; do
      case ${item##*/} in commands|skills) continue ;; esac  # install_grill_me
      cp -R "$item" .opencode/
    done
    sed -e 's|{file:\.\./docs/agents/|{file:../.agent-harness/docs/agents/|g' \
        -e 's|{file:docs/agents/|{file:.agent-harness/docs/agents/|g' \
        "$HARNESS_DIR/.opencode/opencode.jsonc" > .opencode/opencode.jsonc
    echo "created: .opencode/"
  fi
  install_grill_me
}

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
  if [ -L "${HOME}/.gemini" ] || [ -L "${HOME}/.gemini/config" ] || [ -e "$global_hooks" ] || [ -L "$global_hooks" ]; then
    echo "skip: $global_hooks or linked parent exists"
  else
    mkdir -p "$(dirname "$global_hooks")"
    json_cmd=$(printf '%sx' "$GLOBAL_DIR" | LC_ALL=C awk '
    BEGIN {
        ORS = ""
        for (i = 1; i < 32; i++) {
            if (i == 10) continue
            ctrl[i] = sprintf("%c", i)
            if (i == 8) rep[i] = "\\b"
            else if (i == 9) rep[i] = "\\t"
            else if (i == 12) rep[i] = "\\f"
            else if (i == 13) rep[i] = "\\r"
            else rep[i] = sprintf("\\u%04x", i)
        }
    }
    function enc(s,    i, p, out, c, r) {
        out = ""
        while ((p = index(s, "\047")) > 0) {
            out = out substr(s, 1, p - 1) "\047\\\047\047"
            s = substr(s, p + 1)
        }
        s = out s
        gsub(/\\/, "\\\\", s)
        gsub(/"/, "\\\"", s)
        if (s !~ /[\001-\037]/) return s
        for (i = 1; i < 32; i++) {
            if (i == 10) continue
            c = ctrl[i]
            if (!index(s, c)) continue
            r = rep[i]
            out = ""
            while ((p = index(s, c)) > 0) {
                out = out substr(s, 1, p - 1) r
                s = substr(s, p + 1)
            }
            s = out s
        }
        return s
    }
    {
        if (NR > 1) raw = raw "\n" $0
        else raw = $0
    }
    END {
        raw = substr(raw, 1, length(raw) - 1)
        n = split(raw, parts, "\n")
        printf "\047"
        for (j = 1; j <= n; j++) {
            if (j > 1) printf "\\n"
            printf "%s", enc(parts[j])
        }
        printf "/bin/agent\047 harness sync --json"
    }')
    cat > "$global_hooks" <<EOF
{
  "agent-harness-sync": {
    "SessionStart": [
      {
        "type": "command",
        "command": "${json_cmd}",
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

# A fresh clone has an empty submodule folder: fetch the recorded commit, which is then the old version.
if is_submodule && [ ! -e "$HARNESS_DIR/.git" ]; then
  git submodule update --init -- "$HARNESS_DIR"
fi

if [ "$do_update" -eq 1 ]; then
  trap 'rc=$?; if [ "$rc" -ne 0 ]; then echo "Upgrade incomplete. Reconcile reported files, rerun the current installer with --update, then run .agent-harness/bin/agent harness doctor." >&2; fi' EXIT
  old_sha=$(git -C "$HARNESS_DIR" rev-parse --short HEAD 2>/dev/null || true)
  update_checkout "$HARNESS_DIR"
  install_shim agent
  remove_legacy_branch_shim
  migrate_permissions
  migrate_agents_hooks || :
  wire_claude_hook
  install_claude_agents
  install_t3_config
  install_agents_skills
  if [ "$do_opencode" -eq 1 ]; then
    install_opencode
  elif [ -d .opencode/compact ]; then
    install_grill_me
  fi
  new_sha=$(git -C "$HARNESS_DIR" rev-parse --short HEAD 2>/dev/null || true)
  if [ -n "$old_sha" ] && [ -n "$new_sha" ]; then
    if [ "$old_sha" = "$new_sha" ]; then
      echo "harness: $new_sha (up-to-date)"
    else
      echo "harness: $old_sha -> $new_sha"
    fi
  fi
  sync_opencode_compact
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
  finish_install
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

install_shim agent
remove_legacy_branch_shim

if [ -L .agents ] || [ -e .agents/hooks.json ] || [ -L .agents/hooks.json ]; then
  migrate_agents_hooks || echo "skip: .agents/hooks.json or linked .agents exists"
else
  write_agents_hooks created
fi

wire_claude_hook
install_claude_agents
install_t3_config
install_agents_skills

if [ "$do_opencode" -eq 1 ]; then
  install_opencode
fi
finish_install
