export type RoleName =
  | "lead"
  | "worker"
  | "worker-big"
  | "worker-top"
  | "reviewer"
  | "reviewer-light"
  | "reviewer-docs"
  | "researcher"
  | "runner"
  | "scout"

export type ProfileName =
  | "claude-agent"
  | "google-ai-plan"
  | "google-hybrid"
  | "google"
  | "anthropic"
  | "openai"

export type ModelSpec = {
  providerID: string
  id: string
  variant?: string
}

export const ROLE_NAMES: readonly RoleName[] = [
  "lead",
  "worker",
  "worker-big",
  "worker-top",
  "reviewer",
  "reviewer-light",
  "reviewer-docs",
  "researcher",
  "runner",
  "scout",
]

export const DEFAULT_FALLBACK_ORDER: readonly ProfileName[] = [
  "claude-agent",
  "google-ai-plan",
  "google-hybrid",
  "google",
  "anthropic",
  "openai",
]

export const DEFAULT_DEGRADED_COOLDOWN_MS = 15 * 60 * 1000

const m = (providerID: string, id: string, variant?: string): ModelSpec =>
  variant ? { providerID, id, variant } : { providerID, id }

export const BAND_PROFILES: Record<ProfileName, Record<RoleName, ModelSpec>> = {
  "claude-agent": {
    lead: m("claude-agent", "opus", "medium"),
    "worker-top": m("claude-agent", "opus", "medium"),
    reviewer: m("claude-agent", "opus", "medium"),
    "worker-big": m("claude-agent", "sonnet", "xhigh"),
    worker: m("claude-agent", "sonnet", "high"),
    researcher: m("claude-agent", "sonnet", "medium"),
    "reviewer-light": m("claude-agent", "sonnet", "medium"),
    runner: m("claude-agent", "haiku", "medium"),
    scout: m("claude-agent", "haiku", "medium"),
    "reviewer-docs": m("claude-agent", "haiku", "medium"),
  },
  "google-ai-plan": {
    lead: m("google-ai-plan", "gemini-4-neon", "medium"),
    "worker-top": m("google-ai-plan", "gemini-4-neon", "high"),
    reviewer: m("google-ai-plan", "gemini-4-neon", "high"),
    "worker-big": m("google-ai-plan", "gemini-4-neon", "xhigh"),
    worker: m("google-ai-plan", "gemini-4-neon", "medium"),
    researcher: m("google-ai-plan", "gemini-4-neon", "medium"),
    "reviewer-light": m("google-ai-plan", "gemini-4-neon", "medium"),
    runner: m("google-ai-plan", "gemini-3.5-flash-lite", "medium"),
    scout: m("google-ai-plan", "gemini-3.5-flash-lite", "low"),
    "reviewer-docs": m("google-ai-plan", "gemini-3.5-flash-lite", "medium"),
  },
  "google-hybrid": {
    lead: m("google-ai-plan", "gemini-4-neon", "medium"),
    "worker-top": m("google-ai-plan", "gemini-4-neon", "high"),
    reviewer: m("google-ai-plan", "gemini-4-neon", "high"),
    "worker-big": m("google", "gemini-helium", "xhigh"),
    worker: m("google", "gemini-helium", "high"),
    researcher: m("google", "gemini-helium", "medium"),
    "reviewer-light": m("google", "gemini-helium", "medium"),
    runner: m("google", "gemini-3.5-flash-lite", "medium"),
    scout: m("google", "gemini-3.5-flash-lite", "low"),
    "reviewer-docs": m("google", "gemini-3.5-flash-lite", "medium"),
  },
  google: {
    lead: m("google", "gemini-helium", "medium"),
    "worker-top": m("google", "gemini-helium", "high"),
    reviewer: m("google", "gemini-helium", "high"),
    "worker-big": m("google", "gemini-helium", "xhigh"),
    worker: m("google", "gemini-helium", "high"),
    researcher: m("google", "gemini-3.8-flash", "medium"),
    "reviewer-light": m("google", "gemini-3.8-flash", "medium"),
    runner: m("google", "gemini-3.5-flash-lite", "medium"),
    scout: m("google", "gemini-3.5-flash-lite", "low"),
    "reviewer-docs": m("google", "gemini-3.5-flash-lite", "medium"),
  },
  anthropic: {
    lead: m("anthropic", "claude-opus-5-5", "medium"),
    "worker-top": m("anthropic", "claude-opus-5-5", "medium"),
    reviewer: m("anthropic", "claude-opus-5-5", "medium"),
    "worker-big": m("anthropic", "claude-sonnet-5-5", "xhigh"),
    worker: m("anthropic", "claude-sonnet-5-5", "high"),
    researcher: m("anthropic", "claude-sonnet-5-5", "medium"),
    "reviewer-light": m("anthropic", "claude-sonnet-5-5", "medium"),
    runner: m("anthropic", "claude-haiku-5-5", "medium"),
    scout: m("anthropic", "claude-haiku-5-5", "medium"),
    "reviewer-docs": m("anthropic", "claude-haiku-5-5", "medium"),
  },
  openai: {
    lead: m("openai", "gpt-6.3-astra", "medium"),
    "worker-top": m("openai", "gpt-6.3-astra", "medium"),
    reviewer: m("openai", "gpt-6.3-astra", "medium"),
    "worker-big": m("openai", "gpt-6.2-sol", "xhigh"),
    worker: m("openai", "gpt-6.2-sol", "high"),
    researcher: m("openai", "gpt-6.2-sol", "medium"),
    "reviewer-light": m("openai", "gpt-6.1-terra", "medium"),
    runner: m("openai", "gpt-6-luna", "medium"),
    scout: m("openai", "gpt-6-luna", "low"),
    "reviewer-docs": m("openai", "gpt-6-luna", "medium"),
  },
}

