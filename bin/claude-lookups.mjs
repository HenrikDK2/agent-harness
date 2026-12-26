// Claude Code PreToolUse hook on Bash: a lookup in files of the checkout is refused, with the same command
// through bin/agent to send instead. It only refuses, never rewrites or approves, so what runs passes Claude
// Code's permission check as any command does. Anything unexpected lets the command run.
// "--merge FILE" adds the hook to an owner's settings.json and keeps everything else in it.
import { existsSync, lstatSync, readFileSync, renameSync, statSync, unlinkSync, writeFileSync } from "node:fs"
import path from "node:path"

/** install.sh writes the same command into a settings.json that it creates. */
const HOOK = 'h="$CLAUDE_PROJECT_DIR"/.agent-harness/bin/claude-lookups.mjs; [ ! -f "$h" ] || ! command -v node >/dev/null || node "$h"'
// PERF: HOOK1 — fast prefilter skips TS imports and bin/agent probe for non-lookup commands.
const MAYBE_LOOKUP = /\b(?:rg|ripgrep|[efz]?grep|ag|ack|find|fd|tree|cat|zcat|g?sed|head|tail|less|more|bat(?:cat)?|nl|tac)\b/

const hook = async () => {
  const {tool_name, tool_input, cwd} = JSON.parse(readFileSync(0, "utf8"))
  const command = tool_input?.command
  if (tool_name !== "Bash" || typeof command !== "string" || !MAYBE_LOOKUP.test(command)) return
  const root = process.env.CLAUDE_PROJECT_DIR || cwd
  const agent = path.join(root, "bin/agent")
  if (!existsSync(agent)) return
  const {agentRuns, rewriteLookups, suggestLookups} = await import("../.opencode/compact/lookups.ts")
  const where = {root, cwd: cwd || root}
  const plan = rewriteLookups(command, where)
  if (!plan.rewritten) {
    // An option such as "tail -f" keeps a lookup from being rewritten. Without it, the rewrite still says
    // whether the files are in the checkout.
    const {checkShellCommand, startsMore} = await import("../.opencode/compact/shell-guard.ts")
    const scan = {commands: [], grouped: false, opaque: false}
    checkShellCommand(command, false, undefined, undefined, scan)
    const bare = scan.commands
      .flatMap(({name, words}) => words.filter(word => startsMore(name, [word.text])))
      .sort((a, b) => b.from - a.from)
      .reduce((text, {from, to}) => text.slice(0, from) + text.slice(to), command)
    if (bare === command || !rewriteLookups(bare, where).rewritten) return
  }
  if (!agentRuns(agent)) return
  // Where bin/agent cannot take the arguments as written, such as "tail -f", only the suggestion runs.
  // A suggestion may use git grep, so there is none without Git.
  const send = existsSync(path.join(root, ".git")) && suggestLookups(command, where) || plan.rewritten && plan.command
  if (!send) return
  process.stderr.write(`Lookups here go through bin/agent. Send this instead:\n${send}\n`)
  process.exitCode = 2
}

const isObject = value => value !== null && typeof value === "object" && !Array.isArray(value)

const merge = file => {
  if (lstatSync(file).isSymbolicLink()) throw new Error("refusing symlinked settings file")
  const text = readFileSync(file, "utf8")
  // An entry that names this file is the owner's, whatever its command does.
  if (text.includes("claude-lookups")) return
  const settings = JSON.parse(text)
  if (!isObject(settings)) return
  const hooks = settings.hooks === undefined ? (settings.hooks = {}) : settings.hooks
  if (!isObject(hooks) || hooks.PreToolUse !== undefined && !Array.isArray(hooks.PreToolUse)) return
  hooks.PreToolUse ??= []
  hooks.PreToolUse.push({matcher: "Bash", hooks: [{type: "command", command: HOOK, timeout: 10}]})
  const indent = /^([ \t]+)"/m.exec(text)?.[1] ?? 2
  const next = `${file}.${process.pid}.tmp`
  try {
    writeFileSync(next, `${JSON.stringify(settings, null, indent)}\n`, {mode: statSync(file).mode})
    renameSync(next, file)
  } catch (error) {
    try { unlinkSync(next) } catch { /* best-effort cleanup */ }
    throw error
  }
  console.log(`merged: PreToolUse lookup hook into ${file}`)
}

try {
  if (process.argv[2] === "--merge") merge(process.argv[3])
  else await hook()
} catch (error) {
  // A file that is not JSON stays as it is, and install.sh says what it lacks. A broken hook lets the command run.
  if (process.argv[2] === "--merge" && !(error instanceof SyntaxError)) {
    console.error(`error: ${process.argv[3]}: ${error.message}`)
    process.exitCode = 1
  }
}
