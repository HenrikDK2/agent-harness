// Claude Code PreToolUse hook on Bash: a lookup in files of the checkout is refused, with the same command
// through bin/agent to send instead. It only refuses, never rewrites or approves, so what runs passes Claude
// Code's permission check as any command does. Anything unexpected lets the command run.
// "--merge FILE" adds the hook to an owner's settings.json and keeps everything else in it.
import { existsSync, lstatSync, mkdirSync, readFileSync, realpathSync, renameSync, statSync, unlinkSync, writeFileSync } from "node:fs"
import path from "node:path"

/** install.sh writes the same command into a settings.json that it creates. */
const HOOK = 'h="$CLAUDE_PROJECT_DIR"/.agent-harness/lib/claude-lookups.mjs; [ ! -f "$h" ] || ! command -v node >/dev/null || node "$h"'
// PERF: HOOK1 — fast prefilter skips imports for non-lookups; private .mjs strip cache skips Node TS parsing on warm lookups.
const MAYBE_LOOKUP = /\b(?:rg|ripgrep|[efz]?grep|ag|ack|find|fd|tree|cat|zcat|g?sed|head|tail|less|more|bat(?:cat)?|nl|tac)\b/

const ownSafe = (st, dir) => {
  const uid = typeof process.getuid === "function" ? process.getuid() : null
  if (uid !== null && st.uid !== uid) return false
  if ((st.mode & 0o022) !== 0) return false
  return dir ? st.isDirectory() && !st.isSymbolicLink() : st.isFile() && !st.isSymbolicLink()
}

const ensureSafeDir = dir => {
  if (!existsSync(dir)) mkdirSync(dir, {recursive: true, mode: 0o700})
  return ownSafe(lstatSync(dir), true)
}

const writeAtomic = (dest, content, mode = 0o600) => {
  for (let i = 0; ; i++) {
    const tmp = `${dest}.${process.pid}.${Math.random().toString(36).slice(2, 10)}.tmp`
    try {
      writeFileSync(tmp, content, {mode, flag: "wx"})
    } catch (error) {
      if (error?.code === "EEXIST" && i < 8) continue
      throw error
    }
    try {
      renameSync(tmp, dest)
      return
    } catch (error) {
      try { unlinkSync(tmp) } catch { /* best-effort cleanup */ }
      throw error
    }
  }
}

const statSig = st => `${st.ino}:${st.size}:${st.mode}:${st.mtimeNs}:${st.ctimeNs}`

const toFileUrl = async filePath => {
  if (process.platform !== "win32" && filePath.startsWith("/")) {
    return "file://" + filePath.split("/").map(encodeURIComponent).join("/")
  }
  const {pathToFileURL} = await import("node:url")
  return pathToFileURL(filePath).href
}

const hashKey = text => {
  let h1 = 0xcbf29ce484222325n
  let h2 = 0x100000001b3n
  for (let i = 0; i < text.length; i++) {
    h1 ^= BigInt(text.charCodeAt(i))
    h1 = (h1 * 0x100000001b3n) & 0xffffffffffffffffn
    h2 = ((h2 << 5n) - h2 + BigInt(text.charCodeAt(i))) & 0xffffffffffffffffn
  }
  return h1.toString(16).padStart(16, "0") + h2.toString(16).padStart(16, "0")
}

const getSafeCacheRoot = () => {
  try {
    const base = process.env.XDG_CACHE_HOME || (process.env.HOME && path.join(process.env.HOME, ".cache"))
    if (!base || !path.isAbsolute(base)) return null
    const peekRoot = path.join(base, "agent-peek")
    if (!ensureSafeDir(peekRoot)) return null
    const cacheRoot = path.join(peekRoot, "claude-lookups")
    if (!ensureSafeDir(cacheRoot)) return null
    return cacheRoot
  } catch {
    return null
  }
}

const cachedAgentRuns = (agent, cacheRoot, agentRunsFn) => {
  if (!cacheRoot) return agentRunsFn(agent)
  try {
    const real = realpathSync(agent)
    const st = statSync(real, {bigint: true})
    if ((st.mode & 0o111n) === 0n) return false
    const marker = path.join(cacheRoot, `runs-${hashKey(`${real}\0${statSig(st)}`)}.ok`)
    if (existsSync(marker) && ownSafe(lstatSync(marker), false)) return true
    const ok = agentRunsFn(agent)
    if (ok) writeAtomic(marker, "1\n")
    return ok
  } catch {
    return agentRunsFn(agent)
  }
}

