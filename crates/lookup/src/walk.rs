//! The files below a folder, with what rg would leave out marked: hidden names and ignore rules, in rg's order of precedence
//! (.rgignore, .ignore, .gitignore, info/exclude, the global file; a deeper folder before a higher one).

use super::view::{join, os, Kind, View};
use super::{gitindex, Env};
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use ignore::overrides::Override;
use std::collections::HashSet;
use std::fs::File;

pub const IGNORED: u8 = 1;
/// Named in an ignore file with "!": shown even when hidden.
pub const WANTED: u8 = 2;
pub const HIDDEN: u8 = 4;
/// A folder that was not looked into.
pub const CLOSED: u8 = 8;

pub const NAMES_OF_RULES: [&[u8]; 3] = [b".rgignore", b".ignore", b".gitignore"];

#[derive(Default)]
pub struct Node {
    name: u32,
    length: u16,
    pub kind: Option<Kind>,
    pub flags: u8,
    pub first: u32,
    pub count: u32,
    pub parent: u32,
}

/// A walk that finds more is given up: it is the whole disk, not a project, and each entry takes memory.
#[cfg(not(feature = "for-tests"))]
const MOST: usize = 1_000_000;
#[cfg(feature = "for-tests")]
const MOST: usize = 20_000;

/// What is said of a folder with more than that below it.
pub fn too_many(path: &[u8]) -> Vec<u8> {
    [b"agent: not searched, more than ", MOST.to_string().as_bytes(), b" files and folders are below ", path, b": name a smaller folder\n"].concat()
}

/// A folder and all below it: the children of a node stand together, sorted by their bytes.
#[derive(Default)]
pub struct Tree {
    pub nodes: Vec<Node>,
    names: Vec<u8>,
    /// Folders that could not be read, as paths from the root.
    pub failed: Vec<(Vec<u8>, String)>,
    /// It holds too many, and not all of them.
    pub over: bool,
}

impl Tree {
    pub fn name(&self, node: usize) -> &[u8] {
        let node = &self.nodes[node];
        &self.names[node.name as usize..node.name as usize + node.length as usize]
    }

    pub fn children(&self, node: usize) -> std::ops::Range<usize> {
        let node = &self.nodes[node];
        node.first as usize..(node.first + node.count) as usize
    }

    pub fn child(&self, node: usize, name: &[u8]) -> Option<usize> {
        let range = self.children(node);
        let (mut low, mut high) = (range.start, range.end);
        while low < high {
            let middle = (low + high) / 2;
            match self.name(middle).cmp(name) {
                std::cmp::Ordering::Less => low = middle + 1,
                std::cmp::Ordering::Greater => high = middle,
                std::cmp::Ordering::Equal => return Some(middle),
            }
        }
        None
    }

    /// The node of a path from the root.
    pub fn find(&self, path: &[u8]) -> Option<usize> {
        path.split(|&c| c == b'/').filter(|part| !part.is_empty() && *part != b".").try_fold(0, |node, part| self.child(node, part))
    }

    /// The path of a node from the root.
    pub fn path(&self, mut node: usize) -> Vec<u8> {
        let mut parts = Vec::new();
        while node != 0 {
            parts.push(self.name(node));
            node = self.nodes[node].parent as usize;
        }
        parts.reverse();
        parts.join(&b'/')
    }

    fn push(&mut self, name: &[u8], kind: Option<Kind>, flags: u8, parent: usize) {
        self.nodes.push(Node { name: self.names.len() as u32, length: name.len().min(u16::MAX as usize) as u16, kind, flags, parent: parent as u32, ..Node::default() });
        self.names.extend_from_slice(name);
    }

    pub fn memory(&self) -> usize {
        self.nodes.capacity() * std::mem::size_of::<Node>() + self.names.capacity()
    }
}

/// The rules of one folder. A path from the walk's root is made theirs by cutting `skip` bytes and putting `before` in front.
struct Level {
    before: Vec<u8>,
    skip: usize,
    rules: [Option<Gitignore>; 4],
    repository: bool,
}

pub struct Rules {
    levels: Vec<Level>,
    global: Option<Gitignore>,
    git: bool,
}

