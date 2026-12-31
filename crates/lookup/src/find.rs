//! `agent find`: bounded matches, as rg finds them.

use super::format::Format;
use super::index::Learn;
use super::search::{decode, Filter, Found, Matcher};
use super::view::{join, Kind, View};
use super::walk::{self, Rules, Walk};
use super::{missing, text, Ctx};
use ignore::overrides::{Override, OverrideBuilder};
use std::sync::atomic::{AtomicUsize, Ordering};

const BATCH: usize = 1024;
/// A search that has more files than this to make filters of does it alone, so that others need not read them too.
const MANY_UNKNOWN: usize = 64;
/// The largest file that is read in a search of folders, and one given by its name: it stands in memory whole, one for
/// each thread. A search of the whole disk once took 15 GB.
const LARGEST: usize = 16 << 20;
const LARGEST_NAMED: usize = 128 << 20;
/// So many files that could not be read are told.
const TOLD: usize = 20;

#[derive(Default)]
struct Options {
    pattern: Vec<u8>,
    patterns: Vec<Vec<u8>>,
    /// The grouped options as given, each as " -x".
    flags: String,
    counts: bool,
    no_ignore: bool,
    globs: Vec<Vec<u8>>,
    before: u64,
    after: u64,
    paths: Vec<Vec<u8>>,
    missed: bool,
}

fn has(word: &[u8], c: u8) -> bool {
    word.contains(&c)
}

fn parse(ctx: &mut Ctx, args: &[Vec<u8>]) -> Result<Options, i32> {
    if args.is_empty() {
        return Err(super::usage(ctx));
    }
    let mut o = Options::default();
    let mut words = args.iter().cloned();
    let fail = |ctx: &mut Ctx, parts: &[&[u8]]| {
        ctx.out.error(text(parts));
        Err::<Options, i32>(2)
    };
    while let Some(arg) = words.next() {
        let none = o.pattern.is_empty() && o.patterns.is_empty();
        if arg == b"-e" {
            match words.next() {
                Some(pattern) if !pattern.is_empty() => o.patterns.push(pattern),
                _ => return fail(ctx, &[b"agent: -e needs a non-empty pattern"]),
            }
            continue;
        }
        if arg.len() >= 2 && arg[0] == b'-' && b"ABC".contains(&arg[1]) && arg.get(2).is_none_or(u8::is_ascii_digit) {
            let mut value = arg[2..].to_vec();
            if value.is_empty() {
                let Some(next) = words.next() else { return fail(ctx, &[b"agent: ", &arg, b" needs a number"]) };
                value = next;
            }
            if value.is_empty() || value.len() > 3 || !value.iter().all(u8::is_ascii_digit) {
                return fail(ctx, &[b"agent: ", &arg, b" needs a number up to 999"]);
            }
            let number = value.iter().fold(0, |n, &c| n * 10 + u64::from(c - b'0'));
            match arg[1] {
                b'A' => o.after = number,
                b'B' => o.before = number,
                _ => (o.after, o.before) = (number, number),
            }
            continue;
        }
        if arg.len() >= 2 && arg[0] == b'-' && arg[1..].iter().all(|c| b"EFHIRchilnrwu".contains(c)) {
            // Grouped as in grep. Those not named here are what find does anyway.
            let rest = &arg[1..];
            for (letter, flag) in [(b'i', " -i"), (b'F', " -F"), (b'w', " -w")] {
                if has(rest, letter) {
                    o.flags.push_str(flag);
                }
            }
            o.counts |= has(rest, b'c') || has(rest, b'l');
            o.no_ignore |= has(rest, b'u');
            continue;
        }
        match arg.as_slice() {
            b"--no-ignore" => {
                o.no_ignore = true;
                continue;
            }
            b"--glob" | b"--include" | b"--path" | b"--scope" => {
                if none && words.len() < 2 {
                    o.pattern = arg;
                    continue;
                }
                let Some(value) = words.next() else { return fail(ctx, &[b"agent: ", &arg, b" needs a value"]) };
                if arg == b"--path" || arg == b"--scope" {
                    o.paths.push(value);
                } else if !value.is_empty() {
                    o.globs.push(value);
                }
                continue;
            }
            b"-g" => {
                let Some(value) = words.next() else { return fail(ctx, &[b"agent: -g needs a value"]) };
                if !value.is_empty() {
                    o.globs.push(value);
                }
                continue;
            }
            b"--" => {
                if none {
                    if let Some(pattern) = words.next() {
                        o.pattern = pattern;
                    }
                }
                o.paths.extend(words.by_ref());
                break;
            }
            _ => {}
        }
        if let Some(glob) = arg.strip_prefix(b"--glob=").or_else(|| arg.strip_prefix(b"--include=")) {
            if !glob.is_empty() {
                o.globs.push(glob.to_vec());
            }
            continue;
        }
        if arg.starts_with(b"--") && none {
            // An unknown leading --word is more likely the text to look for.
            o.pattern = arg;
            continue;
        }
        if o.pattern.is_empty() && o.patterns.is_empty() {
            if arg.is_empty() {
                return fail(ctx, &[b"agent: pattern must not be empty"]);
            }
            o.pattern = arg;
        } else if ctx.view.exists(&arg) {
            o.paths.push(arg);
        } else if arg.first() == Some(&b'-') {
            return fail(ctx, &[b"agent: unsupported option: ", &arg, b"; find takes -e PATTERN -i -F -w -l -u -A N -B N -C N -g GLOB"]);
        } else if has(&arg, b'*') || has(&arg, b'?') {
            let glob = arg.strip_prefix(b"./").unwrap_or(&arg);
            if !glob.is_empty() {
                o.globs.push(glob.to_vec());
            }
        } else {
            o.missed = true;
            missing(ctx, "path", &arg);
        }
    }
    if o.pattern.is_empty() && o.patterns.is_empty() {
        return fail(ctx, &[b"agent: pattern must not be empty"]);
    }
    Ok(o)
}

