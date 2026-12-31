//! A refactor of a whole project. Whatever a program can do, no agent does: it plans the waves from the files, notes what
//! was read, measures, keeps the plan file and, on a machine that is thrown away, says what to push.

use crate::repo::{find_mut, git, git_fine, git_with, new_task, sha1, short, text, Fields, Repo};
use crate::{stop, Args, Result};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::Path;

const PLAN: &str = "REFACTOR.md";
const DATA: &str = "REFACTOR.json";
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
/// About 35,000 tokens: what one worker can truly read.
const TASK_LINES: u64 = 3000;
const WAVE: usize = 5;
/// Slower by less than this is noise.
const NOISE: (f64, f64) = (1.1, 0.05);

struct Source {
    name: String,
    blob: String,
    lines: u64,
}

fn running(book: &Value) -> Option<&Value> {
    book.get("refactor").filter(|it| it.is_object() && !it.is("closed"))
}

fn finished(task: &Value) -> bool {
    matches!(task.str("state"), "accepted" | "dropped")
}

/// The source files on main, without what nobody writes by hand.
fn sources(repo: &Repo) -> Result<Vec<Source>> {
    let caller = repo.caller;
    let skip = Regex::new(r"(?i)(^|/)(REFACTOR\.(md|json)|ARCHITECTURE\.md|LICENSE[^/]*|COPYING|\.agent\.toml|\.git(ignore|attributes|modules)|package-lock\.json|pnpm-lock\.yaml|go\.sum)$|\.(md|lock|svg)$")
        .map_err(|why| crate::Error::Fault(why.to_string()))?;
    let mut lines = HashMap::new();
    for entry in git(caller, &["diff", "--numstat", "-z", "--no-renames", EMPTY_TREE, &repo.main], &repo.home)?.split('\0') {
        let mut parts = entry.splitn(3, '\t');
        if let (Some(added), Some(_), Some(name)) = (parts.next(), parts.next(), parts.next()) {
            if let Ok(added) = added.parse::<u64>() {
                lines.insert(name.to_string(), added);
            }
        }
    }
    let mut found = Vec::new();
    for entry in git(caller, &["ls-tree", "-r", "-z", "--full-tree", &repo.main], &repo.home)?.split('\0') {
        let Some((head, name)) = entry.split_once('\t') else { continue };
        let mut words = head.split(' ');
        let (mode, blob) = (words.next().unwrap_or(""), words.nth(1).unwrap_or(""));
        let Some(&lines) = lines.get(name) else { continue };
        if mode.starts_with("100") && !skip.is_match(name) {
            found.push(Source { name: name.into(), blob: blob.into(), lines });
        }
    }
    let given: String = found.iter().map(|each| format!("{}\0", each.name)).collect();
    let said = git_with(caller, &["check-attr", "-z", "--stdin", "linguist-generated", "linguist-vendored"], &repo.checkout().unwrap_or_else(|| repo.here.clone()), &[], Some(given.as_bytes()))?;
    let said = String::from_utf8_lossy(&said.stdout).into_owned();
    let mut parts = said.split('\0');
    let mut made = HashSet::new();
    while let (Some(name), Some(_), Some(value)) = (parts.next(), parts.next(), parts.next()) {
        if value == "set" || value == "true" {
            made.insert(name.to_string());
        }
    }
    found.retain(|each| !made.contains(&each.name));
    Ok(found)
}

