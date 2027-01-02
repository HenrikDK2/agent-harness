//! What each provider has left, and so which one works next.

use serde_json::{json, Map, Value};
use agent_base::provider::{Provider, ALL, LENDER, LENT};
use agent_base::sys;
use std::fs::{self, File};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use super::repo::{ascii, me, now, Fields, Repo};
use super::{report, stop, Caller, Result};

/// Seconds. An older answer is asked for again, and a much older one no longer counts.
pub const FRESH: f64 = 5.0 * 60.0;
pub const OLD: f64 = 2.0 * 3600.0;
/// Percent of the five hours.
pub const RESTS: i64 = 10;
/// Seconds for which the app that lends is left alone when it does not work although it says that something is left.
const PAUSE: f64 = 3600.0;

fn file(caller: &Caller) -> PathBuf {
    caller.home().join(".local/state/agent-harness/usage.json")
}

fn read(caller: &Caller) -> Map<String, Value> {
    let mut known: Map<String, Value> = fs::read(file(caller)).ok().and_then(|said| serde_json::from_slice(&said).ok()).unwrap_or_default();
    // The app that lends is never off for good: it comes back by itself.
    for name in [LENDER.name(), LENT] {
        if let Some(each) = known.get_mut(name).filter(|each| each.is("off") && now() - each.num("off") > PAUSE).and_then(Value::as_object_mut) {
            each.shift_remove("off");
        }
    }
    known
}

/// Every change reads the file again under this, so that asking and switching never undo each other.
fn held(caller: &Caller) -> Option<File> {
    let folder = file(caller).parent()?.to_path_buf();
    fs::create_dir_all(&folder).ok()?;
    sys::lock_file(&folder.join("usage.lock"), true)
}

/// Put there whole.
fn write(caller: &Caller, known: &Map<String, Value>) -> std::io::Result<()> {
    let new = file(caller).with_extension(std::process::id().to_string());
    fs::write(&new, spaced(&Value::Object(known.clone())))?;
    fs::rename(&new, file(caller))
}

/// {name: {asked, at, week, hours (null: no such limit), ends (of the week, null: not told), off (since when, by the user)}}
/// for each provider that is used on this computer or switched off.
pub fn left(caller: &Caller) -> Value {
    ask(caller, &ALL)
}

/// The names under which the numbers of an app are kept.
fn entries(app: Provider) -> Vec<&'static str> {
    if app == LENDER { vec![app.name(), LENT] } else { vec![app.name()] }
}

/// The numbers of the app that lends are never older than a few minutes, as what it lends is used up first.
pub fn refresh(caller: &Caller) {
    ask(caller, &[LENDER]);
}

fn ask(caller: &Caller, apps: &[Provider]) -> Value {
    let mut known = read(caller);
    let off = |name: &str| known.get(name).is_some_and(|each| each.is("off"));
    let old = |name: &str| now() - known.get(name).map_or(0.0, |each| each.num("asked")) > FRESH;
    let wanted: Vec<_> = apps.iter().filter(|app| !entries(**app).into_iter().all(off) && signed_in(caller, app.name()) && old(app.name())).map(|app| (entries(*app), asker(*app))).collect();
    if !wanted.is_empty() {
        let answers: Vec<(String, Value)> = std::thread::scope(|scope| {
            let asked: Vec<_> = wanted
                .iter()
                .map(|(names, ask)| {
                    let old: Vec<(&str, Value)> = names.iter().map(|name| (*name, known.get(*name).cloned().unwrap_or_else(|| json!({})))).collect();
                    scope.spawn(move || {
                        let said = ask(caller);
                        let one = |(at, (name, mut new)): (usize, (&str, Value))| {
                            new["asked"] = now().into(); // One that does not answer is not asked again at once.
                            if let Some((Some(week), hours, ends)) = said.get(at) {
                                new["at"] = now().into();
                                new["week"] = (week.round_ties_even() as i64).into();
                                new["hours"] = hours.map(|hours| hours.round_ties_even() as i64).into();
                                new["ends"] = (*ends).into();
                            }
                            (name.to_string(), new)
                        };
                        old.into_iter().enumerate().map(one).collect::<Vec<_>>()
                    })
                })
                .collect();
            asked.into_iter().filter_map(|answer| answer.join().ok()).flatten().collect()
        });
        let _held = held(caller);
        let there = read(caller); // Switched meanwhile, perhaps.
        known = there.clone();
        for (name, mut new) in answers {
            match there.get(&name).and_then(|each| each.get("off")) {
                Some(off) => new["off"] = off.clone(),
                None => {
                    new.as_object_mut().map(|new| new.shift_remove("off"));
                }
            }
            known.insert(name, new);
        }
        if _held.is_some() {
            let _ = write(caller, &known);
        }
    }
    recent(known)
}

