//! Files, and what of them goes up: what looks like a secret, what the hosts or git LFS would lose, the trees to push,
//! and the files that the user gave.

use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use super::{base, path_text, BIG};
use crate::repo::{decode, git_with, os, text, Fields, Repo};
use crate::{stop, Result};

static SECRET: LazyLock<regex::bytes::Regex> = LazyLock::new(|| {
    regex::bytes::Regex::new(r"-----BEGIN [A-Z ]*PRIVATE KEY-----|\b(?:AKIA|ASIA)[0-9A-Z]{16}\b|\bgh[pousr]_[A-Za-z0-9]{36}|\bgithub_pat_\w{22,}|\bxox[baprs]-[A-Za-z0-9-]{10,}|\bsk-(?:ant-|proj-)?[A-Za-z0-9_-]{32,}")
        .expect("a fixed pattern")
});

pub fn secret_name(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    let example = ["example", "sample", "template"].iter().any(|end| name.ends_with(end));
    matches!(name.as_str(), ".env" | ".netrc" | ".pypirc" | "credentials.json" | "id_rsa" | "id_ed25519" | "id_ecdsa")
        || name.starts_with(".env.") && !example
        || [".pem", ".key", ".p12", ".pfx", ".keystore", ".jks"].iter().any(|end| name.ends_with(end))
}

pub fn secret_text(data: &[u8]) -> bool {
    SECRET.is_match(data)
}

/// The content that a pointer of git LFS stands for.
pub fn large_file(data: &[u8]) -> Option<String> {
    let rest = data.strip_prefix(b"version https://git-lfs.github.com/spec/")?;
    let sum = decode(rest).split_once("oid sha256:")?.1.get(..64)?.to_string();
    sum.bytes().all(|c| c.is_ascii_hexdigit()).then_some(sum)
}

/// Whether origin shows that it has this content. Only a folder of this computer can be looked into.
pub fn holds_large(origin: Option<&Path>, sum: &str) -> bool {
    let place = format!("lfs/objects/{}/{}/{sum}", &sum[..2], &sum[2..4]);
    origin.is_some_and(|origin| origin.join(&place).is_file() || origin.join(".git").join(&place).is_file())
}

pub struct Blob {
    pub bytes: u64,
    pub secret: bool,
    pub large: Option<String>,
}

/// An annotated tag's object and, where it tags a tag, that one too: each is an object of its own that goes up.
pub fn tag_objects(repo: &Repo, at: &str) -> Result<Vec<(String, Vec<u8>)>> {
    let (mut found, mut next) = (Vec::new(), Some(at.to_string()));
    while let Some(at) = next {
        let raw = git_with(repo.caller, &["cat-file", "tag", &at], &base(repo), &[], None)?.stdout;
        next = decode(&raw).strip_prefix("object ").and_then(|rest| rest.split_once("\ntype tag\n")).map(|(object, _)| object.to_string());
        found.push((at, raw));
    }
    Ok(found)
}

/// Each of these that is a file: its size, and what its content says. Some are read at a time, whatever their size.
pub fn blobs(repo: &Repo, names: &[&str]) -> Result<BTreeMap<String, Blob>> {
    let cwd = base(repo);
    let ask = |args: &[&str], names: &[&str]| git_with(repo.caller, args, &cwd, &[], Some(format!("{}\n", names.join("\n")).as_bytes()));
    let mut found = BTreeMap::new();
    if names.is_empty() {
        return Ok(found);
    }
    let sizes = ask(&["cat-file", "--batch-check=%(objectname) %(objecttype) %(objectsize)"], names)?;
    for line in decode(&sizes.stdout).lines() {
        if let [name, "blob", bytes] = line.split(' ').collect::<Vec<_>>()[..] {
            found.insert(name.to_string(), Blob { bytes: bytes.parse().unwrap_or(0), secret: false, large: None });
        }
    }
    let (mut parts, mut part, mut held) = (Vec::new(), Vec::new(), 0);
    for (name, blob) in found.iter().filter(|(_, blob)| blob.bytes <= BIG) {
        if held + blob.bytes > 32_000_000 && !part.is_empty() {
            parts.push(std::mem::take(&mut part));
            held = 0;
        }
        part.push(name.clone());
        held += blob.bytes;
    }
    parts.push(part);
    for part in parts.iter().filter(|part| !part.is_empty()) {
        let read = ask(&["cat-file", "--batch"], &part.iter().map(String::as_str).collect::<Vec<_>>())?.stdout;
        let mut at = 0;
        while let Some(end) = read[at..].iter().position(|&c| c == b'\n') {
            let head = decode(&read[at..at + end]);
            let mut words = head.split(' ');
            let (name, bytes) = (words.next().unwrap_or(""), words.nth(1).and_then(|bytes| bytes.parse::<usize>().ok()).unwrap_or(0));
            let from = at + end + 1;
            let data = &read[from..(from + bytes).min(read.len())];
            if let Some(blob) = found.get_mut(name) {
                (blob.secret, blob.large) = (secret_text(data), large_file(data));
            }
            at = (from + bytes + 1).min(read.len());
        }
    }
    Ok(found)
}

