//! `find`, `read`, `files` and `outline`: bounded answers, the same whether the daemon or the client makes them.

pub use crate::io::Out;
use std::sync::atomic::{AtomicUsize, Ordering};
use crate::view::{Kind, Theirs, View};
use crate::{files, find, gitindex, index, outline, read};

pub const MAX_LINES: usize = 400;
pub const MAX_BYTES: usize = 8000;
pub const MAX_MATCHES: usize = 100;

/// What the program says of itself. It is here as the lookups, the lowest that print it, need it.
pub const USAGE: &str = "usage: agent CMD ...
  files [PATH...] [-u] [-g GLOB]
  read FILE [A-B] | read FILE:A-B OTHER:C-D
  find REGEX [PATH...] [-i -F -w -l -u -C N -g GLOB]
  outline FILE...
  compare THEIRS OURS  see where our picture differs from the one to match (compare --help)
  task                 work without supervision: what to do now
  usage                what each provider has left, and which one to use now
  harness guard
  harness check [DIR]
  harness doctor
  layout PICTURE...    alignment and spacing faults of a screen, measured and marked";

/// The variables of the caller that a lookup depends on.
pub const ENV: [&str; 6] = ["HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME", "LC_ALL", "LC_COLLATE", "LANG"];

/// The commands that are answered here.
pub fn is_lookup(command: &[u8]) -> bool {
    matches!(command, b"find" | b"files" | b"read" | b"outline")
}

#[derive(Default)]
pub struct Env(pub Vec<(Vec<u8>, Vec<u8>)>);

impl Env {
    pub fn own() -> Env {
        use std::os::unix::ffi::OsStringExt;
        Env(ENV.iter().filter_map(|&name| Some((name.as_bytes().to_vec(), std::env::var_os(name)?.into_vec()))).collect())
    }

    /// Nothing when unset or empty.
    pub fn get(&self, name: &str) -> Option<&[u8]> {
        self.0.iter().find(|(key, _)| key == name.as_bytes()).map(|(_, value)| value.as_slice()).filter(|value| !value.is_empty())
    }
}

/// Everything that a lookup works with.
pub struct Ctx<'a> {
    pub view: View,
    pub env: Env,
    pub out: Out,
    /// What the daemon remembers about projects, and the caller's mounts when they are not the daemon's.
    pub index: Option<(&'a index::Index, Option<&'a Theirs>)>,
    /// How many more threads may help now.
    pub spare: &'a AtomicUsize,
}

impl Ctx<'_> {
    /// Takes up to `wanted` helpers; what is taken is given back with `give`.
    pub fn take(&self, wanted: usize) -> usize {
        let mut got = 0;
        let _ = self.spare.try_update(Ordering::Relaxed, Ordering::Relaxed, |free| {
            got = free.min(wanted);
            Some(free - got)
        });
        got
    }

    /// The remembered tree of the project that holds this folder, when the daemon can be sure of it.
    pub fn cached(&self, folder: &[u8]) -> Option<index::Cached> {
        let (index, mounts) = self.index?;
        index.project(&self.view, &self.env, mounts, folder)
    }

    pub fn give(&self, got: usize) {
        self.spare.fetch_add(got, Ordering::Relaxed);
    }
}

/// Whether this file system may be read by the daemon: what hangs on a server could keep its threads waiting.
pub fn far(fd: std::os::fd::RawFd) -> bool {
    let mut found: libc::statfs = unsafe { std::mem::zeroed() };
    let known = unsafe { libc::fstatfs(fd, &mut found) } == 0;
    // NFS, FUSE, 9p, SMB.
    !known || [0x6969u64, 0x6573_5546, 0x0102_1997, 0xFF53_4D42, 0xFE53_4D42].contains(&(found.f_type as u64))
}

/// The lookup in this process, with its own view of the files.
pub fn local(args: &[Vec<u8>]) -> i32 {
    // Counting the processors reads every level of the control groups: only the search, which uses helpers, pays that.
    let cores = if args[0] == b"find" { std::thread::available_parallelism().map_or(1, |n| n.get()) } else { 1 };
    let spare = AtomicUsize::new(cores.min(8) - 1);
    let mut ctx = Ctx { view: View::own(), env: Env::own(), out: Out::default(), index: None, spare: &spare };
    let code = run(&mut ctx, args);
    ctx.out.print();
    code
}