export const isProfileName = (value: string): value is ProfileName =>
  Object.prototype.hasOwnProperty.call(BAND_PROFILES, value)

export const isRoleName = (value: string): value is RoleName =>
  (ROLE_NAMES as readonly string[]).includes(value)

export const formatModelSpec = (spec: ModelSpec): string =>
  spec.variant ? `${spec.providerID}/${spec.id}#${spec.variant}` : `${spec.providerID}/${spec.id}`

const QUOTA_ERROR_RE =
  /(?:\b429\b|rate[_\s-]*limit|quota[_\s-]*(?:exceeded|exhausted|limit)|spend[_\s-]*limit|usage[_\s-]*limit|credit[_\s-]*(?:exhausted|limit|balance)|billing[_\s-]*(?:limit|hard)|insufficient[_\s-]*quota|too many requests|resource_exhausted|overloaded_error)/i

export const isQuotaOrRateLimitError = (message: string): boolean =>
  typeof message === "string" && QUOTA_ERROR_RE.test(message)

export type RouterState = {
  configuredProfile: ProfileName | null
  activeProfile: ProfileName | null
  fallbackOrder: ProfileName[]
  degradedUntil: Record<string, number>
  cooldownMs: number
}

export type RouterOptions = {
  provider?: string | null
  fallbackOrder?: readonly string[] | string | null
  cooldownMs?: number
}

const parseFallbackOrder = (
  raw: RouterOptions["fallbackOrder"],
  configured: ProfileName | null,
): ProfileName[] => {
  const list: ProfileName[] = []
  const push = (name: string) => {
    const trimmed = name.trim()
    if (isProfileName(trimmed) && !list.includes(trimmed)) list.push(trimmed)
  }
  if (configured) push(configured)
  if (typeof raw === "string") {
    for (const item of raw.split(",")) push(item)
  } else if (Array.isArray(raw)) {
    for (const item of raw) if (typeof item === "string") push(item)
  }
  return list
}

export const createRouterState = (opts: RouterOptions = {}): RouterState => {
  const rawProvider = opts.provider?.trim() ?? ""
  const configuredProfile = isProfileName(rawProvider) ? rawProvider : null
  return {
    configuredProfile,
    activeProfile: configuredProfile,
    fallbackOrder: parseFallbackOrder(opts.fallbackOrder, configuredProfile),
    degradedUntil: {},
    cooldownMs: opts.cooldownMs ?? DEFAULT_DEGRADED_COOLDOWN_MS,
  }
}

const profileUsesProvider = (profile: ProfileName, providerID: string): boolean => {
  if (profile === providerID) return true
  const roles = BAND_PROFILES[profile]
  return Object.values(roles).some((spec) => spec.providerID === providerID)
}

export const isProfileHealthy = (
  state: RouterState,
  profile: ProfileName,
  nowMs = Date.now(),
): boolean => {
  const profileExpiry = state.degradedUntil[profile]
  if (typeof profileExpiry === "number" && profileExpiry > nowMs) return false
  for (const [key, expiry] of Object.entries(state.degradedUntil)) {
    if (expiry <= nowMs) continue
    if (profileUsesProvider(profile, key)) return false
  }
  return true
}

export const nextHealthyProfile = (
  state: RouterState,
  nowMs = Date.now(),
): ProfileName | null => {
  for (const profile of state.fallbackOrder) {
    if (isProfileHealthy(state, profile, nowMs)) return profile
  }
  return null
}

