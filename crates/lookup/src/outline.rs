//! `agent outline`: the declarations and headings of files, found line by line, bytes as they are.

use super::view::Kind;
use super::{require_file, text, usage, Ctx, Out, MAX_BYTES, MAX_LINES};
use regex::bytes::Regex;
use std::io::{BufRead, BufReader};
use std::sync::LazyLock;

/// A pattern that is built the first time it is used. It matches bytes, and `\s` is the space of the C locale.
macro_rules! re {
    ($pattern:expr) => {{
        static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(concat!("(?s-u)", $pattern)).expect("a fixed pattern"));
        &*RE
    }};
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Md,
    Rs,
    Py,
    Go,
    Js,
    Sh,
    Generic,
}

fn mode_of(path: &[u8]) -> Mode {
    let kinds: [(&[&str], Mode); 6] = [
        (&[".md", ".markdown", ".mdx"], Mode::Md),
        (&[".rs"], Mode::Rs),
        (&[".py"], Mode::Py),
        (&[".go"], Mode::Go),
        (&[".js", ".jsx", ".ts", ".tsx", ".mjs", ".cjs"], Mode::Js),
        (&[".sh", ".bash", ".zsh"], Mode::Sh),
    ];
    let found = kinds.iter().find(|(ends, _)| ends.iter().any(|end| path.ends_with(end.as_bytes())));
    found.map_or(Mode::Generic, |&(_, mode)| mode)
}

pub fn run(ctx: &mut Ctx, args: &[Vec<u8>]) -> i32 {
    let mut files = args;
    if files.first().is_some_and(|first| first == b"--") && (files.len() > 1 || !ctx.view.exists(b"--")) {
        files = &files[1..];
    }
    match files {
        [] => usage(ctx),
        [file] => one(ctx, file),
        _ => many(ctx, files),
    }
}

fn one(ctx: &mut Ctx, file: &[u8]) -> i32 {
    if !require_file(ctx, file) {
        return 1;
    }
    let Ok(open) = ctx.view.open(file) else { return 1 };
    let mut scan = Scan::new(&mut ctx.out, false, mode_of(file));
    let rows = scan.read(open);
    scan.finish(rows);
    0
}

/// Several files share one budget, and each gets its name above its lines.
fn many(ctx: &mut Ctx, files: &[Vec<u8>]) -> i32 {
    let refused: Vec<Option<&str>> = files
        .iter()
        .map(|path| match ctx.view.meta(path).map(|found| found.kind) {
            None => Some("file not found"),
            Some(Kind::Folder) => Some("directory, not a file"),
            Some(Kind::File) => ctx.view.open(path).is_err().then_some("file not readable"),
            Some(_) => Some("not a regular file"),
        })
        .collect();
    let failed = refused.iter().any(Option::is_some);
    let mut used = 0;
    for (path, why) in files.iter().zip(refused) {
        let mut scan = Scan::new(&mut ctx.out, true, mode_of(path));
        scan.total_bytes = used;
        let cut = |out: &mut Out| out.line(text(&[b"... [truncated in ", path, b"; outline the rest separately]"]));
        if !scan.share(&text(&[b"@ ", path])) {
            cut(scan.out);
            break;
        }
        if let Some(why) = why {
            if !scan.share(&text(&[b"agent: ", why.as_bytes(), b": ", path])) {
                cut(scan.out);
                break;
            }
            used = scan.total_bytes;
            continue;
        }
        let rows = ctx.view.open(path).map_or(0, |open| scan.read(open));
        if !scan.stop_all {
            scan.finish(rows);
        }
        if scan.stop_all {
            cut(scan.out);
            break;
        }
        used = scan.total_bytes;
    }
    i32::from(failed)
}

/// The single file has used up its lines or bytes: nothing more is read or said but the trailer.
struct Full;

type Put = Result<(), Full>;

