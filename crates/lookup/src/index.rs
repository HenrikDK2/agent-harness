//! What the daemon remembers: for each project the files that count, and for each file a small filter that says it cannot
//! match. The kernel tells of changes (inotify); where it cannot be relied on, nothing is remembered and the disk is read.
//! Filters of files that are as git recorded them are shared by all checkouts and copies.

use super::search::{Filter, Matcher};
use super::view::{self, join, Kind, Mounts, Theirs, View};
use super::walk::{self, Changed, Rules, Tree, Walk, CLOSED, NAMES_OF_RULES};
use super::{gitindex, Env};
use ignore::overrides::Override;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard, Weak};

/// What all trees and filters may take together. The projects unused longest are forgotten first.
const MEMORY: usize = 16 << 20;
const MOST_NODES: usize = 300_000;
const CHANGES: u32 = libc::IN_CREATE | libc::IN_DELETE | libc::IN_MOVED_FROM | libc::IN_MOVED_TO | libc::IN_DELETE_SELF | libc::IN_MOVE_SELF;
const WRITES: u32 = libc::IN_MODIFY | libc::IN_CLOSE_WRITE | libc::IN_ATTRIB;
const MOST_ROOMS: usize = 1000;

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    /// Not where the daemon's own mounts change what is seen in the project.
    plain: bool,
    dev: u64,
    ino: u64,
    /// The file that names what is ignored everywhere.
    global: Vec<u8>,
}

type Blob = [u8; 20];

#[derive(Default)]
struct Slot {
    filter: Option<Arc<Filter>>,
    /// The content that git knows, while the file is as git saw it.
    blob: Option<Blob>,
    /// Counts the writes, so that a filter of what was read before one is not kept.
    writes: u32,
}

/// The state of the rule files outside the tree: these are looked at, as they are few.
type Stamp = Vec<Option<view::Stamp>>;

#[derive(Default)]
struct State {
    tree: Option<Arc<Tree>>,
    slots: Vec<Slot>,
    /// The watch of each folder in the tree that was read.
    watches: HashMap<u32, i32>,
    /// Folders or rules changed: the whole tree is read again, and keeps the filters of what did not change.
    stale: bool,
    /// Files that came, went or were put over another: the tree holds as long as each is there or not, as in the tree.
    /// Else their folders are read again.
    changed: HashSet<Vec<u8>>,
    changed_below: Vec<Vec<u8>>,
    /// Counts the trees.
    generation: u64,
    outside: Vec<Vec<u8>>,
    stamp: Stamp,
}

impl State {
    /// Forgets the changed names that are again what the tree says, as after a file was written anew beside the old one and
    /// put in its place. The filter of such a file is gone already.
    fn settle(&mut self, view: &View, top: &[u8]) {
        let Some(tree) = self.tree.as_ref().filter(|_| !self.stale) else { return };
        let now = |path: &[u8]| view.link_meta(&join(top, path)).map(|found| found.kind);
        if self.changed.iter().all(|path| tree.find(path).and_then(|node| tree.nodes[node].kind) == now(path)) {
            self.changed.clear();
        }
    }
}

#[derive(Default)]
struct Project {
    /// Read by every search at once, written when the kernel tells of a change or a filter is made.
    state: RwLock<State>,
    /// Held by the search that reads many files which have no filter yet: whoever comes meanwhile gets the filters
    /// that it makes, and does not read the same files again.
    learning: Mutex<bool>,
    learned: Condvar,
    used: AtomicU64,
    /// Its tree is being read: what the kernel tells of it waits, so that nobody else does.
    reading: AtomicBool,
}

struct Watched {
    project: Weak<Project>,
    node: u32,
    generation: u64,
}

struct Event {
    watch: i32,
    mask: u32,
    name: Vec<u8>,
}

#[derive(Default)]
struct Inner {
    projects: HashMap<Key, Arc<Project>>,
    watches: HashMap<i32, Vec<Watched>>,
    blobs: HashMap<Blob, Weak<Filter>>,
    /// Told of folders whose tree is still being read.
    held: Vec<Event>,
}

pub struct Index {
    inotify: Option<OwnedFd>,
    inner: Arc<Mutex<Inner>>,
    /// The daemon's own mounts.
    own: Mutex<Option<Mounts>>,
    /// Whether other callers' mounts change nothing in a project, by the state of their mounts and the project.
    #[allow(clippy::type_complexity)]
    plain: Mutex<HashMap<([u64; 3], Vec<u8>), bool>>,
    clock: AtomicU64,
    /// Trees being read now.
    reading: AtomicUsize,
}

