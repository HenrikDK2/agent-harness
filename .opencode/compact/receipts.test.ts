import assert from "node:assert/strict"
import { mkdtempSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import path from "node:path"
import { test } from "node:test"
import { Archive, callID, captureKind } from "./receipts.ts"

test("callID extracts the first non-empty string identifier", () => {
  assert.equal(callID({ callID: "a", id: "b" }), "a")
  assert.equal(callID({ toolCallId: "c" }), "c")
  assert.equal(callID({ tool_use_id: "d" }), "d")
  assert.equal(callID({ id: "" }), undefined)
  assert.equal(callID({}), undefined)
})

test("captureKind distinguishes host truncation markers from plain prose mentioning truncated", () => {
  assert.equal(captureKind({ status: "completed" }, "const truncated = false\nreturn truncated\n"), "host")
  assert.equal(captureKind({ status: "completed" }, "line 1\n[output truncated to 4096 bytes]"), "partial")
  assert.equal(captureKind({ status: "completed" }, "line 1\nOutput saved to /tmp/out.txt"), "partial")
  assert.equal(captureKind({ status: "completed", result: { metadata: { truncated: true } } }, "ok"), "partial")
  assert.equal(captureKind({ status: "completed", result: { metadata: { complete: false } } }, "ok"), "partial")
  assert.equal(captureKind({ status: "completed", result: { metadata: { outputPath: "/tmp/x" } } }, "ok"), "partial")
})

test("Archive appends, deduplicates, verifies framing, and rejects corrupted bytes", async (t) => {
  const dir = mkdtempSync(path.join(tmpdir(), "receipts-"))
  t.after(() => rmSync(dir, { recursive: true, force: true }))
  const file = path.join(dir, "s.jsonl")
  const archive = new Archive()
  const base = {
    ts: "2026-01-01T00:00:00Z",
    worktree: dir,
    sessionID: "sess-1",
    tool: "shell",
    args: "{}",
    failed: false,
    capture: "host" as const,
  }
  const out = "alpha\nbeta\n".repeat(100)
  const id = await archive.append(file, { ...base, callID: "c1", chars: out.length, output: out })
  assert.ok(id && /^[a-f0-9]{32}$/.test(id))
  assert.equal(archive.resolve("sess-1", { tool: "shell", callID: "c1" }, out), id)
  assert.equal(archive.resolve("sess-1", { tool: "shell", callID: "c1" }, out + "x"), undefined)
  // Corrupting the file invalidates cached receipt resolution.
  writeFileSync(file, "not-the-same\n")
  assert.equal(archive.resolve("sess-1", { tool: "shell", callID: "c1" }, out), undefined)
})