/// The same from what is already known, without asking: a provider can take half a minute to answer, which is longer
/// than an app waits for a command.
pub fn known(caller: &Caller) -> Value {
    recent(read(caller))
}

fn recent(mut known: Map<String, Value>) -> Value {
    known.retain(|_, each| each.is("off") || now() - each.num("at") < OLD);
    Value::Object(known)
}

pub fn codex_home(caller: &Caller) -> std::path::PathBuf {
    folder(caller, Provider::Codex)
}

/// The user's folder of this app, as the caller is told it.
fn folder(caller: &Caller, app: Provider) -> std::path::PathBuf {
    let moved = caller.var_os(app.folder_names().1).filter(|folder| !folder.is_empty()).map(|folder| caller.folder.join(folder).into_os_string());
    app.folder(&caller.home(), moved)
}

/// Whether the app of this provider was ever used here.
pub fn signed_in(caller: &Caller, name: &str) -> bool {
    Provider::named(name).is_some_and(|app| app.sign_in(&caller.home(), &folder(caller, app)).exists())
}

/// Whether the app of this provider asks the harness before its agents run a command, and can then run it. Without that, none of its workers can start.
pub fn guarded(caller: &Caller, name: &str) -> bool {
    unguarded(caller, name).is_empty()
}

/// Why not: "hook", as the app does not run the guard, or "asks", as the guard runs and has to refuse. Empty when all is well.
pub fn unguarded(caller: &Caller, name: &str) -> &'static str {
    let Some(app) = Provider::named(name) else { return "hook" };
    let file = app.hook_file(&folder(caller, app));
    let Ok(said) = fs::read_to_string(&file) else { return "hook" };
    match app {
        Provider::Claude | Provider::Google => return if said.contains("harness guard") { "" } else { "hook" },
        Provider::Codex => {}
    }
    let codex = codex_home(caller);
    // Codex skips a hook until the user has trusted it, and notes that in its settings.
    let (Ok(settings), Ok(hooks)) = (fs::read_to_string(codex.join("config.toml")), serde_json::from_str::<Value>(&said)) else { return "hook" };
    let runs = hooks["hooks"].list("PreToolUse").iter().enumerate().any(|(group, each)| {
        each.list("hooks")
            .iter()
            .enumerate()
            .any(|(number, hook)| hook.str("command").contains("harness guard") && trusted(&settings, &format!("{}:pre_tool_use:{group}:{number}", file.display())))
    });
    if !runs {
        return "hook";
    }
    // The guard notes when it had to refuse a Codex that asks: its workers could run nothing. After an hour it is tried again.
    let caches = caller.var_os("XDG_CACHE_HOME").filter(|folder| !folder.is_empty()).map_or_else(|| caller.home().join(".cache"), |folder| caller.folder.join(folder));
    let lately = fs::metadata(caches.join("agent-harness/codex-asks")).and_then(|found| found.modified()).is_ok_and(|at| at.elapsed().map_or(true, |age| age.as_secs() < 3600));
    if lately { "asks" } else { "" }
}

// Which one is used first is decided here, for `best`, `near` and `told` alike.

/// Seconds until its week ends, when that was told and is still ahead.
fn to_go(each: &Value, at: f64) -> Option<f64> {
    each["ends"].as_f64().map(|ends| ends - at).filter(|&seconds| seconds > 0.0)
}

/// As above, when that is within a day: then it goes before every score.
fn soon(each: &Value, at: f64) -> Option<f64> {
    to_go(each, at).filter(|&seconds| seconds <= 86400.0)
}

/// Percent left for each percent of the 7 days still to go. Above 1, some would be left unused.
fn score(each: &Value, at: f64) -> f64 {
    each.num("week") / to_go(each, at).map_or(100.0, |seconds| seconds / (7.0 * 864.0))
}

/// Run out: it gets no new work, so that the workers already on it can finish.
fn out(each: &Value) -> bool {
    each.is("off") || each.int("week") < 2 || each.get("hours").and_then(Value::as_i64) == Some(0)
}

pub(crate) fn rests(each: &Value) -> bool {
    each.get("hours").and_then(Value::as_i64).is_some_and(|hours| hours < RESTS)
}

