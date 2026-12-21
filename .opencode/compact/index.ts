import { execFile, execFileSync } from "node:child_process"
import { createHash } from "node:crypto"
import { existsSync, lstatSync, readdirSync, readFileSync } from "node:fs"
import { appendFile, mkdir } from "node:fs/promises"
import path from "node:path"
import { Plugin } from "@opencode/plugin"
import { readGitHeadQuick } from "./harness-head.ts"
import {
  MAX_SESSION_ENTRIES,
  buildStepMetric,
  contextOf,
  detectFailureStreak,
  detectStuck,
  extractReadKey,
  extractToolOutput,
  isExecTool,
  isMutatingTool,
  isToolFailure,
  maskMessages,
  setBounded,
  shouldCompact,
  thresholdForModel,
  type ChatMessage,
  type ToolSignature,
} from "./logic.ts"
import {
  createSessionRouterRegistry,
  inferProviderFromError,
  isQuotaOrRateLimitError,
  markDegraded,
  requestedSubagentBand,
  routeSubagentInput,
} from "./router.ts"
import { checkInspection, wrappedCargo } from "./shell-guard.ts"
import { Archive, callID, captureKind } from "./receipts.ts"

const safeId = (id: string): string => id.replace(/[^a-zA-Z0-9._-]/g, "_")

// Older plugin hosts also emit these session events.
const legacyFailure = (type: string): boolean => type === "session.error" || type === "session.retry"