const resolveCachedModules = async cacheRoot => {
  const compactDir = path.resolve(import.meta.dirname, "../.opencode/compact")
  const tsLookupsPath = path.join(compactDir, "lookups.ts")
  const tsGuardPath = path.join(compactDir, "shell-guard.ts")
  const fallback = {
    lookupsUrl: new URL("../.opencode/compact/lookups.ts", import.meta.url).href,
    guardUrl: new URL("../.opencode/compact/shell-guard.ts", import.meta.url).href,
  }
  if (!cacheRoot) return fallback
  try {
    const s1 = statSig(statSync(tsLookupsPath, {bigint: true}))
    const s2 = statSig(statSync(tsGuardPath, {bigint: true}))
    const key = hashKey(`${process.versions.node}\0${tsLookupsPath}\0${s1}\0${s2}`)
    const dir = path.join(cacheRoot, `hook-${key}`)
    const mjsLookups = path.join(dir, "lookups.mjs")
    const mjsGuard = path.join(dir, "shell-guard.mjs")
    if (existsSync(dir) && ownSafe(lstatSync(dir), true)
      && existsSync(mjsLookups) && ownSafe(lstatSync(mjsLookups), false)
      && existsSync(mjsGuard) && ownSafe(lstatSync(mjsGuard), false)) {
      return {lookupsUrl: await toFileUrl(mjsLookups), guardUrl: await toFileUrl(mjsGuard)}
    }
    const mod = await import("node:module")
    if (typeof mod.stripTypeScriptTypes !== "function") return fallback
    if (!ensureSafeDir(dir)) return fallback
    const guardSrc = readFileSync(tsGuardPath, "utf8")
    const lookupsSrc = readFileSync(tsLookupsPath, "utf8")
    if (statSig(statSync(tsLookupsPath, {bigint: true})) !== s1 || statSig(statSync(tsGuardPath, {bigint: true})) !== s2) {
      return fallback
    }
    const origWarn = process.emitWarning
    process.emitWarning = (warning, ...rest) => {
      if (String(warning).includes("stripTypeScriptTypes")) return
      return origWarn.call(process, warning, ...rest)
    }
    let strippedGuard, strippedLookups
    try {
      strippedGuard = mod.stripTypeScriptTypes(guardSrc, {mode: "strip"})
      strippedLookups = mod.stripTypeScriptTypes(lookupsSrc, {mode: "strip"})
        .replace(/(from\s+["']\.\/shell-guard)\.ts(["'])/g, "$1.mjs$2")
    } finally {
      process.emitWarning = origWarn
    }
    writeAtomic(mjsGuard, strippedGuard)
    writeAtomic(mjsLookups, strippedLookups)
    return {lookupsUrl: await toFileUrl(mjsLookups), guardUrl: await toFileUrl(mjsGuard)}
  } catch {
    // Unwritable cache or unsupported Node version: fall back to direct TS import.
    return fallback
  }
}

const hook = async () => {
  const rawInput = readFileSync(0, "utf8")
  if (!rawInput.includes("\\") && !MAYBE_LOOKUP.test(rawInput)) return
  const {tool_name, tool_input, cwd} = JSON.parse(rawInput)
  const command = tool_input?.command
  if (tool_name !== "Bash" || typeof command !== "string" || !MAYBE_LOOKUP.test(command)) return
  const root = process.env.CLAUDE_PROJECT_DIR || cwd
  const agent = path.join(root, "bin/agent")
  if (!existsSync(agent)) return
  const cacheRoot = getSafeCacheRoot()
  const {lookupsUrl, guardUrl} = await resolveCachedModules(cacheRoot)
  const {agentRuns, rewriteLookups, suggestLookups} = await import(lookupsUrl)
  const where = {root, cwd: cwd || root}
  const plan = rewriteLookups(command, where)
  if (!plan.rewritten) {
    // An option such as "tail -f" keeps a lookup from being rewritten. Without it, the rewrite still says
    // whether the files are in the checkout.
    const {checkShellCommand, startsMore} = await import(guardUrl)
    const scan = {commands: [], grouped: false, opaque: false}
    checkShellCommand(command, false, undefined, undefined, scan)
    const bare = scan.commands
      .flatMap(({name, words}) => words.filter(word => startsMore(name, [word.text])))
      .sort((a, b) => b.from - a.from)
      .reduce((text, {from, to}) => text.slice(0, from) + text.slice(to), command)
    if (bare === command || !rewriteLookups(bare, where).rewritten) return
  }
  if (!cachedAgentRuns(agent, cacheRoot, agentRuns)) return
  // Where bin/agent cannot take the arguments as written, such as "tail -f", only the suggestion runs.
  // A suggestion may use git grep, so there is none without Git.
  const send = existsSync(path.join(root, ".git")) && suggestLookups(command, where) || plan.rewritten && plan.command
  if (!send) return
  process.stderr.write(`Lookups here go through bin/agent. Send this instead:\n${send}\n`)
  process.exitCode = 2
}

const isObject = value => value !== null && typeof value === "object" && !Array.isArray(value)

const merge = file => {
  const st = lstatSync(file)
  if (st.isSymbolicLink()) throw new Error("refusing symlinked settings file")
  const text = readFileSync(file, "utf8")
  const settings = JSON.parse(text)
  if (!isObject(settings)) return
  const hooks = settings.hooks === undefined ? (settings.hooks = {}) : settings.hooks
  if (!isObject(hooks) || hooks.PreToolUse !== undefined && !Array.isArray(hooks.PreToolUse)) return
  // An entry that names this file is the owner's, whatever its command does.
  if (Array.isArray(hooks.PreToolUse) && JSON.stringify(hooks.PreToolUse).includes("claude-lookups")) return
  hooks.PreToolUse ??= []
  hooks.PreToolUse.push({matcher: "Bash", hooks: [{type: "command", command: HOOK, timeout: 10}]})
  const indent = /^([ \t]+)"/m.exec(text)?.[1] ?? 2
  writeAtomic(file, `${JSON.stringify(settings, null, indent)}\n`, st.mode & 0o777)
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