// Marks a provider or profile degraded and advances activeProfile to the next healthy profile.
export const markDegraded = (
  state: RouterState,
  providerOrProfile: string,
  nowMs = Date.now(),
): ProfileName | null => {
  const key = providerOrProfile.trim()
  if (key) {
    state.degradedUntil[key] = nowMs + state.cooldownMs
  }
  const next = nextHealthyProfile(state, nowMs)
  state.activeProfile = next
  return next
}

// Resolves the Band-appropriate model for a role under the highest-priority healthy profile
// in the configured allowlist, recovering to preferred profiles once cooldown expires.
// Returns null when no profile override/failover is active or when all approved profiles are degraded.
export const resolveRoleModel = (
  state: RouterState,
  role: string,
  nowMs = Date.now(),
): ModelSpec | null => {
  if (!isRoleName(role)) return null
  const hasDegraded = Object.values(state.degradedUntil).some((expiry) => expiry > nowMs)
  if (!state.configuredProfile && !state.activeProfile && !hasDegraded) return null
  if (state.fallbackOrder.length === 0) return null

  const profile = nextHealthyProfile(state, nowMs)
  state.activeProfile = profile
  if (!profile) return null
  return BAND_PROFILES[profile][role]
}

export type RouteSubagentResult = {
  mutated: boolean
  model?: string
  role?: RoleName
  profile?: ProfileName
  preserved?: boolean
  pinnedSession?: boolean
  blocked?: boolean
  reason?: string
}

// Routes subagent tool inputs to the active healthy profile's Band-appropriate model.
// Never overwrites an explicit input.model, never switches an existing session mid-patch,
// and blocks instead of falling back to an unapproved provider when all allowlisted profiles are degraded.
export const routeSubagentInput = (
  state: RouterState,
  input: Record<string, unknown> | null | undefined,
  nowMs = Date.now(),
): RouteSubagentResult => {
  if (!input || typeof input !== "object") return { mutated: false }
  if (typeof input.sessionID === "string" && input.sessionID.trim().length > 0) {
    return { mutated: false, pinnedSession: true }
  }
  if (typeof input.model === "string" && input.model.trim().length > 0) {
    return { mutated: false, preserved: true }
  }
  const rawRole =
    typeof input.agent === "string"
      ? input.agent
      : typeof input.subagent === "string"
        ? input.subagent
        : typeof input.subagent_type === "string"
          ? input.subagent_type
          : null
  if (!rawRole || !isRoleName(rawRole)) return { mutated: false }

  const spec = resolveRoleModel(state, rawRole, nowMs)
  if (!spec || !state.activeProfile) {
    const hasDegraded = Object.values(state.degradedUntil).some((expiry) => expiry > nowMs)
    if (state.fallbackOrder.length > 0 && (state.configuredProfile !== null || hasDegraded)) {
      return {
        mutated: false,
        blocked: true,
        reason: `BLOCKED: no healthy approved provider in allowlist [${state.fallbackOrder.join(", ")}]`,
        role: rawRole,
      }
    }
    return { mutated: false }
  }

  const formatted = formatModelSpec(spec)
  input.model = formatted
  return { mutated: true, model: formatted, role: rawRole, profile: state.activeProfile }
}

// Infers which provider/profile failed from an error message or model reference.
export const inferProviderFromError = (
  message: string,
  currentProfile: ProfileName | null,
  modelHint?: unknown,
): string => {
  if (typeof modelHint === "string" && modelHint.includes("/")) {
    return modelHint.split("/")[0]
  }
  if (modelHint && typeof modelHint === "object") {
    const obj = modelHint as Record<string, unknown>
    if (typeof obj.providerID === "string" && obj.providerID.length > 0) {
      return obj.providerID
    }
    if (typeof obj.provider === "string" && obj.provider.length > 0) {
      return obj.provider
    }
    if (typeof obj.id === "string" && obj.id.includes("/")) {
      return obj.id.split("/")[0]
    }
  }
  const lower = message.toLowerCase()
  if (lower.includes("claude-agent")) return "claude-agent"
  if (lower.includes("google-ai-plan")) return "google-ai-plan"
  if (lower.includes("anthropic") || lower.includes("claude")) return currentProfile === "anthropic" ? "anthropic" : "claude-agent"
  if (lower.includes("gemini") || lower.includes("google")) return currentProfile === "google" ? "google" : "google-ai-plan"
  if (lower.includes("openai") || lower.includes("gpt-")) return "openai"
  return currentProfile ?? "claude-agent"
}
