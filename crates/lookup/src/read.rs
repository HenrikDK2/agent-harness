//! `agent read`: bounded lines from one or more files. Only what is shown is kept in memory, and a file is read
//! only up to the last line that is asked for.

use super::view::Kind;
use super::{require_file, usage, Ctx, MAX_BYTES, MAX_LINES};
use std::ffi::OsStr;
use std::fs::File;
use std::io::{Read, Seek};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

const USAGE: &str = "agent read FILE [A-B] | read FILE:A-B OTHER:C-D";

pub fn run(ctx: &mut Ctx, args: &[Vec<u8>]) -> i32 {
    if args.iter().take_while(|a| a.as_slice() != b"--").any(|a| a == b"-h" || a == b"--help") {
        ctx.out.line(USAGE);
        ctx.out.line("  Example: agent read README.md 1-20");
        return 0;
    }
    let mut args = args.to_vec();
    if args.is_empty() {
        return usage(ctx);
    }
    if args[0] == b"--" {
        // Preserve an existing file named "--", including a directly adjoining range.
        if !ctx.view.exists(b"--") || (args.len() > 1 && !is_span(ctx, &args[1])) {
            args.remove(0);
        }
        if args.is_empty() {
            ctx.out.error(format!("usage: {USAGE}"));
            return 2;
        }
    } else if args[0].starts_with(b"-") && !ctx.view.exists(&args[0]) {
        ctx.out.error([b"agent: unsupported option: ", args[0].as_slice(), b"; usage: ", USAGE.as_bytes()].concat());
        return 2;
    }
    // 10:20 and 10,20 mean 10-20; a lone 10 means from there on.
    if args.len() > 1 && !ctx.view.exists(&args[1]) {
        if let Some(span) = span_of(&args[1], args.len() == 2) {
            args[1] = span;
        }
    }
    // A-B belongs to the file before it: FILE A-B C-D, FILE A-B OTHER C-D, FILE A-B OTHER:C-D.
    if args.len() > 2 {
        let (mut spans, mut files) = (false, 0);
        for operand in &args {
            if operand.starts_with(b"-") && !ctx.view.exists(operand) {
                spans = false;
                break;
            }
            if is_span(ctx, operand) {
                spans = true;
            } else {
                files += 1;
            }
        }
        if spans {
            if files == 1 && !require_file(ctx, &args[0]) {
                return 1;
            }
            let joined = join_spans(ctx, &args);
            return many(ctx, &joined);
        }
    }
    let mut several = !ctx.view.exists(&args[0]) && ranged(&args[0]).is_some();
    if !several && args.len() > 1 {
        let second = &args[1];
        several = if ranged(second).is_some() {
            true
        } else if second.starts_with(b"-") {
            false
        } else if second.ends_with(b"-") {
            ctx.view.exists(second)
        } else {
            second.iter().any(|c| !c.is_ascii_digit() && *c != b'-')
        };
    }
    if several {
        return many(ctx, &args);
    }
    one(ctx, args)
}

/// Where the last ":" with a digit after it stands.
fn ranged(word: &[u8]) -> Option<usize> {
    word.windows(2).rposition(|w| w[0] == b':' && w[1].is_ascii_digit())
}

/// The name without what looks like a range, unless it exists as it is.
fn bare<'a>(ctx: &Ctx, word: &'a [u8]) -> &'a [u8] {
    match ranged(word) {
        Some(at) if !ctx.view.exists(word) => &word[..at],
        _ => word,
    }
}

fn is_span(ctx: &Ctx, word: &[u8]) -> bool {
    word.first().is_some_and(u8::is_ascii_digit)
        && word.iter().all(|c| c.is_ascii_digit() || *c == b'-')
        && word.iter().filter(|&&c| c == b'-').count() == 1
        && !ctx.view.exists(word)
}

fn span_of(word: &[u8], alone: bool) -> Option<Vec<u8>> {
    let separator = |c: &u8| *c == b':' || *c == b',';
    if !word.iter().all(|c| c.is_ascii_digit() || separator(c)) || word.first().is_some_and(separator) {
        return None;
    }
    match word.iter().filter(|c| separator(c)).count() {
        0 => alone.then(|| [word, b"-"].concat()),
        1 => Some(word.iter().map(|c| if separator(c) { b'-' } else { *c }).collect()),
        _ => None,
    }
}