fn compile(lines: &[u8]) -> Option<Gitignore> {
    let mut builder = GitignoreBuilder::new("");
    for line in lines.split(|&c| c == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if let Ok(line) = std::str::from_utf8(line) {
            let _ = builder.add_line(None, line.strip_prefix('\u{feff}').unwrap_or(line));
        }
    }
    builder.build().ok().filter(|built| !built.is_empty())
}

/// The file that git names for what is ignored everywhere.
pub fn global_file(view: &View, env: &Env) -> Option<Vec<u8>> {
    let home = env.get("HOME");
    let config = env.get("XDG_CONFIG_HOME").map(<[u8]>::to_vec).or_else(|| home.map(|home| join(home, b".config")));
    let named = |file: Option<Vec<u8>>| {
        let text = view.read(&file?)?;
        text.split(|&c| c == b'\n').find_map(|line| {
            let line = line.trim_ascii();
            let rest = line.get(..12).filter(|head| head.eq_ignore_ascii_case(b"excludesfile")).map(|_| &line[12..])?;
            let value = rest.trim_ascii_start().strip_prefix(b"=")?.trim_ascii();
            let value = value.strip_prefix(b"\"").and_then(|v| v.strip_suffix(b"\"")).unwrap_or(value);
            match (value.strip_prefix(b"~/"), home) {
                (Some(rest), Some(home)) => Some(join(home, rest)),
                _ => Some(value.to_vec()),
            }
        })
    };
    named(home.map(|home| join(home, b".gitconfig")))
        .or_else(|| named(config.as_ref().map(|config| join(config, b"git/config"))))
        .or_else(|| config.map(|config| join(&config, b"git/ignore")))
}