/// One project as it is remembered, for one search.
pub struct Cached {
    tree: Arc<Tree>,
    node: usize,
    generation: u64,
    project: Arc<Project>,
    inner: Arc<Mutex<Inner>>,
}

/// Where the filter of a file that is read now goes.
pub struct Learn {
    project: Arc<Project>,
    inner: Arc<Mutex<Inner>>,
    node: usize,
    generation: u64,
    writes: u32,
}

/// Lets the others go on when it is dropped.
pub struct Learning(Arc<Project>);

impl Drop for Learning {
    fn drop(&mut self) {
        *lock(&self.0.learning) = false;
        self.0.learned.notify_all();
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|held| held.into_inner())
}

fn read<T>(state: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    state.read().unwrap_or_else(|held| held.into_inner())
}

fn write<T>(state: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    state.write().unwrap_or_else(|held| held.into_inner())
}

impl Learn {
    pub fn keep(&self, filter: Filter) {
        let filter = Arc::new(filter);
        let blob = {
            let mut state = write(&self.project.state);
            if state.generation != self.generation {
                return;
            }
            let Some(slot) = state.slots.get_mut(self.node).filter(|slot| slot.writes == self.writes) else { return };
            slot.filter = Some(filter.clone());
            slot.blob
        };
        if let Some(blob) = blob {
            lock(&self.inner).blobs.insert(blob, Arc::downgrade(&filter));
        }
    }
}

impl Cached {
    /// Gives the files below the searched folder that a walk would give, of those that are `wanted`. False when the
    /// remembered tree cannot answer and the disk must be walked: what was given until then does not count.
    /// Without `overrides` only git's own folder is left out.
    pub fn list<T>(&self, path: &[u8], overrides: Option<&Override>, hidden: bool, wanted: &impl Fn(usize) -> Option<T>, each: &mut impl FnMut(&[u8], T)) -> bool {
        self.collect(self.node, &mut path.to_vec(), overrides, hidden, wanted, each)
    }

    fn collect<T>(&self, node: usize, path: &mut Vec<u8>, overrides: Option<&Override>, hidden: bool, wanted: &impl Fn(usize) -> Option<T>, each: &mut impl FnMut(&[u8], T)) -> bool {
        for child in self.tree.children(node) {
            let walk::Node { kind, flags, .. } = self.tree.nodes[child];
            // Most files cannot match: that is asked first, before their path is made.
            let found = if kind == Some(Kind::File) { wanted(child) } else { None };
            if found.is_none() && kind != Some(Kind::Folder) {
                continue;
            }
            let name = self.tree.name(child);
            if overrides.is_none() && (name == b".git" || !walk::shows(hidden, flags)) {
                continue;
            }
            let length = path.len();
            if path.last() != Some(&b'/') {
                path.push(b'/');
            }
            path.extend_from_slice(name);
            if overrides.is_none_or(|overrides| walk::takes(overrides, hidden, path, kind == Some(Kind::Folder), flags)) {
                if let Some(found) = found {
                    each(path, found);
                } else if flags & CLOSED != 0 && name != b".git" || !self.collect(child, path, overrides, hidden, wanted, each) {
                    // A folder that was not read, asked for after all.
                    return false;
                }
            }
            path.truncate(length);
        }
        true
    }

    /// Waits while another search makes filters of this project; then the caller is the one that does.
    pub fn learning(&self) -> Learning {
        let mut busy = lock(&self.project.learning);
        while *busy {
            busy = self.project.learned.wait(busy).unwrap_or_else(|held| held.into_inner());
        }
        *busy = true;
        Learning(self.project.clone())
    }

    pub fn filters(&self) -> Filters<'_> {
        Filters { cached: self, state: read(&self.project.state) }
    }
}

/// The filters of a project, held while one search picks its files.
pub struct Filters<'a> {
    cached: &'a Cached,
    state: RwLockReadGuard<'a, State>,
}

impl Filters<'_> {
    /// Nothing when the file cannot match; otherwise whether a filter is still to be made of it.
    pub fn candidate(&self, node: usize, matcher: &Matcher) -> Option<Option<Learn>> {
        let cached = self.cached;
        let slot = self.state.slots.get(node).filter(|_| self.state.generation == cached.generation);
        match slot {
            Some(Slot { filter: Some(filter), .. }) => matcher.may_match(filter).then_some(None),
            Some(slot) => Some(Some(Learn { project: cached.project.clone(), inner: cached.inner.clone(), node, generation: cached.generation, writes: slot.writes })),
            None => Some(None),
        }
    }
}