/// Whether anything is left of what the one app lends of the other makers' models. That is used before all else.
pub fn lends(caller: &Caller, known: &Value) -> bool {
    let each = &known[LENT];
    !each.is("off") && each.int("week") > 0 && each.get("hours").and_then(Value::as_i64) != Some(0) && guarded(caller, LENDER.name())
}

/// A worker on the app that lends ended at once, with a model of its own or a lent one. What it says counts: has that
/// run out, it comes back with its limit. Else something is wrong with it, and it is left alone for a while.
pub fn failed(caller: &Caller, lent: bool) {
    let name = if lent { LENT } else { LENDER.name() };
    change(caller, LENDER, |each| {
        each.shift_remove("asked");
    });
    if !out(&ask(caller, &[LENDER])[name]) {
        pause(caller, &[name]);
    }
}

fn pause(caller: &Caller, names: &[&str]) -> bool {
    let held = held(caller);
    let mut known = read(caller);
    for name in names {
        known.entry(name.to_string()).or_insert_with(|| json!({}))["off"] = now().into();
    }
    held.is_some() && write(caller, &known).is_ok()
}

/// Changes what is kept of this app.
fn change(caller: &Caller, app: Provider, how: impl Fn(&mut Map<String, Value>)) -> bool {
    let held = held(caller);
    let mut known = read(caller);
    for name in entries(app) {
        if let Some(each) = known.entry(name.to_string()).or_insert_with(|| json!({})).as_object_mut() {
            how(each);
        }
    }
    held.is_some() && write(caller, &known).is_ok()
}

/// In the order in which they are to be used.
fn order(known: &Value, at: f64) -> Vec<(&String, &Value)> {
    let place = |each: &Value| (out(each), rests(each), soon(each, at).is_none(), soon(each, at).unwrap_or_else(|| -score(each, at)));
    let mut all: Vec<_> = known.as_object().into_iter().flatten().collect();
    all.sort_by(|one, other| place(one.1).partial_cmp(&place(other.1)).unwrap_or(std::cmp::Ordering::Equal));
    all
}

/// The provider to use next. Empty when nobody knows.
pub fn best(caller: &Caller, known: &Value, but: &[&str]) -> String {
    let next = order(known, now()).into_iter().find(|(name, each)| name.as_str() != LENT && !but.contains(&name.as_str()) && !out(each) && guarded(caller, name));
    next.map(|(name, _)| name.clone()).unwrap_or_default()
}

pub fn told(known: &Value) -> String {
    let at = now();
    let one = |(name, each): (&String, &Value)| {
        let name = if name == LENT { format!("{LENT}'s models of other makers") } else { name.clone() };
        if each.is("off") && (name == LENDER.name() || name.starts_with(LENT)) {
            return format!("{name} did not work, and is tried again in {}", since(each.num("off") + PAUSE - at));
        }
        if each.is("off") {
            return format!("{name} off, by the user, {} ago", since(at - each.num("off")));
        }
        let mut said = format!("{name} {}%", each.int("week"));
        if rests(each) {
            said += &format!(", {}% of its 5 hours", each.int("hours"));
        }
        if let Some(seconds) = to_go(each, at) {
            said += &if seconds < 2.0 * 86400.0 { format!(", ends in {}h", (seconds / 3600.0).ceil()) } else { format!(", ends in {}d", (seconds / 86400.0).round()) };
        }
        if soon(each, at).is_none() {
            said += &format!(" (score {:.2})", score(each, at));
        }
        said
    };
    order(known, at).into_iter().map(one).collect::<Vec<_>>().join("; ")
}

fn since(seconds: f64) -> String {
    match seconds.max(0.0) as i64 {
        it if it < 3600 => format!("{}m", it / 60),
        it if it < 2 * 86400 => format!("{}h", it / 3600),
        it => format!("{}d", it / 86400),
    }
}

// ---------------------------------------------------------------- switched off by the user

fn names() -> [&'static str; 3] {
    ALL.map(Provider::name)
}

/// Those that are off.
pub fn switched_off(caller: &Caller) -> Vec<&'static str> {
    let known = read(caller);
    names().into_iter().filter(|name| known.get(*name).is_some_and(|each| each.is("off"))).collect()
}

/// What to use: the one that is next, or where the numbers name none, those that are left.
pub fn instead(caller: &Caller, but: &[&str]) -> String {
    let next = best(caller, &Value::Object(read(caller)), but);
    if !next.is_empty() {
        return next;
    }
    let gone = switched_off(caller);
    let left: Vec<&str> = names().into_iter().filter(|name| !gone.contains(name) && !but.contains(name)).collect();
    let used: Vec<&str> = left.iter().copied().filter(|name| signed_in(caller, name)).collect();
    if used.is_empty() { left } else { used }.join(" or ")
}

