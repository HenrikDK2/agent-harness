import { strict as assert } from "node:assert"
import { spawnSync } from "node:child_process"
import { mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import path from "node:path"
import { fileURLToPath } from "node:url"
import { after, test } from "node:test"
import { agentRuns, lookupNote, rewriteLookups, suggestLookups } from "./lookups.ts"
import { checkInspection } from "./shell-guard.ts"

const agent = fileURLToPath(new URL("../../bin/agent", import.meta.url))
const temp = mkdtempSync(path.join(tmpdir(), "lookups-"))
const root = path.join(temp, "project")
after(() => rmSync(temp, {recursive: true, force: true}))

const put = (name: string, text: string) => {
  mkdirSync(path.dirname(path.join(root, name)), {recursive: true})
  writeFileSync(path.join(root, name), text)
}
const sh = (command: string, cwd = root) => spawnSync("bash", ["-c", command], {cwd, encoding: "utf8"})
const git = (args: string) => assert.equal(sh(`git -c user.name=t -c user.email=t@example.invalid ${args}`).status, 0)

mkdirSync(root, {recursive: true})
git("init -q")
put("src/a.txt", "alpha one\nbeta two\ngamma $HOME three\n-dash line\nback\\slash\n\"quoted\" 'text'\n")
put("src/with space.txt", "beta in a spaced name\n")
put("src/-lead.txt", "beta behind a dash\n")
put("src/long.txt", Array.from({length: 900}, (_, i) => `line ${i + 1}`).join("\n") + "\n")
put("empty.txt", "")
put("open.txt", "no newline")
put("data.bin", "beta\0gamma\n")
put("out/ignored.log", "beta ignored\n")
put(".gitignore", "out/\n")
git("add -A")
git("commit -qm first")
put("src/new.txt", "beta untracked\n")
git(`worktree add -q ${path.join(temp, "linked")}`)
symlinkSync(path.join(temp, "linked"), path.join(root, "link"))
writeFileSync(path.join(temp, "elsewhere.txt"), "beta outside\n")

const where = {root, agent}
const rewrite = (command: string) => rewriteLookups(command, where)
/** What a reader printed, without the file names and line numbers that "read" adds. */
const bare = (text: string) => text.split("\n").filter(line => line && !/^@ |^==> .* <==$/.test(line)).map(line => line.replace(/^\s*\d+(?::\s|\t)/, "")).join("\n")

const searches = [
  "grep -n beta src/a.txt", "grep -rn beta src", "grep -rn beta .", "grep -c beta src/a.txt", "grep -v beta src/a.txt",
  "grep -o 'bet.' src/a.txt", "grep -w two src/a.txt", "grep -L beta src/a.txt src/long.txt", "grep -e alpha -e gamma src/a.txt",
  "grep -rn --include='*.txt' beta .", "grep -n 'gamma $HOME' src/a.txt", "grep -n \"gamma \\$HOME\" src/a.txt", "grep -F 'back\\slash' src/a.txt",
  "grep -n -- -dash src/a.txt", "grep -n -e -dash src/a.txt", "grep -n \"\\\"quoted\\\" 'text'\" src/a.txt", "grep -n beta 'src/with space.txt'",
  "grep -n beta -- src/-lead.txt", "grep -E 'alpha|beta' src/a.txt", "grep 'alpha\\|beta' src/a.txt", "egrep 'al(ph)+a' src/a.txt",
  "grep -n beta src/a.txt src/none.txt", "grep -n absent src/a.txt", "grep -n beta data.bin", "grep -n beta empty.txt", "grep -rn beta out",
  "grep -rn beta link/src", "rg --no-ignore -n beta out/", "rg --files src", "rg -n beta src", "rg beta src/a.txt", "rg -n -g '*.txt' beta src", "git grep -n beta", "git grep -n beta -- src",
  "git -C src grep -n beta", "find . -name '*.txt' -not -path './link/*'", "find src -type f -name 'a*'",
  "grep -rn beta src | wc -l", "grep -n beta src/a.txt | head -1", "cd src && grep -n beta a.txt", "cd src; grep -rn beta . | head -3",
  "grep -n absent src/a.txt || echo none", "F=src/a.txt; grep -n beta $F", "for f in src/a.txt src/new.txt; do grep -n beta \"$f\"; done",
  "grep -n beta src/a.txt 2>&1 && echo yes", "LC_ALL=C grep -n beta src/a.txt", "timeout 5 grep -n beta src/a.txt",
]

test("a rewritten search prints and reports what the command written did", () => {
  for (const command of searches) {
    const plan = rewrite(command)
    assert.equal(plan.rewritten, 1, command)
    const old = sh(command)
    const now = sh(plan.command)
    const sorted = (text: string) => command.startsWith("rg") || command.startsWith("find") ? text.split("\n").sort().join("\n") : text
    assert.equal(sorted(now.stdout), sorted(old.stdout), plan.command)
    assert.equal(now.status, old.status, plan.command)
    assert.equal(now.stderr, old.stderr, plan.command)
  }
})

const reads = [
  "cat src/a.txt", "cat src/a.txt src/new.txt", "cat 'src/with space.txt'", "cat -- src/-lead.txt", "cat open.txt", "cat empty.txt", "cat data.bin",
  "cat src/none.txt", "cat src/a.txt src/none.txt", "cat -n src/a.txt", "cat -A src/a.txt", "cat out/ignored.log", "cat link/src/a.txt",
  "head src/long.txt", "head -3 src/long.txt", "head -n 3 src/long.txt", "head -c 7 src/a.txt", "head -n -2 src/a.txt", "tail -2 src/long.txt",
  "tail -n +898 src/long.txt", "tail -n 2 src/a.txt src/new.txt", "sed -n 2,4p src/a.txt", "sed -n '1p;3p' src/a.txt", "sed -n '5,9p' src/a.txt",
  "sed -n '$p' src/a.txt", "sed -n '2,$p' src/a.txt", "sed -n '3,4p;1p' src/a.txt", "sed -n -e 2p src/a.txt",
  "nl -ba src/a.txt", "cat src/a.txt | head -2", "cat src/a.txt | tail -2", "cat src/long.txt | sed -n '10,12p'", "nl -ba src/a.txt | sed -n 2,3p",
  "cat src/long.txt | awk 'NR>=10 && NR<=12'", "cat src/long.txt | awk 'NR<4'", "sed -n 1,30p src/long.txt | head -4",
  "cd src && cat a.txt", "cat src/none.txt || echo missing", "for f in src/a.txt src/new.txt; do cat $f; done",
]

test("a rewritten read prints the same lines and reports the same status", () => {
  for (const command of reads) {
    const plan = rewrite(command)
    assert.ok(plan.rewritten >= 1, command)
    const old = sh(command)
    const now = sh(plan.command)
    assert.equal(bare(now.stdout), bare(old.stdout), plan.command)
    assert.equal(now.status, old.status, plan.command)
  }
})

test("a range past the end succeeds, as sed does, and says why nothing came", () => {
  const now = sh(rewrite("sed -n '90,99p' src/a.txt").command)
  assert.deepEqual([now.status, now.stdout.trim()], [0, "agent: src/a.txt has 6 line(s) (requested 90-99)"])
})

test("a search into a file-content pipe keeps the same answer", () => {
  for (const command of ["cat src/a.txt | grep -n beta", "cat src/a.txt | grep -c beta", "cat src/a.txt | grep -e alpha -e beta", "cat src/a.txt | rg beta"]) {
    const plan = rewrite(command)
    assert.match(plan.command, / find --as=/, command)
    const [old, now] = [sh(command), sh(plan.command)]
    assert.equal(now.stdout, old.stdout, plan.command)
    assert.equal(now.status, old.status, plan.command)
  }
})

test("what is no lookup of a file in the checkout stays as written", () => {
  for (const command of [
    "git log --oneline | head -3", "ls | grep a", "cargo test 2>&1 | grep FAILED", "cat > note <<'EOF'\ngrep x src\nEOF", "cat >> note <<EOF\nx\nEOF",
    "sed -i s/a/b/ src/a.txt", "sed s/a/b/ src/a.txt", "cat /etc/hosts", `grep -n beta ${temp}/elsewhere.txt`, "cat ../elsewhere.txt",
    "D=/tmp/x; grep -rn y $D", "grep -rn x /nix/store", "git show HEAD:src/a.txt", "git diff HEAD~1", "git grep -n beta HEAD -- src",
    "git grep --cached -n beta", "ssh host cat src/a.txt", "bash -c 'cat src/a.txt'", "echo 'grep beta src'", "git commit -m 'cat src/a.txt'",
    "x=$(cat src/a.txt)", "echo \"$(grep -c beta src/a.txt)\"", "wc -l `grep -l beta src/a.txt`", "cat src/a.txt | wc -l", "cat src/a.txt src/new.txt | wc -l",
    "cat src/a.txt > copy", "{ cat src/a.txt; cat src/new.txt; } | wc -l", "for f in src/*.txt; do cat $f; done > all", "grep -q beta src/a.txt",
    "grep -n beta src/a.txt > found", "find . -name '*.tmp' -delete", "find . -name '*.txt' -exec cat {} +", "cat() { :; }; cat src/a.txt",
    "git ls-files | xargs grep -n beta", "rg --type-list", "cat < src/a.txt",
  ]) assert.equal(rewrite(command).command, command)
})

test("quoted text, substitutions and lookups left alone keep their bytes", () => {
  const command = "x=$(cat src/a.txt); echo \"grep beta\" && grep -n beta src/a.txt; y=$(grep -c beta src/a.txt)"
  const plan = rewrite(command)
  assert.equal(plan.command, command.replace("&& grep -n", `&& ${agent} find --as=grep -n`))
})

test("long output says how to go on", () => {
  const read = sh(rewrite("cat src/long.txt").command)
  assert.match(read.stdout, /truncated.*pass 401 as next start/)
  const search = sh(rewrite("grep -n line src/long.txt").command)
  assert.match(search.stdout, /truncated: \d+ of 900 lines; narrow/)
  assert.equal(search.status, 0)
  assert.equal(sh(rewrite("grep -n line src/long.txt | wc -l").command).stdout.trim(), "900")
})

test("the note names what ran and counts what was asked", () => {
  const plan = rewrite("bin/agent read src/a.txt; sed -n 1,2p src/a.txt; cat src/a.txt; grep -n beta src/a.txt")
  assert.deepEqual([plan.asked, plan.rewritten, plan.left], [1, 3, 0])
  assert.equal(lookupNote(plan.ran), "bin/agent ran: read src/a.txt 1-2 · read src/a.txt · find --as=grep -n beta src/a.txt")
  assert.ok(lookupNote(Array(50).fill("read src/a.txt")).length <= 200)
  assert.deepEqual(plan.written, ["sed -n 1,2p src/a.txt", "cat src/a.txt", "grep -n beta src/a.txt"])
})

test("in the checkout's top folder the command names bin/agent shortly", () => {
  assert.equal(rewriteLookups("cat src/a.txt", {root}).command, "bin/agent read --as=cat src/a.txt")
  assert.equal(rewriteLookups("cd src && cat a.txt", {root}).command, `cd src && ${path.join(root, "bin/agent")} read --as=cat a.txt`)
  assert.equal(rewriteLookups("cat a.txt", {root, cwd: path.join(root, "src")}).command, `${path.join(root, "bin/agent")} read --as=cat a.txt`)
})

test("a refusal holds the whole command to send, and the guard takes it", () => {
  for (const [command, expected] of [
    ["less src/a.txt && grep -n beta", `${agent} read src/a.txt && ${agent} find --as=git grep --untracked -n -e beta`],
    ["grep -n 'a b'; cat src/a.txt", `${agent} find --as=git grep --untracked -n -e 'a b'; ${agent} read --as=cat src/a.txt`],
    ["tail -f src/a.txt", `${agent} read --as=tail src/a.txt`],
    ["tree", "git ls-files -co --exclude-standard"],
    ["find . -name '*.txt'", "git ls-files -co --exclude-standard -- ':(glob)**/*.txt'"],
    ["rg -u beta src", `${agent} find --as=rg beta src`],
    ["rg --no-ignore beta .", `${agent} find --as=rg beta .`],
    ["find . -type d -name src", `${agent} find --as=find . -type d -name src`],
    ["find . -path ./out -prune -o -name '*.log' -print", "git ls-files -co --exclude-standard -- ':(glob)**/*.log' ':(exclude)out'"],
    ["ag -i beta src", `${agent} find --as=rg -i beta src`],
  ]) {
    assert.equal(checkInspection("shell", {command}, true).blocked, true, command)
    const whole = suggestLookups(command!, where)
    assert.equal(whole, expected, command)
    assert.equal(checkInspection("shell", {command: whole}, true).blocked, false, whole)
    assert.equal(sh(whole!).stderr, "", whole)
  }
  assert.equal(suggestLookups("ack --ruby beta", where), undefined)
  assert.equal(suggestLookups("echo x > y", where), undefined)
})

test("bin/agent that is missing or does not start is not used", () => {
  assert.equal(agentRuns(agent), true)
  assert.equal(agentRuns(path.join(temp, "no-such-agent")), false)
  const broken = path.join(temp, "broken")
  writeFileSync(broken, "#!/bin/sh\nexit 127\n", {mode: 0o755})
  assert.equal(agentRuns(broken), false)
})

test("--as reads and nothing else", () => {
  for (const args of ["find --as=git push", "find --as=git grep -O x", "find --as=find . -delete", "find --as=rg --pre=sh x", "find --as=sh -c true",
    "read --as=sed -n 1w/tmp/x src/a.txt", "read --as=sed -i s/a/b/ src/a.txt", "read --as=tail -f src/a.txt", "read --as=rm src/a.txt"])
    assert.equal(sh(`${agent} ${args}`).status, 2, args)
})