fn stamp(view: &View, files: &[Vec<u8>]) -> Stamp {
    files.iter().map(|file| view.meta(file).map(|found| found.stamp())).collect()
}

/// Rule files that no watch covers: those above the project, git's own, and the global ones.
fn outside(view: &View, env: &Env, top: &[u8]) -> Vec<Vec<u8>> {
    let mut files = Vec::new();
    let mut folder = top.to_vec();
    while folder.len() > 1 {
        let cut = folder.iter().rposition(|&c| c == b'/').unwrap_or(0);
        folder.truncate(cut.max(1));
        files.extend(NAMES_OF_RULES[..2].iter().map(|name| join(&folder, name)));
    }
    excludes(view, top, &mut files);
    files.extend(walk::global_file(view, env));
    if let Some(home) = env.get("HOME") {
        files.push(join(home, b".gitconfig"));
        files.push(join(home, b".config/git/config"));
    }
    files
}

fn excludes(view: &View, top: &[u8], files: &mut Vec<Vec<u8>>) {
    let Some((_, git)) = gitindex::checkout(view, top) else { return };
    files.push(join(&git, b"info/exclude"));
    if let Some(common) = view.read(&join(&git, b"commondir")) {
        files.push(join(&join(&git, common.trim_ascii()), b"info/exclude"));
    }
}

/// Those that only the tree tells of: git's own of the repositories in it, and what links with the name of a rule file lead to.
fn led_to(view: &View, top: &[u8], tree: &Tree) -> Vec<Vec<u8>> {
    let mut files = Vec::new();
    for (node, found) in tree.nodes.iter().enumerate().skip(1) {
        let name = tree.name(node);
        if name == b".git" && found.parent != 0 {
            excludes(view, &join(top, &tree.path(found.parent as usize)), &mut files);
        } else if found.kind == Some(Kind::Link) && NAMES_OF_RULES.contains(&name) {
            files.push(join(top, &tree.path(node)));
        }
    }
    files
}