pub fn overrides(ctx: &Ctx, globs: impl IntoIterator<Item = Vec<u8>>) -> Result<Override, String> {
    let mut builder = OverrideBuilder::new(super::view::os(&ctx.view.at));
    for glob in globs {
        builder.add(&String::from_utf8_lossy(&glob)).map_err(|why| why.to_string())?;
    }
    builder.build().map_err(|why| why.to_string())
}

/// One file to search.
struct File {
    path: Vec<u8>,
    /// Given by name: rg reads those in another way.
    direct: bool,
    /// Where to keep a filter of what is read.
    learn: Option<Learn>,
}

enum Searched {
    Read(Found),
    Failed(String),
    Large,
    Skipped,
}

fn look(view: &View, matcher: &Matcher, file: &File, data: &mut Vec<u8>, seen: &mut Vec<u64>) -> Searched {
    data.clear();
    data.shrink_to(1 << 20);
    match view.open(&file.path).and_then(|open| super::view::read_all(&open, data, if file.direct { LARGEST_NAMED } else { LARGEST })) {
        Ok(true) => {}
        Ok(false) => return Searched::Large,
        Err(why) => return Searched::Failed(format!("{} (os error {})", super::reason(&why), why.raw_os_error().unwrap_or(0))),
    }
    decode(data);
    if let Some(learn) = &file.learn {
        if seen.is_empty() {
            *seen = Filter::scratch();
        }
        learn.keep(Filter::new(data, seen));
    }
    let found = matcher.search(data, file.direct);
    if found.count == 0 && !found.binary {
        Searched::Skipped
    } else {
        Searched::Read(found)
    }
}

/// Searches the files, on several threads where some are free. The answers come in the order of the files.
fn search_all(ctx: &Ctx, matcher: &Matcher, files: &[File]) -> Vec<Searched> {
    let helpers = if files.len() > 16 { ctx.take(files.len() / 16) } else { 0 };
    let next = AtomicUsize::new(0);
    let view = &ctx.view;
    let work = || {
        let (mut data, mut seen) = (Vec::new(), Vec::new());
        let mut done = Vec::new();
        loop {
            let at = next.fetch_add(1, Ordering::Relaxed);
            let Some(file) = files.get(at) else { return done };
            done.push((at, look(view, matcher, file, &mut data, &mut seen)));
        }
    };
    let mut all = std::thread::scope(|scope| {
        let others: Vec<_> = (0..helpers).map(|_| scope.spawn(work)).collect();
        let mut all = work();
        for other in others {
            all.extend(other.join().unwrap_or_default());
        }
        all
    });
    ctx.give(helpers);
    all.sort_unstable_by_key(|(at, _)| *at);
    all.into_iter().map(|(_, found)| found).collect()
}

struct Outcome {
    /// 0 matched, 1 nothing matched.
    code: i32,
    errors: Vec<u8>,
}

