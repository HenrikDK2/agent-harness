//! Git's index, read as it stands: the tracked files of a checkout, and for each what was seen of it when it was added.

use super::view::{join, Kind, Meta, View};

pub struct Entry<'a> {
    /// From the top of the checkout.
    pub path: &'a [u8],
    pub id: [u8; 20],
    pub size: u32,
    pub mtime: (u32, u32),
    pub ctime: (u32, u32),
    pub ino: u32,
}

impl Entry<'_> {
    /// Whether the file is still as git saw it. Git keeps the lower half of each number.
    pub fn is(&self, found: &Meta) -> bool {
        let half = |(seconds, nanos): (i64, i64)| (seconds as u32, nanos as u32);
        found.kind == Kind::File && (found.size as u32, found.ino as u32, half(found.mtime), half(found.ctime)) == (self.size, self.ino, self.mtime, self.ctime)
    }
}

/// The top of the checkout that holds this folder, and the folder of its git files. Paths are the caller's.
pub fn checkout(view: &View, folder: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let mut top = folder.to_vec();
    loop {
        let dot = join(&top, b".git");
        if let Some(found) = view.meta(&dot) {
            if found.kind == Kind::Folder {
                return Some((top, dot));
            }
            let text = view.read(&dot)?;
            let path = text.strip_prefix(b"gitdir: ")?.split(|&c| c == b'\n').next()?;
            return Some((top.clone(), join(&top, path)));
        }
        if top == b"/" || top.is_empty() {
            return None;
        }
        let cut = top.iter().rposition(|&c| c == b'/')?;
        top.truncate(cut.max(1));
    }
}

fn number(bytes: &[u8], at: usize) -> u32 {
    bytes.get(at..at + 4).map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

/// Calls `each` for every entry. A split or unknown index gives none.
pub fn entries(data: &[u8], mut each: impl FnMut(Entry)) {
    if data.len() < 12 || &data[..4] != b"DIRC" {
        return;
    }
    let version = number(data, 4);
    if !(2..=4).contains(&version) {
        return;
    }
    let mut at = 12;
    let mut before: Vec<u8> = Vec::new();
    for _ in 0..number(data, 8) {
        let start = at;
        if at + 62 > data.len() {
            return;
        }
        let flags = u16::from_be_bytes([data[at + 60], data[at + 61]]);
        let mut id = [0; 20];
        id.copy_from_slice(&data[at + 40..at + 60]);
        let (ctime, mtime) = ((number(data, at), number(data, at + 4)), (number(data, at + 8), number(data, at + 12)));
        let (ino, size) = (number(data, at + 20), number(data, at + 36));
        at += if flags & 0x4000 != 0 { 64 } else { 62 };
        let strip = if version == 4 {
            let mut byte = data[at];
            let mut strip = (byte & 127) as usize;
            while byte & 128 != 0 && at + 1 < data.len() {
                at += 1;
                byte = data[at];
                strip = ((strip + 1) << 7) + (byte & 127) as usize;
            }
            at += 1;
            strip
        } else {
            0
        };
        let Some(length) = data.get(at..).and_then(|rest| memchr::memchr(0, rest)) else { return };
        let name = &data[at..at + length];
        at += length + 1;
        if version == 4 {
            before.truncate(before.len().saturating_sub(strip));
            before.extend_from_slice(name);
        } else {
            before.clear();
            before.extend_from_slice(name);
            at = start + (at - start - 1) / 8 * 8 + 8;
        }
        // Links and submodules too, as `git ls-files` lists them.
        each(Entry { path: &before, id, size, mtime, ctime, ino });
    }
}

/// Tracked files below the caller's folder that have this name, as paths from that folder.
pub fn named(view: &View, name: &[u8], most: usize) -> Vec<Vec<u8>> {
    let mut found = Vec::new();
    let Some((top, git)) = checkout(view, &view.at) else { return found };
    let Some(data) = view.read(&join(&git, b"index")) else { return found };
    let mut below = view.at[top.len().min(view.at.len())..].to_vec();
    if below.first() == Some(&b'/') {
        below.remove(0);
    }
    if !below.is_empty() {
        below.push(b'/');
    }
    entries(&data, |entry| {
        if found.len() >= most {
            return;
        }
        if let Some(rest) = entry.path.strip_prefix(below.as_slice()) {
            if rest == name || (rest.ends_with(name) && rest[..rest.len() - name.len()].ends_with(b"/")) {
                found.push(rest.to_vec());
            }
        }
    });
    found
}
