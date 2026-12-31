//! The project's types and functions, and which of them are likely two for one job. How much a word of a name says is
//! taken from the project itself: one that very many names have says nothing.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use agent_walls::lookup::outline::{definitions, Definition};
use regex::Regex;
use serde_json::{json, Value};

use crate::refactor::{kept_by_blob, sources, Source};
use crate::claim::last_try;
use crate::repo::{find_mut, git, git_fine, names, Fields, Repo};
use crate::workflows::flow;
use crate::{stop, Result};

/// A word is common when more names than this have it, or more than one name in 100.
const COMMON: usize = 6;
/// A name that is in more files than this is how things are called here, not one job done again.
const CONVENTION: usize = 4;

pub struct Def {
    pub file: String,
    pub line: usize,
    pub name: String,
    pub is_type: bool,
    words: Vec<String>,
}

impl Def {
    pub fn place(&self) -> String {
        format!("{} {}:{}", self.name, self.file, self.line)
    }
}

/// The words of a name, small letters, without a plural `s`, in order of the alphabet.
fn words(name: &str) -> Vec<String> {
    let chars: Vec<char> = name.chars().collect();
    let mut found = vec![String::new()];
    for (at, &c) in chars.iter().enumerate() {
        let capital = c.is_uppercase()
            && at > 0
            && (chars[at - 1].is_lowercase() || chars[at - 1].is_uppercase() && chars.get(at + 1).is_some_and(|next| next.is_lowercase()));
        if capital || !c.is_alphanumeric() {
            found.push(String::new());
        }
        if c.is_alphanumeric() {
            if let Some(word) = found.last_mut() {
                word.extend(c.to_lowercase());
            }
        }
    }
    for word in &mut found {
        if word.len() > 3 && word.ends_with('s') && !word.ends_with("ss") {
            word.pop();
        }
    }
    found.retain(|word| word.len() > 1);
    found.sort_unstable();
    found.dedup();
    found
}

fn test(file: &str) -> bool {
    let mut parts: Vec<&str> = file.split('/').collect();
    let name = parts.pop().unwrap_or("");
    let stem = name.split('.').next().unwrap_or("");
    parts.iter().any(|part| matches!(*part, "tests" | "test" | "__tests__" | "testdata" | "fixtures" | "benches" | "examples") || part.ends_with("_tests"))
        || stem.starts_with("test_")
        || stem.starts_with("tests_")
        || stem.ends_with("_test")
        || stem.ends_with("_tests")
        || matches!(stem, "tests" | "conftest")
        || name.contains(".test.")
        || name.contains(".spec.")
}

/// The language: names are only compared within one, so that two sides of a binding are no doubles.
fn family(file: &str) -> &str {
    match file.rsplit_once('.').map_or("", |(_, end)| end) {
        "js" | "jsx" | "ts" | "tsx" | "mjs" | "cjs" => "js",
        "sh" | "bash" | "zsh" => "sh",
        other => other,
    }
}

/// Whether one file is in the crate or package that is the API of the other's: `x` beside `x_api` or `x-api`.
fn api_of(one: &str, other: &str) -> bool {
    one.split('/').any(|part| {
        let base = part.strip_suffix("_api").or_else(|| part.strip_suffix("-api"));
        base.is_some_and(|base| other.split('/').any(|each| each == base))
    })
}

fn made_of(file: &str, found: Vec<Definition>) -> impl Iterator<Item = Def> + '_ {
    found.into_iter().map(move |each| Def { file: file.to_string(), line: each.line, words: words(&each.name), name: each.name, is_type: each.is_type })
}

fn encode(found: &[Definition]) -> Vec<u8> {
    let mut out = Vec::new();
    for each in found.iter().filter(|each| each.name.len() < 256) {
        out.extend_from_slice(&(each.line as u32).to_le_bytes());
        out.push(u8::from(each.is_type));
        out.push(each.name.len() as u8);
        out.extend_from_slice(each.name.as_bytes());
    }
    out
}