fn join_spans(ctx: &Ctx, args: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let mut joined = Vec::new();
    let (mut file, mut unread): (&[u8], &[u8]) = (b"", b"");
    for operand in args {
        if !file.is_empty() && is_span(ctx, operand) {
            if !unread.is_empty() && unread != file {
                joined.push(unread.to_vec());
            }
            joined.push([file, b":", operand].concat());
            unread = b"";
            continue;
        }
        if !unread.is_empty() {
            joined.push(unread.to_vec());
        }
        unread = operand;
        file = bare(ctx, operand);
    }
    if !unread.is_empty() {
        joined.push(unread.to_vec());
    }
    joined
}

/// The lines of an open file, a block at a time.
struct Lines {
    file: File,
    block: Box<[u8]>,
    from: usize,
    to: usize,
}

struct Line {
    bytes: u64,
    binary: bool,
}

impl Lines {
    fn new(file: File) -> Lines {
        Lines { file, block: vec![0; 1 << 16].into_boxed_slice(), from: 0, to: 0 }
    }

    /// False at the end of the file.
    fn fill(&mut self) -> bool {
        if self.from == self.to {
            self.from = 0;
            self.to = loop {
                match self.file.read(&mut self.block) {
                    Err(why) if why.kind() == std::io::ErrorKind::Interrupted => {}
                    got => break got.unwrap_or(0),
                }
            };
        }
        self.from < self.to
    }

    /// Passes up to `want` lines: how many it passed, and whether the one after them holds binary data.
    fn skip(&mut self, want: u64) -> (u64, bool) {
        let (mut rows, mut begun) = (0, false);
        while rows < want {
            if !self.fill() {
                return (rows + u64::from(begun), false);
            }
            let chunk = &self.block[self.from..self.to];
            let nul = memchr::memchr(0, chunk);
            let mut used = 0;
            for end in memchr::memchr_iter(b'\n', chunk) {
                if nul.is_some_and(|nul| nul < end) {
                    return (rows, true);
                }
                rows += 1;
                used = end + 1;
                if rows == want {
                    break;
                }
            }
            if rows == want {
                self.from += used;
                break;
            }
            if nul.is_some() {
                return (rows, true);
            }
            begun = used < chunk.len();
            self.from = self.to;
        }
        (rows, false)
    }

    /// The next line. `kept` gets its bytes from `start` on, `most` of them at most.
    fn next(&mut self, start: u64, most: usize, kept: &mut Vec<u8>) -> Option<Line> {
        kept.clear();
        if !self.fill() {
            return None;
        }
        let mut line = Line { bytes: 0, binary: false };
        while self.fill() {
            let chunk = &self.block[self.from..self.to];
            let end = memchr::memchr(b'\n', chunk);
            let part = &chunk[..end.unwrap_or(chunk.len())];
            if memchr::memchr(0, part).is_some() {
                line.binary = true;
                return Some(line);
            }
            let skipped = start.saturating_sub(line.bytes).min(part.len() as u64) as usize;
            let taken = (part.len() - skipped).min(most - kept.len());
            kept.extend_from_slice(&part[skipped..skipped + taken]);
            line.bytes += part.len() as u64;
            self.from += part.len();
            if end.is_some() {
                self.from += 1;
                break;
            }
        }
        Some(line)
    }
}

/// A number of any length, held at the largest that fits.
fn number(digits: &[u8]) -> u64 {
    digits.iter().take_while(|c| c.is_ascii_digit()).fold(0u64, |n, c| n.saturating_mul(10).saturating_add(u64::from(c - b'0')))
}

fn positive(word: &[u8]) -> bool {
    word.iter().all(u8::is_ascii_digit) && word.iter().any(|&c| c != b'0')
}

/// Which lines show their number: the first and each fifth. On every line they are a tenth of what a reader pays for.
/// An empty line shows none.
#[derive(Default)]
struct Numbers {
    next: u64,
}

impl Numbers {
    fn before(&mut self, row: u64, empty: bool) -> String {
        if empty || row < self.next {
            return String::new();
        }
        self.next = row - row % 5 + 5;
        format!("{row}: ")
    }
}

/// Adds to a number written in digits, without a limit on its length.
fn added(digits: &[u8], mut more: u64) -> Vec<u8> {
    let mut sum = digits.to_vec();
    for digit in sum.iter_mut().rev() {
        more += u64::from(*digit - b'0');
        *digit = b'0' + (more % 10) as u8;
        more /= 10;
    }
    if more > 0 {
        sum.splice(0..0, more.to_string().into_bytes());
    }
    sum
}