impl Index {
    pub fn new() -> Index {
        let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
        Index { inotify: (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd) }), inner: Arc::default(), own: Mutex::new(Mounts::own()), plain: Mutex::default(), clock: AtomicU64::new(0), reading: AtomicUsize::new(0) }
    }

    /// Takes in what the kernel has told. A change that was made before a command was run is in the queue by now.
    fn hear(&self, inner: &mut Inner) {
        let Some(inotify) = &self.inotify else { return };
        for event in std::mem::take(&mut inner.held) {
            self.apply(inner, event);
        }
        let mut room = [0u64; 8192];
        loop {
            let got = unsafe { libc::read(inotify.as_raw_fd(), room.as_mut_ptr().cast(), std::mem::size_of_val(&room)) };
            if got <= 0 {
                break;
            }
            let bytes = unsafe { std::slice::from_raw_parts(room.as_ptr().cast::<u8>(), got as usize) };
            let mut at = 0;
            while at + 16 <= bytes.len() {
                let word = |from: usize| u32::from_ne_bytes([bytes[from], bytes[from + 1], bytes[from + 2], bytes[from + 3]]);
                let (watch, mask, length) = (word(at) as i32, word(at + 4), word(at + 12) as usize);
                let name = &bytes[at + 16..at + 16 + length];
                let name = name[..memchr::memchr(0, name).unwrap_or(name.len())].to_vec();
                at += 16 + length;
                if mask & libc::IN_Q_OVERFLOW != 0 {
                    // Something was lost: nothing remembered is certain.
                    inner.projects.clear();
                    self.forget_watches(inner);
                    inner.held.clear();
                } else {
                    self.apply(inner, Event { watch, mask, name });
                }
            }
        }
    }

    /// Whether a caller that lives in other mounts sees in this project what everyone sees.
    fn plain(&self, mounts: &Theirs, top: &[u8]) -> bool {
        let key = mounts.state().map(|state| (state, top.to_vec()));
        if let Some(known) = key.as_ref().and_then(|key| lock(&self.plain).get(key).copied()) {
            return known;
        }
        let plain = mounts.text().is_some_and(|text| view::plain(top, &text));
        // Not kept when the mounts changed meanwhile.
        if let Some(key) = key.filter(|(state, _)| mounts.state().as_ref() == Some(state)) {
            let mut known = lock(&self.plain);
            // Each command has a room of its own, and those of the past are not asked for again.
            if known.len() >= MOST_ROOMS {
                known.clear();
            }
            known.insert(key, plain);
        }
        plain
    }

    /// The project that holds `folder`, read now if it must be.
    pub fn project(&self, view: &View, env: &Env, mounts: Option<&Theirs>, folder: &[u8]) -> Option<Cached> {
        self.inotify.as_ref()?;
        if folder.split(|&c| c == b'/').any(|part| part == b"..") {
            return None;
        }
        let full = walk::absolute(&view.at, folder);
        let (top, _) = gitindex::checkout(view, &full)?;
        let root = view.meta(&top)?;
        let global = walk::global_file(view, env).unwrap_or_default();
        let plain = view.without_links(&top)
            && if view.apart() {
                mounts.is_some_and(|mounts| self.plain(mounts, &top))
            } else {
                let own = lock(&self.own).as_mut().and_then(Mounts::text);
                own.is_some_and(|text| view::plain(&top, &text))
            };
        // What another caller's mounts show here is not known to be the same, and their numbers are used again.
        if !plain && view.apart() {
            return None;
        }
        let key = Key { plain, dev: root.dev, ino: root.ino, global };
        let project = {
            let mut inner = lock(&self.inner);
            self.hear(&mut inner);
            inner.projects.entry(key.clone()).or_default().clone()
        };
        project.used.store(self.clock.fetch_add(1, Ordering::Relaxed) + 1, Ordering::Relaxed);
        let current = |state: &State| {
            let tree = state.tree.as_ref().filter(|_| !state.stale && state.changed.is_empty() && state.stamp == stamp(view, &state.outside))?;
            Some((tree.clone(), state.generation))
        };
        let remembered = current(&read(&project.state));
        let (tree, generation) = match remembered {
            Some(found) => found,
            None => {
                let mut state = write(&project.state);
                state.settle(view, &top);
                // Another may have read it while this one waited.
                match current(&state) {
                    Some(found) => found,
                    None => self.read(view, env, &project, &top, state)?,
                }
            }
        };
        let below = full.get(top.len()..).unwrap_or_default();
        let node = tree.find(below)?;
        if tree.nodes[node].kind != Some(Kind::Folder) || tree.nodes[node].flags & CLOSED != 0 {
            return None;
        }
        // A folder that is itself left out is searched when it is named, which the remembered tree cannot say.
        let mut up = node;
        while up != 0 {
            if tree.nodes[up].flags & (walk::IGNORED | walk::HIDDEN) != 0 {
                return None;
            }
            up = tree.nodes[up].parent as usize;
        }
        Some(Cached { tree, node, generation, project, inner: self.inner.clone() })
    }

    /// The lock of the project is kept while it is read: whoever else asks for it waits, others go on.
    fn read(&self, view: &View, env: &Env, project: &Arc<Project>, top: &[u8], mut state: RwLockWriteGuard<State>) -> Option<(Arc<Tree>, u64)> {
        let inotify = self.inotify.as_ref()?.as_raw_fd();
        project.reading.store(true, Ordering::SeqCst);
        self.reading.fetch_add(1, Ordering::SeqCst);
        let changed = std::mem::take(&mut state.changed);
        let below = std::mem::take(&mut state.changed_below);
        let old = state.tree.take();
        let led = old.as_ref().map(|old| led_to(view, top, old)).unwrap_or_default();
        let outside = [outside(view, env, top), led.clone()].concat();
        let stamp = stamp(view, &outside);
        let folders = Changed::of(changed.iter().map(|path| walk::parent(path)));
        let before = old.as_deref().filter(|_| !state.stale && state.outside == outside && state.stamp == stamp).map(|old| (old, &folders));
        (state.stale, state.outside, state.stamp) = (false, outside, stamp);
        let watched = std::mem::take(&mut state.watches);
        let mut watches = HashMap::new();
        let mut unsure = false;
        let mut watch = |folder: Result<&File, usize>, node: usize| {
            let folder = match folder {
                Ok(folder) => folder,
                Err(was) => {
                    match watched.get(&(was as u32)) {
                        Some(&watch) => _ = watches.insert(node as u32, watch),
                        None => unsure = true,
                    }
                    return;
                }
            };
            let path = format!("/proc/self/fd/{}\0", folder.as_raw_fd());
            let mask = CHANGES | WRITES | libc::IN_ONLYDIR | libc::IN_EXCL_UNLINK;
            let watch = unsafe { libc::inotify_add_watch(inotify, path.as_ptr().cast(), mask) };
            unsure |= watch < 0 || super::far(folder.as_raw_fd());
            watches.insert(node as u32, watch);
        };
        let mut rules = Rules::above(view, env, top);
        let tree = walk::walk(view, top, &mut rules, &Walk { no_ignore: false, only: None, before }, Some(&mut watch));
        unsure |= !tree.failed.is_empty() || tree.over || tree.nodes.len() > MOST_NODES || view.refused();

        // Files that this tree is the first to tell of were not looked at before they were read: the next call reads it again.
        state.stale = led_to(view, top, &tree) != led;

        // What was known of each file and has not changed is kept.
        let mut slots: Vec<Slot> = (0..tree.nodes.len()).map(|_| Slot::default()).collect();
        match old {
            Some(old) => {
                let touched = changed.iter().chain(&below).filter_map(|path| old.find(path)).collect();
                keep(&old, &mut state.slots, 0, &tree, &mut slots, 0, &touched);
            }
            None => as_recorded(view, top, &tree, &mut slots),
        }
        state.slots = slots;
        state.watches = watches.clone();
        state.generation = self.clock.fetch_add(1, Ordering::Relaxed) + 1;
        let generation = state.generation;
        let tree = Arc::new(tree);
        state.tree = (!unsure).then(|| tree.clone());
        let blobs: Vec<(usize, Blob)> = state.slots.iter().enumerate().filter(|(_, slot)| slot.filter.is_none()).filter_map(|(node, slot)| Some((node, slot.blob?))).collect();
        drop(state);

        let mut inner = lock(&self.inner);
        // Folders that are no longer in the tree, as they were moved out of it. If another project is just taking up such
        // a watch, the kernel says that it ended, and that project is read again.
        let still: HashSet<i32> = watches.values().copied().collect();
        for watch in watched.into_values().filter(|watch| !still.contains(watch)) {
            self.forget(&mut inner, watch, |other| other.generation < generation && std::ptr::eq(other.project.as_ptr(), Arc::as_ptr(project)));
        }
        for (node, watch) in watches {
            let held = inner.watches.entry(watch).or_default();
            held.retain(|other| other.project.upgrade().is_some_and(|other| !Arc::ptr_eq(&other, project)));
            held.push(Watched { project: Arc::downgrade(project), node, generation });
        }
        // A file written since and read by another search may have a filter that is no longer that of its content in git.
        self.hear(&mut inner);
        let filters: Vec<(usize, Arc<Filter>)> = blobs.iter().filter_map(|(node, blob)| Some((*node, inner.blobs.get(blob)?.upgrade()?))).collect();
        {
            let mut state = write(&project.state);
            if state.generation == generation {
                for (node, filter) in filters {
                    state.slots[node].filter = Some(filter);
                }
            }
        }
        project.reading.store(false, Ordering::SeqCst);
        self.reading.fetch_sub(1, Ordering::SeqCst);
        self.hear(&mut inner);
        self.trim(&mut inner, project);
        (!unsure).then_some((tree, generation))
    }

    fn apply(&self, inner: &mut Inner, event: Event) {
        let held = inner.watches.get(&event.watch);
        let later = match held {
            None => self.reading.load(Ordering::SeqCst) > 0,
            Some(held) => held.iter().any(|watched| watched.project.upgrade().is_some_and(|project| project.reading.load(Ordering::SeqCst))),
        };
        if later {
            inner.held.push(event);
        } else if let Some(held) = held {
            for watched in held {
                change(watched, &event);
            }
        }
    }

    /// Forgets the projects unused longest until what is held fits.
    fn trim(&self, inner: &mut Inner, keep: &Arc<Project>) {
        inner.blobs.retain(|_, filter| filter.strong_count() > 0);
        loop {
            let mut seen = HashSet::new();
            let mut held = 0;
            for project in inner.projects.values() {
                let Ok(state) = project.state.try_read() else { continue };
                held += state.tree.as_ref().map_or(0, |tree| tree.memory()) + state.slots.capacity() * std::mem::size_of::<Slot>();
                held += state.slots.iter().filter_map(|slot| slot.filter.as_ref()).filter(|filter| seen.insert(Arc::as_ptr(filter))).map(|filter| filter.memory()).sum::<usize>();
            }
            if held <= MEMORY {
                return;
            }
            let oldest = inner.projects.iter().filter(|(_, project)| !Arc::ptr_eq(project, keep)).min_by_key(|(_, project)| project.used.load(Ordering::Relaxed)).map(|(key, _)| key.clone());
            let Some(oldest) = oldest else { return };
            inner.projects.remove(&oldest);
            self.forget_watches(inner);
            inner.blobs.retain(|_, filter| filter.strong_count() > 0);
        }
    }

    fn forget_watches(&self, inner: &mut Inner) {
        for watch in inner.watches.keys().copied().collect::<Vec<i32>>() {
            self.forget(inner, watch, |_| false);
        }
    }

    /// Ends a watch when all that hold it are `gone`, or their projects are.
    fn forget(&self, inner: &mut Inner, watch: i32, gone: impl Fn(&Watched) -> bool) {
        let (Some(inotify), Some(held)) = (&self.inotify, inner.watches.get_mut(&watch)) else { return };
        held.retain(|other| other.project.strong_count() > 0 && !gone(other));
        if held.is_empty() {
            inner.watches.remove(&watch);
            unsafe { libc::inotify_rm_watch(inotify.as_raw_fd(), watch) };
        }
    }
}