fn decode(mut rest: &[u8]) -> Vec<Definition> {
    let mut found = Vec::new();
    while rest.len() >= 6 {
        let size = rest[5] as usize;
        let Some(name) = rest.get(6..6 + size) else { break };
        let line = u32::from_le_bytes(rest[..4].try_into().unwrap_or_default()) as usize;
        found.push(Definition { line, is_type: rest[4] == 1, name: String::from_utf8_lossy(name).into_owned() });
        rest = &rest[6 + size..];
    }
    found
}

/// The definitions of main, outside tests and what a program made.
pub struct Index {
    pub defs: Vec<Def>,
    /// How many different names have this word.
    names_with: HashMap<String, usize>,
    /// The files that define this name.
    files_of: HashMap<String, usize>,
    /// The definitions that have this word, for the words that say something.
    having: HashMap<String, Vec<usize>>,
    common: usize,
}

impl Index {
    pub fn of_main(repo: &Repo) -> Result<Index> {
        let files: Vec<Source> = sources(repo)?.into_iter().filter(|each| !test(&each.name)).collect();
        let kept = kept_by_blob(repo, "refactor-definitions", &files, |file, content| encode(&definitions(file.as_bytes(), content.as_bytes())))?;
        let defs = files.iter().zip(&kept).flat_map(|(file, payload)| made_of(&file.name, decode(payload))).collect();
        Ok(Index::of(defs))
    }

    /// The part of it that shares a word with `asked`. What main's list says is written once for each commit of main,
    /// and only the lines with these words are read again: every `done` and every brief looks here.
    fn about_words(repo: &Repo, asked: &HashSet<String>) -> Result<Index> {
        let head = git(repo.caller, &["rev-parse", &repo.main], &repo.home)?;
        let path = repo.home.join("refactor-index");
        let kept = fs::read_to_string(&path).unwrap_or_default();
        let Some(common) = kept.strip_prefix(&format!("{head} ")).and_then(|rest| rest.lines().next()?.parse().ok()) else {
            let index = Index::of_main(repo)?;
            index.keep(repo, &path, &head)?;
            return Ok(index);
        };
        let fault = |why: regex::Error| crate::Error::Fault(why.to_string());
        let either = |words: &HashSet<String>| words.iter().map(|word| regex::escape(word)).collect::<Vec<_>>().join("|");
        let mut index = Index { defs: Vec::new(), names_with: HashMap::new(), files_of: HashMap::new(), having: HashMap::new(), common };
        if asked.is_empty() {
            return Ok(index);
        }
        // A definition: ` word word \tname\tfile\tline\ttype\tfiles`.
        for found in Regex::new(&format!(r"(?m)^ (?:\S+ )*(?:{}) .*$", either(asked))).map_err(fault)?.find_iter(&kept) {
            let mut parts = found.as_str().split('\t');
            let (Some(words), Some(name), Some(file), Some(line), Some(is_type), Some(files)) = (parts.next(), parts.next(), parts.next(), parts.next(), parts.next(), parts.next()) else { continue };
            index.files_of.insert(name.to_string(), files.parse().unwrap_or(0));
            let words = words.split_whitespace().map(str::to_string).collect();
            index.defs.push(Def { file: file.to_string(), line: line.parse().unwrap_or(0), name: name.to_string(), is_type: is_type == "1", words });
        }
        // How many names have each word of these: `=word count`.
        let seen: HashSet<String> = index.defs.iter().flat_map(|def| def.words.iter().cloned()).chain(asked.iter().cloned()).collect();
        for found in Regex::new(&format!(r"(?m)^=({}) (\d+)$", either(&seen))).map_err(fault)?.captures_iter(&kept) {
            index.names_with.insert(found[1].to_string(), found[2].parse().unwrap_or(0));
        }
        index.connect();
        Ok(index)
    }