/// One file, with a start and an end: `FILE [A-B] [--column N]` or `FILE A B`.
fn one(ctx: &mut Ctx, mut args: Vec<Vec<u8>>) -> i32 {
    let mut column = 1;
    if args.len() > 2 && args[args.len() - 2] == b"--column" {
        let last = &args[args.len() - 1];
        if !positive(last) {
            ctx.out.error("agent: column must be a positive integer");
            return 2;
        }
        column = number(last);
        args.truncate((args.len() - 2).min(3));
    }
    if args.len() > 3 {
        return usage(ctx);
    }
    let file = args[0].clone();
    let (start, end): (&[u8], Option<&[u8]>) = match args.len() {
        1 => (b"1", None),
        2 => {
            let range = &args[1];
            let Some(dash) = memchr::memchr(b'-', range) else {
                ctx.out.error([b"agent: expected start end or start-end range, got: ", range.as_slice()].concat());
                return usage(ctx);
            };
            let end = &range[dash + 1..];
            if end.contains(&b'-') {
                ctx.out.error([b"agent: invalid range: ", range.as_slice()].concat());
                return 2;
            }
            (&range[..dash], (!end.is_empty()).then_some(end))
        }
        _ => (&args[1], Some(&args[2])),
    };
    if !require_file(ctx, &file) {
        return 1;
    }
    if !positive(start) || end.is_some_and(|end| !positive(end)) {
        ctx.out.error("agent: start and end must be positive integers");
        return 2;
    }
    shown(ctx, &file, start, end, column)
}

fn shown(ctx: &mut Ctx, path: &[u8], raw_start: &[u8], raw_end: Option<&[u8]>, column: u64) -> i32 {
    let trim = |digits: &[u8]| digits[digits.iter().take_while(|&&c| c == b'0').count()..].to_vec();
    let start = trim(raw_start);
    let asked = raw_end.map(trim);
    let before = |a: &[u8], b: &[u8]| (a.len(), a) < (b.len(), b);
    if asked.as_ref().is_some_and(|end| before(end, &start)) {
        ctx.out.error([b"agent: end (", raw_end.unwrap_or_default(), b") must be >= start (", raw_start, b")"].concat());
        return 2;
    }
    let cap_end = added(&start, MAX_LINES as u64 - 1);
    let (end, capped) = match asked {
        Some(end) if !before(&cap_end, &end) => (end, false),
        _ => (cap_end, true),
    };
    let (first, last) = (number(&start), number(&end));
    let limit = MAX_BYTES - 130; // room for the longest trailer

    let file = match ctx.view.open(path) {
        Ok(file) => file,
        Err(_) => {
            ctx.out.error([b"agent: file not readable: ", path].concat());
            return 1;
        }
    };
    let mut lines = Lines::new(file);
    let (mut row, mut binary) = lines.skip(first - 1);
    let mut kept = Vec::new();
    let (mut bytes, mut printed, mut more) = (0, 0, false);
    let (mut short_line, mut rest) = (None, None);
    let mut numbers = Numbers::default();
    while !binary {
        let cut = if row + 1 == first { column - 1 } else { 0 };
        let Some(line) = lines.next(cut, limit, &mut kept) else { break };
        if line.binary {
            binary = true;
            break;
        }
        row += 1;
        if row > last {
            more = true;
            break;
        }
        if row == first && column > 1 && column > line.bytes {
            short_line = Some(line.bytes);
            break;
        }
        let prefix = numbers.before(row, line.bytes == 0);
        let length = if line.bytes == 0 { 0 } else { (line.bytes - cut).saturating_add(prefix.len() as u64) };
        let mut out = if length == 0 { Vec::new() } else { [prefix.as_bytes(), &kept].concat() };
        if bytes as u64 + length + 1 > limit as u64 {
            if printed == 0 {
                out.truncate(limit - 1);
                // Back up at most 3 bytes for a genuine incomplete trailing UTF-8 sequence.
                if let Some(at) = out.iter().rposition(|&c| !(0x80..0xc0).contains(&c)) {
                    let (lead, tail) = (out[at], out.len() - at);
                    let incomplete = match lead {
                        0xc2..=0xdf => tail < 2,
                        0xe0..=0xef => tail < 3,
                        0xf0..=0xf4 => tail < 4,
                        _ => false,
                    };
                    if incomplete && at > prefix.len() {
                        out.truncate(at);
                    }
                }
                let next = column.saturating_add(((out.len() - prefix.len()) as u64).max(1));
                ctx.out.line(&out);
                printed = 1;
                rest = Some(format!("line {row} has {} bytes; pass {row}- --column {next} to continue", line.bytes).into_bytes());
            } else {
                let to: &[u8] = if capped { b"" } else { &end };
                rest = Some([format!("pass {row}-").as_bytes(), to, b" to continue"].concat());
            }
            break;
        }
        ctx.out.line(&out);
        bytes += out.len() + 1;
        printed += 1;
    }

    if printed > 0 {
        note(ctx, path, first, first + printed - 1);
    }

    if binary {
        let at = row + 1;
        if printed == 0 {
            let size = size_of(ctx, path);
            ctx.out.error([format!("agent: binary file, {size} bytes: ").as_bytes(), path].concat());
            return 1;
        }
        ctx.out.line(format!("... [stopped: binary data at line {at}]"));
    } else if let Some(size) = short_line {
        ctx.out.line(format!("agent: line {first} has {size} bytes"));
    } else if let Some(rest) = rest {
        ctx.out.line([format!("... [truncated: capped at {MAX_BYTES} bytes; ").as_bytes(), &rest, b"]"].concat());
    } else if more && capped {
        let next = added(&end, 1);
        ctx.out.line([format!("... [truncated: capped at {MAX_LINES} lines; pass ").as_bytes(), &next, b" as next start]"].concat());
    } else if printed == 0 {
        ctx.out.line([b"agent: ", path, format!(" has {row} line(s) (requested ").as_bytes(), &start, b"-", &end, b")"].concat());
    }
    0
}