/// The mode that git gives a file or a link.
fn mode_of(file: &Path) -> Option<&'static str> {
    let found = fs::symlink_metadata(file).ok()?;
    match found {
        _ if found.is_symlink() => Some("120000"),
        _ if !found.is_file() => None,
        _ if found.permissions().mode() & 0o111 != 0 => Some("100755"),
        _ => Some("100644"),
    }
}

/// Mode and name of content of each file and link; `write`: git keeps them.
fn hashes(repo: &Repo, files: &[&Path], write: bool) -> Result<Vec<(&'static str, String)>> {
    let cwd = base(repo);
    let hash = |how: &str, given: &[u8]| -> Result<Vec<String>> {
        let mut args = vec!["hash-object", "--no-filters", how];
        args.extend(write.then_some("-w"));
        let run = git_with(repo.caller, &args, &cwd, &[], Some(given))?;
        if !run.status.success() {
            return stop(format!("git hash-object failed: {}", decode(&run.stderr).trim()));
        }
        Ok(decode(&run.stdout).lines().map(str::to_string).collect())
    };
    let modes: Vec<&str> = files.iter().map(|file| mode_of(file).unwrap_or("100644")).collect();
    let paths: String = files.iter().zip(&modes).filter(|(_, mode)| **mode != "120000").map(|(file, _)| format!("{}\n", text(file))).collect();
    let mut plain = if paths.is_empty() { Vec::new() } else { hash("--stdin-paths", os(&paths).as_encoded_bytes())? }.into_iter();
    let mut found = Vec::new();
    for (file, mode) in files.iter().zip(modes) {
        let sum = match mode {
            "120000" => hash("--stdin", fs::read_link(file)?.as_os_str().as_bytes())?.pop(),
            _ => plain.next(),
        };
        let Some(sum) = sum else { return stop(format!("git hash-object gave nothing for {}", file.display())) };
        found.push((mode, sum));
    }
    Ok(found)
}

/// A file of its own to build a tree in, so no index of anybody changes.
pub struct Index(pub PathBuf);

impl Index {
    pub fn new(repo: &Repo) -> Index {
        Index(repo.home.join(format!("wrap-index-{}", std::process::id())))
    }

    pub fn git(&self, repo: &Repo, args: &[&str], cwd: &Path, given: Option<&[u8]>) -> Result<String> {
        let file = text(&self.0);
        let run = git_with(repo.caller, args, cwd, &[("GIT_INDEX_FILE", &file)], given)?;
        if !run.status.success() {
            return stop(format!("git {} failed: {}", args.first().copied().unwrap_or_default(), decode(&run.stderr).trim()));
        }
        Ok(decode(&run.stdout).trim_end_matches('\n').to_string())
    }
}

