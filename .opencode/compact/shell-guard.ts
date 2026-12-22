const SEARCH = new Set(["rg", "grep", "egrep", "fgrep", "ag", "ack", "git grep","zgrep","ripgrep"])
const TREE = new Set(["find", "fd", "tree"])
export const DENIED_SHELL_COMMANDS = new Set([
  ...SEARCH, ...TREE, "cat", "sed", "head", "tail", "less", "more", "bat", "nl", "tac", "batcat", "zcat", "gsed",
])

type Segment = {
  words: string[]
  // Input comes from a pipe, a redirect or xargs, so no file operand is needed.
  fed: boolean
  writes: boolean
  // Text of the command before the pipe.
  source: string
}

// Printing a range or numbering lines. sed scripts can also write files and run commands.
const SED_SCRIPT = /^(?:\d+|\$)(?:,(?:\d+|\$|\+\d+))?[pdq]$|^\/[\w .:=-]+\/(?:,\/[\w .:=-]+\/)?[pd]$|^s([/|#,])[^\n;\\]*\1[^\n;\\]*\1g?$/
const CHECK = /(?:^|\s)cargo (?:test|build|check|clippy|nextest|fmt)(?:\s|$)/

// A refusal costs the agent a whole step. Let a read-only command run when the host's output
// cap is enough to bound it. Refuse the rest: writes, commands that start others, commands that
// follow or wait, and walks through folders that Git ignores.
const isBounded = (command: string, {words, fed, writes, source}: Segment): boolean => {
  if (writes) return false
  const flags = words.filter(word => word.startsWith("-") && word.length > 1)
  const plain = words.filter(word => !word.startsWith("-"))
  const has = (pattern: RegExp) => flags.some(flag => pattern.test(flag))
  if (command === "find" || command === "fd") {
    if (has(/^-(?:exec|ok|delete|fprint|fls)|^--exec|^-[a-zA-Z]*[xX]$/)) return false
    if (command === "fd") return true
    const depth = Number(words[words.indexOf("-maxdepth") + 1])
    return words.includes("-maxdepth") && depth <= 2 || words.length > 0 && !/^(?:-|\.{0,2}\/*$|~)/.test(words[0])
  }
  if (!fed && plain.length === 0) return false
  // A pipe hides whether the check passed.
  if (fed && CHECK.test(source)) return false
  if (command === "cat" || command === "nl" || command === "head") return true
  if (command === "tail") return !has(/^-[a-zA-Z0-9]*[fF]|^--(?:follow|retry)/)
  if (command === "sed") {
    if (has(/^(?!-(?:[nErsu]+|e)$|--(?:quiet|silent|regexp-extended)$)/)) return false
    const scripts = words.includes("-e") ? words.filter((_, i) => words[i - 1] === "-e") : plain.slice(0, 1)
    return (fed || plain.length > scripts.length) && scripts.length > 0 && scripts.every(script => script.split(";").every(part => SED_SCRIPT.test(part.trim())))
  }
  if (["rg", "ripgrep", "git grep"].includes(command))
    return !has(/^--(?:pre|hostname-bin|no-ignore|open-files|unrestricted)|^-[a-zA-Z]*[uO]/)
  if (["grep", "egrep", "fgrep"].includes(command)) {
    if (fed) return true
    if (plain.length < 2 && !has(/^-[a-zA-Z]*e|^--regexp=/)) return false
    const recursive = has(/^-[a-zA-Z]*[rR]|^--(?:recursive|dereference-recursive|directories)/)
    return !recursive || plain.length > 1 && !plain.slice(1).some(word => /^(?:\.{0,2}\/*|~.*|\*)$/.test(word))
  }
  return false
}

const COMMAND_PREFIXES = new Set([
  "env",
  "command",
  "builtin",
  "exec",
  "nohup",
  "time",
  "nice",
  "sudo",
  "timeout",
  "xargs",
  "git",
  "!",
])

// Wrapper flags that consume the following shell word as their argument.
const WRAPPER_VALUE_FLAGS: Record<string, ReadonlySet<string>> = {
  git: new Set(["-C", "-c", "--git-dir", "--work-tree", "--namespace", "--config-env"]),
  nice: new Set(["-n", "--adjustment"]),
  env: new Set(["-u", "--unset", "-C", "--chdir", "-S", "--split-string", "-a"]),
  sudo: new Set(["-u", "-g", "-C", "-h", "-p", "-r", "-t", "-T", "-U"]),
  timeout: new Set(["-k", "--kill-after", "-s", "--signal"]),
  xargs: new Set([
    "-n",
    "-L",
    "-I",
    "-P",
    "-d",
    "-E",
    "-s",
    "-a",
    "--max-args",
    "--max-lines",
    "--replace",
    "--max-procs",
    "--delimiter",
    "--eof",
    "--max-chars",
    "--arg-file",
  ]),
  exec: new Set(["-a"]),
}

const SHELL_KEYWORDS = new Set([
  "if",
  "then",
  "elif",
  "else",
  "fi",
  "do",
  "done",
  "while",
  "until",
  "for",
  "case",
  "{",
  "}",
])

export type ShellGuardResult =
  | { blocked: false }
  | { blocked: true; command: string; reason: string }

const isWhitespace = (ch: string): boolean => ch === " " || ch === "\t" || ch === "\r"

const isDigit = (ch: string): boolean => ch >= "0" && ch <= "9"

const isEnvAssignment = (token: string): boolean =>
  /^[A-Za-z_][A-Za-z0-9_]*=/.test(token)

const baseCommandName = (token: string): string => {
  const slash = token.lastIndexOf("/")
  return slash >= 0 ? token.slice(slash + 1) : token
}

// Token-aware shell command checker that catches unbounded inspection
// only in command positions (start of command, after |, ||, ;, &, &&, newline, (, $(, `),
// avoiding false positives on quoted strings, commit messages, or arguments.
export const checkShellCommand = (command: string): ShellGuardResult => {
  if (!command || typeof command !== "string") return { blocked: false }

  const scan = (src: string): string | null => {
    let i = 0
    const len = src.length
    let atCommandPos = true
    let activeWrapper: string | null = null
    let wrapperPositionalToSkip = 0
    let skipNextWord = false
    let piped = false
    // Under sudo, or with output redirected before the command name.
    let refused = false
    let start = 0
    let source = ""
    let redirected = false

    const readWord = (): { token: string; quoted: boolean; quotedBeforeEq: boolean; seenEq: boolean; hit: string | null } => {
      let token = ""
      let quoted = false
      let seenEq = false
      let quotedBeforeEq = false

      while (i < len) {
        const c = src[i]
        if (
          isWhitespace(c) ||
          c === "\n" ||
          c === ";" ||
          c === "|" ||
          c === "&" ||
          c === "(" ||
          c === ")" ||
          c === ">" ||
          c === "<"
        ) {
          break
        }

        if (c === "\\") {
          if (!seenEq) quotedBeforeEq = true
          if (i + 1 < len) {
            token += src[i + 1]
            i += 2
          } else {
            i += 1
          }
          continue
        }

        if (c === "'") {
          quoted = true
          if (!seenEq) quotedBeforeEq = true
          i += 1
          while (i < len && src[i] !== "'") {
            token += src[i]
            i += 1
          }
          if (i < len && src[i] === "'") i += 1
          continue
        }

        if (c === '"') {
          quoted = true
          if (!seenEq) quotedBeforeEq = true
          i += 1
          while (i < len && src[i] !== '"') {
            if (src[i] === "\\" && i + 1 < len) {
              token += src[i + 1]
              i += 2
              continue
            }
            if (src[i] === "$" && src[i + 1] === "(") {
              const sub = extractParenSub(src, i + 2)
              const hit = scan(sub.inner)
              if (hit) return { token, quoted, quotedBeforeEq, seenEq, hit }
              i = sub.end
              continue
            }
            if (src[i] === "`") {
              const sub = extractBacktickSub(src, i + 1)
              const hit = scan(sub.inner)
              if (hit) return { token, quoted, quotedBeforeEq, seenEq, hit }
              i = sub.end
              continue
            }
            token += src[i]
            i += 1
          }
          if (i < len && src[i] === '"') i += 1
          continue
        }

        if (c === "$" && src[i + 1] === "(") {
          const sub = extractParenSub(src, i + 2)
          const hit = scan(sub.inner)
          if (hit) return { token, quoted, quotedBeforeEq, seenEq, hit }
          i = sub.end
          continue
        }

        if (c === "`") {
          const sub = extractBacktickSub(src, i + 1)
          const hit = scan(sub.inner)
          if (hit) return { token, quoted, quotedBeforeEq, seenEq, hit }
          i = sub.end
          continue
        }

        if (c === "=" && !seenEq) {
          seenEq = true
        }
        token += c
        i += 1
      }

      return { token, quoted, quotedBeforeEq, seenEq, hit: null }
    }

    // Reads ahead to the end of this command. The caller still scans the same text for substitutions.
    const segment = (): Segment => {
      const from = i
      const words: string[] = []
      let fed = piped || redirected
      let writes = false
      while (i < len && (!/[\n;|&)]/.test(src[i]) || src.startsWith("&>", i))) {
        if (isWhitespace(src[i])) { i += 1; continue }
        const redirect = /^(?:\d*|&)([<>])([<>&|]*)\s*([^\s;|)]*)/.exec(src.slice(i))
        if (redirect) {
          if (redirect[1] === "<") fed = true
          else if (redirect[3] !== "/dev/null" && !(redirect[2] === "&" && /^\d$/.test(redirect[3]))) writes = true
          i += redirect[0].length
          continue
        }
        const at = i
        words.push(readWord().token)
        if (i === at) i += 1
      }
      i = from
      return {words, fed, writes, source}
    }

    while (i < len) {
      const ch = src[i]

      // Skip horizontal whitespace
      if (isWhitespace(ch)) {
        i += 1
        continue
      }

      // Comment to end of line
      if (ch === "#") {
        while (i < len && src[i] !== "\n") i += 1
        continue
      }

      // Command separators reset command position
      if (ch === "\n" || ch === ";" || ch === "|" || ch === "&" || ch === "(") {
        source = src.slice(start, i)
        if ((ch === "|" || ch === "&") && src[i + 1] === ch) {
          i += 2
          piped = false
        } else {
          piped = ch === "|" || ch === "\n" && piped && source.trim() === ""
          i += ch === "|" && src[i + 1] === "&" ? 2 : 1
        }
        start = i
        redirected = refused = false
        atCommandPos = true
        activeWrapper = null
        wrapperPositionalToSkip = 0
        skipNextWord = false
        continue
      }

      if (ch === ")") {
        i += 1
        atCommandPos = false
        activeWrapper = null
        wrapperPositionalToSkip = 0
        skipNextWord = false
        continue
      }

      // Handle redirections with optional leading fd digits: e.g. < file, > /dev/null, 2>/dev/null, 2>&1
      let redirPos = i
      while (redirPos < len && isDigit(src[redirPos])) redirPos += 1
      if (redirPos < len && (src[redirPos] === ">" || src[redirPos] === "<")) {
        const op = src[redirPos]
        if (op === "<") redirected = true
        // Written before the command name, as in "> file cat x".
        else if (atCommandPos && !/^>[>|]?\s*(?:\/dev\/null|&\d)/.test(src.slice(redirPos))) refused = true
        i = redirPos + 1
        if (i < len && (src[i] === op || src[i] === "&" || (op === ">" && src[i] === "|") || (op === "<" && src[i] === ">"))) {
          i += 1
          if (op === "<" && i < len && src[i] === "<") i += 1 // <<<
        }
        // If target is glued (no whitespace), consume it now; otherwise skip the next word.
        if (i < len && !isWhitespace(src[i]) && src[i] !== "\n" && src[i] !== ";" && src[i] !== "|" && src[i] !== "&") {
          const target = readWord()
          if (target.hit) return target.hit
        } else {
          skipNextWord = true
        }
        continue
      }

      const word = readWord()
      if (word.hit) return word.hit
      const { token, quoted, quotedBeforeEq, seenEq } = word

      if (token.length === 0) continue

      if (skipNextWord) {
        skipNextWord = false
        continue
      }

      if (!atCommandPos) {
        continue
      }

      // Env assignment (e.g. FOO=1, FOO="1", FOO='1'): only valid if the NAME= prefix itself wasn't quoted.
      if (!quotedBeforeEq && seenEq && isEnvAssignment(token)) {
        continue
      }

      if (!quoted && SHELL_KEYWORDS.has(token)) {
        activeWrapper = null
        wrapperPositionalToSkip = 0
        continue
      }

      if (activeWrapper !== null) {
        if (token === "--") {
          // Ending options does not consume timeout's required duration.
          if (activeWrapper === "git" || wrapperPositionalToSkip > 0) continue
          activeWrapper = null
          wrapperPositionalToSkip = 0
          continue
        }
        const valueFlags = WRAPPER_VALUE_FLAGS[activeWrapper]
        if (valueFlags && valueFlags.has(token)) {
          skipNextWord = true
          continue
        }
        if (activeWrapper === "command" && (token === "-v" || token === "-V")) {
          atCommandPos = false
          activeWrapper = null
          wrapperPositionalToSkip = 0
          continue
        }
        if (token.startsWith("-")) {
          continue
        }
        if (wrapperPositionalToSkip > 0) {
          wrapperPositionalToSkip -= 1
          continue
        }
        if (activeWrapper === "git") {
          if (token === "grep" && (refused || !isBounded("git grep", segment()))) return "git grep"
          atCommandPos = false
          activeWrapper = null
          continue
        }
        activeWrapper = null
      }

      const cmdName = baseCommandName(token)
      if (cmdName === "agent") {
        const rest = src.slice(i).trimStart()
        if (/^run(?:\s|$)/.test(rest) || /^[^\s;|&]*['"$`\\]/.test(rest))
          return "agent run"
      }
      if (COMMAND_PREFIXES.has(cmdName)) {
        if (cmdName === "sudo") refused = true
        if (cmdName === "xargs") redirected = true
        activeWrapper = cmdName
        wrapperPositionalToSkip = cmdName === "timeout" ? 1 : 0
        continue
      }

      if (DENIED_SHELL_COMMANDS.has(cmdName)) {
        const ahead = segment()
        if (refused || !isBounded(cmdName, ahead))
          return ahead.writes || cmdName === "sed" && /(?:^|\s)(?:-[a-zA-Z]*i|--in-place)/.test(ahead.words.join(" ")) ? "write" :
            ahead.fed && CHECK.test(ahead.source) ? "pipe" : cmdName
        activeWrapper = null
      }

      atCommandPos = false
    }

    return null
  }

  const blockedCmd = scan(command)
  if (!blockedCmd) return { blocked: false }
  return denyInspection(blockedCmd)
}

const denyInspection = (command: string): ShellGuardResult => {
  if (command === "agent run")
    return { blocked: true, command, reason: "Runner only: use standalone bin/agent run --format cargo-test or check with authorized literal arguments." }
  if (command === "write")
    return { blocked: true, command, reason: "Change files with the edit or write tool, not the shell." }
  if (command === "pipe")
    return { blocked: true, command, reason: "Run the check without a pipe, which hides its exit status. Long output is saved to a file." }
  if (TREE.has(command))
    return { blocked: true, command, reason: "Use git ls-files 'PATTERN', or name a folder to search." }
  const replacement = SEARCH.has(command) ? "find PATTERN [PATH]" : "read FILE START-END"
  return {
    blocked: true,
    command,
    reason: `Use bin/agent ${replacement} instead of ${command}. Keep required full reads in the read tool.`,
  }
}

// Keep authorization and execution unambiguous: no shell expansion, chains,
// quoting, redirects or wrapper options in host-mediated capture.
const supportedCargo = (command: string): boolean => {
  if (!/^(?:bin\/run )?cargo test(?: [A-Za-z0-9_:.,=+-]+)*$/.test(command)) return false
  for (const arg of command.replace(/^bin\/run /,"").split(" ").slice(2)) {
    if (arg === "--") break
    if (/^(?:--config|--manifest|--target-dir|--lockfile|--no-run|--help|--version|-h$|-Z|-C|\+|@)/.test(arg)) return false
  }
  return true
}

export const wrappedCargo = (command: string): string | undefined => {
  const check = /^bin\/agent run --format check(?: --timeout \d+(?:\.\d+)?)? -- (.+)$/.exec(command)?.[1]
  if (check && supportedCheck(check)) return check
  const inner = /^bin\/agent run --format cargo-test(?: --timeout \d+(?:\.\d+)?)? -- (.+)$/.exec(command)?.[1]
  return inner && supportedCargo(inner) ? inner : undefined
}

const supportedCheck = (command: string): boolean => {
  if (!/^[A-Za-z0-9_:.,=+/-]+(?: [A-Za-z0-9_:.,=+/-]+)*$/.test(command)) return false
  if (/^git diff (?:--cached --check|--check(?: HEAD)?)$/.test(command)) return true
  if (/^(?:node --test|python3 -m unittest)(?: |$)/.test(command)) return true
  if (command==="cargo fmt --check") return true
  if (!/^(?:bin\/run )?cargo (?:build|check|clippy|nextest run|metadata(?=.* --no-deps(?: |$)))(?: |$)/.test(command)) return false
  return !/ (?:--config|--manifest|--target-dir|--lockfile|--no-run|--help|--version|-h|-Z|-C|\+)/.test(command)
}

export const checkInspection = (tool: string, input?: Record<string, unknown>): ShellGuardResult => {
  if (tool === "grep" || tool === "glob") return denyInspection(tool === "grep" ? tool : "find")
  if ((tool === "shell" || tool === "bash") && typeof input?.command === "string") {
    const plain = input.command.trim().replace(/[ \t]+/g," ")
    if (supportedCargo(plain) || supportedCheck(plain))
      return denyInspection("agent run")
    return checkShellCommand(input.command)
  }
  return { blocked: false }
}

const extractParenSub = (src: string, start: number): { inner: string; end: number } => {
  let depth = 1
  let i = start
  while (i < src.length && depth > 0) {
    const c = src[i]
    if (c === "\\") {
      i += 2
      continue
    }
    if (c === "'") {
      i += 1
      while (i < src.length && src[i] !== "'") i += 1
      if (i < src.length) i += 1
      continue
    }
    if (c === '"') {
      i += 1
      while (i < src.length && src[i] !== '"') {
        if (src[i] === "\\") i += 2
        else i += 1
      }
      if (i < src.length) i += 1
      continue
    }
    if (c === "(") depth += 1
    else if (c === ")") depth -= 1
    i += 1
  }
  const inner = depth === 0 ? src.slice(start, i - 1) : src.slice(start)
  return { inner, end: i }
}

const extractBacktickSub = (src: string, start: number): { inner: string; end: number } => {
  let i = start
  let inner = ""
  while (i < src.length && src[i] !== "`") {
    if (src[i] === "\\" && i + 1 < src.length) {
      inner += src[i + 1]
      i += 2
      continue
    }
    inner += src[i]
    i += 1
  }
  return { inner, end: i < src.length ? i + 1 : i }
}