    fn keep(&self, repo: &Repo, path: &Path, head: &str) -> Result<()> {
        let mut out = format!("{head} {}\n", self.common);
        for (word, count) in &self.names_with {
            out += &format!("={word} {count}\n");
        }
        for def in &self.defs {
            let words: String = def.words.iter().map(|word| format!("{word} ")).collect();
            out += &format!(" {words}\t{}\t{}\t{}\t{}\t{}\n", def.name, def.file, def.line, u8::from(def.is_type), self.files_of.get(&def.name).copied().unwrap_or(0));
        }
        // Whole or not at all: others read it meanwhile.
        let next = repo.home.join(format!("refactor-index-{}", repo.caller.pid));
        fs::write(&next, out)?;
        fs::rename(&next, path)?;
        Ok(())
    }

    fn connect(&mut self) {
        for (at, def) in self.defs.iter().enumerate() {
            for word in def.words.iter().filter(|word| self.names_with.get(*word).map_or(true, |&count| count <= self.common)) {
                self.having.entry(word.clone()).or_default().push(at);
            }
        }
    }

    fn of(defs: Vec<Def>) -> Index {
        let mut seen: HashMap<&str, HashSet<&str>> = HashMap::new();
        for def in &defs {
            seen.entry(&def.name).or_default().insert(&def.file);
        }
        let mut names_with: HashMap<String, usize> = HashMap::new();
        let mut counted = HashSet::new();
        for def in &defs {
            if counted.insert(def.name.as_str()) {
                for word in &def.words {
                    *names_with.entry(word.clone()).or_default() += 1;
                }
            }
        }
        let common = COMMON.max(seen.len() / 100);
        let files_of = seen.into_iter().map(|(name, files)| (name.to_string(), files.len())).collect();
        let mut index = Index { defs, names_with, files_of, having: HashMap::new(), common };
        index.connect();
        index
    }

    fn says(&self, word: &str) -> bool {
        self.names_with.get(word).map_or(true, |&count| count <= self.common)
    }

    /// Whether these two are likely one job done twice: the same name, or names that differ only in common words.
    fn double(&self, one: &Def, other: &Def) -> bool {
        if one.file == other.file || one.is_type != other.is_type || family(&one.file) != family(&other.file) || api_of(&one.file, &other.file) || api_of(&other.file, &one.file) {
            return false;
        }
        if self.files_of.get(&other.name).is_some_and(|&count| count > CONVENTION) || matches!(one.name.as_str(), "main") {
            return false;
        }
        let shared = one.words.iter().filter(|word| other.words.contains(word) && self.says(word)).count();
        // One word says too little: `step` and `reset` are what things do, and a type of one word only counts where a
        // file is named after it. With `to` or `from` the order of the words matters.
        if one.words == other.words {
            let turned = one.name != other.name && one.words.iter().any(|word| word == "to" || word == "from");
            let says = one.words.len() > 1 || one.is_type && (named_for(one) || named_for(other));
            return shared > 0 && says && !turned;
        }
        // Nearly the same: types that share two words that say something and differ only in common ones.
        let apart = one.words.iter().filter(|word| !other.words.contains(word)).chain(other.words.iter().filter(|word| !one.words.contains(word)));
        one.is_type && shared > 1 && apart.clone().all(|word| !self.says(word))
    }

    /// The definitions on main that this one likely doubles, the same name first.
    fn doubled(&self, new: &Def) -> Vec<&Def> {
        let mut at: Vec<usize> = new.words.iter().filter_map(|word| self.having.get(word)).flatten().copied().collect();
        at.sort_unstable();
        at.dedup();
        let mut found: Vec<&Def> = at.into_iter().map(|at| &self.defs[at]).filter(|each| self.double(new, each)).collect();
        found.sort_by_key(|each| (each.name != new.name, each.words != new.words));
        found
    }