struct Scan<'a> {
    out: &'a mut Out,
    multi: bool,
    total_bytes: usize,
    stop_all: bool,
    mode: Mode,
    fence: Option<Vec<u8>>,
    count: usize,
    bytes: usize,
    truncated: bool,
    longest: usize,
    /// In a class, or in an `impl` or `trait`: its members are named on one line.
    inside: bool,
    margin: Option<Vec<u8>>,
    members: Vec<u8>,
    arms: bool,
    js_obj: bool,
    js_obj_margin: Vec<u8>,
    js_in_fn: bool,
    js_fn_margin: Vec<u8>,
    /// A function inside a method that has not closed yet: its line number and its line.
    pending: Option<(usize, Vec<u8>)>,
    /// Set for `definitions`: what is defined is collected here and nothing is printed.
    found: Option<Vec<Definition>>,
    /// In a `trait`, or an `impl` of one: what is named there belongs to an API, not to this file.
    contract: bool,
}

/// A type or a function that a file defines.
pub struct Definition {
    pub line: usize,
    pub name: String,
    pub is_type: bool,
}

/// The types and functions of this content, as the outline of a file with this path finds them. Methods of a `trait`,
/// or of an `impl` of one, are left out, and so is a type that only passes another of the same name on.
pub fn definitions(path: &[u8], content: &[u8]) -> Vec<Definition> {
    let mode = mode_of(path);
    if mode == Mode::Md {
        return Vec::new();
    }
    let mut out = Out { parts: Vec::new() };
    let mut scan = Scan::new(&mut out, false, mode);
    scan.found = Some(Vec::new());
    for (at, line) in content.split(|&c| c == b'\n').enumerate() {
        // In collect mode nothing fills up.
        let _ = scan.line(at + 1, line);
    }
    let _ = scan.emit_pending();
    scan.found.unwrap_or_default()
}

/// The name a line of an outline defines, and whether it is a type.
fn defined(line: &[u8]) -> Option<(&[u8], bool)> {
    let found = re!(
        r#"^\s*(?:export\s+)?(?:default\s+)?(?:pub(?:\([^)]*\))?\s+)?(?:(?:async|const|unsafe|abstract|declare)\s+|extern\s+(?:"[^"]*"\s+)?)*(fn|func|function\*?|def|struct|enum|trait|type|class|interface)\s+(?:\([^)]*\)\s*)?([A-Za-z_$][A-Za-z0-9_$]*)"#
    )
    .captures(line);
    if let Some(found) = found {
        let (word, name) = (found.get(1)?.as_bytes(), found.get(2)?.as_bytes());
        let is_type = matches!(word, b"struct" | b"enum" | b"trait" | b"type" | b"class" | b"interface");
        // `type X = other::X;` only passes it on.
        let passed = word == b"type" && line.split(|&c| c == b'=').nth(1).is_some_and(|right| {
            let right = trim_end(right);
            let right = right.strip_suffix(b";").unwrap_or(right);
            right.strip_suffix(name).is_some_and(|rest| rest.ends_with(b"::") || rest.ends_with(b"."))
        });
        return (!passed).then_some((name, is_type));
    }
    // An arrow function with a name, and a shell function.
    let found = re!(r"^\s*(?:export\s+)?(?:const|let|var)\s+([A-Za-z_$][A-Za-z0-9_$]*)\s*(?::[^=]+)?=\s*(?:async\s+)?(?:function\b|\([^)]*\)\s*(?::[^=]+)?=>|[A-Za-z_$][A-Za-z0-9_$]*\s*=>)")
        .captures(line)
        .or_else(|| re!(r"^([A-Za-z_][A-Za-z0-9_]*)\s*\(\)\s*\{").captures(line))?;
    Some((found.get(1)?.as_bytes(), false))
}

fn trailer() -> String {
    format!("... [truncated: outline capped at {MAX_LINES} lines / {MAX_BYTES} bytes]")
}

fn space(c: u8) -> bool {
    c == b' ' || (b'\t'..=b'\r').contains(&c)
}

fn indent_of(line: &[u8]) -> usize {
    line.iter().position(|&c| !space(c)).unwrap_or(line.len())
}

fn trim_end(line: &[u8]) -> &[u8] {
    &line[..line.iter().rposition(|&c| !space(c)).map_or(0, |at| at + 1)]
}