fn switch(caller: &Caller, off: bool, given: &str) -> Result<()> {
    let given = if given.eq_ignore_ascii_case(LENT) { LENDER.name() } else { given };
    let Some((app, name)) = Provider::named(given).map(|app| (app, app.name())) else {
        return stop(format!("There is no {given}. The providers: {}.", names().join(", ")));
    };
    // A worker or a judge: their commands reach this file only through the door of their room, so they are asked here.
    if let Ok(repo) = Repo::look(caller) {
        let book = repo.read()?;
        let who = me(caller, &book);
        if repo.worker_slot().is_some() || !who.is_empty() && book.get("manager").is_some_and(|manager| manager.as_str() != Some(&who)) {
            return stop("Only the manager or the user switches a provider off or on. Report that it is wanted, and go on.");
        }
    }
    const UNSAVED: &str = "Not switched: the harness's own folder cannot be written from here. The user runs this command in a terminal.";
    if off && app == LENDER {
        change(caller, app, |each| {
            each.shift_remove("asked");
        });
        let known = ask(caller, &[app]);
        let says = told(&known.as_object().into_iter().flatten().filter(|(name, _)| entries(app).contains(&name.as_str())).map(|(name, each)| (name.clone(), each.clone())).collect());
        let working: Vec<&str> = entries(app).into_iter().filter(|name| !out(&known[*name])).collect();
        if working.is_empty() && !says.is_empty() {
            caller.say(format!("It has run out, and is used again by itself once its limit resets. It says: {says}"));
            return Ok(());
        }
        if !pause(caller, &working) {
            return stop(UNSAVED);
        }
        caller.say(format!("{name} is never switched off for good. It is left alone for {}, and then used again by itself. It says: {}", since(PAUSE), if says.is_empty() { "nothing" } else { &says }));
        return Ok(());
    }
    let known = read(caller);
    let others = names().iter().filter(|&&each| each != name && known.get(each).is_some_and(|each| each.is("off"))).count();
    if off && others == ALL.len() - 1 {
        return stop(format!("{name} stays on: the other two are off, and somebody has to work."));
    }
    let done = change(caller, app, |each| {
        if !off {
            each.shift_remove("off");
        } else if !each.contains_key("off") {
            each.insert("off".into(), now().into());
        }
        // It is asked again at once.
        each.shift_remove("asked");
    });
    if !done {
        return stop(UNSAVED);
    }
    caller.say(match off {
        true => format!("{name} is off for every project on this computer until `agent usage on {name}`. Nothing new starts on it."),
        false => format!("{name} is on again."),
    });
    Ok(())
}

/// `agent usage`, `agent usage off NAME` and `agent usage on NAME`.
pub fn main(caller: &Caller, words: &[String]) -> i32 {
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    match words[..] {
        [] => {
            let known = left(caller);
            let or = |text: String, other: &str| if text.is_empty() { other.into() } else { text };
            let next = if lends(caller, &known) { format!("what {LENT} has of other makers' models, before all else") } else if switched_off(caller).is_empty() { or(best(caller, &known, &[]), "any") } else { instead(caller, &[]) };
            caller.say(format!("Use {next}. Left of the week: {}", or(told(&known), "unknown")));
            0
        }
        [how @ ("off" | "on"), name] => report(caller, switch(caller, how == "off", name)),
        _ => report(caller, stop("agent usage [off NAME | on NAME]")),
    }
}

// ---------------------------------------------------------------- asking them

/// Percent left of the week and of the five hours, and when the week ends (seconds since 1970).
type Left = (Option<f64>, Option<f64>, Option<i64>);
/// One for each of its `entries`, or none.
type Ask = fn(&Caller) -> Vec<Left>;

/// How long one may take to answer.
const PATIENCE: Duration = Duration::from_secs(25);

/// How each is asked for what is left of it.
fn asker(app: Provider) -> Ask {
    match app {
        Provider::Claude => |caller| claude(caller).into_iter().collect(),
        Provider::Codex => |caller| codex(caller).into_iter().collect(),
        Provider::Google => google,
    }
}