fn search(ctx: &mut Ctx, o: &Options, paths: &[Vec<u8>], single: bool) -> Outcome {
    let mut errors = Vec::new();
    let nothing = |errors: Vec<u8>| Outcome { code: 1, errors };
    let mut patterns = o.patterns.clone();
    if !o.pattern.is_empty() {
        patterns.push(o.pattern.clone());
    }
    let set = |flag| o.flags.contains(flag);
    let globs = o.globs.iter().cloned().chain([b"!.git".to_vec()]);
    let overrides = match overrides(ctx, if single { Vec::new() } else { globs.collect() }) {
        Ok(overrides) => overrides,
        Err(why) => return nothing(format!("rg: {why}\n").into_bytes()),
    };
    let matcher = match Matcher::new(&patterns, set("-F"), set("-i"), set("-w")) {
        Ok(matcher) => matcher,
        Err(why) => return nothing(format!("rg: {why}\n").into_bytes()),
    };

    let direct = paths.len() <= 10 && paths.iter().all(|path| !ctx.view.is_folder(path));
    let mut files = Vec::new();
    let mut learning = None;
    for path in paths {
        if !ctx.view.is_folder(path) {
            files.push(File { path: path.clone(), direct, learn: None });
            continue;
        }
        if !o.no_ignore {
            if let Some(cached) = ctx.cached(path) {
                let before = files.len();
                let pick = |files: &mut Vec<File>| {
                    let filters = cached.filters();
                    let globs = (!o.globs.is_empty()).then_some(&overrides);
                    cached.list(path, globs, true, &|node| filters.candidate(node, &matcher), &mut |name, learn| files.push(File { path: name.to_vec(), direct: false, learn }))
                };
                let unknown = |files: &[File]| files.iter().filter(|file| file.learn.is_some()).count() > MANY_UNKNOWN;
                let mut listed = pick(&mut files);
                if listed && learning.is_none() && unknown(&files[before..]) {
                    let turn = cached.learning();
                    // Another may have made them while this one waited.
                    files.truncate(before);
                    listed = pick(&mut files);
                    learning = unknown(&files[before..]).then_some(turn);
                }
                if listed {
                    continue;
                }
                files.truncate(before);
            }
        }
        let mut rules = if o.no_ignore { Rules::none() } else { Rules::above(&ctx.view, &ctx.env, path) };
        let how = Walk { no_ignore: o.no_ignore, only: Some((&overrides, true, path)), before: None };
        let tree = walk::walk(&ctx.view, path, &mut rules, &how, None);
        if tree.over {
            return nothing(walk::too_many(path));
        }
        for (failed, why) in tree.failed.iter().take(TOLD) {
            let failed = if failed.is_empty() { path.clone() } else { join(path, failed) };
            errors.extend(text(&[b"rg: ", &failed, b": ", why.as_bytes(), b"\n"]));
        }
        list(&tree, 0, &mut path.clone(), &mut |path| files.push(File { path, direct: false, learn: None }));
    }

    let single = if single { Some(paths[0].as_slice()) } else { None };
    let mut format = Format::new(single, o.counts, o.before, o.after);
    let (mut large, mut failed) = (Vec::new(), 0);
    'all: for batch in files.chunks(BATCH) {
        for (file, found) in batch.iter().zip(search_all(ctx, &matcher, batch)) {
            match found {
                Searched::Skipped => {}
                Searched::Large => large.push(&file.path),
                Searched::Failed(_) if failed >= TOLD => {}
                Searched::Failed(why) => {
                    failed += 1;
                    errors.extend(text(&[b"rg: ", &file.path, b": ", why.as_bytes(), b"\n"]));
                }
                Searched::Read(found) => {
                    let name = single.is_none().then_some(file.path.as_slice());
                    if (found.count > 0 && !found.rows.is_empty()) && !format.file(name, found.rows, found.count) {
                        break 'all;
                    }
                    if found.binary {
                        format.binary(&file.path);
                    }
                }
            }
        }
    }
    drop(learning);
    let matched = format.finish(&ctx.view, &mut ctx.out);
    if let Some(first) = large.first() {
        let more = if large.len() > 1 { format!(", +{} more", large.len() - 1) } else { String::new() };
        let (most, how) = if direct { (LARGEST_NAMED >> 20, "read it with awk") } else { (LARGEST >> 20, "to search one, name the file itself") };
        ctx.out.line(text(&[format!("... [over {most} MB, not searched: ").as_bytes(), first, more.as_bytes(), b"; ", how.as_bytes(), b"]"]));
    }
    Outcome { code: if matched { 0 } else { 1 }, errors }
}