/// Where a lookup goes to its module: one line each.
pub fn run(ctx: &mut Ctx, args: &[Vec<u8>]) -> i32 {
    let rest = &args[1..];
    match args[0].as_slice() {
        b"find" => find::run(ctx, rest),
        b"outline" => outline::run(ctx, rest),
        b"files" => files::run(ctx, rest),
        b"read" => read::run(ctx, rest),
        _ => 2,
    }
}

pub fn usage(ctx: &mut Ctx) -> i32 {
    ctx.out.error(USAGE);
    2
}

pub fn text(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

/// Name the likely file, so a wrong folder does not cost a search.
pub fn missing(ctx: &mut Ctx, what: &str, path: &[u8]) {
    let name = path.rsplit(|&c| c == b'/').next().unwrap_or_default();
    let mut near = Vec::new();
    if !name.is_empty() && !name.iter().any(|c| b"*?[\\".contains(c)) {
        for (nth, found) in gitindex::named(&ctx.view, name, 6).iter().enumerate() {
            match nth {
                0 => near.extend_from_slice(b"; did you mean "),
                5 => {
                    near.extend_from_slice(b", ...");
                    break;
                }
                _ => near.extend_from_slice(b", "),
            }
            near.extend_from_slice(found);
        }
    }
    ctx.out.error(text(&[b"agent: ", what.as_bytes(), b" not found: ", path, &near]));
}

/// False, and the reason said, when this is not a file that can be read.
pub fn require_file(ctx: &mut Ctx, path: &[u8]) -> bool {
    let Some(found) = ctx.view.meta(path) else {
        missing(ctx, "file", path);
        return false;
    };
    let say = |ctx: &mut Ctx, why: &str| ctx.out.error(text(&[b"agent: ", why.as_bytes(), b": ", path]));
    match found.kind {
        Kind::Folder => {
            // The usual next step is a listing, so give it here.
            ctx.out.error(text(&[b"agent: directory, not a file: ", path, b"; it holds:"]));
            listing(ctx, path);
            false
        }
        Kind::File => {
            let may = ctx.view.open(path).is_ok();
            if !may {
                say(ctx, "file not readable");
            }
            may
        }
        _ => {
            say(ctx, "not a regular file");
            false
        }
    }
}

/// The names in a folder as `ls -Ap` gives them: folders with a slash, in the order of the caller's language.
fn listing(ctx: &mut Ctx, path: &[u8]) {
    let mut names = match ctx.view.list(path) {
        Ok((_, names)) => names,
        Err(why) => {
            ctx.out.error(text(&[b"ls: cannot open directory '", path, b"': ", reason(&why).as_bytes()]));
            return;
        }
    };
    let locale = ctx.env.get("LC_ALL").or_else(|| ctx.env.get("LC_COLLATE")).or_else(|| ctx.env.get("LANG")).unwrap_or(b"C");
    let plain = locale == b"C" || locale == b"POSIX" || locale.starts_with(b"C.");
    names.sort_by_cached_key(|(name, _)| (if plain { Default::default() } else { collation(name) }, name.clone()));
    let mut total = 0;
    for (mut name, kind) in names {
        if kind == Kind::Folder {
            name.push(b'/');
        }
        total += name.len() + 1;
        if total > 1500 {
            ctx.out.error("...");
            break;
        }
        ctx.out.error(&name);
    }
}

/// Close to what the locales of glibc do with names: letters and digits first, then the case, the small letter first.
fn collation(name: &[u8]) -> (String, Vec<bool>) {
    // Signs of money count, before the digits; other signs only decide between names that are otherwise alike.
    let letters: Vec<char> = String::from_utf8_lossy(name).chars().filter(|&c| c.is_alphanumeric() || "$¢£¤¥€".contains(c)).collect();
    let folded = letters.iter().flat_map(|c| c.to_lowercase()).map(|c| match c {
        'à'..='å' => 'a',
        'è'..='ë' => 'e',
        'ì'..='ï' => 'i',
        'ò'..='ö' => 'o',
        'ù'..='ü' => 'u',
        '¢' | '£' | '¤' | '¥' | '€' => '%',
        other => other,
    });
    (folded.collect(), letters.iter().map(|c| c.is_uppercase()).collect())
}

/// An error of the system in the words of the C library.
pub fn reason(why: &std::io::Error) -> String {
    let said = why.to_string();
    said.split(" (os error").next().unwrap_or(&said).to_string()
}