/// Takes over what is known of the files that are in both trees, but for the touched ones and what lies below them.
fn keep(old: &Tree, from: &mut [Slot], was: usize, tree: &Tree, into: &mut [Slot], node: usize, touched: &HashSet<usize>) {
    if touched.contains(&was) {
        return;
    }
    if tree.nodes[node].kind == Some(Kind::File) {
        into[node] = std::mem::take(&mut from[was]);
    }
    for child in tree.children(node) {
        if let Some(was) = old.child(was, tree.name(child)) {
            keep(old, from, was, tree, into, child, touched);
        }
    }
}

/// Marks the files that are as git recorded them: their filters are the same in every copy.
fn as_recorded(view: &View, top: &[u8], tree: &Tree, slots: &mut [Slot]) {
    let Some((_, git)) = gitindex::checkout(view, top) else { return };
    let index = join(&git, b"index");
    let (Some(data), Some(written)) = (view.read(&index), view.meta(&index)) else { return };
    gitindex::entries(&data, |entry| {
        let Some(node) = tree.find(entry.path) else { return };
        // One changed in the same moment as the index was written may have changed since, unseen by its times.
        let latest = entry.mtime.max(entry.ctime);
        if (latest.0 as i64, latest.1 as i64) >= written.mtime {
            return;
        }
        let Some(found) = view.link_meta(&join(top, entry.path)) else { return };
        if entry.is(&found) {
            slots[node].blob = Some(entry.id);
        }
    });
}

