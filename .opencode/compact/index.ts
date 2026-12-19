import { execFile, execFileSync } from "node:child_process"
import { existsSync, lstatSync, readdirSync, readFileSync } from "node:fs"
import { appendFile, mkdir } from "node:fs/promises"
import path from "node:path"
import { Plugin } from "@opencode/plugin"
import {
  MAX_SESSION_ENTRIES,
  THRESHOLD,
  buildStepMetric,
  contextOf,
  detectStuck,
  extractToolOutput,
  isToolFailure,
  maskMessages,
  setBounded,
  shouldCompact,
  type ChatMessage,
  type ToolSignature,
} from "./logic.ts"
import {
  createRouterState,
  inferProviderFromError,
  isQuotaOrRateLimitError,
  markDegraded,
  routeSubagentInput,
} from "./router.ts"
import { checkShellCommand } from "./shell-guard.ts"

const safeId = (id: string): string => id.replace(/[^a-zA-Z0-9._-]/g, "_")

const appendJsonl = async (filePath: string, row: unknown): Promise<void> => {
  await mkdir(path.dirname(filePath), { recursive: true })
  await appendFile(filePath, `${JSON.stringify(row)}\n`, "utf8")
}

// Resolves the shared repo root (works in both main checkouts and linked git worktrees).
const resolveCommonRoot = (root: string): string => {
  try {
    const raw = execFileSync("git", ["-C", root, "rev-parse", "--git-common-dir"], {
      encoding: "utf8",
      timeout: 2000,
      stdio: ["ignore", "pipe", "ignore"],
    }).trim()
    if (raw) {
      const commonGitDir = path.resolve(root, raw)
      return path.dirname(commonGitDir)
    }
  } catch {
    // Not a git checkout; fall back to root.
  }
  return root
}

const isGitSubmodule = (dir: string): boolean => {
  try {
    return lstatSync(path.join(dir, ".git")).isFile()
  } catch {
    return false
  }
}

const resolveHarnessDir = (root: string, commonRoot: string): string | null => {
  for (const base of [root, commonRoot]) {
    const candidate = path.join(base, ".agent-harness")
    if (
      existsSync(path.join(candidate, ".opencode", "compact")) ||
      existsSync(path.join(candidate, ".git"))
    ) {
      return candidate
    }
  }
  return null
}

const gitOutput = (dir: string, args: string[]): string | null => {
  try {
    const out = execFileSync("git", ["-C", dir, ...args], {
      encoding: "utf8",
      timeout: 2000,
      stdio: ["ignore", "pipe", "ignore"],
    }).trim()
    return out.length > 0 ? out : null
  } catch {
    return null
  }
}

const checkCompactDrift = (
  root: string,
  harnessDir: string | null,
): { status: string; drifted: string[] } => {
  if (!harnessDir) return { status: "harness-missing", drifted: [] }
  const localDir = path.join(root, ".opencode", "compact")
  const harnessCompactDir = path.join(harnessDir, ".opencode", "compact")
  if (!existsSync(harnessCompactDir)) return { status: "harness-compact-missing", drifted: [] }
  if (!existsSync(localDir)) return { status: "local-compact-missing", drifted: [] }

  const names = new Set<string>([
    ...readdirSync(harnessCompactDir),
    ...readdirSync(localDir),
  ])
  const drifted: string[] = []
  for (const name of [...names].sort()) {
    const a = path.join(harnessCompactDir, name)
    const b = path.join(localDir, name)
    if (!existsSync(a) || !existsSync(b)) {
      drifted.push(name)
      continue
    }
    try {
      const sa = lstatSync(a)
      const sb = lstatSync(b)
      if (!sa.isFile() || !sb.isFile()) continue
      if (!readFileSync(a).equals(readFileSync(b))) drifted.push(name)
    } catch {
      drifted.push(name)
    }
  }
  return drifted.length === 0
    ? { status: "in-sync", drifted: [] }
    : { status: `DRIFT(${drifted.join(",")})`, drifted }
}

const extractModelName = (raw: unknown): string | null => {
  if (typeof raw === "string" && raw.trim().length > 0) return raw.trim()
  if (raw && typeof raw === "object") {
    const obj = raw as Record<string, unknown>
    const provider =
      typeof obj.providerID === "string"
        ? obj.providerID
        : typeof obj.provider === "string"
          ? obj.provider
          : null
    const id =
      typeof obj.modelID === "string"
        ? obj.modelID
        : typeof obj.id === "string"
          ? obj.id
          : null
    if (provider && id) return `${provider}/${id}`
    if (id) return id
  }
  return null
}

