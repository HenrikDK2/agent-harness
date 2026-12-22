import assert from "node:assert/strict"
import { test } from "node:test"
import { checkShellCommand, checkInspection, wrappedCargo } from "./shell-guard.ts"

test("runs read-only inspection that the output cap bounds", () => {
  for (const cmd of [
    "cat README.md", "sed -n '1,10p' file.txt", "sed -n '1,5p;9p' file", "head -n 20 foo.rs", "tail -n5 app.log",
    "git status | head -n 5", "ls -la; cat foo.txt", "true && sed 's/a/b/' x", "echo $(cat f)", "echo `tail -n 1 f`",
    "FOO=1 cat bar.txt", "/usr/bin/cat bar.txt", "env -u FOO cat file", "timeout -s KILL 5 head -n 1 file",
    "xargs -n 1 cat", "< file cat", "2>/dev/null cat file", "cat a >&2", "cat a 2>&1 | head", "git log\nhead -n 5 x",
    "python3 -m pytest tests | tail -20", "npm test 2>&1 | grep -i fail", "git status |\n grep branch",
    "grep -rn foo src", "grep foo f 2>/dev/null", "grep -n 'a > b' f", "rg foo", "git -C repo grep needle",
    "find src -name '*.py'", "find . -maxdepth 2 -type d", "git ls-files | xargs grep -n foo",
  ]) assert.equal(checkInspection("shell", {command: cmd}).blocked, false, `expected allowed: ${cmd}`)
})

test("refuses inspection that writes, starts commands, waits or walks ignored folders", () => {
  for (const [cmd, advice] of [
    ["cat > f <<EOF\nx\nEOF", "edit or write"], ["cat <<EOF >> f\nx\nEOF", "edit or write"],
    ["grep foo f > 2024.log", "edit or write"], ["cat a &> f", "edit or write"], ["echo $(cat f > g)", "edit or write"],
    ["sed -i s/a/b/ f", "edit or write"], ["sed -n -i 1p f", "edit or write"], ["git ls-files | xargs sed -i s/a/b/", "edit or write"],
    ["> out cat x", "bin/agent"], ["sudo cat /etc/shadow", "bin/agent"], ["sed 's/a/b/w out' f", "bin/agent"],
    ["sed '1e rm x' f", "bin/agent"], ["sed -f script f", "bin/agent"], ["tail -f app.log", "bin/agent"], ["less f", "bin/agent"],
    ["cat", "bin/agent"], ["grep foo", "bin/agent"], ["grep -rn foo", "bin/agent"], ["grep -rn foo .", "bin/agent"],
    ["rg --pre cat x", "bin/agent"], ["rg -uu x", "bin/agent"], ["git grep -Oless x", "bin/agent"],
    ["find . -name x", "git ls-files"], ["find src -name x -delete", "git ls-files"], ["find src -exec rm {} +", "git ls-files"],
    ["fd foo -x rm", "git ls-files"],
    ["cargo test 2>&1 | tail -5", "without a pipe"], ["timeout 5 cargo build |& tail", "without a pipe"],
    ["cd x && cargo clippy | grep warn", "without a pipe"],
  ]) {
    const result = checkInspection("shell", {command: cmd})
    assert.ok(result.blocked && result.reason.includes(advice), `${cmd}: ${JSON.stringify(result)}`)
  }
})

test("allows cat, sed, head, tail when used as arguments, commit messages, or test names", () => {
  const allowed = [
    'git commit -m "fix cat and head handling in shell guard"',
    "git commit -m 'replace sed/tail globs with token parser'",
    "cargo test test_head_and_tail_latency",
    "bin/agent find 'cat|sed|head|tail' .opencode/",
    "git rev-parse HEAD",
    "git diff --stat origin/main...HEAD",
    "echo 'do not run $(cat foo) in single quotes'",
    "bin/agent read src/cat.rs 1 40",
    "ls -la ./tail_dir/head_file",
    "nice -n 10 echo head",
    "env -u FOO echo cat",
    "< file printf tail",
    "2>/dev/null echo sed",
    "command -v cat",
    "command -V head",
  ]
  for (const cmd of allowed) {
    const res = checkShellCommand(cmd)
    assert.equal(res.blocked, false, `expected allowed: ${cmd}`)
  }
})

test("native search tools stay redirected; reviews, full reads and tests run", () => {
  for (const tool of ["grep","glob"]) assert.ok(checkInspection(tool, {}).blocked)
  assert.equal(checkInspection("read", {path:"AGENTS.md"}).blocked,false)
  for (const command of [
    "git show abcd1234:file", "git diff abcd1234..1234abcd", "bin/agent find grep",
    "npm test -- --grep name", "sh scripts/test.sh", "git log --grep=foo", "command -v rg",
  ]) assert.equal(checkInspection("bash", {command}).blocked,false,command)
})

test("absolute timeout keeps inspection and runner checks in command position", () => {
  const literal = "bin/agent run --format cargo-test -- cargo test --bins"
  assert.equal(wrappedCargo(literal), "cargo test --bins")
  for (const prefix of ["/usr/bin/timeout 5", "/usr/bin/timeout -s TERM -- 5s"]) {
    const command = `${prefix} ${literal}`
    assert.equal(wrappedCargo(command), undefined)
    const runner = checkInspection("shell", {command})
    assert.ok(runner.blocked && runner.command === "agent run", command)
    assert.ok(checkInspection("bash", {command: `${prefix} less needle`}).blocked)
    assert.equal(checkShellCommand(`${prefix} echo rg`).blocked, false)
  }
})
