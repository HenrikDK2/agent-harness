#!/usr/bin/env node
// Local Claude Code sessions compact earlier than cloud ones. The committed settings hold the cloud
// size, so this puts the local size in .claude/settings.local.json, which cloud sessions never read.
// A size that is there already is the owner's choice.
import { execFileSync } from "node:child_process"
import { appendFileSync, existsSync, lstatSync, mkdirSync, readFileSync, renameSync, statSync, unlinkSync, writeFileSync } from "node:fs"
import path from "node:path"

const LOCAL = { autoCompactWindow: 300000, modelSettings: { "claude-haiku-5-5": { autoCompactWindow: 90000 } } }
const FILE = ".claude/settings.local.json"
const isObject = (value) => typeof value === "object" && value !== null && !Array.isArray(value)
const git = (cwd, ...args) => execFileSync("git", ["-C", cwd, ...args], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }).trim()

try {
  // Worktrees share the file of the main checkout. Resolve relative --git-common-dir for Git <2.31 portability.
  const target = process.argv[2] || process.cwd()
  const common = path.resolve(target, git(target, "rev-parse", "--git-common-dir"))
  const root = path.basename(common) === ".git" ? path.dirname(common) : target
  const file = path.join(root, FILE)
  const linked = [path.dirname(file), file].some((at) => lstatSync(at, { throwIfNoEntry: false })?.isSymbolicLink())
  const settings = existsSync(file) ? JSON.parse(readFileSync(file, "utf8")) : {}

  if (!linked && isObject(settings) && !("autoCompactWindow" in settings)) {
    const models = isObject(settings.modelSettings) ? settings.modelSettings : {}
    const merged = { ...settings, ...LOCAL, modelSettings: { ...models } }
    for (const [model, own] of Object.entries(LOCAL.modelSettings)) {
      const existing = isObject(models[model]) ? models[model] : {}
      merged.modelSettings[model] = { ...own, ...existing }
    }

    try {
      git(root, "check-ignore", "-q", FILE)
    } catch {
      const infoDir = path.join(common, "info")
      const exclude = path.join(infoDir, "exclude")
      if (![infoDir, exclude].some((at) => lstatSync(at, { throwIfNoEntry: false })?.isSymbolicLink())) {
        mkdirSync(infoDir, { recursive: true })
        const prior = existsSync(exclude) ? readFileSync(exclude, "utf8") : ""
        if (!prior.split(/\r?\n/).includes(FILE)) appendFileSync(exclude, `\n${FILE}\n`)
      }
    }
    mkdirSync(path.dirname(file), { recursive: true })
    const mode = existsSync(file) ? statSync(file).mode : 0o600
    const content = `${JSON.stringify(merged, null, 2)}\n`
    for (let i = 0; ; i++) {
      const draft = `${file}.${process.pid}.${Math.random().toString(36).slice(2, 10)}.tmp`
      try {
        writeFileSync(draft, content, { mode, flag: "wx" })
      } catch (error) {
        if (error?.code === "EEXIST" && i < 8) continue
        throw error
      }
      try {
        renameSync(draft, file)
        break
      } catch (error) {
        try { unlinkSync(draft) } catch { /* best-effort cleanup */ }
        throw error
      }
    }
  }
} catch {
  // No git, or a file that is not plain JSON: leave everything as it is.
}