fn size_of(ctx: &Ctx, path: &[u8]) -> u64 {
    let Ok(mut file) = ctx.view.open(path) else { return 0 };
    match file.metadata().map(|found| found.len()) {
        Ok(0) | Err(_) => {}
        Ok(size) => return size,
    }
    // Some files of the system name no size: count them.
    let _ = file.rewind();
    std::io::copy(&mut file, &mut std::io::sink()).unwrap_or(0)
}

/// A file as a word of the next command.
fn quoted(word: &[u8]) -> Vec<u8> {
    if !word.is_empty() && word.iter().all(|c| c.is_ascii_alphanumeric() || b"._/:@%+=,-".contains(c)) {
        return word.to_vec();
    }
    let mut out = vec![b'\''];
    for &c in word {
        if c == b'\'' {
            out.extend_from_slice(b"'\\''");
        } else {
            out.push(c);
        }
    }
    out.push(b'\'');
    out
}

fn note(ctx: &Ctx, path: &[u8], from: u64, to: u64) {
    let at = Path::new(OsStr::from_bytes(&ctx.view.at));
    crate::notes::read(&at.join(OsStr::from_bytes(path)), from, to);
}

/// What several ranges share: the room that is left, and what did not fit any more.
#[derive(Default)]
struct Shared {
    bytes: usize,
    total: usize,
    failed: bool,
    header: Vec<u8>,
    /// The words of the next call, once the room is full.
    rest: Vec<Vec<u8>>,
    rest_size: usize,
    unread: usize,
}

impl Shared {
    fn say(&mut self, ctx: &mut Ctx, text: &[u8]) {
        ctx.out.line(text);
        self.bytes += text.len() + 1;
    }

    fn fail(&mut self, ctx: &mut Ctx, text: &[&[u8]]) {
        self.say(ctx, &[b"agent: ".as_slice(), &text.concat()].concat());
        self.failed = true;
        self.header.clear();
    }

    fn put_off(&mut self, word: &[u8]) {
        let word = quoted(word);
        self.rest_size += word.len() + 1;
        self.rest.push(word);
    }
}

/// Independent ranges from several files under one shared cap. Bad operands do not hide good ones.
fn many(ctx: &mut Ctx, specs: &[Vec<u8>]) -> i32 {
    let mut shared = Shared::default();
    for spec in specs {
        if !shared.rest.is_empty() {
            if shared.rest_size <= 250 {
                shared.put_off(spec);
            } else {
                shared.unread += 1;
            }
            continue;
        }
        span(ctx, &mut shared, spec);
    }
    if !shared.rest.is_empty() {
        let mut rest = Vec::new();
        for word in &shared.rest {
            rest.push(b' ');
            rest.extend_from_slice(word);
        }
        if rest.len() > 250 {
            let mut short = Vec::new();
            let mut fit = 0;
            for word in &shared.rest {
                if short.len() + word.len() + 1 > 230 {
                    break;
                }
                short.push(b' ');
                short.extend_from_slice(word);
                fit += 1;
            }
            let left = shared.rest.len() - fit + shared.unread;
            if short.is_empty() {
                short = rest[..230].to_vec();
            }
            short.extend_from_slice(format!("... (+{left} unread)").as_bytes());
            rest = short;
        }
        let cap = if shared.total >= MAX_LINES { format!("{MAX_LINES} lines") } else { format!("{MAX_BYTES} bytes") };
        ctx.out.line([format!("... [truncated: capped at {cap}; next: read").as_bytes(), &rest, b"]"].concat());
    }
    i32::from(shared.failed)
}

