import assert from "node:assert/strict"
import { test } from "node:test"
import {
  KEEP_RECENT_TOOLS,
  MASK_MIN_CHARS,
  MASK_QUANTUM,
  THRESHOLD,
  buildStepMetric,
  contextOf,
  detectStuck,
  extractToolOutput,
  isToolFailure,
  maskMessages,
  maskWatermark,
  setBounded,
  shouldCompact,
  type ChatMessage,
} from "./logic.ts"

const t = (input: number, read = 0, write = 0) => ({ input, cache: { read, write } })

test("sums input and both cache counters", () => assert.equal(contextOf(t(1, 2, 3)), 6))
test("below threshold does not compact", () =>
  assert.equal(shouldCompact(t(THRESHOLD - 1), new Set(), "a"), false))
test("at threshold compacts", () =>
  assert.equal(shouldCompact(t(0, THRESHOLD - 5, 5), new Set(), "a"), true))
test("pending session is skipped, others are not", () => {
  const pending = new Set(["a"])
  assert.equal(shouldCompact(t(THRESHOLD), pending, "a"), false)
  assert.equal(shouldCompact(t(THRESHOLD), pending, "b"), true)
})

test("watermark quantizes masking to preserve prompt-cache prefix", () => {
  assert.equal(maskWatermark(KEEP_RECENT_TOOLS + MASK_QUANTUM - 1), 0)
  assert.equal(maskWatermark(KEEP_RECENT_TOOLS + MASK_QUANTUM), MASK_QUANTUM)
  assert.equal(maskWatermark(KEEP_RECENT_TOOLS + MASK_QUANTUM + 4), MASK_QUANTUM)
  assert.equal(maskWatermark(KEEP_RECENT_TOOLS + MASK_QUANTUM * 2), MASK_QUANTUM * 2)
})

