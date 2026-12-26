// Explicit offline exporter: node typescript.mjs /absolute/path/to/typescript.js FILE.ts ...
import {createRequire} from "node:module"
import {execFileSync} from "node:child_process"
import {createHash} from "node:crypto"
import {readFileSync} from "node:fs"
import {relative} from "node:path"

const [modulePath,...rawFiles] = process.argv.slice(2)
const files = rawFiles.map(f => relative(process.cwd(),f))
const ts = createRequire(import.meta.url)(modulePath)
const git = (...args) => execFileSync("git",args,{encoding:"utf8"}).trim()
const sha = git("rev-parse","HEAD")
if (!files.length || git("status","--porcelain")) throw Error("use clean checkout and explicit files")
const program = ts.createProgram(files,{noEmit:true,strict:true,types:[],target:ts.ScriptTarget.ESNext})
if (ts.getPreEmitDiagnostics(program).length) throw Error("TypeScript diagnostics prevent export")
const checker = program.getTypeChecker()
const rows = []
const hashes = {}
for (const source of program.getSourceFiles()) {
  if (program.isSourceFileDefaultLibrary(source)) continue
  const file = relative(process.cwd(),source.fileName)
  if (!files.includes(file)) throw Error(`include dependency: ${file}`)
  const raw = readFileSync(file)
  if (raw.toString()!==source.text) throw Error(`encoding or source drift: ${file}`)
  hashes[file] = createHash("sha256").update(raw).digest("hex")
  function visit(node) {
    if (ts.isIdentifier(node)) {
      let symbol = checker.getSymbolAtLocation(node)
      if (symbol && symbol.flags & ts.SymbolFlags.Alias) symbol = checker.getAliasedSymbol(symbol)
      for (const decl of symbol?.declarations ?? []) {
        const target = decl.getSourceFile()
        const path = relative(process.cwd(),target.fileName)
        if (decl.name!==node && files.includes(path) && decl.name && ts.isIdentifier(decl.name))
          rows.push([path,target.getLineAndCharacterOfPosition(decl.getStart()).line+1,
                     file,source.getLineAndCharacterOfPosition(node.getStart()).line+1,1,decl.name.text])
      }
    }
    ts.forEachChild(node,visit)
  }
  visit(source)
}
if (git("status","--porcelain") || git("rev-parse","HEAD")!==sha) throw Error("checkout changed")
console.log(JSON.stringify({sha,kind:"typescript",version:ts.version,hashes,rows}))