fn change(watched: &Watched, event: &Event) {
    let Some(project) = watched.project.upgrade() else { return };
    let mut state = write(&project.state);
    let state = &mut *state;
    let Some(tree) = state.tree.clone().filter(|_| state.generation == watched.generation) else {
        state.stale = true;
        return;
    };
    let folder = watched.node as usize;
    let written = |slot: &mut Slot| *slot = Slot { writes: slot.writes + 1, ..Slot::default() };
    if event.mask & (libc::IN_DELETE_SELF | libc::IN_MOVE_SELF | libc::IN_UNMOUNT | libc::IN_IGNORED) != 0 {
        state.stale = true;
        let mut path = tree.path(folder);
        if !path.is_empty() {
            path.push(b'/');
        }
        state.changed_below.push(path);
        return;
    }
    // Where a repository begins, the rules of the one around it end.
    state.stale |= event.name == b".git" || NAMES_OF_RULES.contains(&event.name.as_slice());
    if event.name.is_empty() {
        // Of the folder itself: it may have been shut or opened.
        state.stale |= event.mask & libc::IN_ATTRIB != 0;
        return;
    }
    let mut path = tree.path(folder);
    if !path.is_empty() {
        path.push(b'/');
    }
    path.extend_from_slice(&event.name);
    let child = tree.child(folder, &event.name);
    if event.mask & libc::IN_ISDIR != 0 {
        state.stale |= event.mask & (CHANGES | libc::IN_ATTRIB) != 0;
        if event.mask & CHANGES != 0 {
            path.push(b'/');
            state.changed_below.push(path);
        }
        return;
    }
    if let Some(node) = child {
        written(&mut state.slots[node]);
    }
    // Names that came or went, and writes to a file that the tree does not know yet.
    if event.mask & CHANGES != 0 || child.is_none() {
        state.changed.insert(path);
    }
}