/// One to six `#` and a space.
fn heading(line: &[u8]) -> bool {
    let marks = line.iter().take(7).take_while(|&&c| c == b'#').count();
    (1..=6).contains(&marks) && line.get(marks).is_some_and(|&c| space(c))
}

/// A `}` that closes a block, with nothing but punctuation after it.
fn closes(line: &[u8]) -> bool {
    line.first() == Some(&b'}') && line[1..].iter().all(|&c| space(c) || b"),;".contains(&c))
}

/// What follows the pattern, when the text starts with it.
fn after<'t>(pattern: &Regex, text: &'t [u8]) -> Option<&'t [u8]> {
    pattern.find(text).map(|found| &text[found.end()..])
}

fn name_of(text: &[u8]) -> Option<&[u8]> {
    re!(r"^[\#A-Za-z_$][A-Za-z0-9_$]*").find(text).map(|found| found.as_bytes())
}

fn without_star(text: &[u8]) -> &[u8] {
    match text.strip_prefix(b"*") {
        Some(rest) => &rest[indent_of(rest)..],
        None => text,
    }
}

impl<'a> Scan<'a> {
    fn new(out: &'a mut Out, multi: bool, mode: Mode) -> Self {
        Scan {
            out,
            multi,
            total_bytes: 0,
            stop_all: false,
            mode,
            fence: None,
            count: 0,
            bytes: 0,
            truncated: false,
            longest: 0,
            inside: false,
            margin: None,
            members: Vec::new(),
            arms: false,
            js_obj: false,
            js_obj_margin: Vec::new(),
            js_in_fn: false,
            js_fn_margin: Vec::new(),
            pending: None,
            found: None,
            contract: false,
        }
    }

    /// Takes a line of several files into their common budget.
    fn share(&mut self, line: &[u8]) -> bool {
        // Below the whole budget, so that the note of what was cut still fits.
        if self.total_bytes + line.len() + 1 > MAX_BYTES - 200 {
            return false;
        }
        self.out.line(line);
        self.total_bytes += line.len() + 1;
        true
    }

    fn put(&mut self, line: &[u8]) -> Put {
        if self.multi {
            if self.share(line) {
                self.count += 1;
            } else {
                self.stop_all = true;
            }
            return Ok(());
        }
        let limit = MAX_BYTES - trailer().len() - 1;
        if self.count >= MAX_LINES {
            self.truncated = true;
            return Err(Full);
        }
        if self.bytes + line.len() + 1 > limit {
            if self.count == 0 {
                self.out.line(&line[..line.len().min(limit - 1)]);
                self.count += 1;
            }
            self.truncated = true;
            return Err(Full);
        }
        self.out.line(line);
        self.bytes += line.len() + 1;
        self.count += 1;
        Ok(())
    }

    fn define(&mut self, number: usize, name: &[u8], is_type: bool) {
        if let Some(found) = &mut self.found {
            found.push(Definition { line: number, name: String::from_utf8_lossy(name).into_owned(), is_type });
        }
    }

    fn emit(&mut self, number: usize, line: &[u8]) -> Put {
        if self.found.is_some() {
            if let Some((name, is_type)) = defined(line) {
                self.define(number, name, is_type);
            }
            return Ok(());
        }
        self.put(&text(&[number.to_string().as_bytes(), b": ", line]))
    }

    fn emit_pending(&mut self) -> Put {
        match self.pending.take() {
            Some((number, line)) => self.emit(number, &line),
            None => Ok(()),
        }
    }

    /// One line names the members of a class: "    12 open, 30 close".
    fn flush(&mut self) {
        if self.members.is_empty() {
            return;
        }
        let members = std::mem::take(&mut self.members);
        if self.multi {
            // Never full: several files have only the common budget.
            let _ = self.put(&members);
        } else if self.count >= MAX_LINES || self.bytes + members.len() + 1 > MAX_BYTES - trailer().len() - 1 {
            self.truncated = true;
        } else {
            self.out.line(&members);
            self.bytes += members.len() + 1;
            self.count += 1;
        }
    }