test("masks only old bulky tool outputs and preserves recent or short outputs", () => {
  const big = "x".repeat(MASK_MIN_CHARS + 50)
  const small = "ok"
  const total = KEEP_RECENT_TOOLS + MASK_QUANTUM
  const msgs: ChatMessage[] = Array.from({ length: total }, (_, i) => ({
    role: "tool",
    parts: [{ type: "tool-result", tool: "shell", output: i === 1 ? small : big }],
  }))
  const stats = maskMessages(msgs, "sess1", KEEP_RECENT_TOOLS, MASK_QUANTUM, MASK_MIN_CHARS, "/repo/target/agent-records")
  assert.equal(stats.watermark, MASK_QUANTUM)
  assert.equal(stats.maskedCount, MASK_QUANTUM - 1)
  assert.ok(stats.savedChars > 0)
  assert.match(msgs[0].parts![0].output as string, /^\[masked tool #0 \(shell, .*\/repo\/target\/agent-records\/sess1\.jsonl/)
  assert.equal(msgs[1].parts![0].output, small)
  assert.equal(msgs[MASK_QUANTUM].parts![0].output, big)
})

test("masks all OpenCode V2 nested tool-result part shapes", () => {
  const big = "y".repeat(MASK_MIN_CHARS + 20)
  const total = KEEP_RECENT_TOOLS + MASK_QUANTUM
  const msgs: ChatMessage[] = [
    { role: "tool", parts: [{ type: "tool-result", tool: "shell", output: { value: big } }] },
    { role: "tool", parts: [{ type: "tool", tool: "read", state: { output: big } }] },
    { role: "tool", parts: [{ type: "tool_result", name: "grep", content: [{ type: "text", text: big }] }] },
    { role: "tool", parts: [{ type: "tool-result", tool: "shell", output: { text: big } }] },
    { role: "tool", parts: [{ type: "tool", tool: "shell", state: { output: { value: big } } }] },
    ...Array.from({ length: total - 5 }, () => ({
      role: "tool",
      parts: [{ type: "tool-result", tool: "shell", output: big }],
    })),
  ]
  const stats = maskMessages(msgs, "v2sess")
  assert.equal(stats.maskedCount, 5)
  assert.match((msgs[0].parts![0].output as { value: string }).value, /^\[masked tool #0/)
  assert.match(msgs[1].parts![0].state!.output as string, /^\[masked tool #1/)
  const blocks = msgs[2].parts![0].content as Array<{ text: string }>
  assert.equal(blocks.length, 1)
  assert.match(blocks[0].text, /^\[masked tool #2/)
  assert.match((msgs[3].parts![0].output as { text: string }).text, /^\[masked tool #3/)
  assert.match((msgs[4].parts![0].state!.output as { value: string }).value, /^\[masked tool #4/)
})

test("extracts OpenCode V2 execute.after outputs and detects failures without leading space", () => {
  assert.equal(extractToolOutput({ status: "completed", result: { output: "hello" } }), "hello")
  assert.equal(extractToolOutput({ status: "completed", result: { value: "val" } }), "val")
  assert.equal(
    extractToolOutput({ status: "completed", result: { content: [{ type: "text", text: "a" }, { type: "text", text: "b" }] } }),
    "a\nb",
  )
  assert.equal(extractToolOutput({ status: "error", error: { message: "boom" } }), "boom")
  assert.equal(extractToolOutput({ output: "legacy" }), "legacy")

  assert.equal(isToolFailure({ status: "error" }, ""), true)
  assert.equal(isToolFailure({ status: "completed" }, "error[E0308]: mismatched types"), true)
  assert.equal(isToolFailure({ status: "completed" }, "FAIL test_foo"), true)
  assert.equal(isToolFailure({ status: "completed" }, "command failed"), true)
  assert.equal(isToolFailure({ status: "completed" }, "exit code 2"), true)
  assert.equal(isToolFailure({ status: "completed" }, "ok: 10 passed; 0 failed"), false)
})

test("setBounded caps map size and evicts oldest entry", () => {
  const m = new Map<string, number>()
  setBounded(m, "a", 1, 3)
  setBounded(m, "b", 2, 3)
  setBounded(m, "c", 3, 3)
  // Touch "a" so "b" becomes oldest
  setBounded(m, "a", 10, 3)
  setBounded(m, "d", 4, 3)
  assert.equal(m.size, 3)
  assert.equal(m.has("b"), false)
  assert.equal(m.get("a"), 10)
  assert.equal(m.get("c"), 3)
  assert.equal(m.get("d"), 4)
})

test("detects three consecutive identical failing tool calls", () => {
  const sig = { tool: "shell", argsKey: "<verify-cmd>", failed: true }
  assert.equal(detectStuck([sig, sig]), null)
  assert.deepEqual(detectStuck([sig, sig, sig]), sig)
  assert.equal(detectStuck([sig, { ...sig, failed: false }, sig]), null)
})

test("builds structured step metric with honest null output and optional model/branch", () => {
  const m = buildStepMetric(
    "s1",
    { input: 10, output: 5, cache: { read: 20, write: 3 } },
    900,
    false,
    false,
    "2026-12-18T00:00:00Z",
    { model: "google-ai-plan/gemini-4-neon", branch: "harness-hardening" },
  )
  assert.equal(m.context, 33)
  assert.equal(m.maskedChars, 900)
  assert.equal(m.output, 5)
  assert.equal(m.model, "google-ai-plan/gemini-4-neon")
  assert.equal(m.branch, "harness-hardening")

  const missingOut = buildStepMetric(
    "s2",
    { input: 100, cache: { read: 50, write: 10 } },
    0,
    false,
    false,
    "2026-12-18T00:00:00Z",
  )
  assert.equal(missingOut.output, null)
  assert.equal("model" in missingOut, false)
  assert.equal("branch" in missingOut, false)

  const zeroOut = buildStepMetric(
    "s3",
    { input: 10, output: 0, cache: { read: 0, write: 0 } },
    0,
    false,
    false,
    "2026-12-18T00:00:00Z",
  )
  assert.equal(zeroOut.output, 0)
})