/// The path without "." and "..", taken as written.
pub fn absolute(at: &[u8], path: &[u8]) -> Vec<u8> {
    let mut parts: Vec<&[u8]> = Vec::new();
    let joined = join(at, path);
    for part in joined.split(|&c| c == b'/') {
        match part {
            b"" | b"." => {}
            b".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    let mut out = vec![b'/'];
    out.extend(parts.join(&b'/'));
    out
}

impl Level {
    /// Reads the rules that stand in one folder. `top` says whether git's rules reach this folder at all.
    fn read(view: &View, folder: &[u8], before: Vec<u8>, skip: usize, has: impl Fn(&[u8]) -> bool, git: bool) -> Level {
        let repository = has(b".git");
        let mut rules: [Option<Gitignore>; 4] = [None, None, None, None];
        for (slot, name) in NAMES_OF_RULES.iter().enumerate() {
            if (slot < 2 || git) && has(name) {
                rules[slot] = view.read(&join(folder, name)).and_then(|text| compile(&text));
            }
        }
        if repository {
            rules[3] = exclude(view, folder).and_then(|text| compile(&text));
        }
        Level { before, skip, rules, repository }
    }

    /// The same for the folder at this path from the walk's root.
    fn below(view: &View, top: &[u8], path: &[u8], has: impl Fn(&[u8]) -> bool, git: bool) -> Level {
        Level::read(view, &join(top, path), Vec::new(), if path.is_empty() { 0 } else { path.len() + 1 }, has, git)
    }
}

fn exclude(view: &View, top: &[u8]) -> Option<Vec<u8>> {
    let dot = join(top, b".git");
    let git = if view.is_folder(&dot) {
        dot
    } else {
        // A worktree: the file names its git folder, and that one names the repository's.
        let text = view.read(&dot)?;
        let git = join(top, text.strip_prefix(b"gitdir: ")?.split(|&c| c == b'\n').next()?);
        match view.read(&join(&git, b"commondir")) {
            Some(common) => join(&git, common.trim_ascii()),
            None => git,
        }
    };
    view.read(&join(&git, b"info/exclude"))
}

impl Rules {
    pub fn none() -> Rules {
        Rules { levels: Vec::new(), global: None, git: false }
    }

    /// What applies to the folder `top` from the folders above it.
    pub fn above(view: &View, env: &Env, top: &[u8]) -> Rules {
        let folder = absolute(&view.at, top);
        let mut above: Vec<usize> = folder.iter().enumerate().filter(|(at, &c)| c == b'/' && *at + 1 < folder.len()).map(|(at, _)| at).collect();
        above.reverse();
        let git = gitindex::checkout(view, &folder).is_some();
        let mut levels = Vec::new();
        let mut within = git && !view.exists(&join(&folder, b".git"));
        for cut in above {
            let parent = &folder[..cut.max(1)];
            let mut before = folder[cut + 1..].to_vec();
            before.push(b'/');
            let level = Level::read(view, parent, before, 0, |name| view.exists(&join(parent, name)), within);
            within &= !level.repository;
            levels.push(level);
        }
        levels.reverse();
        let global = if git { global_file(view, env).and_then(|file| view.read(&file)).and_then(|text| compile(&text)) } else { None };
        Rules { levels, global, git }
    }

    /// Whether a path from the walk's root is ignored (Some(true)), kept by a "!" (Some(false)), or not named.
    fn matched(&self, path: &[u8], folder: bool) -> Option<bool> {
        let mut answer: [Option<bool>; 4] = [None; 4];
        let mut repository_passed = false;
        for level in self.levels.iter().rev() {
            let mut local = None;
            for (slot, rules) in level.rules.iter().enumerate() {
                if answer[slot].is_some() || (slot >= 2 && repository_passed) {
                    continue;
                }
                let Some(rules) = rules else { continue };
                let local = local.get_or_insert_with(|| join_parts(&level.before, &path[level.skip..]));
                let found = rules.matched(os(local), folder);
                if !found.is_none() {
                    answer[slot] = Some(found.is_ignore());
                }
            }
            repository_passed |= level.repository;
        }
        answer.into_iter().flatten().next().or_else(|| {
            let found = self.global.as_ref()?.matched(os(path), folder);
            (!found.is_none()).then(|| found.is_ignore())
        })
    }
}

fn join_parts(before: &[u8], rest: &[u8]) -> Vec<u8> {
    [before, rest].concat()
}

/// How a walk treats what it finds.
pub struct Walk<'a> {
    pub no_ignore: bool,
    /// Look only into folders that would be searched; without it (a tree to remember), into every folder that no rule ignores.
    pub only: Option<(&'a Override, bool, &'a [u8])>,
    /// The tree as it was, by the same rules, and the folders whose names changed since. Only those are read again.
    pub before: Option<(&'a Tree, &'a Changed<'a>)>,
}

/// The folder that holds this path, both from the walk's root.
pub fn parent(path: &[u8]) -> &[u8] {
    &path[..path.iter().rposition(|&c| c == b'/').unwrap_or(0)]
}

/// Folders that are read again, and all those above them: found once, as each folder of the tree asks for them.
pub struct Changed<'a> {
    folders: HashSet<&'a [u8]>,
    above: HashSet<&'a [u8]>,
}

impl<'a> Changed<'a> {
    pub fn of(folders: impl Iterator<Item = &'a [u8]>) -> Changed<'a> {
        let folders: HashSet<&[u8]> = folders.collect();
        let mut above = HashSet::new();
        for mut folder in folders.iter().copied() {
            while !folder.is_empty() {
                folder = parent(folder);
                if !above.insert(folder) {
                    break;
                }
            }
        }
        Changed { folders, above }
    }
}

/// Told of every folder before its names are read, so that nothing can change unseen in between. One that is not read
/// again is given as its node in the tree before.
pub type Watch<'a> = &'a mut dyn FnMut(Result<&File, usize>, usize);

pub fn walk(view: &View, top: &[u8], rules: &mut Rules, how: &Walk, mut watch: Option<Watch>) -> Tree {
    let mut tree = Tree::default();
    tree.push(b"", Some(Kind::Folder), 0, 0);
    let mut path = Vec::new();
    folder(view, top, rules, how, &mut tree, 0, how.before.map(|_| 0), &mut path, &mut watch);
    tree.nodes.shrink_to_fit();
    tree.names.shrink_to_fit();
    tree
}

/// Whether a walk that shows only what would be searched takes this entry.
pub fn takes(overrides: &Override, hidden: bool, path: &[u8], folder: bool, flags: u8) -> bool {
    let found = overrides.matched(os(path), folder);
    if !found.is_none() {
        return found.is_whitelist();
    }
    shows(hidden, flags)
}

/// The same where no glob names the entry.
pub fn shows(hidden: bool, flags: u8) -> bool {
    flags & IGNORED == 0 && (flags & WANTED != 0 || hidden || flags & HIDDEN == 0)
}

#[allow(clippy::too_many_arguments)]
fn folder(view: &View, top: &[u8], rules: &mut Rules, how: &Walk, tree: &mut Tree, at: usize, was: Option<usize>, path: &mut Vec<u8>, watch: &mut Option<Watch>) {
    if tree.over {
        return;
    }
    let first = tree.nodes.len();
    let levels = rules.levels.len();
    let known = how.before.zip(was);
    match known.filter(|((_, changed), _)| !changed.folders.contains(path.as_slice())) {
        Some(((before, changed), was)) => {
            if let Some(watch) = watch {
                watch(Err(was), at);
            }
            // The rules here are needed only where a folder below is read again.
            if changed.above.contains(path.as_slice()) {
                rules.levels.push(Level::below(view, top, path, |name| before.child(was, name).is_some(), rules.git));
            }
            for child in before.children(was) {
                let node = &before.nodes[child];
                tree.push(before.name(child), node.kind, node.flags, at);
            }
        }
        None => {
            if !list(view, top, rules, how, tree, at, path, watch) {
                return;
            }
        }
    }
    tree.over = tree.nodes.len() > MOST;
    let count = tree.nodes.len() - first;
    tree.nodes[at].first = first as u32;
    tree.nodes[at].count = count as u32;
    for node in first..first + count {
        if tree.nodes[node].kind != Some(Kind::Folder) {
            continue;
        }
        let name = tree.name(node).to_vec();
        // A remembered tree does not look into what rules leave out, nor into git's own folder.
        if how.only.is_none() && (tree.nodes[node].flags & IGNORED != 0 || name == b".git") {
            tree.nodes[node].flags |= CLOSED;
            continue;
        }
        let was = known.and_then(|((before, _), was)| before.child(was, &name).filter(|&was| before.nodes[was].kind == Some(Kind::Folder) && before.nodes[was].flags & CLOSED == 0));
        let length = path.len();
        if length > 0 {
            path.push(b'/');
        }
        path.extend_from_slice(&name);
        folder(view, top, rules, how, tree, node, was, path, watch);
        path.truncate(length);
    }
    rules.levels.truncate(levels);
}

/// Reads the names in one folder. False when it cannot be read.
#[allow(clippy::too_many_arguments)]
fn list(view: &View, top: &[u8], rules: &mut Rules, how: &Walk, tree: &mut Tree, at: usize, path: &mut Vec<u8>, watch: &mut Option<Watch>) -> bool {
    let full = join(top, path);
    let listed = view.open_as(if full.is_empty() { b"." } else { &full }, libc::O_RDONLY | libc::O_DIRECTORY).and_then(|open| {
        if let Some(watch) = watch {
            watch(Ok(&open), at);
        }
        super::view::entries(&open)
    });
    let mut names = match listed {
        Ok(names) => names,
        Err(why) => {
            let said = format!("{} (os error {})", super::reason(&why), why.raw_os_error().unwrap_or(0));
            tree.failed.push((path.clone(), said));
            return false;
        }
    };
    names.sort_unstable();
    if !how.no_ignore {
        let has = |name: &[u8]| names.binary_search_by(|(found, _)| found.as_slice().cmp(name)).is_ok();
        rules.levels.push(Level::below(view, top, path, has, rules.git));
    }
    for (name, kind) in &names {
        let mut flags = if name.first() == Some(&b'.') { HIDDEN } else { 0 };
        let length = path.len();
        if length > 0 {
            path.push(b'/');
        }
        path.extend_from_slice(name);
        if !how.no_ignore {
            match rules.matched(path, *kind == Kind::Folder) {
                Some(true) => flags |= IGNORED,
                Some(false) => flags |= WANTED,
                None => {}
            }
        }
        let taken = match &how.only {
            Some((overrides, hidden, shown)) => takes(overrides, *hidden, &join(shown, path), *kind == Kind::Folder, flags),
            None => true,
        };
        path.truncate(length);
        if taken {
            tree.push(name, Some(*kind), flags, at);
        }
    }
    true
}