    /// Reads until the file or the budget ends, and returns the number of lines read.
    fn read(&mut self, file: std::fs::File) -> usize {
        let mut file = BufReader::with_capacity(64 << 10, file);
        let mut line = Vec::new();
        let mut row = 0;
        loop {
            line.clear();
            if !matches!(file.read_until(b'\n', &mut line), Ok(1..)) {
                return row;
            }
            if line.last() == Some(&b'\n') {
                line.pop();
            }
            row += 1;
            if self.line(row, &line).is_err() || self.truncated || self.stop_all {
                return row;
            }
        }
    }

    fn finish(&mut self, rows: usize) {
        if !self.truncated && !self.stop_all {
            self.flush();
            // A last function that no longer fits ends the answer here, without the note.
            if self.emit_pending().is_err() {
                return;
            }
        }
        if self.stop_all {
            return;
        }
        if self.truncated {
            self.out.line(trailer());
        } else if self.count == 0 {
            let mut said = format!("no outline: no top-level definitions in {rows} lines");
            if self.longest > 2000 {
                said += &format!("; longest has {} bytes", self.longest);
            }
            if self.multi {
                let _ = self.put(said.as_bytes());
            } else {
                self.out.line(said);
            }
        }
    }

    fn line(&mut self, number: usize, line: &[u8]) -> Put {
        self.longest = self.longest.max(line.len());
        if matches!(self.mode, Mode::Py | Mode::Rs | Mode::Js) && line.first().is_some_and(|&c| !space(c) && c != b'}' && c != b')') {
            self.flush();
            self.emit_pending()?;
            if self.truncated || self.stop_all {
                return if self.multi { Ok(()) } else { Err(Full) };
            }
            self.inside = re!(r"^(@[^ ]+ )*(export\s+)?(default\s+)?(abstract\s+)?class\s").is_match(line)
                || (self.mode == Mode::Rs && re!(r"^(pub(\([^)]*\))?\s+)?(unsafe\s+)?(impl|trait)[\s<]").is_match(line));
            self.contract = self.inside && re!(r"^(pub(\([^)]*\))?\s+)?(unsafe\s+)?(trait[\s<]|impl\b.*\sfor\s)").is_match(line);
            self.margin = None;
            self.js_obj = false;
            self.js_obj_margin.clear();
            self.js_in_fn = false;
            self.js_fn_margin.clear();
        }
        let indent = indent_of(line);
        let indented = indent > 0 && indent < line.len();
        if self.inside && indented {
            self.member(number, line, indent);
            return Ok(());
        }
        if number == 1 && self.mode == Mode::Generic && line.starts_with(b"#!") && line[2..].windows(2).any(|two| two == b"sh") {
            self.mode = Mode::Sh;
        }
        let found = match self.mode {
            Mode::Md => return self.markdown(number, line),
            Mode::Rs => re!(
                r#"^(pub(\([^)]*\))?\s+)?(async\s+|const\s+|unsafe\s+|extern\s+("[^"]*"\s+)?)?(fn|struct|enum|trait|impl|mod|type|const|static|macro_rules!)[\s<]"#
            )
            .is_match(line),
            Mode::Py => re!(r"^(async\s+)?(def|class)\s+[A-Za-z_]").is_match(line),
            Mode::Go => re!(r"^(package|func|type|const|var)\s+").is_match(line),
            Mode::Js => return self.script(number, line, indent),
            Mode::Sh => return self.shell(number, line, indent),
            Mode::Generic => {
                heading(line)
                    || re!(r"^(pub(\([^)]*\))?\s+)?(async\s+)?(fn|func|def|class|struct|enum|trait|impl|interface|type|mod|export)\s+").is_match(line)
                    || re!(r"^[A-Za-z_][A-Za-z0-9_]*\s*\(\)\s*\{").is_match(line)
            }
        };
        if found {
            self.emit(number, line)?;
        }
        Ok(())
    }