    /// The likely doubles in groups, the largest first.
    pub fn groups(&self) -> Vec<Vec<&Def>> {
        fn root(up: &mut [usize], mut at: usize) -> usize {
            while up[at] != at {
                up[at] = up[up[at]];
                at = up[at];
            }
            at
        }
        let mut up: Vec<usize> = (0..self.defs.len()).collect();
        for places in self.having.values() {
            for (nth, &one) in places.iter().enumerate() {
                for &other in &places[nth + 1..] {
                    if self.double(&self.defs[one], &self.defs[other]) && self.double(&self.defs[other], &self.defs[one]) {
                        let (a, b) = (root(&mut up, one), root(&mut up, other));
                        up[a.max(b)] = a.min(b);
                    }
                }
            }
        }
        let mut groups: HashMap<usize, Vec<&Def>> = HashMap::new();
        for at in 0..self.defs.len() {
            groups.entry(root(&mut up, at)).or_default().push(&self.defs[at]);
        }
        let mut groups: Vec<(usize, Vec<&Def>)> = groups.into_iter().filter(|(_, group)| group.len() > 1).collect();
        // First the surer ones: two words that say something, or two files named after it. Then the largest.
        groups.sort_by_cached_key(|(first, group)| {
            let sure = group[0].words.iter().filter(|word| self.says(word)).count() > 1 || group.iter().filter(|each| named_for(each)).count() > 1;
            (std::cmp::Reverse((sure, group.len(), group[0].is_type)), *first)
        });
        groups.into_iter().map(|each| each.1).collect()
    }

    /// What is there already that these words are about: names whose saying words the text has, the most said first.
    pub fn about(&self, asked: &HashSet<String>, most: usize) -> Vec<&Def> {
        let mut found: Vec<(usize, usize, bool, &Def)> = self
            .defs
            .iter()
            .filter_map(|def| {
                let hit = def.words.iter().filter(|word| asked.contains(*word) && self.says(word)).count();
                let weight: usize = def.words.iter().filter(|word| asked.contains(*word) && self.says(word)).map(|word| self.common + 1 - self.names_with[word].min(self.common)).sum();
                // Two of its words, or all of what it says.
                let all = hit > 0 && def.words.iter().all(|word| !self.says(word) || asked.contains(word));
                (hit > 1 || all).then_some((hit, weight, def.is_type, def))
            })
            .collect();
        found.sort_by_key(|each| std::cmp::Reverse((each.0, each.2, each.1)));
        let mut named = HashSet::new();
        found.into_iter().map(|each| each.3).filter(|def| named.insert(&def.name)).take(most).collect()
    }
}

/// Whether the file is named after what it defines, which is then what the file is about.
fn named_for(def: &Def) -> bool {
    let stem = Path::new(&def.file).file_stem().and_then(|it| it.to_str()).unwrap_or("");
    words(stem) == def.words
}

/// A new definition that likely doubles one of main: its name, its place, and the places of up to two old ones.
pub struct Double {
    pub name: String,
    pub new: String,
    pub old: Vec<String>,
}

/// The definitions the work in `folder` adds to what was at `base` that likely double one of main, the surest first:
/// types, then what a file is named after, then the same name, then the rarest words. One whose old definition the
/// work took away replaces it, and is none.
pub fn added(repo: &Repo, folder: &Path, base: &str) -> Result<Vec<Double>> {
    let mut changed = names(repo.caller, &["diff", "--name-only", "--no-renames", base], folder)?;
    changed.extend(names(repo.caller, &["ls-files", "--others", "--exclude-standard"], folder)?);
    let mut fresh: Vec<Def> = Vec::new();
    let mut now: HashMap<&str, HashSet<String>> = HashMap::new();
    for file in changed.iter().filter(|file| !test(file)) {
        let content = fs::read(folder.join(file)).unwrap_or_default();
        let found = definitions(file.as_bytes(), &content);
        now.insert(file, found.iter().map(|each| each.name.clone()).collect());
        if found.is_empty() {
            continue;
        }
        let was = git_fine(repo.caller, &["cat-file", "blob", &format!("{base}:{file}")], folder)?;
        let was: HashSet<String> = if was.status.success() { definitions(file.as_bytes(), &was.stdout).into_iter().map(|each| each.name).collect() } else { HashSet::new() };
        fresh.extend(made_of(file, found).filter(|each| !was.contains(&each.name)));
    }
    if fresh.is_empty() {
        return Ok(Vec::new());
    }
    // What a program made is not the worker's.
    let files: Vec<&str> = fresh.iter().map(|each| each.file.as_str()).collect();
    let made = crate::refactor::made(repo.caller, folder, &files)?;
    let asked: HashSet<String> = fresh.iter().flat_map(|each| each.words.iter().cloned()).collect();
    let index = Index::about_words(repo, &asked)?;
    let mut found = Vec::new();
    let mut said = HashSet::new();
    for new in fresh.iter().filter(|each| !made.contains(&each.file)) {
        let stays = |old: &&Def| now.get(old.file.as_str()).map_or(true, |there| there.contains(&old.name));
        let mut old: Vec<&Def> = index.doubled(new).into_iter().filter(stays).collect();
        old.sort_by_key(|each| (!named_for(each), each.name != new.name));
        let Some(first) = old.first() else { continue };
        // Each name once, and each old one once.
        if said.insert(new.name.clone()) && said.insert(first.place()) {
            let rank = (!new.is_type, 2 - usize::from(named_for(new)) - usize::from(named_for(first)), first.name != new.name, new.words.iter().map(|word| index.names_with.get(word).copied().unwrap_or(0)).min());
            found.push((rank, Double { name: new.name.clone(), new: new.place(), old: old.iter().take(2).map(|each| each.place()).collect() }));
        }
    }
    found.sort_by(|one, other| one.0.cmp(&other.0));
    Ok(found.into_iter().map(|each| each.1).collect())
}