/// Without the marks of the agent that runs this, or the program believes to be a part of it.
fn start(caller: &Caller, command: &[&str]) -> Option<Child> {
    let mut run = caller.command(command[0]);
    run.args(&command[1..]).current_dir(caller.home()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    for (name, _) in &caller.env {
        let text = name.to_string_lossy();
        let marked = ALL.iter().flat_map(|app| app.marks()).chain(&["T3CODE"]).any(|mark| text.starts_with(mark));
        if marked && !text.ends_with("_HOME") && text != Provider::Claude.folder_names().1 {
            run.env_remove(name);
        }
    }
    run.spawn().ok()
}

/// What `answer` makes of what it prints, if that is there in time. The program is ended then.
fn hear<T: Send + 'static>(mut child: Child, given: &str, answer: impl FnOnce(&mut dyn BufRead) -> Option<T> + Send + 'static) -> Option<T> {
    let mut input = child.stdin.take();
    let mut output = std::io::BufReader::new(child.stdout.take()?);
    match &mut input {
        Some(pipe) if !given.is_empty() => {
            // One that has ended already would end this program with it. Only Codex is written to.
            let before = unsafe { libc::signal(libc::SIGPIPE, libc::SIG_IGN) };
            drop(pipe.write_all(given.as_bytes()));
            unsafe { libc::signal(libc::SIGPIPE, before) };
        }
        _ => input = None,
    }
    let (said, heard) = mpsc::channel();
    // Left behind when a program of its own still holds the pipe.
    std::thread::spawn(move || said.send(answer(&mut output)));
    // Its input stays open: a server ends with it, before it has answered.
    let found = heard.recv_timeout(PATIENCE).ok().flatten();
    drop(input);
    let _ = child.kill();
    let _ = child.wait();
    found
}

fn all(output: &mut dyn BufRead) -> Option<String> {
    let mut said = String::new();
    output.read_to_string(&mut said).ok()?;
    Some(said)
}