    /// A line in a class: a method at the margin of its first line adds its name.
    fn member(&mut self, number: usize, line: &[u8], indent: usize) {
        if *self.margin.get_or_insert_with(|| line[..indent].to_vec()) != line[..indent] {
            return;
        }
        let mut rest = &line[indent..];
        match self.mode {
            Mode::Py => match after(re!(r"^(async\s+)?def\s+"), rest) {
                Some(name) => rest = name,
                None => return,
            },
            Mode::Rs => match after(re!(r#"^(pub(\([^)]*\))?\s+)?(default\s+)?(const\s+)?(async\s+)?(unsafe\s+)?(extern\s+"[^"]*"\s+)?fn\s+"#), rest) {
                Some(name) => rest = name,
                None => return,
            },
            _ => {
                while let Some(left) = after(re!(r"^(public|private|protected|static|override|abstract|readonly|async|get|set)\s+"), rest) {
                    rest = left;
                }
                rest = without_star(rest);
                // `name(` or `name<T>(`.
                if !re!(r"^[\#A-Za-z_$][A-Za-z0-9_$]*\s*(<[^(]*>)?\(").is_match(rest) || trim_end(rest).ends_with(b";") {
                    return;
                }
            }
        }
        let Some(name) = name_of(rest) else { return };
        if self.found.is_some() {
            if !self.contract {
                self.define(number, name, false);
            }
            return;
        }
        self.members.extend_from_slice(if self.members.is_empty() { b"    " } else { b", " });
        self.members.extend_from_slice(number.to_string().as_bytes());
        self.members.push(b' ');
        self.members.extend_from_slice(name);
    }

    fn markdown(&mut self, number: usize, line: &[u8]) -> Put {
        if let Some(found) = re!(r"^ ? ? ?(```+|~~~+)").find(line) {
            let mark = &found.as_bytes()[found.as_bytes().iter().take_while(|&&c| c == b' ').count()..];
            match &self.fence {
                None => self.fence = Some(mark.to_vec()),
                Some(fence) if mark.starts_with(fence) && line[found.end()..].iter().all(|&c| c == b' ' || c == b'\t') => self.fence = None,
                Some(_) => {}
            }
        } else if self.fence.is_none() && heading(line) {
            self.emit(number, line)?;
        }
        Ok(())
    }

    /// JavaScript and TypeScript. In a top-level object, its functions and the ones inside them are named too.
    fn script(&mut self, number: usize, line: &[u8], indent: usize) -> Put {
        if !self.inside && self.js_obj {
            if closes(line) {
                self.emit_pending()?;
                self.js_obj = false;
                self.js_obj_margin.clear();
                self.js_in_fn = false;
                self.js_fn_margin.clear();
            } else if indent > 0 && indent < line.len() {
                self.property(number, line, indent)?;
            }
            return Ok(());
        }
        if re!(r"^(export\s+)?(default\s+)?(async\s+|abstract\s+)?(function|class|interface|type|enum)\s+").is_match(line)
            || re!(r"^(export\s+)?const\s+[A-Za-z_$][A-Za-z0-9_$]*\s*=\s*(async\s*)?(<[^>]*>\s*)?(\(|function(\s|\()|[A-Za-z_$][A-Za-z0-9_$]*\s*=>)")
                .is_match(line)
        {
            self.emit(number, line)?;
        } else if re!(r"^(export\s+)?default\s+([A-Za-z_$][A-Za-z0-9_$.]*\()?\s*\{\s*$").is_match(line)
            || re!(r"^(export\s+)?(const|let|var)\s+[A-Za-z_$][A-Za-z0-9_$]*\s*=\s*([A-Za-z_$][A-Za-z0-9_$.]*\()?\s*\{\s*$").is_match(line)
        {
            self.emit(number, line)?;
            self.js_obj = true;
            self.js_obj_margin.clear();
            self.js_in_fn = false;
            self.js_fn_margin.clear();
        }
        Ok(())
    }

    fn property(&mut self, number: usize, line: &[u8], indent: usize) -> Put {
        let (margin, body) = line.split_at(indent);
        if self.js_obj_margin.is_empty() {
            self.js_obj_margin = margin.to_vec();
        }
        let at_margin = margin == self.js_obj_margin;
        if self.js_in_fn {
            if at_margin && closes(body) {
                self.emit_pending()?;
                self.js_in_fn = false;
                self.js_fn_margin.clear();
                return Ok(());
            }
            if margin.len() > self.js_obj_margin.len() {
                return self.local(number, line, indent);
            }
        }
        if !at_margin {
            return Ok(());
        }
        let opens = trim_end(body).ends_with(b"{");
        let value = re!(r"^[A-Za-z_$][A-Za-z0-9_$]*\s*:\s*(async\s*)?(<[^>]*>\s*)?(\(|function(\s|\()|[A-Za-z_$][A-Za-z0-9_$]*\s*=>)").is_match(body);
        let method = !value && {
            let rest = without_star(after(re!(r"^(async|get|set)\s+"), body).unwrap_or(body));
            // Narrower than for a class: no private names, and no `>` among the type's arguments.
            re!(r"^[A-Za-z_$][A-Za-z0-9_$]*\s*(<[^>]*>)?\(").is_match(rest)
                && !trim_end(rest).ends_with(b";")
                && name_of(rest).is_some_and(|name| {
                    let keywords = ["if", "for", "while", "switch", "catch", "else", "try", "finally", "with", "do", "return", "throw", "new", "case", "default"];
                    !keywords.iter().any(|word| word.as_bytes() == name)
                })
        };
        if value || method {
            self.emit(number, line)?;
            if opens {
                self.js_in_fn = true;
                self.js_fn_margin.clear();
            }
        }
        Ok(())
    }

    /// A line in the body of such a function: a function at its first margin, with the lines it spans.
    fn local(&mut self, number: usize, line: &[u8], indent: usize) -> Put {
        let (margin, body) = line.split_at(indent);
        if self.js_fn_margin.is_empty() {
            self.js_fn_margin = margin.to_vec();
        }
        if margin != self.js_fn_margin {
            return Ok(());
        }
        if closes(body) {
            if let Some((start, first)) = self.pending.take() {
                return self.put(&text(&[format!("{start}-{number}: ").as_bytes(), &first]));
            }
        }
        let assigned = re!(r"^const\s+[A-Za-z_$][A-Za-z0-9_$]*\s*=\s*(async\s*)?(<[^>]*>\s*)?(\(|function(\s|\()|[A-Za-z_$][A-Za-z0-9_$]*\s*=>)").is_match(body)
            && (body.windows(2).any(|two| two == b"=>") || re!(r"=\s*(async\s*)?function(\s|\()").is_match(body) || trim_end(body).ends_with(b"("));
        if assigned || re!(r"^(async\s+)?function\*?\s+[A-Za-z_$][A-Za-z0-9_$]*\s*(<[^>]*>)?\(").is_match(body) {
            self.emit_pending()?;
            if trim_end(body).ends_with(b"{") {
                self.pending = Some((number, line.to_vec()));
            } else {
                self.emit(number, line)?;
            }
        }
        Ok(())
    }

    fn shell(&mut self, number: usize, line: &[u8], indent: usize) -> Put {
        // A top-level case is how scripts name their subcommands.
        if re!(r"^case\s.*\sin\s*$").is_match(line) {
            self.arms = true;
            self.margin = None;
            return Ok(());
        }
        if line.starts_with(b"esac") {
            self.arms = false;
            return Ok(());
        }
        if self.arms {
            if let Some(arm) = re!(r"^\s*[A-Za-z_-][A-Za-z0-9_ |-]*\)").find(line) {
                if *self.margin.get_or_insert_with(|| line[..indent].to_vec()) == line[..indent] {
                    self.emit(number, arm.as_bytes())?;
                }
                return Ok(());
            }
        }
        if re!(r"^[A-Za-z_][A-Za-z0-9_]*\s*\(\)").is_match(line) || re!(r"^function\s+[A-Za-z_][A-Za-z0-9_]*").is_match(line) {
            self.emit(number, line)?;
        }
        Ok(())
    }
}
