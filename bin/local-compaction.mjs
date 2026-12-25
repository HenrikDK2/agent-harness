#!/usr/bin/env node
// Local Claude Code sessions compact earlier than cloud ones. The committed settings hold the cloud
// size, so this puts the local size in .claude/settings.local.json, which cloud sessions never read.
// A size that is there already is the owner's choice.
import { execFileSync } from "node:child_process"
import { appendFileSync, existsSync, lstatSync, mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs"
import path from "node:path"

const LOCAL = { autoCompactWindow: 300000, modelSettings: { "claude-haiku-5-5": { autoCompactWindow: 100000 } } }
const FILE = ".claude/settings.local.json"
const isObject = (value) => typeof value === "object" && value !== null && !Array.isArray(value)
const git = (cwd, ...args) => execFileSync("git", ["-C", cwd, ...args], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }).trim()

try {
  // Worktrees share the file of the main checkout.
  const common = git(process.argv[2], "rev-parse", "--path-format=absolute", "--git-common-dir")
  const root = path.basename(common) === ".git" ? path.dirname(common) : process.argv[2]
  const file = path.join(root, FILE)
  const linked = [path.dirname(file), file].some((at) => lstatSync(at, { throwIfNoEntry: false })?.isSymbolicLink())
  const settings = existsSync(file) ? JSON.parse(readFileSync(file, "utf8")) : {}

  if (!linked && isObject(settings) && !("autoCompactWindow" in settings)) {
    const models = isObject(settings.modelSettings) ? settings.modelSettings : {}
    const merged = { ...settings, ...LOCAL, modelSettings: { ...models } }
    for (const [model, own] of Object.entries(LOCAL.modelSettings)) merged.modelSettings[model] = { ...own, ...models[model] }

    try {
      git(root, "check-ignore", "-q", FILE)
    } catch {
      mkdirSync(path.join(common, "info"), { recursive: true })
      appendFileSync(path.join(common, "info/exclude"), `\n${FILE}\n`)
    }
    mkdirSync(path.dirname(file), { recursive: true })
    const draft = `${file}.${process.pid}`
    writeFileSync(draft, `${JSON.stringify(merged, null, 2)}\n`)
    renameSync(draft, file)
  }
} catch {
  // No git, or a file that is not plain JSON: leave everything as it is.
}