/// Where the work in this folder began.
pub fn base_of(repo: &Repo, folder: &Path) -> Option<String> {
    git(repo.caller, &["merge-base", &repo.main, "HEAD"], folder).ok()
}

/// Whether a task of this kind makes code.
fn codes(task: &Value) -> bool {
    !task.is("scope") && task.str("kind") != "refactor" && flow(task).result != "words"
}

/// For the brief: what is there already that the task's words are about. Saves the search, and the second one.
pub fn already(repo: &Repo, task: &Value) -> Vec<String> {
    let words = [task.strs("words").join(" "), task.text("brief")].join(" ");
    let asked: HashSet<String> = words.split(|c: char| !c.is_alphanumeric() && c != '_').flat_map(self::words).filter(|word| word.len() > 3).collect();
    let Some(index) = codes(task).then(|| Index::about_words(repo, &asked).ok()).flatten() else { return Vec::new() };
    index.about(&asked, 6).into_iter().map(|def| format!("Already there: {}", def.place())).collect()
}

/// `done`: a new definition that doubles one of main is refused once. The next `done`, with words, says why both stay.
pub fn refuse(repo: &Repo, task: &mut Value, folder: &Path, said: bool) -> Result<()> {
    if !codes(task) {
        return Ok(());
    }
    // What cannot be looked up never holds a `done`.
    let found = base_of(repo, folder).and_then(|base| added(repo, folder, &base).ok()).unwrap_or_default();
    if found.is_empty() && !task.is("doubled") {
        return Ok(());
    }
    let at = last_try(task)["at"].clone();
    let pairs: Vec<String> = found.iter().take(3).map(|each| format!("{}, beside {}", each.new, each.old.join(" and "))).collect();
    let refused = task.is("doubled") && task["doubled"]["at"] == at;
    task["doubled"] = if pairs.is_empty() { Value::Null } else { json!({"at": at, "pairs": pairs}) };
    let id = task.id();
    let kept = task["doubled"].clone();
    repo.change(|book| {
        find_mut(book, id)?["doubled"] = kept.clone();
        Ok(())
    })?;
    if pairs.is_empty() || refused && said {
        return Ok(());
    }
    stop(format!(
        "Likely a second one of what is there:\n  {}\nExtend the old one, or replace it with yours and remove it. If both must exist: agent task done {} \"WHAT CHANGED. Both stay because ...\"",
        pairs.join("\n  "),
        task.str("called")
    ))
}

/// What the judge is told of it.
pub fn evidence(task: &Value) -> Option<String> {
    let pairs = task.get("doubled")?.get("pairs")?.as_array()?;
    let pairs: Vec<&str> = pairs.iter().filter_map(Value::as_str).collect();
    Some(format!("Two of one kept, so the worker's claim says why both must exist: {}. Judge that reason.", pairs.join("; ")))
}