fn under(name: &str, path: &str) -> bool {
    name.strip_prefix(path.trim_end_matches('/')).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// Those the refactor is about.
fn inside(refactor: &Value, mut found: Vec<Source>) -> Vec<Source> {
    let folders = refactor.strs("folders");
    found.retain(|each| (folders.is_empty() || folders.iter().any(|folder| under(&each.name, folder))) && !refactor.list("skipped").iter().any(|skipped| under(&each.name, skipped[0].as_str().unwrap_or(""))));
    found
}

/// What the accepted tasks went through: each file as it was then.
fn marks(book: &Value) -> HashSet<(&str, &str)> {
    book.list("tasks")
        .iter()
        .filter(|task| task.str("state") == "accepted")
        .filter_map(|task| task.get("audited")?.as_object())
        .flatten()
        .filter_map(|(name, blob)| Some((name.as_str(), blob.as_str()?)))
        .collect()
}

fn thousands(number: u64) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn progress(refactor: &Value, book: &Value, files: &[Source]) -> String {
    let marks = marks(book);
    let done = files.iter().filter(|each| marks.contains(&(each.name.as_str(), each.blob.as_str()))).count();
    let closed = if refactor.is("closed") { ", closed" } else { "" };
    let wave = if refactor.int("wave") > 0 { format!(", wave {} of {}", refactor.int("wave"), refactor.int("waves")) } else { String::new() };
    format!("refactor: {} of {} files{wave}{closed}", thousands(done as u64), thousands(files.len() as u64))
}

/// The text of each file, in the order asked.
fn contents(repo: &Repo, files: &[Source]) -> Result<Vec<String>> {
    let given: String = files.iter().map(|each| format!("{}\n", each.blob)).collect();
    let said = git_with(repo.caller, &["cat-file", "--batch"], &repo.home, &[], Some(given.as_bytes()))?.stdout;
    let mut at = 0;
    let mut found = Vec::new();
    while at < said.len() {
        let Some(end) = said[at..].iter().position(|&c| c == b'\n') else { break };
        let size: usize = String::from_utf8_lossy(&said[at..at + end]).rsplit(' ').next().and_then(|size| size.parse().ok()).unwrap_or(0);
        let from = at + end + 1;
        found.push(String::from_utf8_lossy(&said[from..(from + size).min(said.len())]).into_owned());
        at = from + size + 1;
    }
    Ok(found)
}

fn debt() -> Result<(Regex, Regex)> {
    let fault = |why: regex::Error| crate::Error::Fault(why.to_string());
    Ok((
        Regex::new(r"\b(TODO|FIXME|HACK|XXX)\b").map_err(fault)?,
        Regex::new(r"\.unwrap\(\)|\bpanic!\(|\btodo!\(|\bunimplemented!\(|except\s*:|catch\s*(\([^)]*\))?\s*\{\s*\}").map_err(fault)?,
    ))
}

fn numbers(repo: &Repo, files: &[Source], limit: u64) -> Result<Value> {
    let (markers, swallowed) = debt()?;
    let (mut left, mut caught, mut copies) = (0, 0, 0);
    let mut seen = HashSet::new();
    for content in contents(repo, files)? {
        left += markers.find_iter(&content).count();
        caught += swallowed.find_iter(&content).count();
        let lines: Vec<&str> = content.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
        for block in lines.windows(6) {
            if block.iter().map(|line| line.len()).sum::<usize>() >= 80 && !seen.insert(sha1(block.join("\n").as_bytes())) {
                copies += 1;
            }
        }
    }
    Ok(json!({"files": files.len(), "lines": files.iter().map(|each| each.lines).sum::<u64>(), "over": files.iter().filter(|each| each.lines > limit).count(),
        "markers": left, "swallowed": caught, "copies": copies}))
}

fn said_numbers(numbers: &Value, limit: u64) -> String {
    let get = |key: &str| thousands(numbers.int(key) as u64);
    format!(
        "{} files, {} lines, over {limit} lines: {}, TODOs: {}, panics or swallowed errors: {}, repeated blocks: {}",
        get("files"), get("lines"), get("over"), get("markers"), get("swallowed"), get("copies")
    )
}

/// The faster of two runs, so a first build does not count.
fn speed(repo: &Repo, command: &str, cwd: &Path) -> Result<f64> {
    let logs = repo.home.join("logs");
    fs::create_dir_all(&logs)?;
    let mut best = f64::MAX;
    for _ in 0..2 {
        let (code, output, seconds) = crate::checks::run(repo.caller, command, cwd, repo.config().timeout_minutes as f64, &logs.join("refactor-speed"), "refactor", None)?;
        if code != 0 {
            return stop(format!("The speed command fails: {command}\n{}", short(&output, 600)));
        }
        best = best.min(seconds);
    }
    Ok(best)
}

fn slower(now: f64, then: f64) -> bool {
    now > then * NOISE.0 + NOISE.1
}

/// `add ... --as refactor`: no task yet, the program makes them.
pub fn begin(repo: &Repo, args: &Args) -> Result<()> {
    if repo.worker_slot().is_some() {
        return stop("Only the manager starts a refactor.");
    }
    let book = repo.read()?;
    let files = sources(repo)?;
    if let Some(refactor) = running(&book) {
        return stop(format!("A refactor already runs here ({}). Run: agent task", progress(refactor, &book, &files)));
    }
    let mut folders = Vec::new();
    for folder in &args.scope {
        if !files.iter().any(|each| under(&each.name, folder)) {
            return stop(format!("No source file is under {folder}."));
        }
        folders.push(folder.trim_end_matches('/').to_string());
    }
    let mut refactor = json!({"base": git(repo.caller, &["rev-parse", &repo.main], &repo.home)?, "folders": folders, "skipped": [], "wave": 0, "waves": 0});
    let files = inside(&refactor, files);
    let mut sizes: Vec<u64> = files.iter().map(|each| each.lines).collect();
    sizes.sort_unstable();
    let most = sizes.get(sizes.len().saturating_sub(1) * 9 / 10).copied().unwrap_or(0);
    let limit = (most.div_ceil(100) * 100).clamp(300, 1000);
    refactor["limit"] = limit.into();
    refactor["first"] = numbers(repo, &files, limit)?;
    let said = said_numbers(&refactor["first"], limit);
    repo.change(|book| {
        book["refactor"] = refactor.clone();
        Ok(())
    })?;
    repo.caller.say(format!("A refactor begins. The program measured: {said}.\nIt makes the tasks itself. Run: agent task"));
    Ok(())
}

/// The open files in tasks, those that most others name first.
fn chunks(repo: &Repo, files: Vec<Source>, open: &HashSet<String>) -> Result<Vec<Vec<Source>>> {
    let stem = |name: &str| {
        let path = Path::new(name);
        let stem = path.file_stem().and_then(|it| it.to_str()).unwrap_or("");
        let parent = path.parent().and_then(Path::file_name).and_then(|it| it.to_str()).unwrap_or(stem);
        if matches!(stem, "mod" | "lib" | "main" | "index" | "__init__") { parent } else { stem }.to_string()
    };
    let wanted: HashSet<String> = files.iter().map(|each| stem(&each.name)).collect();
    let mut named: HashMap<String, u64> = HashMap::new();
    for content in contents(repo, &files)? {
        let words: HashSet<&str> = content.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-').filter(|word| wanted.contains(*word)).collect();
        for word in words {
            *named.entry(word.to_string()).or_default() += 1;
        }
    }
    let folder = |name: &str| name.rsplit_once('/').map_or("", |(folder, _)| folder).to_string();
    let mut folders: BTreeMap<String, (u64, Vec<Source>)> = BTreeMap::new();
    for file in files.into_iter().filter(|each| open.contains(&each.name)) {
        let entry = folders.entry(folder(&file.name)).or_default();
        entry.0 = entry.0.max(named.get(&stem(&file.name)).copied().unwrap_or(0));
        entry.1.push(file);
    }
    let mut folders: Vec<(u64, Vec<Source>)> = folders.into_values().collect();
    folders.sort_by_key(|each| std::cmp::Reverse(each.0));
    let mut found: Vec<Vec<Source>> = Vec::new();
    let mut size = 0;
    for file in folders.into_iter().flat_map(|each| each.1) {
        if found.is_empty() || size + file.lines > TASK_LINES {
            found.push(Vec::new());
            size = 0;
        }
        size += file.lines;
        if let Some(chunk) = found.last_mut() {
            chunk.push(file);
        }
    }
    Ok(found)
}

/// The next wave, once the last one is done, or the end.
pub fn advance(repo: &Repo, book: &mut Value) -> Result<()> {
    let Some(refactor) = running(book).cloned() else { return Ok(()) };
    let waits = book.list("tasks").iter().any(|task| task.is("scope") && !finished(task));
    if refactor["speed"].is_null() || waits {
        return Ok(());
    }
    let files = inside(&refactor, sources(repo)?);
    let limit = refactor.int("limit") as u64;
    let marks = marks(book);
    let open: HashSet<String> = files.iter().filter(|each| each.lines > limit || !marks.contains(&(each.name.as_str(), each.blob.as_str()))).map(|each| each.name.clone()).collect();
    let wave = refactor.int("wave") + 1;
    if open.is_empty() {
        let now = numbers(repo, &files, limit)?;
        let command = refactor.str("speed");
        let mut seconds = 0.0;
        if command != "none" {
            seconds = speed(repo, command, &repo.checkout().unwrap_or_else(|| repo.here.clone()))?;
        }
        book["refactor"]["now"] = now;
        book["refactor"]["seconds"] = seconds.into();
        if command != "none" && slower(seconds, refactor.num("first_seconds")) && !refactor.is("slow_task") {
            book["refactor"]["slow_task"] = true.into();
            new_task(book, "Refactor: the program got slower than at the start. Find why and fix it", "", false, json!({"kind": "refactor", "scope": [], "wave": wave}));
            book["refactor"]["wave"] = wave.into();
            book["refactor"]["waves"] = wave.into();
        } else {
            book["refactor"]["closed"] = true.into();
        }
        return Ok(());
    }
    let chunks = chunks(repo, files, &open)?;
    for chunk in chunks.iter().take(WAVE) {
        let lines: u64 = chunk.iter().map(|each| each.lines).sum();
        let first = &chunk[0].name;
        let place = first.rsplit_once('/').map_or(first.as_str(), |(folder, _)| folder);
        let many = if chunk.len() == 1 { "file" } else { "files" };
        let words = format!("Refactor, wave {wave}: {place} ({} {many}, {} lines)", chunk.len(), thousands(lines));
        let scope: Vec<&str> = chunk.iter().map(|each| each.name.as_str()).collect();
        new_task(book, &words, "", false, json!({"kind": "refactor", "scope": scope, "wave": wave}));
    }
    book["refactor"]["wave"] = wave.into();
    book["refactor"]["waves"] = (wave - 1 + chunks.len().div_ceil(WAVE) as i64).into();
    Ok(())
}

fn thrown_away(repo: &Repo) -> bool {
    repo.caller.home().join(".local/state/agent-harness/throwaway").exists()
}

/// Main and the branches of the work that is not finished, when origin has them not as they are.
fn unpushed(repo: &Repo) -> Result<Vec<String>> {
    if git_fine(repo.caller, &["remote", "get-url", "origin"], &repo.home)?.status.success() {
        let refs = git(repo.caller, &["for-each-ref", "--format=%(refname) %(objectname)", &format!("refs/heads/{}", repo.main), "refs/heads/agent-work", "refs/remotes/origin"], &repo.home)?;
        let there: HashMap<&str, &str> = refs.lines().filter_map(|line| line.split_once(' ')).filter_map(|(name, at)| Some((name.strip_prefix("refs/remotes/origin/")?, at))).collect();
        return Ok(refs
            .lines()
            .filter_map(|line| line.split_once(' '))
            .filter_map(|(name, at)| Some((name.strip_prefix("refs/heads/")?, at)))
            .filter(|(name, at)| there.get(name) != Some(at))
            .map(|(name, _)| name.to_string())
            .collect());
    }
    Ok(Vec::new())
}

/// What the lead is to do or to know.
pub fn steps(repo: &Repo, book: &mut Value) -> Result<Vec<String>> {
    let Some(refactor) = book.get("refactor").filter(|it| it.is_object()).cloned() else { return Ok(Vec::new()) };
    let mut steps = Vec::new();
    if refactor.is("closed") {
        if !refactor.is("told") {
            let limit = refactor.int("limit") as u64;
            let seconds = |key: &str| if refactor.str("speed") == "none" { "not measured".to_string() } else { format!("{:.2}s", refactor.num(key)) };
            steps.push(format!(
                "The refactor is done. Tell the user, once.\n  Before: {}, speed {}\n  After:  {}, speed {}\n  The plan file is {PLAN}.",
                said_numbers(&refactor["first"], limit),
                seconds("first_seconds"),
                said_numbers(&refactor["now"], limit),
                seconds("seconds")
            ));
            book["refactor"]["told"] = true.into();
        }
    } else if refactor["speed"].is_null() {
        steps.push(format!(
            "Refactor, one question first. Which command measures how fast this program is (it must succeed)? Then: agent task speed \"COMMAND\", or: agent task speed none\n  A file may have up to {} lines. The user wants another limit? Add: --limit N",
            refactor.int("limit")
        ));
    }
    if thrown_away(repo) {
        let unpushed = unpushed(repo)?;
        if !unpushed.is_empty() {
            match refactor.str("push") {
                "" => steps.push(format!("This machine is thrown away. Ask the user once: may I push these branches to origin after each wave: {}? Then: agent task push yes, or: agent task push no", unpushed.join(", "))),
                "yes" => steps.push(format!("Push, after each wave and when your usage runs low: agent task push   ({})", unpushed.join(", "))),
                _ => {}
            }
        }
    }
    Ok(steps)
}

/// `speed COMMAND|none [--limit N]`
pub fn speed_is(repo: &Repo, args: &Args) -> Result<()> {
    let command = args.text().trim().to_string();
    let book = repo.read()?;
    if running(&book).is_none() || command.is_empty() {
        return stop("agent task speed \"COMMAND\"|none [--limit N], while a refactor runs.");
    }
    let limit = match args.limit.as_deref().map(str::parse::<u64>) {
        Some(Ok(limit)) if limit >= 50 => Some(limit),
        Some(_) => return stop("--limit takes a number of lines, 50 or more."),
        None => None,
    };
    let seconds = if command == "none" { 0.0 } else { speed(repo, &command, &repo.checkout().unwrap_or_else(|| repo.here.clone()))? };
    repo.change(|book| {
        let refactor = &mut book["refactor"];
        refactor["speed"] = command.as_str().into();
        refactor["first_seconds"] = seconds.into();
        if let Some(limit) = limit {
            refactor["limit"] = limit.into();
        }
        Ok(())
    })?;
    repo.caller.say(if command == "none" { "Speed is not measured. Run: agent task".into() } else { format!("Speed now: {seconds:.2}s. Run: agent task") });
    Ok(())
}

/// `skip PATH "REASON"`
pub fn skip(repo: &Repo, args: &Args) -> Result<()> {
    if repo.worker_slot().is_some() {
        return stop("Only the manager leaves something out. Use `stuck`, and say why.");
    }
    let reason = scrub(args.text().trim());
    if reason.is_empty() {
        return stop("Say why: agent task skip PATH \"REASON\"");
    }
    let path = args.id.trim_end_matches('/').to_string();
    if !sources(repo)?.iter().any(|each| under(&each.name, &path)) {
        return stop(format!("No source file is under {path}."));
    }
    repo.change(|book| {
        if running(book).is_none() {
            return stop("No refactor runs here.");
        }
        book["refactor"].list_mut("skipped").push(json!([path, reason]));
        Ok(())
    })?;
    repo.caller.say(format!("Left out: {path} ({reason}). Tell the user."));
    Ok(())
}

/// `push [yes|no]`
pub fn push(repo: &Repo, args: &Args) -> Result<()> {
    let caller = repo.caller;
    if !thrown_away(repo) {
        return stop("Nothing is pushed: this is the user's computer.");
    }
    let answer = args.text();
    if !matches!(answer, "" | "yes" | "no") {
        return stop("agent task push [yes|no]");
    }
    let book = repo.change(|book| {
        if !book["refactor"].is_object() {
            return stop("No refactor runs here.");
        }
        if !answer.is_empty() {
            book["refactor"]["push"] = answer.into();
        }
        Ok(book.clone())
    })?;
    if book["refactor"].str("push") != "yes" {
        caller.say("Nothing is pushed: the user has not said yes.");
        return Ok(());
    }
    save(repo, true)?;
    let branches = unpushed(repo)?;
    let mut refused = Vec::new();
    for branch in &branches {
        let refspec = format!("refs/heads/{branch}:refs/heads/{branch}");
        let run = git_with(caller, &[&crate::wrap::PUSH[..], &[refspec.as_str()]].concat(), &repo.home, &[("GIT_TERMINAL_PROMPT", "0")], None)?;
        if !run.status.success() {
            refused.push(format!("  {branch}: {}", short(String::from_utf8_lossy(&run.stderr).trim(), 300)));
        }
    }
    if !refused.is_empty() {
        return stop(format!("origin refused. Tell the user. Never force it or go another way:\n{}", refused.join("\n")));
    }
    caller.say(if branches.is_empty() { "origin has it all.".into() } else { format!("Pushed: {}", branches.join(", ")) });
    Ok(())
}

/// Lines of a file, from 1, that the worker did not see.
fn unread(notes: &str, name: &str, lines: u64) -> Option<String> {
    let mut seen: Vec<(u64, u64)> = notes
        .lines()
        .filter_map(|line| {
            let mut parts = line.rsplitn(3, '\t');
            let (to, from) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
            (parts.next()? == name).then_some((from, to))
        })
        .collect();
    seen.sort_unstable();
    let mut next = 1;
    for (from, to) in seen {
        if from > next {
            break;
        }
        next = next.max(to + 1);
    }
    (next <= lines).then(|| format!("  {name} {next}-{lines}"))
}

/// `done` of such a task: refused while lines are unread or something got worse. The worker writes nothing.
pub fn done(repo: &Repo, task: &mut Value, path: &Path) -> Result<()> {
    if !task.is("scope") {
        return Ok(());
    }
    let caller = repo.caller;
    let book = repo.read()?;
    let Some(refactor) = book.get("refactor").filter(|it| it.is_object()) else { return Ok(()) };
    let limit = refactor.int("limit") as u64;
    let base = git(caller, &["merge-base", &repo.main, "HEAD"], path)?;
    let old: HashMap<String, Source> = sources(repo)?.into_iter().map(|each| (each.name.clone(), each)).collect();
    let mut changed: Vec<String> = crate::repo::names(caller, &["diff", "--name-only", &base], path)?;
    changed.extend(crate::repo::names(caller, &["ls-files", "--others", "--exclude-standard"], path)?);
    changed.retain(|name| name != PLAN && name != DATA);
    let scope: Vec<String> = task.strs("scope").iter().map(|name| name.to_string()).collect();
    let now = |name: &str| fs::read_to_string(path.join(name)).ok();
    let notes = fs::read_to_string(repo.scratch(task.text("slot")).join(agent_walls::lookup::notes::NOTES)).unwrap_or_default();
    let missing = |name: &str| {
        let was = old.get(name)?.lines;
        unread(&notes, name, now(name).map_or(was, |content| was.min(content.lines().count() as u64)))
    };
    // A later try does not read again what the first was let through with.
    if !task.is("audited") {
        let unread: Vec<String> = scope.iter().filter_map(|name| missing(name)).collect();
        if !unread.is_empty() {
            return stop(format!("Not done: you have not read these lines. Read them (agent read FILE FROM TO), fix what you find, then `done` again:\n{}", unread.iter().take(20).cloned().collect::<Vec<_>>().join("\n")));
        }
    }
    let (markers, swallowed) = debt()?;
    let mut files: Vec<&String> = scope.iter().chain(changed.iter().filter(|name| !scope.contains(name))).collect();
    files.sort();
    let mut wrong = Vec::new();
    let (mut before, mut after) = (0, 0);
    for name in &files {
        let Some(content) = now(name) else { continue };
        let lines = content.lines().count() as u64;
        if refactor.list("skipped").iter().any(|skipped| under(name, skipped[0].as_str().unwrap_or(""))) || !(scope.contains(name) || changed.contains(name)) {
            continue;
        }
        if scope.contains(name) && lines > limit {
            wrong.push(format!("  {name}: {lines} lines, more than {limit}. Split it by what each part owns"));
        }
        if scope.contains(name) && markers.is_match(&content) {
            wrong.push(format!("  {name}: a TODO, FIXME, HACK or XXX is left. Do it or remove it"));
        }
        after += swallowed.find_iter(&content).count();
        if let Some(was) = old.get(name.as_str()) {
            before += swallowed.find_iter(&git(caller, &["cat-file", "blob", &was.blob], path)?).count();
        }
    }
    if after > before {
        wrong.push(format!("  panics or swallowed errors: {before} before, {after} now. Pass the errors on"));
    }
    let command = refactor.str("speed");
    if wrong.is_empty() && !matches!(command, "" | "none") && !changed.is_empty() {
        let seconds = speed(repo, command, path)?;
        if slower(seconds, refactor.num("first_seconds")) {
            wrong.push(format!("  slower: {:.2}s at the start, {seconds:.2}s now ({command})", refactor.num("first_seconds")));
        }
    }
    if !wrong.is_empty() {
        return stop(format!("Not done yet:\n{}", wrong.join("\n")));
    }
    // A file counts as gone through when it was the task's, is new, was gone through before, or was read whole.
    let marks = marks(&book);
    let mut audited = Map::new();
    for name in files {
        let was = old.get(name.as_str());
        let counts = scope.contains(name) || was.is_none_or(|was| marks.contains(&(name.as_str(), was.blob.as_str()))) || missing(name).is_none();
        if counts && path.join(name).is_file() {
            audited.insert(name.clone(), git(caller, &["hash-object", "--", name], path)?.into());
        }
    }
    let key = task.id();
    let unchanged = changed.is_empty();
    repo.change(|book| {
        let own = find_mut(book, key)?;
        own["audited"] = audited.clone().into();
        own["unchanged"] = unchanged.into();
        Ok(())
    })?;
    task["audited"] = audited.into();
    task["unchanged"] = unchanged.into();
    Ok(())
}

/// What the worker is told.
pub fn brief(book: &Value, task: &Value, key: &str) -> Vec<String> {
    let Some(refactor) = book.get("refactor").filter(|_| task.is("scope") || task.str("kind") == "refactor") else { return Vec::new() };
    let mut lines = Vec::new();
    let scope = task.strs("scope");
    if !scope.is_empty() {
        lines.push(format!("\nYOUR FILES. Read every line of each (agent read FILE, or your read tool). The program notes it; you write nothing down.\n  {}", scope.join("\n  ")));
    }
    lines.push(format!(
        "Fix what is wrong there: split a file over {} lines by what each part owns, share what is double, remove dead code and old ways, pass errors on instead of panics or silence, leave no TODO. It behaves the same and is no slower. On a path run very often, add a test that counts allocations.\nCommit each step that works. Then: agent task done {key} \"done\"",
        refactor.int("limit")
    ));
    lines
}

pub fn evidence(task: &Value) -> Option<String> {
    task.is("scope").then(|| "REFACTOR: read only the diff. The program checked the rest. Say yes or no.".into())
}

fn scrub(words: &str) -> String {
    match Regex::new(r#"[\w.+-]+@[\w-]+\.[\w.-]+|(/home|/Users|/root)/[^\s'"]*|\S+\.(png|jpe?g|gif|webp)\b"#) {
        Ok(private) => private.replace_all(words, "…").into_owned(),
        Err(_) => String::new(),
    }
}

fn kept(task: &Value) -> Value {
    let mut kept = Map::new();
    for key in ["id", "words", "state", "kind", "scope", "wave", "audited", "began"] {
        if let Some(value) = task.get(key) {
            kept.insert(key.into(), value.clone());
        }
    }
    if let Some(at) = task.list("tries").first().and_then(|first| first.get("at")).filter(|_| !task.is("began")) {
        kept.insert("began".into(), at.clone());
    }
    // Only the program's words: the repository may be public.
    kept.insert("words".into(), json!([scrub(task.strs("words").first().copied().unwrap_or(""))]));
    kept.into()
}

fn plan(refactor: &Value, tasks: &[&Value], line: &str) -> String {
    let limit = refactor.int("limit") as u64;
    let mut said = format!("# Refactor\n\nWritten by `agent task`: do not edit. To go on, on any machine: `agent task`.\n\nGoal: the same behaviour, no slower, files up to {limit} lines, no leftovers, no swallowed errors.\n\n{line}\n\nAt the start: {}\n", said_numbers(&refactor["first"], limit));
    if refactor.is("now") {
        said.push_str(&format!("At the end: {}\n", said_numbers(&refactor["now"], limit)));
    }
    if !refactor.str("speed").is_empty() {
        said.push_str(&format!("Speed is measured with: {}\n", scrub(refactor.str("speed"))));
    }
    for skipped in refactor.list("skipped") {
        said.push_str(&format!("Left out: {} ({})\n", skipped[0].as_str().unwrap_or(""), skipped[1].as_str().unwrap_or("")));
    }
    let mut wave = 0;
    for task in tasks {
        if task.int("wave") != wave {
            wave = task.int("wave");
            said.push_str(&format!("\n## Wave {wave}\n\n"));
        }
        let mark = match task.str("state") {
            "accepted" => "x",
            "dropped" => "-",
            _ => " ",
        };
        let branch = if matches!(task.str("state"), "accepted" | "dropped" | "open") { String::new() } else { format!(" (in progress, branch agent-work/{})", task.id()) };
        said.push_str(&format!("- [{mark}] {}: {}{branch}\n", task.id(), task.strs("words").first().copied().unwrap_or("")));
    }
    said
}

/// Writes the plan file onto main when a task was finished or a decision made, and says where the refactor stands.
/// `all`: also when only who works on what changed, as before a push.
pub fn save(repo: &Repo, all: bool) -> Result<Option<String>> {
    let book = repo.read()?;
    let Some(refactor) = book.get("refactor").filter(|it| it.is_object()) else { return Ok(None) };
    let mut tasks: Vec<&Value> = book.list("tasks").iter().filter(|task| task.is("scope") || task.str("kind") == "refactor").collect();
    tasks.sort_by_key(|task| task.id());
    let done = tasks.iter().filter(|task| finished(task)).count();
    let stamp = sha1(json!([done, refactor["wave"], refactor["closed"], refactor["skipped"], refactor["speed"], refactor["limit"], refactor["push"]]).to_string().as_bytes());
    // Long over: a screen does not read all files for it.
    if !all && refactor.is("told") && refactor.str("stamp") == stamp {
        return Ok(None);
    }
    let line = progress(refactor, &book, &inside(refactor, sources(repo)?));
    if all || refactor.str("stamp") != stamp {
        let mut data = refactor.clone();
        if let Some(data) = data.as_object_mut() {
            data.remove("stamp");
            data.remove("push");
        }
        let data = json!({"refactor": data, "tasks": tasks.iter().map(|task| kept(task)).collect::<Vec<_>>()});
        commit(repo, &[(PLAN, plan(refactor, &tasks, &line)), (DATA, format!("{data:#}\n"))])?;
        repo.change(|book| {
            book["refactor"]["stamp"] = stamp.as_str().into();
            Ok(())
        })?;
    }
    Ok((!refactor.is("told")).then_some(line))
}

fn commit(repo: &Repo, files: &[(&str, String)]) -> Result<()> {
    let caller = repo.caller;
    let _held = repo.lock("main", "", None)?;
    let at = repo.checkout().unwrap_or_else(|| repo.here.clone());
    let mut entries = Map::new();
    for (name, content) in files {
        let run = git_with(caller, &["hash-object", "-w", "--stdin"], &repo.home, &[], Some(content.as_bytes()))?;
        entries.insert(name.to_string(), json!(["100644", String::from_utf8_lossy(&run.stdout).trim()]));
    }
    let base = git(caller, &["rev-parse", &repo.main], &repo.home)?;
    let tree = crate::landing::tree(caller, &at, &base, &entries)?;
    if tree == git(caller, &["rev-parse", &format!("{base}^{{tree}}")], &at)? {
        return Ok(());
    }
    let new = git(caller, &["commit-tree", &tree, "-p", &base, "-m", "Refactor: the plan"], &at)?;
    let moved = crate::landing::forward(repo, &at, &new, &base, &[])?;
    if !moved.status.success() {
        return stop(format!("The plan file could not be written onto {}: {}", repo.main, text(Path::new(String::from_utf8_lossy(&moved.stderr).trim()))));
    }
    Ok(())
}

/// A clone without a list takes the refactor from the plan files on main, and the unfinished branches from origin.
pub fn restore(repo: &Repo) -> Result<bool> {
    let caller = repo.caller;
    if repo.file.exists() || repo.worker_slot().is_some() {
        return Ok(false);
    }
    let saved = git_fine(caller, &["cat-file", "blob", &format!("{}:{DATA}", repo.main)], &repo.here)?;
    let Ok(mut saved) = serde_json::from_slice::<Value>(&saved.stdout) else { return Ok(false) };
    if !saved["refactor"].is_object() {
        return Ok(false);
    }
    let tasks = std::mem::take(saved.list_mut("tasks"));
    repo.change(|book| {
        book["refactor"] = saved["refactor"].clone();
        for mut task in tasks {
            if !finished(&task) {
                task["state"] = "open".into();
            }
            let id = task.id();
            let words = task.strs("words").first().copied().unwrap_or("").to_string();
            let next = book.int("next").max(id);
            book["next"] = id.into();
            new_task(book, &words, "", false, task);
            book["next"] = (next + 1).into();
        }
        Ok(())
    })?;
    let there = git(caller, &["for-each-ref", "--format=%(refname:strip=3)", "refs/remotes/origin/agent-work"], &repo.here)?;
    for branch in there.lines() {
        git_fine(caller, &["branch", "--no-track", branch, &format!("origin/{branch}")], &repo.here)?;
    }
    caller.say("This clone had no list: the refactor was taken from its plan file.");
    Ok(true)
}
