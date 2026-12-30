//! What an edit in the user's own checkout may still touch: what git leaves out, and what `.agent.toml` names.

use super::{bytes, env, home, join, path};
use crate::lookup::{gitindex, view::View};
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use std::fs;
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------- what git ignores

fn rules(file: &Path) -> Option<Gitignore> {
    let text = fs::read(file).ok()?;
    let mut builder = GitignoreBuilder::new("");
    for line in text.split(|&c| c == b'\n') {
        if let Ok(line) = std::str::from_utf8(line.strip_suffix(b"\r").unwrap_or(line)) {
            let _ = builder.add_line(None, line.strip_prefix('\u{feff}').unwrap_or(line));
        }
    }
    builder.build().ok().filter(|built| !built.is_empty())
}

/// `core.excludesFile` as the last of git's settings files names it, else git's own place for it.
fn excludes_file(root: &Path) -> Option<PathBuf> {
    let home = home();
    let config = env("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".config"));
    let expand = |value: &str| value.strip_prefix("~/").map_or_else(|| PathBuf::from(value), |rest| home.join(rest));
    let mut left = vec![join(root, ".git/config")];
    match env("GIT_CONFIG_GLOBAL") {
        Some(named) => left.push(named.into()),
        None => left.extend([home.join(".gitconfig"), config.join("git/config")]),
    }
    left.push("/etc/gitconfig".into());
    // The last of this list is read first, and a later value replaces an earlier one.
    let mut named = None;
    let mut read = 0;
    while let Some(file) = left.pop() {
        read += 1;
        let Ok(text) = fs::read_to_string(&file) else { continue };
        let mut section = String::new();
        let mut included = Vec::new();
        for line in text.lines().map(str::trim) {
            if let Some(header) = line.strip_prefix('[') {
                section = header.split([']', ' ']).next().unwrap_or_default().to_ascii_lowercase();
                continue;
            }
            let Some((key, value)) = line.split_once('=') else { continue };
            let (key, value) = (key.trim().to_ascii_lowercase(), value.trim().trim_matches('"'));
            match (section.as_str(), key.as_str()) {
                ("core", "excludesfile") => named = Some(expand(value)),
                ("include", "path") if read < 20 => included.push(file.parent().unwrap_or(Path::new("/")).join(expand(value))),
                _ => {}
            }
        }
        left.extend(included.into_iter().rev());
    }
    Some(named.unwrap_or_else(|| config.join("git/ignore")))
}

/// What `git check-ignore -q NAME` says: a path that git does not track and that its rules leave out.
pub(super) fn ignored(root: &Path, name: &[u8]) -> bool {
    let inside = |held: &[u8], path: &[u8]| path.len() > held.len() && path.starts_with(held) && path[held.len()] == b'/';
    let mut tracked = false;
    if let Some(index) = View::own().read(bytes(&join(root, ".git/index"))) {
        gitindex::entries(&index, |entry| tracked |= entry.path == name || inside(name, entry.path) || inside(entry.path, name));
    }
    if tracked {
        return false;
    }
    let parts: Vec<&[u8]> = name.split(|&c| c == b'/').collect();
    let mut folders: Vec<Option<Gitignore>> = Vec::with_capacity(parts.len());
    let below = [rules(&join(root, ".git/info/exclude")), excludes_file(root).and_then(|file| rules(&root.join(file)))];
    for end in 1..=parts.len() {
        let folder = parts[..end - 1].join(&b'/');
        folders.push(rules(&root.join(path(&folder)).join(".gitignore")));
        let folder = end < parts.len() || root.join(path(name)).is_dir();
        let nearest = folders.iter().enumerate().rev().filter_map(|(from, rules)| Some((from, rules.as_ref()?)));
        let found = nearest.chain(below.iter().flatten().map(|rules| (0, rules))).find_map(|(from, rules)| {
            let found = rules.matched(path(&parts[from..end].join(&b'/')), folder);
            (!found.is_none()).then(|| found.is_ignore())
        });
        // Nothing below a folder that is left out can be taken back.
        if found == Some(true) {
            return true;
        }
    }
    false
}

// ---------------------------------------------------------------- .agent.toml

/// The value of `direct` at the top of a TOML file, as the starts of names. Nothing where the file is not TOML:
/// the whole text is walked through, as a broken file means that nothing is decided by it.
pub(super) fn direct(text: &str) -> Option<Vec<String>> {
    let mut reader = Toml { rest: text };
    let mut found = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut top = true;
    loop {
        reader.blank(true);
        if reader.rest.is_empty() {
            return Some(found);
        }
        if reader.eat("[") {
            let twice = reader.eat("[");
            reader.key()?;
            if !reader.eat("]") || (twice && !reader.eat("]")) {
                return None;
            }
            top = false;
        } else {
            let key = reader.key()?;
            if !reader.eat("=") {
                return None;
            }
            let value = reader.value(0)?;
            if top {
                if seen.contains(&key) {
                    return None;
                }
                if key == "direct" {
                    found = match value {
                        Item::Text(text) => text.chars().map(String::from).collect(),
                        Item::List(items) => items.into_iter().map(|item| if let Item::Text(text) = item { Some(text) } else { None }).collect::<Option<_>>()?,
                        Item::Other => return None,
                    };
                }
                seen.push(key);
            }
        }
        reader.blank(false);
        if !reader.rest.is_empty() && !reader.eat("\n") && !reader.eat("\r\n") {
            return None;
        }
    }
}

enum Item {
    Text(String),
    List(Vec<Item>),
    Other,
}

struct Toml<'a> {
    rest: &'a str,
}

