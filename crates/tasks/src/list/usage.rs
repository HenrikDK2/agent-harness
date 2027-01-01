//! What each provider has left, and so which one works next.

use serde_json::{json, Map, Value};
use agent_base::provider::{Provider, ALL};
use agent_base::sys;
use std::fs::{self, File};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use super::spent;
use super::climb;
use super::repo::{ascii, me, now, Fields, Repo};
use super::{report, stop, Caller, Result};

/// Seconds. An older answer is asked for again, and a much older one no longer counts.
pub const FRESH: f64 = 5.0 * 60.0;
pub const OLD: f64 = 2.0 * 3600.0;
/// Percent of the five hours.
pub const RESTS: i64 = 10;

fn file(caller: &Caller) -> PathBuf {
    caller.home().join(".local/state/agent-harness/usage.json")
}

fn read(caller: &Caller) -> Map<String, Value> {
    fs::read(file(caller)).ok().and_then(|said| serde_json::from_slice(&said).ok()).unwrap_or_default()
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
    let mut known = read(caller);
    let wanted: Vec<_> = ALL.into_iter().map(|app| (app.name(), asker(app))).filter(|(name, _)| !known.get(*name).is_some_and(|each| each.is("off")) && signed_in(caller, name) && now() - known.get(*name).map_or(0.0, |each| each.num("asked")) > FRESH).collect();
    if !wanted.is_empty() {
        let answers: Vec<(String, Value)> = std::thread::scope(|scope| {
            let asked: Vec<_> = wanted
                .iter()
                .map(|&(name, ask)| {
                    let old = known.get(name).cloned().unwrap_or_else(|| json!({}));
                    scope.spawn(move || {
                        let mut new = old;
                        new["asked"] = now().into(); // One that does not answer is not asked again at once.
                        if let Some((Some(week), hours, ends)) = ask(caller) {
                            new["at"] = now().into();
                            new["week"] = (week.round_ties_even() as i64).into();
                            new["hours"] = hours.map(|hours| hours.round_ties_even() as i64).into();
                            new["ends"] = ends.into();
                            if let Some(new) = new.as_object_mut() {
                                new.shift_remove("failing");
                            }
                        } else if new.get("failing").is_none() {
                            new["failing"] = now().into(); // Since when it could not be read.
                        }
                        (name.to_string(), new)
                    })
                })
                .collect();
            asked.into_iter().filter_map(|answer| answer.join().ok()).collect()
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

/// In the order in which they are to be used.
fn order(known: &Value, at: f64) -> Vec<(&String, &Value)> {
    let place = |each: &Value| (out(each), rests(each), soon(each, at).is_none(), soon(each, at).unwrap_or_else(|| -score(each, at)));
    let mut all: Vec<_> = known.as_object().into_iter().flatten().collect();
    all.sort_by(|one, other| place(one.1).partial_cmp(&place(other.1)).unwrap_or(std::cmp::Ordering::Equal));
    all
}

/// The provider to use next. Empty when nobody knows.
pub fn best(caller: &Caller, known: &Value, but: &[&str]) -> String {
    let next = order(known, now()).into_iter().find(|(name, each)| !but.contains(&name.as_str()) && !out(each) && guarded(caller, name));
    next.map(|(name, _)| name.clone()).unwrap_or_default()
}

/// The group needs enough of one week for its strongest worker.
pub(crate) fn for_group(caller: &Caller, known: &Value, right: &str) -> (Provider, bool) {
    let own = climb::mine(caller);
    let primary = Provider::named(right).unwrap_or_else(|| {
        if off(caller, own.name()) {
            instead(caller, &[]).split(" or ").next().and_then(Provider::named).unwrap_or(own)
        } else {
            own
        }
    });
    let low = |app: Provider| known[app.name()]["week"].as_i64().is_some_and(|week| week < 20);
    if !low(primary) {
        return (primary, true);
    }
    let next = order(known, now()).into_iter()
        .find(|(name, each)| *name != primary.name() && !out(each) && each.int("week") >= 20 && guarded(caller, name));
    match next.and_then(|(name, _)| Provider::named(name)) {
        Some(app) => (app, true),
        None => (primary, false),
    }
}

/// Whether a worker on `mine` may go on although `right` is next: its score is within 10% and no end of a week decides.
pub fn near(known: &Value, mine: &str, right: &str) -> bool {
    let at = now();
    let (Some(mine), Some(right)) = (known.get(mine), known.get(right)) else { return false };
    soon(right, at).is_none() && !out(mine) && score(mine, at) >= 0.9 * score(right, at)
}

/// The provider for the next try of a task whose last one failed on `mine`: the one that is next, as each try is a new
/// worker that reads all again. Where both have about as much left, it stays, or it would go back and forth.
pub fn after<'a>(known: &Value, mine: &'a str, right: &'a str) -> &'a str {
    if !mine.is_empty() && near(known, mine, right) && !known.get(mine).is_some_and(rests) { mine } else { right }
}

/// The name of the provider whose model this is, or empty.
pub fn provider(model: &str) -> &'static str {
    Provider::of_model(model).map_or("", Provider::name)
}

pub fn told(known: &Value) -> String {
    let at = now();
    let one = |(name, each): (&String, &Value)| {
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

/// Whether the user has switched this provider off, for every project on this computer.
pub fn off(caller: &Caller, name: &str) -> bool {
    read(caller).get(name).is_some_and(|each| each.is("off"))
}

/// The provider this agent runs on, where the user has switched it off.
pub fn switched(caller: &Caller) -> Option<&'static str> {
    let mine = provider(&climb::ran_on(caller).0);
    off(caller, mine).then_some(mine)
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

/// The models of these that can be asked for, as they are named to a manager.
pub fn models(caller: &Caller, listed: &[&str]) -> Vec<String> {
    let gone = switched_off(caller);
    listed.iter().filter(|model| !gone.contains(&provider(model))).map(|model| model.to_string()).collect()
}

/// The middle model of each provider that is on, as a text names it.
pub fn middles(caller: &Caller) -> Vec<String> {
    let named = |model: String| model[..1].to_uppercase() + &model[1..];
    models(caller, &ALL.map(|app| app.sizes().0)).into_iter().map(named).collect()
}

fn switch(caller: &Caller, off: bool, given: &str) -> Result<()> {
    let Some(name) = Provider::named(given).map(Provider::name) else {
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
    let held = held(caller);
    let mut known = read(caller);
    let others = names().iter().filter(|&&each| each != name && known.get(each).is_some_and(|each| each.is("off"))).count();
    if off && others == ALL.len() - 1 {
        return stop(format!("{name} stays on: the other two are off, and somebody has to work."));
    }
    let each = known.entry(name.to_string()).or_insert_with(|| json!({}));
    if let Some(each) = each.as_object_mut() {
        if !off {
            each.shift_remove("off");
        } else if !each.contains_key("off") {
            each.insert("off".into(), now().into());
        }
        // It is asked again at once, and an old failure to answer is no news.
        each.shift_remove("asked");
        each.shift_remove("failing");
    }
    if held.is_none() || write(caller, &known).is_err() {
        return stop("Not switched: the harness's own folder cannot be written from here. The user runs this command in a terminal.");
    }
    caller.say(match off {
        true => format!("{name} is off for every project on this computer until `agent usage on {name}`. Its agents at work hand in and stop."),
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
            let next = if switched_off(caller).is_empty() { or(best(caller, &known, &[]), "any") } else { instead(caller, &[]) };
            caller.say(format!("Use {next}. Left of the week: {}", or(told(&known), "unknown")));
            if spent::concerns(caller) {
                let lines = spent::largest(caller, 3, false);
                if !lines.is_empty() {
                    caller.say(format!("Largest waste:\n{}", lines.join("\n")));
                }
            }
            0
        }
        ["waste"] => {
            caller.say(spent::largest(caller, 20, false).join("\n"));
            0
        }
        ["waste", "release"] => {
            caller.say(spent::largest(caller, 3, true).join("\n"));
            0
        }
        ["starts"] => {
            caller.say(spent::starts().to_string());
            0
        }
        [how @ ("off" | "on"), name] => report(caller, switch(caller, how == "off", name)),
        _ => report(caller, stop("agent usage [off NAME | on NAME]")),
    }
}

// ---------------------------------------------------------------- asking them

/// Percent left of the week and of the five hours, and when the week ends (seconds since 1970).
type Left = (Option<f64>, Option<f64>, Option<i64>);
type Ask = fn(&Caller) -> Option<Left>;

/// How long one may take to answer.
const PATIENCE: Duration = Duration::from_secs(25);

/// How each is asked for what is left of it.
fn asker(app: Provider) -> Ask {
    match app {
        Provider::Claude => claude,
        Provider::Codex => codex,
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

fn google(caller: &Caller) -> Option<Left> {
    let said: Value = serde_json::from_str(&hear(start(caller, &[Provider::Google.app(), "--mode", "plan", "--output-format", "json", "-p", "/usage"])?, "", all)?).ok()?;
    let own = said["command"]["data"].list("groups").iter().find(|group| group.str("name").to_lowercase().contains("gemini"))?;
    let bucket = |window: &str| own.list("buckets").iter().rfind(|each| !each.is("disabled") && each.str("window") == window);
    let left = |window: &str| bucket(window).map(|each| 100.0 * each.num("remaining_fraction"));
    Some((left("weekly"), left("5h"), bucket("weekly").and_then(|each| utc(each.str("reset_time")))))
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