// Quantized observation masking + searchable session records + loop guard +
// token-aware shell guard + Band 1/2/3 provider routing & failover +
// JSONL token telemetry + 200k safety-ceiling compaction.
export default Plugin.define({
  id: "agent-compact",
  async setup(ctx) {
    const root = ctx.location?.directory ?? process.cwd()
    const commonRoot = resolveCommonRoot(root)
    const harnessDir = path.join(root, ".agent-harness")
    const syncScript = path.join(harnessDir, "bin", "sync-harness")

    // Skip auto-pull when .agent-harness is a git submodule (.git is a file)
    // so the superproject working tree is never dirtied unexpectedly.
    if (
      process.env.AGENT_HARNESS_NO_SYNC !== "1" &&
      existsSync(syncScript) &&
      !isGitSubmodule(harnessDir)
    ) {
      try {
        const child = execFile(
          syncScript,
          [],
          { cwd: root, timeout: 5000, windowsHide: true },
          () => {
            // Fail-open: ignore sync errors so offline sessions never break.
          },
        )
        child.unref()
      } catch {
        // Fail-open: ignore spawn errors.
      }
    }

    const recordsDir = path.join(commonRoot, "target", "agent-records")
    const metricsFile = path.join(commonRoot, "target", "agent-metrics", "steps.jsonl")

    const pluginOpts = (ctx as { options?: { provider?: string; fallbackOrder?: string[] | string } }).options
    const router = createRouterState({
      provider: process.env.HARNESS_PROVIDER ?? pluginOpts?.provider ?? null,
      fallbackOrder: process.env.HARNESS_FALLBACK_ORDER ?? pluginOpts?.fallbackOrder ?? null,
    })

    const resolvedHarnessDir = resolveHarnessDir(root, commonRoot)
    const harnessSha = resolvedHarnessDir ? gitOutput(resolvedHarnessDir, ["rev-parse", "--short", "HEAD"]) : null
    const currentBranch = gitOutput(root, ["rev-parse", "--abbrev-ref", "HEAD"])
    const allowlistLabel =
      router.fallbackOrder.length > 0 ? router.fallbackOrder.join(",") : "default(none)"
    const drift = checkCompactDrift(root, resolvedHarnessDir)
    const banner = `[agent-compact] harness=${harnessSha ?? "none"} allowlist=[${allowlistLabel}] compact=${drift.status}`
    if (drift.drifted.length > 0) {
      console.warn(banner)
    } else {
      console.log(banner)
    }

    const pending = new Set<string>()
    const history = new Map<string, ToolSignature[]>()
    const lastSavedChars = new Map<string, number>()
    const lastStuck = new Map<string, boolean>()

    // 0. Token-aware shell guard + Band 1/2/3 subagent routing before tool execution.
    await ctx.tool.hook("execute.before", (event: any) => {
      const tool = String(event.tool ?? "")
      const input = (event.input ?? event.args) as Record<string, unknown> | undefined

      if ((tool === "shell" || tool === "bash") && input && typeof input.command === "string") {
        const verdict = checkShellCommand(input.command)
        if (verdict.blocked) {
          throw new Error(verdict.reason)
        }
      }

      if ((tool === "subagent" || tool === "task") && input) {
        const routed = routeSubagentInput(router, input)
        if (routed.blocked) {
          throw new Error(
            routed.reason ??
              `BLOCKED: no healthy approved provider in allowlist [${router.fallbackOrder.join(", ")}]`,
          )
        }
        if (routed.mutated) {
          console.log(
            `[agent-compact] routed subagent ${routed.role} -> ${routed.model} (profile=${routed.profile})`,
          )
        }
      }
    })

    // 1. Archive full tool outputs on disk so masked turns stay 100% recoverable,
    //    detect quota/rate-limit errors for failover, and track recent tool signatures.
    await ctx.tool.hook("execute.after", async (event: any) => {
      const sessionID = String(event.sessionID ?? "unknown")
      const tool = String(event.tool ?? "tool")
      const argsKey = JSON.stringify(event.input ?? event.args ?? "").slice(0, 240)
      const output = extractToolOutput(event)
      const failed = isToolFailure(event, output)

      const isSubagentTool = tool === "subagent" || tool === "task"
      if (isSubagentTool && failed && isQuotaOrRateLimitError(output)) {
        const modelHint = event.input?.model ?? event.args?.model ?? null
        const failedProvider = inferProviderFromError(output, router.activeProfile, modelHint)
        const nextProfile = markDegraded(router, failedProvider)
        console.warn(
          `[agent-compact] quota/rate-limit detected for ${failedProvider}; active profile -> ${nextProfile ?? "none"}`,
        )
      }

      const list = history.get(sessionID) ?? []
      list.push({ tool, argsKey, failed })
      if (list.length > 12) list.shift()
      setBounded(history, sessionID, list, MAX_SESSION_ENTRIES)

      try {
        await appendJsonl(path.join(recordsDir, `${safeId(sessionID)}.jsonl`), {
          ts: new Date().toISOString(),
          tool,
          args: argsKey,
          failed,
          chars: output.length,
          output,
        })
      } catch (error) {
        console.error(`[agent-compact] record write failed for ${sessionID}`, error)
      }
    })

    // 2. Mask old bulky tool outputs on outgoing model requests (cache-quantized)
    //    and inject a stop-loss nudge when a stuck loop is detected.
    await ctx.session.hook("context", (event: any) => {
      const sessionID = String(event.sessionID ?? "unknown")
      if (Array.isArray(event.messages)) {
        const stats = maskMessages(
          event.messages as ChatMessage[],
          safeId(sessionID),
          undefined,
          undefined,
          undefined,
          recordsDir,
        )
        setBounded(lastSavedChars, sessionID, stats.savedChars, MAX_SESSION_ENTRIES)
      }
      const stuck = detectStuck(history.get(sessionID) ?? [])
      setBounded(lastStuck, sessionID, stuck !== null, MAX_SESSION_ENTRIES)
      if (stuck && Array.isArray(event.system)) {
        event.system.push({
          type: "text",
          text: `[loop-guard] Repeated failing call (${stuck.tool}) detected 3x. Stop retrying the same command; inspect root cause or report BLOCKED.`,
        })
      }
    })

    // 3. Log per-step telemetry, enforce the 200k safety compaction ceiling,
    //    and failover on session quota/spend-limit errors.
    const controller = new AbortController()
    void (async () => {
      for await (const event of ctx.event.subscribe({
        types: ["session.step.ended", "session.compaction.ended", "session.error", "session.retry"] as any,
        signal: controller.signal,
      })) {
        try {
          const data = (event as any).data ?? {}
          const sessionID = String(data.sessionID ?? "unknown")

          if (event.type === "session.error" || event.type === "session.retry") {
            const errMsg = extractToolOutput({ status: "error", error: data.error ?? data.message ?? data })
            if (isQuotaOrRateLimitError(errMsg)) {
              const failedProvider = inferProviderFromError(errMsg, router.activeProfile, data.model ?? null)
              const nextProfile = markDegraded(router, failedProvider)
              console.warn(
                `[agent-compact] ${event.type} quota/spend-limit for ${failedProvider}; active profile -> ${nextProfile ?? "none"}`,
              )
            }
            continue
          }

          if (event.type === "session.compaction.ended") {
            pending.delete(sessionID)
            continue
          }
          if (!data.tokens) continue
          const compactNow = shouldCompact(data.tokens, pending, sessionID)
          const metric = buildStepMetric(
            sessionID,
            data.tokens,
            lastSavedChars.get(sessionID) ?? 0,
            compactNow,
            lastStuck.get(sessionID) ?? false,
            undefined,
            { model: extractModelName(data.model), branch: currentBranch },
          )
          try {
            await appendJsonl(metricsFile, metric)
          } catch (error) {
            console.error(`[agent-compact] metric write failed for ${sessionID}`, error)
          }
          if (!compactNow) continue
          pending.add(sessionID)
          console.log(
            `[agent-compact] ${sessionID} context ${contextOf(data.tokens)} >= ${THRESHOLD}, compacting`,
          )
          try {
            await ctx.session.compact({ sessionID })
          } catch (error) {
            pending.delete(sessionID)
            console.error(`[agent-compact] compact failed for ${sessionID}`, error)
          }
        } catch (error) {
          console.error("[agent-compact] event handler error", error)
        }
      }
    })()

    return () => controller.abort()
  },
})