impl Toml<'_> {
    fn eat(&mut self, word: &str) -> bool {
        let found = self.rest.strip_prefix(word);
        if let Some(rest) = found {
            self.rest = rest;
        }
        found.is_some()
    }

    /// Spaces and comments, and with `lines` also line ends.
    fn blank(&mut self, lines: bool) {
        loop {
            self.rest = self.rest.trim_start_matches([' ', '\t']);
            if self.rest.starts_with('#') {
                self.rest = &self.rest[self.rest.find('\n').unwrap_or(self.rest.len())..];
            }
            if !(lines && (self.eat("\n") || self.eat("\r\n"))) {
                return;
            }
        }
    }

    fn key(&mut self) -> Option<String> {
        let mut whole = String::new();
        loop {
            self.blank(false);
            if self.rest.starts_with(['"', '\'']) {
                whole.push_str(&self.string()?);
            } else {
                let size = self.rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-').unwrap_or(self.rest.len());
                if size == 0 {
                    return None;
                }
                whole.push_str(&self.rest[..size]);
                self.rest = &self.rest[size..];
            }
            self.blank(false);
            if !self.eat(".") {
                return Some(whole);
            }
            whole.push('.');
        }
    }

    fn string(&mut self) -> Option<String> {
        let end = ["\"\"\"", "'''", "\"", "'"].into_iter().find(|end| self.eat(end))?;
        let (plain, long) = (end.starts_with('\''), end.len() == 3);
        if long {
            let _ = self.eat("\n") || self.eat("\r\n");
        }
        let mut text = String::new();
        loop {
            if self.eat(end) {
                return Some(text);
            }
            let mut letters = self.rest.chars();
            let mut c = letters.next()?;
            if c == '\n' && !long {
                return None;
            }
            if c == '\\' && !plain {
                c = match letters.next()? {
                    'n' => '\n',
                    't' => '\t',
                    'r' => '\r',
                    'b' => '\x08',
                    'f' => '\x0c',
                    c @ ('"' | '\\') => c,
                    size @ ('u' | 'U') => {
                        let digits: String = letters.by_ref().take(if size == 'u' { 4 } else { 8 }).collect();
                        char::from_u32(u32::from_str_radix(&digits, 16).ok()?)?
                    }
                    ' ' | '\t' | '\r' | '\n' if long => {
                        self.rest = letters.as_str().trim_start_matches([' ', '\t', '\r', '\n']);
                        continue;
                    }
                    _ => return None,
                };
            }
            text.push(c);
            self.rest = letters.as_str();
        }
    }

    fn value(&mut self, depth: usize) -> Option<Item> {
        self.blank(false);
        if self.rest.starts_with(['"', '\'']) {
            return self.string().map(Item::Text);
        }
        if depth > 50 {
            return None;
        }
        if self.eat("[") {
            let mut items = Vec::new();
            loop {
                self.blank(true);
                if self.eat("]") {
                    return Some(Item::List(items));
                }
                items.push(self.value(depth + 1)?);
                self.blank(true);
                if !self.eat(",") && !self.rest.starts_with(']') {
                    return None;
                }
            }
        }
        if self.eat("{") {
            loop {
                self.blank(false);
                if self.eat("}") {
                    return Some(Item::Other);
                }
                self.key()?;
                if !self.eat("=") {
                    return None;
                }
                self.value(depth + 1)?;
                self.blank(false);
                if !self.eat(",") && !self.rest.starts_with('}') {
                    return None;
                }
            }
        }
        let size = self.rest.find(['\n', ',', ']', '}', '#']).unwrap_or(self.rest.len());
        let word = self.rest[..size].trim_end();
        let number = word.trim_start_matches(['+', '-']);
        let known = matches!(word, "true" | "false") || matches!(number, "inf" | "nan") || (number.starts_with(|c: char| c.is_ascii_digit()) && number.chars().all(|c| c.is_ascii_hexdigit() || "xob_.:+-TZtz ".contains(c)));
        self.rest = &self.rest[size..];
        known.then_some(Item::Other)
    }
}