const safeArgsKey = (raw: unknown): string => {
  try {
    return (JSON.stringify(raw ?? "") ?? "").slice(0, 240)
  } catch {
    return String(raw ?? "").slice(0, 240)
  }
}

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

  let names: Set<string>
  try {
    names = new Set<string>([
      ...readdirSync(harnessCompactDir),
      ...readdirSync(localDir),
    ])
  } catch {
    return { status: "check-error", drifted: [] }
  }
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
    const directory = ctx.location?.directory ?? process.cwd()
    const root = gitOutput(directory, ["rev-parse", "--show-toplevel"]) ?? directory
    const commonRoot = resolveCommonRoot(root)
    const harnessDir = path.join(root, ".agent-harness")
    const syncScript = path.join(harnessDir, "bin", "sync-harness")

    // Skip background update discovery for pinned submodules.
    if (
      process.env.AGENT_HARNESS_NO_SYNC !== "1" &&
      existsSync(syncScript) &&
      !isGitSubmodule(harnessDir)
    ) {
      await new Promise<void>((resolve) => {
        try {
          execFile(
            syncScript,
            [],
            { cwd: root, timeout: 5000, windowsHide: true },
            () => resolve(), // Fail-open: ignore sync errors so offline sessions never break.
          )
        } catch {
          resolve()
        }
      })
    }

    const recordsDir = path.join(commonRoot, "target", "agent-records")
    const metricsDir = path.join(commonRoot, "target", "agent-metrics")
    const metricsFile = path.join(metricsDir, "steps.jsonl")
    const routesFile = path.join(metricsDir, "routes.jsonl")

    const pluginOpts = (ctx as { options?: { provider?: string; fallbackOrder?: string[] | string } }).options
    const routers = createSessionRouterRegistry({
      provider: process.env.HARNESS_PROVIDER ?? pluginOpts?.provider ?? null,
      fallbackOrder: process.env.HARNESS_FALLBACK_ORDER ?? pluginOpts?.fallbackOrder ?? null,
    })

    const resolvedHarnessDir = resolveHarnessDir(root, commonRoot)
    const harnessSha = resolvedHarnessDir ? gitOutput(resolvedHarnessDir, ["rev-parse", "--short", "HEAD"]) : null
    const currentBranch = gitOutput(root, ["rev-parse", "--abbrev-ref", "HEAD"])
    const allowlistLabel =
      routers.shared.fallbackOrder.length > 0 ? routers.shared.fallbackOrder.join(",") : "default(none)"
    const drift = checkCompactDrift(root, resolvedHarnessDir)
    const banner = `[agent-compact] harness=${harnessSha ?? "none"} allowlist=[${allowlistLabel}] compact=${drift.status}`
    if (drift.drifted.length > 0) {
      console.warn(banner)
    } else {
      console.log(banner)
    }

    const pending = new Set<string>()
    const history = new Map<string, ToolSignature[]>()
    const recentReads = new Map<string, Set<string>>()
    const repeatedRead = new Map<string, string | null>()
    const lastSavedChars = new Map<string, number>()
    const lastStuck = new Map<string, boolean>()
    const sessionHarnessSha = new Map<string, string>()
    const staleNotified = new Map<string, string>()
    const REMOTE_HEAD_TTL_MS = 60_000
    let remoteHarnessSha: string | null = null
    let remoteCheckedAt = 0
    let remoteCheckInFlight = false

    const refreshRemoteHarnessSha = (): void => {
      if (
        !resolvedHarnessDir ||
        !existsSync(path.join(resolvedHarnessDir, ".git")) ||
        process.env.AGENT_HARNESS_NO_SYNC === "1" ||
        remoteCheckInFlight ||
        Date.now() - remoteCheckedAt < REMOTE_HEAD_TTL_MS
      ) {
        return
      }
      remoteCheckInFlight = true
      remoteCheckedAt = Date.now()
      try {
        const child = execFile(
          "git",
          ["-C", resolvedHarnessDir, "ls-remote", "origin", "refs/heads/main"],
          {
            timeout: 3000,
            windowsHide: true,
            env: { ...process.env, GIT_TERMINAL_PROMPT: "0" },
          },
          (err, stdout) => {
            if (err || !stdout) {
              remoteCheckInFlight = false
              return
            }
            const sha = (stdout.trim().split(/\s+/)[0] ?? "").toLowerCase()
            if (!/^[0-9a-f]{40}$/.test(sha)) {
              remoteCheckInFlight = false
              return
            }
            const localHead = readGitHeadQuick(resolvedHarnessDir)?.toLowerCase()
            if (localHead && (localHead.startsWith(sha) || sha.startsWith(localHead))) {
              remoteHarnessSha = sha
              remoteCheckInFlight = false
              return
            }
            // Only flag stale if remote SHA is not already an ancestor of local HEAD
            // (exit 0 => local is ahead / contains origin/main; exit 1 or missing object => stale).
            try {
              const anc = execFile(
                "git",
                ["-C", resolvedHarnessDir, "merge-base", "--is-ancestor", sha, "HEAD"],
                { timeout: 2000, windowsHide: true },
                (ancErr) => {
                  remoteCheckInFlight = false
                  remoteHarnessSha = ancErr ? sha : null
                },
              )
              anc.unref()
            } catch {
              remoteCheckInFlight = false
              remoteHarnessSha = sha
            }
          },
        )
        child.unref()
      } catch {
        remoteCheckInFlight = false
      }
    }
    refreshRemoteHarnessSha()

    const maybeBindDetectedProfile = (sessionID: string, rawModel: unknown, source: string): void => {
      const detected = routers.bindSessionModel(sessionID, rawModel)
      if (detected) {
        console.log(
          `[agent-compact] session=${sessionID} detected active provider=${detected} (from ${source}); allowlist=[${detected}]`,
        )
      }
    }

    const activeRoles = new Map<string,string>()
    const surfaces = new Map<string,{role:string; provider:string; beforeBytes:number; schemaBytes:number; systemBytes:number}>()
    const resume = new Set<string>()
    // Only offer tools present in this request after role filtering. Never cache a schema.
    const available = new Map<string,string[]>()
    const selected = new Map<string,string>()
    const optional = /^opencode_(models|list_mcp_events|list_mcp_resources|read_mcp_resource)$/
    await ctx.session.hook("compaction", event => {
      // Summary generation needs no tool definitions.
      event.tools = {}
      if (resume.size >= MAX_SESSION_ENTRIES) resume.clear()
      resume.add(event.sessionID)
    })
    const archive = new Archive()
    // 0. Token-aware shell guard + Band 1/2/3 subagent routing before tool execution.
    await ctx.tool.hook("execute.before", (event: any) => {
      const sessionID = String(event.sessionID ?? "unknown")
      const tool = String(event.tool ?? "")
      const input = (event.input ?? event.args) as Record<string, unknown> | undefined
      if (event.model !== undefined) {
        maybeBindDetectedProfile(sessionID, event.model, "execute.before")
      }

      const discovery = typeof input?.command === "string" && tool==="shell"
        ? /^bin\/agent tools (search|load|regex) ([\w.^$-]+)$/.exec(input.command) : null
      if (discovery && input) {
        const role = event.agent ?? activeRoles.get(sessionID)
        const key = `${sessionID}:${role}`
        const names = available.get(key)
        if (!names || !role || !ctx.permission?.assert) throw new Error("Tool discovery unsupported")
        const [,action,name] = discovery
        if (action!=="load") {
          input.command = `AGENT_AVAILABLE=${names.join(",")} bin/agent tools ${action} '${name}'`
          return
        }
        if (!names.includes(name)) throw new Error("Tool unavailable or denied")
        return ctx.permission.assert({sessionID,agent:role,action:name,resources:["*"],save:[]}).then((decision: unknown)=>{
          if (decision === false || decision === "deny") throw new Error("Tool denied")
          setBounded(selected,key,name,MAX_SESSION_ENTRIES)
          input.command = `AGENT_AVAILABLE=${name} bin/agent tools load ${name}`
        })
      }
      const verdict = checkInspection(tool, input)
      if (verdict.blocked) {
        const wrapped = verdict.command === "agent run" && typeof input?.command === "string"
          ? wrappedCargo(input.command) : undefined
        const role = event.agent ?? activeRoles.get(sessionID)
        if (!wrapped || !input || role !== "runner" || !ctx.permission?.assert) throw new Error(verdict.reason)
        const command = input.command
        const permission = ctx.permission.assert({sessionID, agent: role, action: "shell", resources: [wrapped], save: []})
        return Promise.resolve(permission).then((decision: unknown) => {
          if (decision === false || decision === "deny") throw new Error("command denied")
          input.command = "AGENT_ROLE=runner " + command
        })
      }

      if ((tool === "subagent" || tool === "task") && input) {
        const sessionRouter = routers.forSession(sessionID)
        const requestedBand = requestedSubagentBand(input)
        const requestedVariant = typeof input.variant === "string" ? input.variant : null
        const requestedModel = typeof input.model === "string" ? input.model : null
        const routed = routeSubagentInput(sessionRouter, input)
        if (routed.role || routed.blocked || routed.preserved || routed.pinnedSession) {
          void appendJsonl(routesFile, {
            ts: new Date().toISOString(),
            branch: currentBranch,
            role: routed.role ?? (input.agent ?? input.subagent ?? input.subagent_type ?? null),
            band: routed.band ?? null,
            model: routed.model ?? requestedModel,
            overriddenFrom: routed.overriddenFrom ?? null,
            profile: routed.profile ?? sessionRouter.activeProfile,
            requestedBand,
            requestedVariant,
            preserved: Boolean(routed.preserved),
            pinnedSession: Boolean(routed.pinnedSession),
            blocked: Boolean(routed.blocked),
          }).catch(() => {
            // Fail-open: never break subagent dispatch on telemetry errors.
          })
        }
        if (routed.blocked) {
          throw new Error(
            routed.reason ??
              `BLOCKED: no healthy approved provider in allowlist [${sessionRouter.fallbackOrder.join(", ")}]`,
          )
        }
        if (routed.overriddenFrom) {
          console.warn(
            `[agent-compact] overrode subagent ${routed.role} (band=${routed.band}): ${routed.overriddenFrom} -> ${routed.model} (profile=${routed.profile})`,
          )
        } else if (routed.mutated) {
          console.log(
            `[agent-compact] routed subagent ${routed.role} (band=${routed.band}) -> ${routed.model} (profile=${routed.profile})`,
          )
        }
      }
    })

    // 1. Archive the host-visible text (the host may already have clipped it),
    //    detect quota/rate-limit errors for failover, track repeated reads, and record tool signatures.
    await ctx.tool.hook("execute.after", async (event) => {
      const sessionID = String(event.sessionID ?? "unknown")
      const tool = String(event.tool ?? "tool")
      const raw = event.input ?? ("args" in event ? event.args : undefined)
      const input = raw && typeof raw === "object" ? raw as Record<string, unknown> : undefined
      const argsKey = safeArgsKey(input)
      const output = extractToolOutput(event)
      const failed = isToolFailure(event, output, isExecTool(tool))

      const isSubagentTool = tool === "subagent" || tool === "task"
      if (isSubagentTool && failed && isQuotaOrRateLimitError(output)) {
        const sessionRouter = routers.forSession(sessionID)
        const modelHint = input?.model ?? null
        const failedProvider = inferProviderFromError(output, sessionRouter.activeProfile, modelHint)
        const nextProfile = markDegraded(sessionRouter, failedProvider)
        console.warn(
          `[agent-compact] session=${sessionID} quota/rate-limit detected for ${failedProvider}; active profile -> ${nextProfile ?? "none"}`,
        )
      }

      if (isMutatingTool(tool)) {
        recentReads.delete(sessionID)
        repeatedRead.delete(sessionID)
      } else if (!failed) {
        const readKey = extractReadKey(tool, input)
        if (readKey) {
          const seen = recentReads.get(sessionID) ?? new Set<string>()
          const fingerprint = readKey + ":" + createHash("sha256").update(output).digest("hex")
          if (seen.has(fingerprint)) {
            setBounded(repeatedRead, sessionID, readKey, MAX_SESSION_ENTRIES)
          } else {
            seen.add(fingerprint)
            if (seen.size > 60) {
              const first = seen.values().next()
              if (!first.done) seen.delete(first.value)
            }
            setBounded(recentReads, sessionID, seen, MAX_SESSION_ENTRIES)
            repeatedRead.delete(sessionID)
          }
        }
      }

      const list = history.get(sessionID) ?? []
      list.push({ tool, argsKey, failed })
      if (list.length > 12) list.shift()
      setBounded(history, sessionID, list, MAX_SESSION_ENTRIES)

      try {
        await archive.append(path.join(recordsDir, `${safeId(sessionID)}.jsonl`), {
          callID: callID(event),
          capture: captureKind(event,output),
          ts: new Date().toISOString(),
          worktree: root,
          sessionID,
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
    //    and inject stop-loss nudges for stuck loops, failure streaks, or repeated unchanged reads.
    await ctx.session.hook("context", (event: any) => {
      const sessionID = String(event.sessionID ?? "unknown")
      if (typeof event.agent === "string") setBounded(activeRoles,sessionID,event.agent,MAX_SESSION_ENTRIES)
      if (event.tools && typeof event.tools === "object" && !Array.isArray(event.tools)) {
        const measure = process.env.AGENT_MEASURE_SCHEMAS === "1"
        const bytes = (value:unknown) => Buffer.byteLength(JSON.stringify(value ?? {}))
        const beforeBytes = measure ? bytes(event.tools) : 0
        if (!Object.isFrozen(event.tools)) {
          for (const name of Object.keys(event.tools)) {
            if (name==="grep" || name==="glob" ||
                (["worker","worker-big","runner","reviewer","scout"].includes(event.agent)
                && /^(automation_|generate_|opencode_session_|opencode_worktree_|classify$)/.test(name)))
              Reflect.deleteProperty(event.tools,name)
          }
          const key = `${sessionID}:${event.agent}`
          const choices = Object.keys(event.tools).filter(name=>optional.test(name))
          if (choices.length && event.tools.shell && typeof ctx.permission?.assert==="function" && Array.isArray(event.system)) {
            setBounded(available,key,choices,MAX_SESSION_ENTRIES)
            for (const name of choices) if (selected.get(key)!==name) Reflect.deleteProperty(event.tools,name)
            event.system.push({type:"text",text:"Optional host tools: bin/agent tools search WORD, then bin/agent tools load NAME."})
          } else available.delete(key)
        }
        if (measure) setBounded(surfaces,sessionID,{
          role: event.agent, provider: event.model?.providerID, beforeBytes,
          schemaBytes: bytes(event.tools), systemBytes: bytes(event.system),
        },MAX_SESSION_ENTRIES)
      }
      if (Array.isArray(event.system) && resume.delete(sessionID) && event.agent !== "scout") {
        let text = "After compaction check bin/agent log resume against HEAD before reusing verification."
        if (resolvedHarnessDir) {
          try {
            const packet = execFileSync(path.join(resolvedHarnessDir,"bin/agent"),["log","resume","--budget","1200"],
              {cwd:root,timeout:2500,encoding:"utf8",stdio:["ignore","pipe","pipe"]})
            // Do not promote user-controlled claims or log contents into system instructions.
            const head = /^candidate ([a-f0-9]{40,64})\n/.exec(packet)?.[1]
            const receipt = /^candidate [a-f0-9]{40,64}\nblockers: none recorded\nverified: [^\n]+\nlog: ([a-f0-9]{32}) /.exec(packet)?.[1]
            if (head) text += ` Ledger HEAD=${head}; `+
              (receipt ? `receipt=${receipt}` : "verification unavailable")
          } catch { text += " Ledger unavailable." }
        }
        event.system.push({type:"text",text})
      }
      if (event.model !== undefined) {
        maybeBindDetectedProfile(sessionID, event.model, "context")
      }
      if (Array.isArray(event.messages) && sessionID !== "unknown") {
        const stats = maskMessages(
          event.messages as ChatMessage[],
          (part,text) => archive.resolve(sessionID,part,text),
        )
        setBounded(lastSavedChars, sessionID, stats.savedChars, MAX_SESSION_ENTRIES)
      }
      const recent = history.get(sessionID) ?? []
      const stuck = detectStuck(recent)
      const streak = stuck ? null : detectFailureStreak(recent)
      setBounded(lastStuck, sessionID, stuck !== null || streak !== null, MAX_SESSION_ENTRIES)
      if (Array.isArray(event.system)) {
        if (stuck) {
          event.system.push({
            type: "text",
            text: `[loop-guard] Repeated failing call (${stuck.tool}) detected 3x. Stop retrying the same command; inspect root cause or report BLOCKED.`,
          })
        } else if (streak) {
          event.system.push({
            type: "text",
            text: `[loop-guard] 5 consecutive tool failures detected. Pause retrying; inspect root cause or report BLOCKED.`,
          })
        }
        const dupRead = repeatedRead.get(sessionID)
        if (dupRead) {
          repeatedRead.delete(sessionID)
          event.system.push({
            type: "text",
            text: `[read-guard] Unchanged range (${dupRead}) already read this session. Reuse earlier context or read only needed lines.`,
          })
        }
        if (resolvedHarnessDir) {
          refreshRemoteHarnessSha()
          const currentSha = readGitHeadQuick(resolvedHarnessDir)
          if (currentSha) {
            const normCurrent = currentSha.toLowerCase()
            if (
              remoteHarnessSha &&
              !normCurrent.startsWith(remoteHarnessSha) &&
              !remoteHarnessSha.startsWith(normCurrent) &&
              staleNotified.get(sessionID) !== remoteHarnessSha
            ) {
              setBounded(staleNotified, sessionID, remoteHarnessSha, MAX_SESSION_ENTRIES)
              event.system.push({
                type: "text",
                text: `[harness-stale] local=${currentSha.slice(0, 7)} origin=${remoteHarnessSha.slice(0, 7)}: use current installer --update (README)`,
              })
            }
            const prevSha = sessionHarnessSha.get(sessionID)
            if (!prevSha) {
              setBounded(sessionHarnessSha, sessionID, currentSha, MAX_SESSION_ENTRIES)
            } else if (prevSha !== currentSha) {
              setBounded(sessionHarnessSha, sessionID, currentSha, MAX_SESSION_ENTRIES)
              const changedRaw = gitOutput(resolvedHarnessDir, [
                "diff",
                "--name-only",
                prevSha,
                currentSha,
                "--",
                "docs/agents/",
              ])
              if (changedRaw) {
                const allFiles = changedRaw.split("\n").map((s) => s.trim()).filter(Boolean)
                const shown = allFiles.slice(0, 8).map((f) => `.agent-harness/${f}`)
                const extra = allFiles.length > 8 ? ` (+${allFiles.length - 8} more)` : ""
                event.system.push({
                  type: "text",
                  text: `[harness-updated] ${prevSha.slice(0, 7)}->${currentSha.slice(0, 7)}: re-read ${shown.join(", ")}${extra}.`,
                })
              }
            }
          }
        }
      }
    })

    // 3. Log per-step telemetry, enforce model-aware compaction ceilings (90k Haiku / 200k default),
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

          if (legacyFailure(event.type)) {
            const errMsg = extractToolOutput({ status: "error", error: data.error ?? data.message ?? data })
            if (isQuotaOrRateLimitError(errMsg)) {
              const sessionRouter = routers.forSession(sessionID)
              const failedProvider = inferProviderFromError(errMsg, sessionRouter.activeProfile, data.model ?? null)
              const nextProfile = markDegraded(sessionRouter, failedProvider)
              console.warn(
                `[agent-compact] session=${sessionID} ${event.type} quota/spend-limit for ${failedProvider}; active profile -> ${nextProfile ?? "none"}`,
              )
            }
            continue
          }

          if (event.type === "session.compaction.ended") {
            if (resume.size >= MAX_SESSION_ENTRIES) resume.clear()
            resume.add(sessionID)
            pending.delete(sessionID)
            recentReads.delete(sessionID)
            repeatedRead.delete(sessionID)
            continue
          }
          if (!data.tokens) continue
          if (data.model !== undefined) {
            maybeBindDetectedProfile(sessionID, data.model, "session.step.ended")
          }
          const modelName = extractModelName(data.model)
          const compactLimit = thresholdForModel(modelName)
          const compactNow = shouldCompact(data.tokens, pending, sessionID, compactLimit)
          const metric = buildStepMetric(
            sessionID,
            data.tokens,
            lastSavedChars.get(sessionID) ?? 0,
            compactNow,
            lastStuck.get(sessionID) ?? false,
            undefined,
            { model: modelName, branch: currentBranch },
          )
          try {
            await appendJsonl(metricsFile, {...metric, worktree:root, surface:surfaces.get(sessionID)})
          } catch (error) {
            console.error(`[agent-compact] metric write failed for ${sessionID}`, error)
          }
          if (!compactNow) continue
          pending.add(sessionID)
          console.log(
            `[agent-compact] ${sessionID} context ${contextOf(data.tokens)} >= ${compactLimit} (${modelName ?? "default"}), compacting`,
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
