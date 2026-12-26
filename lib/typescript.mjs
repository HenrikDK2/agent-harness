// Explicit offline exporter: node typescript.mjs /absolute/path/to/typescript.js FILE.ts ...
import {createRequire} from "node:module"
import {execFileSync} from "node:child_process"
import {createHash} from "node:crypto"
import {readFileSync} from "node:fs"
import {isAbsolute,relative} from "node:path"

const [modulePath,...rawFiles] = process.argv.slice(2)
const usage = "usage: node lib/typescript.mjs /abs/path/to/typescript.js FILE.ts ..."
if (modulePath === "-h" || modulePath === "--help" || rawFiles.includes("-h") || rawFiles.includes("--help")) {
  console.log(usage)
  process.exit(0)
}
if (!modulePath || !rawFiles.length) {
  console.error(usage)
  process.exit(2)
}
const cwd = process.cwd()
const files = rawFiles.map(f => {
  const rel = relative(cwd,f)
  if (!rel || rel === ".." || rel.startsWith("../") || isAbsolute(rel))
    throw Error(`file outside repository: ${f}`)
  return rel
})
const fileSet = new Set(files)
const ts = createRequire(import.meta.url)(modulePath)
const git = (...args) => execFileSync("git",args,{encoding:"utf8"}).trim()
function repoState() {
  const lines = git("status","--porcelain=v2","--branch").split("\n").filter(Boolean)
  const oidLine = lines.find(line => line.startsWith("# branch.oid "))
  const sha = oidLine ? oidLine.slice("# branch.oid ".length) : ""
  const dirty = lines.some(line => !line.startsWith("#"))
  if (!/^[a-f0-9]{40}(?:[a-f0-9]{24})?$/.test(sha)) throw Error("use clean checkout and explicit files")
  return {sha, dirty}
}
const startState = repoState()
const sha = startState.sha
if (startState.dirty) throw Error("use clean checkout and explicit files")
const program = ts.createProgram(files,{noEmit:true,strict:true,types:[],target:ts.ScriptTarget.ESNext})
if (ts.getPreEmitDiagnostics(program).length) throw Error("TypeScript diagnostics prevent export")
const checker = program.getTypeChecker()
const rows = []
const hashes = {}
const relCache = new Map()
const lineCache = new Map()
const relPath = source => {
  let path = relCache.get(source.fileName)
  if (path === undefined) {
    path = relative(cwd,source.fileName)
    relCache.set(source.fileName,path)
  }
  return path
}
const lineOf = (source,pos) => {
  let map = lineCache.get(source)
  if (!map) {
    map = new Map()
    lineCache.set(source,map)
  }
  let line = map.get(pos)
  if (line === undefined) {
    line = source.getLineAndCharacterOfPosition(pos).line+1
    map.set(pos,line)
  }
  return line
}
for (const source of program.getSourceFiles()) {
  if (program.isSourceFileDefaultLibrary(source)) continue
  const file = relPath(source)
  if (!fileSet.has(file)) throw Error(`include dependency: ${file}`)
  const raw = readFileSync(file)
  if (raw.toString()!==source.text) throw Error(`encoding or source drift: ${file}`)
  hashes[file] = createHash("sha256").update(raw).digest("hex")
  function visit(node) {
    if (ts.isIdentifier(node)) {
      let symbol = checker.getSymbolAtLocation(node)
      if (symbol && symbol.flags & ts.SymbolFlags.Alias) symbol = checker.getAliasedSymbol(symbol)
      for (const decl of symbol?.declarations ?? []) {
        const target = decl.getSourceFile()
        const path = relPath(target)
        if (decl.name!==node && fileSet.has(path) && decl.name && ts.isIdentifier(decl.name))
          rows.push([path,lineOf(target,decl.getStart()),file,lineOf(source,node.getStart()),1,decl.name.text])
      }
    }
    ts.forEachChild(node,visit)
  }
  visit(source)
}
const endState = repoState()
if (endState.dirty || endState.sha!==sha) throw Error("checkout changed")
console.log(JSON.stringify({sha,kind:"typescript",version:ts.version,hashes,rows}))