impl Drop for Index {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// A tree of these files of the computer under these names, and of what `kept` has of an earlier tree.
pub fn tree_of(repo: &Repo, files: &[(String, PathBuf)], kept: &[(String, (String, String))]) -> Result<String> {
    let cwd = base(repo);
    let found = hashes(repo, &files.iter().map(|(_, file)| file.as_path()).collect::<Vec<_>>(), true)?;
    let mut lines: String = kept.iter().map(|(name, (mode, sum))| format!("{mode} {sum}\t{name}\0")).collect();
    lines.extend(files.iter().zip(found).map(|((name, _), (mode, sum))| format!("{mode} {sum}\t{name}\0")));
    let index = Index::new(repo);
    index.git(repo, &["update-index", "-z", "--index-info"], &cwd, Some(os(&lines).as_encoded_bytes()))?;
    index.git(repo, &["write-tree"], &cwd, None)
}

/// The name of a file in the list: `home/` under `.git/agent`, `files/` of the project, else `outside/`.
pub fn in_list(repo: &Repo, file: &Path) -> String {
    let root = repo.checkout().unwrap_or_else(|| repo.here.clone());
    match (file.strip_prefix(&repo.home), file.strip_prefix(&root)) {
        (Ok(rest), _) => format!("home/{}", text(rest)),
        (_, Ok(rest)) => format!("files/{}", text(rest)),
        _ => format!("outside/{}", text(file).trim_start_matches('/')),
    }
}

/// Where the file of such a name is here.
pub fn source(repo: &Repo, name: &str) -> PathBuf {
    let (space, rest) = name.split_once('/').unwrap_or((name, ""));
    let root = match space {
        "home" => repo.home.clone(),
        "files" => repo.checkout().unwrap_or_else(|| repo.here.clone()),
        _ => {
            let there = Path::new("/").join(os(rest));
            // In a clone, what came from outside lies under `kept/`.
            return if there.symlink_metadata().is_ok() { there } else { repo.home.join("kept/outside").join(os(rest)) };
        }
    };
    root.join(os(rest))
}

/// Every file and link at or under `path`, named from `name`. Also the folders that are empty, and the repositories of
/// their own, whose history no tree holds.
pub fn under(name: &str, path: &Path, found: &mut Vec<(String, PathBuf)>, empty: &mut Vec<String>, repos: &mut Vec<PathBuf>) {
    if mode_of(path).is_some() {
        found.push((name.to_string(), path.to_path_buf()));
        return;
    }
    // A repository of its own: none of it is taken. (`files/`: the project itself.)
    if name != "files/" && path.join(".git").symlink_metadata().is_ok() {
        repos.push(path.to_path_buf());
        return;
    }
    let Ok(entries) = fs::read_dir(path) else { return };
    let mut none = true;
    for entry in entries.flatten() {
        none = false;
        if entry.file_name() != ".git" {
            under(&format!("{name}/{}", text(Path::new(&entry.file_name()))), &entry.path(), found, empty, repos);
        }
    }
    if none {
        empty.push(name.to_string());
    }
}

/// Of the files at or under `path`, those that origin's list does not hold as they are now. A file counts only under a
/// name that the user gave.
pub fn unlisted(repo: &Repo, book: &Value, path: &Path, list: &BTreeMap<String, (String, String)>) -> Result<(usize, Vec<PathBuf>)> {
    let given: Vec<(&str, PathBuf)> = book.strs("given").into_iter().map(|name| (name, source(repo, name))).collect();
    let (mut files, mut empty, mut repos) = (Vec::new(), Vec::new(), Vec::new());
    under(&path_text(path), path, &mut files, &mut empty, &mut repos);
    let all = hashes(repo, &files.iter().map(|(_, file)| file.as_path()).collect::<Vec<_>>(), false)?;
    let count = files.len();
    let missing = files.into_iter().zip(all).filter(|((_, file), (mode, sum))| {
        let listed = given.iter().find_map(|(name, root)| {
            let rest = file.strip_prefix(root).ok()?;
            list.get(&if rest.as_os_str().is_empty() { name.to_string() } else { format!("{name}/{}", text(rest)) })
        });
        listed.is_none_or(|(was, held)| was != mode || held != sum)
    });
    Ok((count, missing.map(|((_, file), _)| file).chain(repos).collect()))
}