fn claude(caller: &Caller) -> Option<Left> {
    let said = hear(start(caller, &[Provider::Claude.app(), "-p", "/usage", "--no-session-persistence", "--settings", r#"{"disableAllHooks":true}"#])?, "", all)?;
    let line = |name: &str| {
        let found = regex::Regex::new(&format!(r"(?im)^\W*current {name}[^:\n]*: *([\d.]+)% used(.*)$")).ok()?;
        let found = found.captures(&said)?;
        Some((100.0 - found[1].parse::<f64>().ok()?, found.get(2).map_or("", |rest| rest.as_str())))
    };
    let week = line(r"week \(all");
    Some((week.map(|(left, _)| left), line("session").map(|(left, _)| left), week.and_then(|(_, rest)| resets(rest, now()))))
}

/// When "resets Jan 5, 2027, 8:30pm (Zone)" is, in the local time it is written in. The date or the year may be missing.
/// None for any other form.
fn resets(rest: &str, at: f64) -> Option<i64> {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let found = regex::Regex::new(r"resets (?:([A-Z][a-z]{2}) (\d{1,2})(?:, (\d{4}))?, )?(\d{1,2})(?::(\d\d))?(am|pm)(?: \(|\s*$)").ok()?.captures(rest)?;
    let number = |group: usize| found.get(group).and_then(|text| text.as_str().parse::<i32>().ok());
    let hour = number(4).filter(|hour| (1..=12).contains(hour))? % 12 + if &found[6] == "pm" { 12 } else { 0 };
    let minute = number(5).unwrap_or(0);
    let (now, empty) = (at as i64, unsafe { std::mem::zeroed::<libc::tm>() });
    let mut today = empty;
    if unsafe { libc::localtime_r(&now, &mut today) }.is_null() {
        return None;
    }
    let on = |year: i32, month: i32, day: i32| {
        let mut time = libc::tm { tm_year: year, tm_mon: month, tm_mday: day, tm_hour: hour, tm_min: minute, tm_isdst: -1, ..empty };
        i64::from(unsafe { libc::mktime(&mut time) })
    };
    let Some(month) = found.get(1) else {
        let first = on(today.tm_year, today.tm_mon, today.tm_mday);
        return Some(if first > now as i64 { first } else { on(today.tm_year, today.tm_mon, today.tm_mday + 1) });
    };
    let (month, day) = (MONTHS.iter().position(|each| *each == month.as_str())? as i32, number(2)?);
    match number(3) {
        Some(year) => Some(on(year - 1900, month, day)),
        None => (-1..=1).map(|add| on(today.tm_year + add, month, day)).min_by_key(|found| found.abs_diff(now as i64)),
    }
}

/// Its server answers for as long as it is spoken to, so it is stopped after the answer.
fn codex(caller: &Caller) -> Option<Left> {
    let lines = [
        json!({"id": 1, "method": "initialize", "params": {"clientInfo": {"name": "agent", "version": "1"}}}),
        json!({"method": "initialized"}),
        json!({"id": 2, "method": "account/rateLimits/read"}),
    ];
    let given: String = lines.iter().map(|line| format!("{line}\n")).collect();
    let limits = hear(start(caller, &[Provider::Codex.app(), "app-server"])?, &given, |output| {
        for line in output.lines() {
            let mut answer: Value = serde_json::from_str(&line.ok()?).ok()?;
            if answer["id"] == 2 {
                return Some(answer["result"]["rateLimits"].take());
            }
        }
        None
    })?;
    let windows: Vec<&Value> = ["primary", "secondary"].iter().filter_map(|name| limits.get(*name).filter(|window| window.is_object())).collect();
    let window = |long: bool| windows.iter().find(|each| (each.num("windowDurationMins") > 1440.0) == long);
    let left = |long: bool| window(long).map(|each| 100.0 - each.num("usedPercent"));
    limits.is_object().then(|| (left(true), left(false), window(true).and_then(|each| each["resetsAt"].as_i64())))
}

/// Its own models have one limit, and those of the other makers that it lends another.
fn google(caller: &Caller) -> Vec<Left> {
    let said = start(caller, &[Provider::Google.app(), "--mode", "plan", "--output-format", "json", "-p", "/usage"]).and_then(|child| hear(child, "", all));
    let Some(said) = said.and_then(|said| serde_json::from_str::<Value>(&said).ok()) else { return Vec::new() };
    let of = |own: bool| {
        let group = said["command"]["data"].list("groups").iter().find(|group| group.str("name").to_lowercase().contains("gemini") == own)?;
        let bucket = |window: &str| group.list("buckets").iter().rfind(|each| !each.is("disabled") && each.str("window") == window);
        let left = |window: &str| bucket(window).map(|each| 100.0 * each.num("remaining_fraction"));
        Some((left("weekly"), left("5h"), bucket("weekly").and_then(|each| utc(each.str("reset_time")))))
    };
    [true, false].into_iter().map(|own| of(own).unwrap_or((None, None, None))).collect()
}

/// "2027-01-02T01:24:47Z" as seconds since 1970.
fn utc(text: &str) -> Option<i64> {
    let found = regex::Regex::new(r"^(\d{4})-(\d\d)-(\d\d)T(\d\d):(\d\d):(\d\d)(?:\.\d+)?Z$").ok()?.captures(text)?;
    let number = |group: usize| found[group].parse::<i32>().ok();
    let empty = unsafe { std::mem::zeroed::<libc::tm>() };
    let mut time = libc::tm { tm_year: number(1)? - 1900, tm_mon: number(2)? - 1, tm_mday: number(3)?, tm_hour: number(4)?, tm_min: number(5)?, tm_sec: number(6)?, ..empty };
    Some(i64::from(unsafe { libc::timegm(&mut time) }))
}

/// Whether Codex's settings hold a hash that the user has trusted for this hook. Only the two ways
/// such a table is written are read: its own heading, or one line under `[hooks.state]`.
fn trusted(settings: &str, key: &str) -> bool {
    let named = [format!("\"{key}\""), format!("'{key}'")];
    let hash = |line: &str| line.split_once("trusted_hash").and_then(|(_, rest)| rest.trim_start().strip_prefix('=')).is_some_and(|rest| !rest.trim_start().starts_with("\"\"") && !rest.trim().is_empty());
    let mut table = "";
    for line in settings.lines().map(str::trim) {
        if line.starts_with('[') {
            table = line;
        } else if table == "[hooks.state]" && named.iter().any(|name| line.starts_with(name.as_str())) && hash(line) {
            return true;
        } else if named.iter().any(|name| table == format!("[hooks.state.{name}]")) && hash(line) {
            return true;
        }
    }
    false
}

/// As `json.dumps` writes it on one line.
fn spaced(value: &Value) -> String {
    let compact = value.to_string();
    let mut out = String::with_capacity(compact.len() * 2);
    let (mut quoted, mut escape) = (false, false);
    for c in compact.chars() {
        out.push(c);
        if !quoted && matches!(c, ':' | ',') {
            out.push(' ');
        }
        quoted ^= c == '"' && !escape;
        escape = quoted && c == '\\' && !escape;
    }
    ascii(&out)
}