/// The file, opened, when it is one that can be read.
fn readable(ctx: &Ctx, path: &[u8]) -> Option<File> {
    let file = ctx.view.open(path).ok()?;
    file.metadata().ok()?.is_file().then_some(file)
}

/// One FILE or FILE:A-B among several.
fn span(ctx: &mut Ctx, shared: &mut Shared, spec: &[u8]) {
    let limit = MAX_BYTES - 300;
    // Opening a FIFO or device can wait forever.
    match ctx.view.meta(bare(ctx, spec)).map(|found| found.kind) {
        Some(Kind::Folder) => return shared.fail(ctx, &[b"directory, not a file: ", spec]),
        Some(Kind::File) | None => {}
        Some(_) => return shared.fail(ctx, &[b"not a regular file: ", spec]),
    }
    let mut path = spec;
    let mut range: &[u8] = b"";
    if let Some(colon) = memchr::memrchr(b':', spec) {
        let tail = &spec[colon + 1..];
        let digits = tail.iter().take_while(|c| c.is_ascii_digit()).count();
        let after = &tail[digits..];
        if digits > 0 && (after.is_empty() || (after[0] == b'-' && after[1..].iter().all(u8::is_ascii_digit))) {
            (path, range) = (&spec[..colon], tail);
        }
    }
    let mut file = None;
    if !range.is_empty() {
        file = readable(ctx, spec);
        if file.is_some() {
            (path, range) = (spec, b"");
        }
    }
    let Some(file) = file.or_else(|| readable(ctx, path)) else {
        return shared.fail(ctx, &[b"not a readable file: ", spec]);
    };
    // No end is 0.
    let (mut first, mut last) = (1, 0);
    if !range.is_empty() {
        let dash = memchr::memchr(b'-', range);
        first = number(&range[..dash.unwrap_or(range.len())]);
        let end = dash.map(|dash| &range[dash + 1..]);
        last = match end {
            Some(end) => number(end),
            None => first,
        };
        let zero_end = end.is_some_and(|end| !end.is_empty()) && last == 0;
        if zero_end || first < 1 || (last > 0 && last < first) {
            return shared.fail(ctx, &[b"invalid range: ", spec]);
        }
    }
    if path != shared.header {
        shared.say(ctx, &[b"@ ", crate::format::shown(path)].concat());
        shared.header = path.to_vec();
    }
    let mut lines = Lines::new(file);
    let (mut row, mut binary) = lines.skip(first - 1);
    let (mut shown, mut full, mut upto) = (false, false, 0);
    let mut numbers = Numbers::default();
    let mut kept = Vec::new();
    while !binary {
        let Some(line) = lines.next(0, limit, &mut kept) else { break };
        if line.binary {
            binary = true;
            break;
        }
        row += 1;
        if last > 0 && row > last {
            break;
        }
        let number = numbers.before(row, line.bytes == 0);
        let size = line.bytes.saturating_add(number.len() as u64 + 1);
        if (shared.bytes as u64).saturating_add(size) > limit as u64 || shared.total >= MAX_LINES {
            if size > limit as u64 && shared.total < MAX_LINES {
                let note = format!("agent: line {row} has {} bytes; read it alone", line.bytes);
                if shared.bytes + note.len() < limit {
                    shared.say(ctx, note.as_bytes());
                    shown = true;
                    shared.total += 1;
                    continue;
                }
            }
            full = true;
            let to = if last > 0 { last.to_string() } else { String::new() };
            shared.put_off(&[path, format!(":{row}-{to}").as_bytes()].concat());
            break;
        }
        if kept.is_empty() {
            shared.say(ctx, b"");
        } else {
            shared.say(ctx, &[number.as_bytes(), &kept].concat());
        }
        shown = true;
        shared.total += 1;
        upto = row;
    }
    if upto > 0 {
        note(ctx, path, first, upto);
    }
    if binary {
        row += 1;
        shared.fail(ctx, &[format!("binary data at line {row}").as_bytes()]);
    }
    if !shown && !full && row < first {
        shared.fail(ctx, &[path, format!(" has {row} line(s)").as_bytes()]);
    }
}
