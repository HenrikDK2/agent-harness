//! `agent files`: a bounded file list, as `rg --files` gives it.

use super::find::{list, overrides};
use super::format::shown;
use super::walk::{self, Rules, Walk};
use super::{missing, text, Ctx, MAX_BYTES, MAX_LINES};

pub fn run(ctx: &mut Ctx, args: &[Vec<u8>]) -> i32 {
    let mut no_ignore = false;
    let mut globs = Vec::new();
    let mut paths = Vec::new();
    let mut after = Vec::new();
    let mut words = args.iter();
    while let Some(arg) = words.next() {
        match arg.as_slice() {
            b"--" => {
                // What follows the caller's own "--" comes first.
                after = words.by_ref().filter(|word| word.as_slice() != b"--").cloned().collect();
            }
            b"-u" | b"--no-ignore" => no_ignore = true,
            b"-g" | b"--glob" => {
                let Some(glob) = words.next() else {
                    ctx.out.error(text(&[b"agent files: missing argument for ", arg]));
                    return 2;
                };
                globs.push(glob.clone());
            }
            _ => {
                if let Some(glob) = arg.strip_prefix(b"--glob=").or_else(|| arg.strip_prefix(b"-g")) {
                    globs.push(glob.to_vec());
                } else {
                    paths.push(arg.clone());
                }
            }
        }
    }
    after.append(&mut paths);
    let mut paths: Vec<Vec<u8>> = after;
    if paths.is_empty() {
        paths.push(b".".to_vec());
    }
    for path in &paths {
        if !ctx.view.exists(path) {
            missing(ctx, "path", path);
            return 1;
        }
    }
    // Allow explicitly named paths under target/, node_modules/, or __pycache__/ without needing -u.
    for path in &paths {
        let framed = [b"/", path.as_slice(), b"/"].concat();
        no_ignore |= [&b"/target/"[..], b"/node_modules/", b"/__pycache__/"].iter().any(|part| framed.windows(part.len()).any(|w| w == *part));
    }
    let skipped: &[&str] = if no_ignore { &["!.git/"] } else { &["!.git/", "!__pycache__/", "!node_modules/", "!target/"] };
    let all = skipped.iter().map(|glob| glob.as_bytes().to_vec()).chain(globs);
    let found = overrides(ctx, all.collect::<Vec<_>>());
    // All names in one piece, one to a line.
    let mut names = Vec::new();
    let take = |names: &mut Vec<u8>, name: &[u8]| {
        names.extend_from_slice(name);
        names.push(b'\n');
    };
    if let Ok(overrides) = found {
        for path in &paths {
            if !ctx.view.is_folder(path) {
                take(&mut names, path);
                continue;
            }
            if !no_ignore {
                let before = names.len();
                if ctx.cached(path).is_some_and(|cached| cached.list(path, Some(&overrides), false, &|_| Some(()), &mut |name, ()| take(&mut names, name))) {
                    continue;
                }
                names.truncate(before);
            }
            let mut rules = if no_ignore { Rules::none() } else { Rules::above(&ctx.view, &ctx.env, path) };
            let how = Walk { no_ignore, only: Some((&overrides, false, path)), before: None };
            let tree = walk::walk(&ctx.view, path, &mut rules, &how, None);
            if tree.over {
                let mut said = walk::too_many(path);
                said.pop();
                ctx.out.error(said);
                return 1;
            }
            list(&tree, 0, &mut path.clone(), &mut |name| take(&mut names, &name));
        }
    }
    let lines: Vec<&[u8]> = names.split(|&c| c == b'\n').filter(|line| line.iter().any(|&c| c != b' ' && c != b'\t')).collect();
    // Each folder is named once, with its files under it; what lies in no folder stands by itself, first.
    let mut split: Vec<(&[u8], &[u8])> = lines.into_iter().map(|line| parts(shown(line))).collect();
    split.sort_unstable();
    let (mut count, mut bytes, mut more) = (0, 0, 0);
    let mut under: &[u8] = b"";
    for (folder, name) in split {
        // A folder is named only where a file of it still fits under it.
        let head = if folder == under { 0 } else { 1 };
        let indent: &[u8] = if folder.is_empty() { b"" } else { b"  " };
        let size = head * (folder.len() + 1) + indent.len() + name.len() + 1;
        if count + head >= MAX_LINES || bytes + size > MAX_BYTES {
            more += 1;
            continue;
        }
        if head == 1 {
            ctx.out.line(folder);
            under = folder;
        }
        ctx.out.line([indent, name].concat());
        count += head + 1;
        bytes += size;
    }
    if more > 0 {
        ctx.out.line(format!("... [truncated: {more} more file(s); narrow path or pass -g GLOB]"));
    }
    0
}

/// The folder of a name, up to its last "/", and the rest.
fn parts(name: &[u8]) -> (&[u8], &[u8]) {
    let cut = memchr::memrchr(b'/', name).map_or(0, |at| at + 1);
    // "./" stays only before a name that would read as an option.
    let cut = if &name[..cut] == b"./" { 0 } else { cut };
    name.split_at(cut)
}