/// Every file below a node, in order.
pub fn list(tree: &walk::Tree, node: usize, path: &mut Vec<u8>, each: &mut impl FnMut(Vec<u8>)) {
    for child in tree.children(node) {
        let kind = tree.nodes[child].kind;
        if kind != Some(Kind::File) && kind != Some(Kind::Folder) {
            continue;
        }
        let length = path.len();
        let name = tree.name(child);
        if path.last() != Some(&b'/') {
            path.push(b'/');
        }
        path.extend_from_slice(name);
        if kind == Some(Kind::File) {
            each(path.clone());
        } else {
            list(tree, child, path, each);
        }
        path.truncate(length);
    }
}

pub fn run(ctx: &mut Ctx, args: &[Vec<u8>]) -> i32 {
    let mut o = match parse(ctx, args) {
        Ok(o) => o,
        Err(code) => return code,
    };
    for path in &o.paths {
        let Some(found) = ctx.view.meta(path) else {
            missing(ctx, "path", path);
            return 1;
        };
        let device = path.starts_with(b"/dev/") || path.starts_with(b"/proc/");
        if !device && found.kind == Kind::Other {
            ctx.out.error(text(&[b"agent: not a regular file: ", path]));
            return 1;
        }
    }
    let named = o.paths.len();
    if o.paths.is_empty() {
        // Never widen a search whose named path is missing.
        if o.missed {
            return 1;
        }
        o.paths.push(b".".to_vec());
    }
    let paths = o.paths.clone();
    let single = paths.len() == 1 && !ctx.view.is_folder(&paths[0]);
    let mut found = search(ctx, &o, &paths, single);
    if found.code == 1 && o.patterns.is_empty() {
        // Text such as "call(" is not a regex, and grep habits write alternatives as \|.
        let mut retry = None;
        let mut cause = Vec::new();
        if !found.errors.is_empty() {
            let said = String::from_utf8_lossy(&found.errors).to_lowercase();
            if ["regex parse error", "unmatched", "invalid", "missing"].iter().any(|word| said.contains(word)) {
                cause = found.errors.clone();
                o.flags.push_str(" -F");
                retry = Some("not a valid regex; searched for the literal text");
            }
        } else {
            let line = [o.flags.as_bytes(), b" ", &o.pattern].concat();
            let fixed = line.windows(2).position(|w| w == b"-F");
            match fixed {
                Some(at) if line[at + 2..].iter().any(|&c| c == b'\\' || c == b'|') => {
                    o.flags = o.flags.replace("-F", "");
                    retry = Some("these are regex matches; the literal text of -F is absent");
                }
                Some(_) => {}
                None if line.windows(2).any(|w| w == b"\\|") => {
                    let mut pattern = Vec::new();
                    let mut bytes = o.pattern.iter().copied().peekable();
                    while let Some(c) = bytes.next() {
                        if c == b'\\' && bytes.peek() == Some(&b'|') {
                            continue;
                        }
                        pattern.push(c);
                    }
                    o.pattern = pattern;
                    retry = Some("no literal |; searched with \\| read as |");
                }
                None => {}
            }
        }
        if let Some(retry) = retry {
            found = search(ctx, &o, &paths, single);
            if found.code == 0 {
                ctx.out.line(format!("agent: {retry}"));
            } else if !cause.is_empty() {
                while cause.last() == Some(&b'\n') {
                    cause.pop();
                }
                ctx.out.error(cause);
                return 2;
            }
        }
    }
    if !found.errors.is_empty() {
        found.errors.pop();
        ctx.out.error(found.errors);
        return 2;
    }
    if found.code != 0 {
        if single {
            ctx.out.error("agent: no matches");
        } else {
            ctx.out.error("agent: no matches; gitignored files skipped (pass -u or explicit path)");
        }
        if !o.pattern.is_empty() && ctx.view.exists(&o.pattern) && (named == 0 || (named == 1 && paths[0] == b".")) {
            ctx.out.error(text(&[b"note: '", &o.pattern, b"' is an existing path; usage: agent find REGEX [PATH...]"]));
        }
        return found.code;
    }
    i32::from(o.missed)
}
