//! What the manager does: write down the user's words, hand out work, and doubt every result.

use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, Stdio};
use std::time::{Duration, Instant, UNIX_EPOCH};

use super::builder::{start_builder, start_daily};
use super::checks::{keep_pictures, stop_orphan, stop_running, TIMED_OUT};
use super::copies::{last_sign, release, tail};
use super::judge::evidence;
use super::landing::{in_the_way, landed, live_edits, unnamed};
use super::problems;
use super::real::{given, not_to_match, wants_real, WANT_PHOTO};
use super::repo::{
    ago, event, failures, fault_task, find, find_mut, first_in_line, git, git_file, git_fine, me, new_task, now, quote, repairing, research_first, short, waits_for, words_from, Fields, Repo, CONFIG,
    DAY, ONLY, PAGE,
};
use super::setup::{init, protect};
use super::usage;
use super::worker::{brief, landed_unseen, locked, still_unsaved, SILENT};
use super::workflows::{deeper, flow, kind, kinds, lacking, menu, thin};
use super::{signal_fd, stop, stopped, Args, Result};

const SLOW_CHECK: f64 = 10.0 * 60.0;
const MOST_STANDING: usize = 1000;
const MOST_BRIEF: usize = 5000;
const TELL_EVERY: f64 = 20.0 * 60.0;
const WAKE: f64 = TELL_EVERY;
/// A worker that was asked for this recently may still be starting.
const JUST_ASKED: f64 = 10.0 * 60.0;

fn tasks(book: &Value) -> &[Value] {
    book.list("tasks")
}

fn finished(task: &Value) -> bool {
    matches!(task.str("state"), "accepted" | "dropped")
}

/// A field that Python's list holds as a number, matched against one.
fn same(value: &Value, number: i64) -> bool {
    value.as_i64() == Some(number)
}

fn holds(task: &Value, key: &str, number: i64) -> bool {
    task.list(key).iter().any(|each| same(each, number))
}

fn joined(ids: &[i64]) -> String {
    ids.iter().map(i64::to_string).collect::<Vec<_>>().join(", ")
}

/// The last `count` of these.
fn last<T>(all: &[T], count: usize) -> &[T] {
    &all[all.len().saturating_sub(count)..]
}

pub fn add(repo: &Repo, args: &Args) -> Result<()> {
    let caller = repo.caller;
    let wishes = args.words.iter().map(|words| words_from(caller, words)).collect::<Result<Vec<_>>>()?;
    let proof = args.proof.as_deref().unwrap_or("");
    if wishes.len() > 1 && wishes.iter().any(|words| !words.contains(' ')) {
        return stop("Put quotes around each wish: agent task add \"FIRST WISH\" \"SECOND WISH\"");
    }
    if wishes.len() > 1 && (!proof.is_empty() || args.top) {
        return stop("--proof and --top belong to one wish. Add that one by itself.");
    }
    let work = args.kind.as_deref().unwrap_or("");
    known_kind(work, "Say what kind of work it is, with --as KIND:")?;
    let written = args.brief.as_deref().filter(|words| !words.is_empty());
    if wishes.len() > 1 && written.is_some() {
        return stop("Each task needs a brief of its own. Add them without --brief, and then: agent task brief ID");
    }
    let detail = match written {
        Some(words) => in_depth(repo, words)?,
        None => String::new(),
    };
    if !repo.known.get() {
        init(repo, args)?;
    }
    protect(repo)?;
    let before = args.before.as_deref().filter(|key| !key.is_empty());
    let mut said = Vec::new();
    repo.change(|book| {
        not_to_match(book, &[detail.as_str(), proof].join(" "))?;
        for words in &wishes {
            for task in tasks(book) {
                let first = task.strs("words").first().copied().unwrap_or("");
                if !args.new && task.str("state") != "dropped" && same_wish(words, first) {
                    return stop(format!(
                        "Nothing added. This is the same as task {id} ({}): {}\nAnother one: add --new\nThe same, and still wrong or more to say: agent task tell {id} \"...\"",
                        task.str("state"),
                        short(first, 160),
                        id = task.text("id")
                    ));
                }
            }
        }
        let parent = match before {
            Some(key) => Some(find(book, key)?.id()),
            None => None,
        };
        // Each such task measures everything again. Ten of them for one slow thing means ten times the same long run.
        if work == "speed" && !args.new {
            if let Some(open) = tasks(book).iter().find(|task| kind(task) == "speed" && matches!(task.str("state"), "open" | "running")) {
                return stop(format!(
                    "Nothing added. Task {id} already makes things faster: {}\nThe same long run would show this too? Then it is one more line in that list, not a task: agent task tell {id} \"...\"\nSomething else entirely, with a measurement of its own? The same with --new",
                    short(open.strs("words").first().copied().unwrap_or(""), 200),
                    id = open.text("id")
                ));
            }
        }
        let planning = repo.worker_slot().and_then(|slot| {
            tasks(book).iter().find(|each| each.str("state") == "running" && each["slot"].as_i64() == Some(slot) && kind(each) == "plan").map(|each| each.id())
        });
        let mut added: Vec<i64> = Vec::new();
        for words in &wishes {
            let mut task = new_task(book, words, proof, args.top, json!({"kind": work})).clone();
            let id = task.id();
            let mut reference = given(repo, book, &mut task, args, words)?.into_iter().map(Value::from).collect::<Vec<_>>();
            if reference.is_empty() {
                if let Some(parent) = parent {
                    reference = find(book, parent)?.list("reference").to_vec();
                }
            }
            task["reference"] = reference.into();
            task["brief"] = detail.as_str().into();
            if let Some(plan) = planning {
                task["planned_by"] = plan.into();
            }
            if let (true, Some(previous)) = (args.steps, added.last()) {
                task["behind"] = json!([previous]);
                task["uses"] = "the step before it".into();
            }
            added.push(id);
            ask_for_picture(book, &mut task, &mut said)?;
            *find_mut(book, id)? = task;
            if let Some(parent) = parent {
                find_mut(book, parent)?.list_mut("needs").push(id.into());
                let list = book.list_mut("tasks");
                if let Some(at) = list.iter().position(|task| task.id() == id) {
                    let task = list.remove(at);
                    let at = list.iter().position(|task| task.id() == parent).unwrap_or(list.len());
                    list.insert(at, task);
                }
            }
        }
        for line in said.drain(..) {
            caller.say(line);
        }
        let task = find(book, added.last().copied().unwrap_or_default())?.clone();
        Ok((added, task, parent.is_some()))
    })
    .map(|(added, task, part)| {
        caller.say(format!("Added task {}. Now run: agent task", joined(&added)));
        if thin(&task) {
            caller.say(format!("It does not start before it has a brief. {}\n  agent task brief ID - <<'EOF'", deeper()));
        }
        if !part && wishes.len() == 1 && flow(&task).look != "none" && flow(&task).result != "words" {
            caller.say(
                "Several results that have nothing to do with each other? Split it: agent task add \"PART\" \"PART\" --as KIND --before ID\nWhat one run finds, what is in the same files, or what needs the same build stays ONE task, with all of it as a list in the brief.",
            );
        }
    })
}

fn known_kind(name: &str, say: &str) -> Result<()> {
    if kinds().iter().any(|(known, _)| known == name) {
        return Ok(());
    }
    stop(format!("{say}\n{}", menu()))
}

fn word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn in_depth(repo: &Repo, words: &str) -> Result<String> {
    let words = words_from(repo.caller, words)?;
    let length = words.chars().count();
    if length > MOST_BRIEF {
        return stop(format!("Nothing saved. This brief has {length} characters, and nobody follows more than {MOST_BRIEF}. Split the task, or say less."));
    }
    let root = repo.checkout().unwrap_or_else(|| repo.here.clone());
    let gaps = lacking(&words, &|name| name.chars().count() > 1 && name.chars().any(word) && root.join(name).exists());
    if !gaps.is_empty() {
        return stop(format!(
            "Nothing saved. Missing, or too short to help anyone, each on a line that begins with its name:\n  {}\nSo simple that there is no more to say? Then it is `small`: agent task as small ID",
            gaps.join("\n  ")
        ));
    }
    Ok(words)
}

/// Its plan's worker may still set right a task it added: else the plan goes back to repair what one command repairs.
fn planned(repo: &Repo, book: &Value, task: &Value) -> bool {
    let slot = repo.worker_slot();
    task.str("state") == "open"
        && tasks(book).iter().any(|each| task.get("planned_by").is_some_and(|plan| plan.as_i64() == Some(each.id())) && each.str("state") == "running" && each["slot"].as_i64() == slot)
}

/// What the manager adds to the user's words, for the worker and the judge. The words themselves stay as they are.
pub fn deepen(repo: &Repo, args: &Args) -> Result<()> {
    let words = in_depth(repo, args.text())?;
    let (id, running) = repo.change(|book| {
        let task = find(book, &args.id)?;
        if repo.worker_slot().is_some() && !planned(repo, book, task) {
            return stop("Only the manager writes the brief.");
        }
        if finished(task) {
            return stop(format!("Task {} is {}.", task.text("id"), task.str("state")));
        }
        not_to_match(book, &words)?;
        let task = find_mut(book, &args.id)?;
        task["brief"] = words.as_str().into();
        Ok((task.id(), task.str("state") == "running"))
    })?;
    let next = if running { ". Its worker is running: send them the same now." } else { ". Now run: agent task" };
    repo.caller.say(format!("Task {id} has it{next}"));
    Ok(())
}

/// Without a picture nobody can tell whether it is right. The wish is kept, and the user says what it should look like, once.
fn ask_for_picture(book: &Value, task: &mut Value, said: &mut Vec<String>) -> Result<()> {
    if flow(task).needs != "picture" || task.is("reference") || task.is("asked_picture") {
        return Ok(());
    }
    let real = wants_real(book);
    task["state"] = "asking".into();
    task["asked_picture"] = true.into();
    task["only"] = "".into();
    task["question"] = if real {
        format!("What should it look like? {WANT_PHOTO}")
    } else {
        "What should it look like? Find the picture that fits among those of the user and the project: agent task as KIND ID --like PATH. None? Work it out from all that the user wrote and what stands beside it, and say it in detail.".into()
    }
    .into();
    said.push(format!(
        "Task {id} has no picture to match, so it waits for you. Find one that fits: agent task as {} {id} {}",
        kind(task),
        if real { "--photo URL" } else { "--like PATH" },
        id = task.text("id")
    ));
    Ok(())
}

/// The manager decides how a task is worked on. Nothing starts without that.
pub fn choose(repo: &Repo, args: &Args) -> Result<()> {
    let caller = repo.caller;
    if repo.worker_slot().is_some() {
        return stop("Only the manager chooses. Use `stuck`, and say which kind it is.");
    }
    let Some(work) = args.kind.as_deref().filter(|kind| !kind.is_empty()) else {
        caller.say(format!("The kinds of work:\n{}", menu()));
        return Ok(());
    };
    known_kind(work, "There is no such kind. These are the kinds of work:")?;
    let stages: Vec<&str> = kinds().iter().find(|(name, _)| name == work).map_or(Vec::new(), |(_, flow)| flow.stages.iter().map(|(name, _)| name.as_str()).collect());
    let begin = args.begin.as_deref().filter(|stage| !stage.is_empty());
    if begin.is_some_and(|stage| !stages.contains(&stage)) {
        let all = stages.join(", ");
        return stop(format!("--from takes a stage of {work}: {}.", if all.is_empty() { "it has none" } else { &all }));
    }
    if args.ids.is_empty() {
        return stop("Which task? agent task as KIND ID...");
    }
    let mut said = Vec::new();
    repo.change(|book| {
        let chosen = args.ids.iter().map(|key| Ok(find(book, key)?.id())).collect::<Result<Vec<_>>>()?;
        for id in chosen {
            let mut task = find(book, id)?.clone();
            if !matches!(task.str("state"), "open" | "asking" | "held") {
                return stop(format!("Task {id} is {}. Its kind can change only before someone works on it.", task.str("state")));
            }
            if task.get("kind").and_then(Value::as_str) != Some(work) {
                task["kind"] = work.into();
                task["stage"] = 0.into();
                task["passed"] = false.into();
            }
            if let Some(stage) = begin {
                task["stage"] = stages.iter().position(|name| *name == stage).unwrap_or(0).into();
            }
            let mut reference = task.list("reference").to_vec();
            reference.extend(given(repo, book, &mut task, args, "")?.into_iter().map(Value::from));
            task["reference"] = reference.into();
            if task.str("state") == "asking" && task.is("asked_picture") && (task.is("reference") || flow(&task).needs != "picture") {
                task["state"] = "open".into();
                task["question"] = "".into();
                task["asked_picture"] = false.into();
            } else if task.str("state") == "open" {
                ask_for_picture(book, &mut task, &mut said)?;
            }
            *find_mut(book, id)? = task;
        }
        Ok(())
    })?;
    for line in said {
        caller.say(line);
    }
    caller.say(format!("Task {}: {work}. Now run: agent task", args.ids.join(", ")));
    Ok(())
}

/// The same words, apart from little ones. A single other word can be another wish: level 2, level 3.
pub fn same_wish(one: &str, other: &str) -> bool {
    let words = |text: &str| {
        text.to_lowercase()
            .split(|c| !word(c))
            .filter(|each| !matches!(*each, "" | "the" | "a" | "an" | "please" | "still" | "is" | "are"))
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    words(one) == words(other)
}

pub fn tell(repo: &Repo, args: &Args) -> Result<()> {
    let caller = repo.caller;
    if repo.worker_slot().is_some() {
        return stop(format!("Only the manager passes on the user's words. You can use: agent task ask {} \"...\"", args.id));
    }
    let words = words_from(caller, args.text())?;
    let (id, was, looked) = repo.change(|book| {
        let mut task = find(book, &args.id)?.clone();
        let (id, was) = (task.id(), task.str("state").to_string());
        if was == "asking" && task.is("about") {
            return stop(format!("What did the user decide?\n{}", either(&task)));
        }
        let own = was == "asking" && !task.is("only"); // What the manager decided is no permission from the user.
        let said = if was == "asking" {
            format!("Asked: {}\nThe {}: {words}", task.text("question"), if own { "manager decided" } else { "user answered" })
        } else {
            words.clone()
        };
        task.list_mut("words").push(said.into());
        // What the user sends with a complaint mostly shows what is wrong, so it is not what this has to look like.
        let label = format!("{id}-sent{}", task.list("words").len());
        let kept = keep_pictures(repo, &words, &caller.folder, &label, &|_| true)?;
        task.list_mut("sent_pictures").extend(kept.into_iter().map(Value::from));
        if matches!(was.as_str(), "accepted" | "judging") {
            if let Some(last) = task.list_mut("tries").last_mut() {
                last["failed"] = format!("the user said: {words}").into();
            }
            event(book, "user rejected", json!({"task": id}));
        }
        // The next judge starts over, with the user's words. The worker still gets what the last one found.
        let manager = words.trim_start_matches(|c| !word(c)).to_lowercase().starts_with("the manager, not the user");
        let helped = if own || manager { task.get("helped").cloned().unwrap_or(json!(0)) } else { json!(now()) }; // Else it could go on for ever.
        let still = task.list("issues").last().cloned().unwrap_or_else(|| task.get("still").cloned().unwrap_or(json!([])));
        task["helped"] = helped;
        task["stage"] = 0.into();
        task["passed"] = false.into();
        task["see"] = "".into();
        task["issues"] = json!([]);
        task["still"] = still;
        if was != "running" {
            let done = if matches!(was.as_str(), "asking" | "held" | "open") { task.get("finished").cloned().unwrap_or(json!("")) } else { json!("") };
            task["state"] = "open".into();
            task["slot"] = Value::Null;
            task["told"] = false.into();
            task["question"] = "".into();
            task["finished"] = done;
            task["sent"] = 0.into();
        }
        let looked = flow(&task).look != "none";
        *find_mut(book, id)? = task;
        if was != "running" {
            first_in_line(book, id);
        }
        for other in book.list_mut("tasks") {
            // Its question was about this repair.
            if other.str("state") == "asking" && other.get("about").is_some_and(|about| same(about, id)) {
                let mut needs: Vec<Value> = other.list("needs").iter().filter(|need| !same(need, id)).cloned().collect();
                needs.push(id.into());
                other["state"] = "open".into();
                other["question"] = "".into();
                other["about"] = Value::Null;
                other["needs"] = needs.into();
            }
        }
        Ok((id, was, looked))
    })?;
    let next = if was == "running" {
        ". Its worker is running: send them the same words now, and that all earlier ones still count."
    } else {
        " and is first in line. Now run: agent task"
    };
    caller.say(format!("Task {id} has it{next}"));
    if words.chars().count() < 300 && !matches!(was.as_str(), "asking" | "running") && looked {
        caller.say(format!("Would a worker know from this line what to do? If not, look into it and write the brief anew: agent task brief {id} - <<'EOF'"));
    }
    Ok(())
}

/// What the list says of a task that waits, with the manager's reason where one was given.
fn waiting_for(book: &Value, task: &Value) -> Result<String> {
    let waits = waits_for(book, task)?;
    if waits.is_empty() {
        return Ok(String::new());
    }
    let behind = waits.iter().any(|&id| holds(task, "behind", id));
    let mut why = if behind && task.is("uses") { task.str("uses") } else { "" };
    if why.is_empty() && research_first(book, task)?.is_some_and(|id| waits.contains(&id)) {
        why = "the research on how this project is built";
    }
    let why = if why.is_empty() { String::new() } else { format!(" (it needs: {})", short(why, 200)) };
    // The research that added it is named once, as research.
    let research = research_first(book, task)?;
    let plan = task.get("planned_by").and_then(Value::as_i64).filter(|plan| waits.contains(plan) && Some(*plan) != research);
    let plan = plan.map_or(String::new(), |plan| format!(" (plan {plan} added it and is not accepted yet)"));
    Ok(format!(" after {}{plan}{why}", joined(&waits)))
}

/// Which is offered first. Each worker has its own copy, so a task waits only with a reason. Unlike parts, dropping one leaves the other.
pub fn after(repo: &Repo, args: &Args) -> Result<()> {
    let why = args.needs.as_deref().map(str::trim);
    if why == Some("") {
        return stop("Refused: each worker has its own copy, and the builder joins them. Give what it uses of the other, or the user's words.");
    }
    let (id, others, waits, running) = repo.change(|book| {
        let id = find(book, &args.id)?.id();
        if repo.worker_slot().is_some() && !planned(repo, book, find(book, id)?) {
            return stop("Only the manager orders the tasks.");
        }
        let others = args.after.iter().map(|each| Ok(find(book, each)?.id())).collect::<Result<Vec<_>>>()?;
        if find(book, id)?.is("fault") && !others.is_empty() {
            return stop(format!("Not done: task {id} repairs the way of working, so it comes before all other work and waits behind none."));
        }
        let mut seen = others.clone();
        let mut at = 0;
        while at < seen.len() {
            let each = seen[at];
            at += 1;
            if each == id {
                return stop(format!("Then task {each} would wait for itself."));
            }
            for more in waits_for(book, find(book, each)?)? {
                if !seen.contains(&more) {
                    seen.push(more);
                }
            }
        }
        // `behind` blocks, as it did in lists from before there was a reason. `order` does not.
        let task = find_mut(book, id)?;
        if let Some(fields) = task.as_object_mut() {
            for key in ["behind", "order", "uses"] {
                fields.shift_remove(key);
            }
        }
        if let Some(why) = why {
            task["behind"] = json!(others);
            task["uses"] = why.into();
        } else if !others.is_empty() {
            task["order"] = json!(others);
        }
        let task = find(book, id)?;
        Ok((id, others, waiting_for(book, task)?, task.str("state") == "running"))
    })?;
    let mut said = format!("Task {id} {}", if waits.is_empty() { "waits for no other task.".into() } else { format!("starts{waits}.") });
    if !others.is_empty() && why.is_none() {
        said = format!(
            "Task {id} is offered after {}, and beside them as soon as a place is free: each worker has its own copy. Does it use something of theirs? Then it waits only with --needs \"WHAT\"",
            joined(&others)
        );
        if !waits.is_empty() {
            said += &format!("\nIt still starts{waits}.");
        }
    }
    if running && !others.is_empty() {
        said += " It is running now, so this counts only if it is given back.";
    }
    repo.caller.say(said);
    Ok(())
}

/// Readable once this process has ended.
fn pidfd(pid: i32) -> Option<OwnedFd> {
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
    (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd as i32) })
}

/// Sleeps until all of these can be read, or the time is over. False when it is over. A signal ends it with an error.
fn wait_for(fds: &[i32], limit: Duration) -> Result<bool> {
    let end = Instant::now() + limit;
    let mut left: Vec<libc::pollfd> = fds.iter().chain([&signal_fd()]).map(|&fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 }).collect();
    while left.len() > 1 {
        let rest = end.saturating_duration_since(Instant::now());
        if rest.is_zero() {
            return Ok(false);
        }
        unsafe { libc::poll(left.as_mut_ptr(), left.len() as libc::nfds_t, rest.as_millis() as libc::c_int + 1) };
        stopped()?;
        left.retain(|each| each.revents == 0);
    }
    Ok(true)
}

/// The exit code, as Python gives it, or nothing when it still runs after this time.
fn ended(child: &mut Child, limit: Duration) -> Result<Option<i32>> {
    if let Some(end) = pidfd(child.id() as i32) {
        if !wait_for(&[end.as_raw_fd()], limit)? {
            return Ok(None);
        }
    }
    let status = child.wait()?;
    Ok(Some(status.code().unwrap_or_else(|| -status.signal().unwrap_or(0))))
}

/// What a program printed and its exit code. Nothing when it cannot start or takes longer than ten seconds.
fn asked(repo: &Repo, program: &str, args: &[&str]) -> Result<Option<(i32, String)>> {
    let mut printed = temporary()?;
    let mut command = repo.caller.command(program);
    command.args(args).stdin(Stdio::null()).stdout(printed.try_clone()?).stderr(Stdio::null());
    let Ok(mut child) = command.spawn() else { return Ok(None) };
    let Some(code) = ended(&mut child, Duration::from_secs(10))? else {
        let _ = child.kill();
        let _ = child.wait();
        return Ok(None);
    };
    let mut text = Vec::new();
    std::io::Seek::rewind(&mut printed)?;
    std::io::Read::read_to_end(&mut printed, &mut text)?;
    Ok(Some((code, String::from_utf8_lossy(&text).into_owned())))
}

/// A file without a name, in memory.
fn temporary() -> Result<fs::File> {
    let fd = unsafe { libc::memfd_create(c"agent".as_ptr(), libc::MFD_CLOEXEC) };
    crate::sys::check(fd)?;
    Ok(unsafe { fs::File::from_raw_fd(fd) })
}

/// What the user asked the lead to open. It runs outside the walls as a program of theirs: in main, with the screen and systemd, and stays when all agents are gone.
pub fn open_for_user(repo: &Repo, args: &Args) -> Result<()> {
    let caller = repo.caller;
    let refused = "Not opened: only the lead itself opens things, for the user, in a command that the harness's hook saw.";
    // The broker says from outside who asks. A worker's copy and a subagent have their own marks, and a proof or check says "check".
    if repo.worker_slot().is_some() || !caller.var("AGENT_ID").is_empty() || caller.var("AGENT_DOOR") != "1" {
        return stop(refused);
    }
    let words = words_from(caller, args.text())?;
    if args.run.is_empty() {
        return stop("Open what? agent task open \"THEIR WORDS\" -- COMMAND...");
    }
    // What marks it as an agent's stays, so git still keeps it off main. The screen is the one of the user's session.
    let mut env: Vec<_> = caller.env.iter().filter(|(name, _)| !name.as_encoded_bytes().starts_with(b"AGENT_")).cloned().collect();
    let mut set = |name: &str, value: &str| {
        env.retain(|(known, _)| known != name);
        env.push((name.into(), value.into()));
    };
    if caller.var("T3CODE_THREAD_ID").is_empty() {
        set("CLAUDECODE", "1");
    }
    if let Some((_, session)) = asked(repo, "systemctl", &["--user", "show-environment"])? {
        for (name, value) in session.lines().filter_map(|line| line.split_once('=')) {
            if matches!(name, "DISPLAY" | "WAYLAND_DISPLAY") {
                set(name, value);
            }
        }
    }
    if !env.iter().any(|(name, value)| (name == "DISPLAY" || name == "WAYLAND_DISPLAY") && !value.is_empty()) {
        return stop("Not opened: this computer has no screen to show it on.");
    }
    repo.change(|book| {
        if book.get("manager").and_then(Value::as_str) != Some(&me(caller, book)) {
            return stop(refused);
        }
        let command = args.run.iter().map(|word| quote(word)).collect::<Vec<_>>().join(" ");
        event(book, "opened", json!({"words": words, "command": command}));
        Ok(())
    })?;
    const SCOPE: [&str; 5] = ["systemd-run", "--user", "--scope", "--quiet", "--collect"];
    let mut run: Vec<&str> = args.run.iter().map(String::as_str).collect();
    // Closing the app's thread ends all that systemd counts to it.
    if asked(repo, SCOPE[0], &[&SCOPE[1..], &["true"]].concat())?.is_some_and(|(code, _)| code == 0) {
        run.splice(0..0, SCOPE);
    }
    let logs = repo.home.join("logs");
    fs::create_dir_all(&logs)?;
    let log = logs.join(format!("open-{}.log", UNIX_EPOCH.elapsed().unwrap_or_default().as_nanos()));
    let out = fs::File::create(&log)?;
    let mut command = caller.command(run[0]);
    command.args(&run[1..]).env_clear().envs(env.iter().map(|(name, value)| (name, value))).current_dir(repo.checkout().unwrap_or_else(|| repo.here.clone()));
    command.stdin(Stdio::null()).stdout(out.try_clone()?).stderr(out);
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            // Nothing else of this command goes along, or whoever waits for its output to end would wait for this program.
            libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, 4u32); // CLOSE_RANGE_CLOEXEC
            Ok(())
        });
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(why) => {
            let text = why.to_string();
            let text = text.split(" (os error").next().unwrap_or_default();
            return stop(format!("Not opened: [Errno {}] {text}: '{}'", why.raw_os_error().unwrap_or(0), run[0]));
        }
    };
    let code = ended(&mut child, Duration::from_secs(3))?; // A program that cannot start says so at once.
    if let Some(code) = code.filter(|&code| code != 0) {
        let text = String::from_utf8_lossy(&fs::read(&log)?).into_owned();
        return stop(format!("It ended with exit {code}. The end of its output, all of it in {}:\n{}", log.display(), tail(&text, 12)));
    }
    let how = if code == Some(0) { "It ran and ended." } else { "Opened, and it stays until the user closes it." };
    caller.say(format!("{how} Its output: {}", log.display()));
    Ok(())
}

pub fn drop(repo: &Repo, args: &Args) -> Result<()> {
    let caller = repo.caller;
    let words = words_from(caller, args.text())?;
    let (alone, parts) = repo.change(|book| {
        let key = find(book, &args.id)?.id();
        let worker = repo.worker_slot().is_some();
        if worker && !planned(repo, book, find(book, key)?) {
            return stop("Only the user drops a task. Use `stuck` or `ask`.");
        }
        let mut parts = only_for(book, key)?;
        // A plan's worker takes back only what its plan added.
        if worker {
            parts.retain(|&part| find(book, part).is_ok_and(|part| planned(repo, book, part)));
        }
        let mut alone = Vec::new(); // Others may be in the same check.
        for &each in [key].iter().chain(&parts) {
            if find(book, each)?.str("state") != "queued" {
                alone.push(each);
            }
        }
        Ok((alone, parts))
    })?;
    for each in alone {
        stop_running(repo, each);
    }
    let (id, earlier, live, left) = repo.change(|book| {
        let task = find_mut(book, &args.id)?;
        if !task.is("landed") {
            task["landed"] = json!(landed(repo, task, None)?);
        }
        let live = if task.str("state") == "running" {
            unnamed(repo, task, &[])?
        } else {
            let files = task.strs("files");
            live_edits(repo)?.keys().filter(|name| files.contains(&name.as_str())).cloned().collect()
        };
        release(repo, task)?;
        task["state"] = "dropped".into();
        task["dropped"] = words.as_str().into();
        let (id, earlier) = (task.id(), task.strs("landed").iter().rev().copied().collect::<Vec<_>>().join(" "));
        for &each in &parts {
            let part = find_mut(book, each)?;
            release(repo, part)?;
            part["state"] = "dropped".into();
            part["dropped"] = words.as_str().into();
        }
        let left: Vec<i64> = tasks(book).iter().filter(|each| each.get("planned_by").and_then(Value::as_i64) == Some(id) && each.str("state") == "open").map(|each| each.id()).collect();
        Ok((id, earlier, live, left))
    })?;
    start_builder(repo)?; // It stopped if it was busy with this one.
    if !live.is_empty() {
        caller.say(still_unsaved(repo, &live));
    }
    caller.say(format!("Dropped task {id}. If a worker had it, stop that worker."));
    if !parts.is_empty() {
        caller.say(format!("Dropped its parts too: {}. Stop their workers as well.", joined(&parts)));
    }
    if !left.is_empty() && repo.worker_slot().is_none() {
        let commands: Vec<String> = left.iter().map(|each| format!("agent task drop {each} \"its plan was dropped\"")).collect();
        caller.say(format!(
            "It was a plan, and these tasks it added are still open: {}. They no longer wait for it. Unwanted too? {}",
            joined(&left),
            commands.join(" && ")
        ));
    }
    if !earlier.is_empty() {
        caller.say(format!("Its earlier work is still on {}. Unwanted too? agent task add \"Undo {earlier}\" --as rework", repo.main));
    }
    Ok(())
}

/// The unfinished parts that only this task needs, and their parts.
fn only_for(book: &Value, whole: i64) -> Result<Vec<i64>> {
    let mut gone = vec![whole];
    let mut at = 0;
    while at < gone.len() {
        for part in find(book, gone[at])?.list("needs") {
            let part = find(book, part.as_i64().unwrap_or_default())?;
            let id = part.id();
            let needed = tasks(book).iter().any(|each| !gone.contains(&each.id()) && !finished(each) && holds(each, "needs", id));
            if !gone.contains(&id) && !needed && !part.is("fault") && !matches!(part.str("state"), "judging" | "accepted" | "dropped") {
                gone.push(id);
            }
        }
        at += 1;
    }
    Ok(gone.split_off(1))
}

pub fn pause(repo: &Repo, args: &Args) -> Result<()> {
    let caller = repo.caller;
    let words = words_from(caller, args.text());
    let (keys, spare) = repo.change(|book| {
        if book.str("paused").contains("init --main") {
            return stop(format!("Nothing starts already. It waits for this: {}", book.str("paused")));
        }
        book["paused"] = words?.into();
        let running: Vec<&Value> = tasks(book).iter().filter(|task| task.str("state") == "running").collect();
        // The guard ends these at their next step.
        let stopped: Vec<Value> = running.iter().filter_map(|task| task.list("tries").last()).map(|last| last["who"].clone()).collect();
        let mut keys: Vec<i64> = tasks(book).iter().filter(|task| matches!(task.str("state"), "queued" | "building")).map(|task| task.id()).collect();
        keys.extend(running.iter().map(|task| task.id()));
        let mut spare: Vec<String> = book.get("manager").and_then(Value::as_str).map(str::to_string).into_iter().collect();
        spare.push(me(caller, book));
        book["stopped"] = stopped.into();
        Ok((keys, spare))
    })?;
    fs::create_dir_all(&repo.slots)?;
    fs::File::options().create(true).append(true).open(repo.slots.join("paused"))?; // The hooks look for this before they look at anything else.
    stop_rooms(repo, &spare)?;
    // The builder stops at once too, and so do the proofs. What it was checking keeps its place, and is checked after the pause.
    for key in keys {
        stop_running(repo, key);
        for note in logs(repo, &format!("running-{key}-")) {
            stop_orphan(&note);
        }
    }
    repo.change(|book| {
        let running: Vec<i64> = tasks(book).iter().filter(|task| task.str("state") == "running").map(|task| task.id()).collect();
        for id in running {
            if landed_unseen(repo, book, id)? {
                continue;
            }
            let task = find_mut(book, id)?;
            if task.is("slot") {
                let slot = repo.slot(task.text("slot"));
                if slot.join(".git").exists() {
                    let _ = fs::remove_file(git_file(caller, &slot, "index.lock")?); // Its owner was just stopped.
                }
            }
            release(repo, task)?;
            if let Some(last) = task.list_mut("tries").last_mut() {
                last["ended"] = "paused".into();
            }
            task["state"] = "open".into();
            task["sent"] = 0.into();
        }
        Ok(())
    })?;
    caller.say("Paused. The builder, the proofs and the commands of workers are stopped, and nothing new starts. Their tasks are open again with all work kept. A worker ends at its next step, where its app runs the guard. Later: agent task resume");
    Ok(())
}

/// The files in `logs` whose name begins so.
fn logs(repo: &Repo, start: &str) -> Vec<std::path::PathBuf> {
    let Ok(found) = fs::read_dir(repo.home.join("logs")) else { return Vec::new() };
    found.flatten().filter(|each| each.file_name().to_string_lossy().starts_with(start)).map(|each| each.path()).collect()
}

/// When the process with this number began, as the kernel counts it.
fn born(pid: i32) -> Option<String> {
    let text = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    text.rsplit_once(')')?.1.split_whitespace().nth(19).map(str::to_string)
}

/// End each command that runs in a room of this project, but those of the manager, and wait until it is gone.
pub fn stop_rooms(repo: &Repo, spare: &[String]) -> Result<()> {
    let asking = repo.caller.var("AGENT_ROOM_PID");
    let mut ending = Vec::new();
    for note in logs(repo, "room-") {
        let Some(pid) = note.file_name().and_then(|name| name.to_str()?.get(5..)?.parse::<i32>().ok()) else { continue };
        let Ok(text) = fs::read_to_string(&note) else { continue };
        let (when, who) = text.trim().split_once(' ').unwrap_or((text.trim(), ""));
        // Taken first, so that the number cannot go to another process in between.
        let end = pidfd(pid);
        let Some(there) = born(pid) else { continue };
        if there != when {
            let _ = fs::remove_file(&note);
        } else if pid.to_string() != asking && !spare.iter().any(|each| each == who) {
            unsafe { libc::kill(pid, libc::SIGTERM) };
            ending.extend(end);
        }
    }
    for end in ending {
        wait_for(&[end.as_raw_fd()], Duration::from_secs(15))?;
    }
    Ok(())
}

pub fn resume(repo: &Repo, args: &Args) -> Result<()> {
    repo.change(|book| {
        if book.str("paused").contains("init --main") {
            return stop(format!("First: {}", book.str("paused")));
        }
        book["paused"] = "".into();
        book["stopped"] = json!([]);
        Ok(())
    })?;
    let _ = fs::remove_file(repo.slots.join("paused"));
    start_builder(repo)?;
    repo.caller.say("Resumed. Now run: agent task");
    Ok(())
}

/// What the user wants in the end. It is kept here, so that every new manager knows it.
pub fn goal(repo: &Repo, args: &Args) -> Result<()> {
    let words = standing(repo, args)?;
    let goal = repo.change(|book| {
        if !words.is_empty() || args.reached {
            book["goal"] = words.as_str().into();
        }
        Ok(if book.is("goal") { book.text("goal") } else { "none".into() })
    })?;
    repo.caller.say(format!("The goal: {goal}"));
    Ok(())
}

/// How the user wants everything done, whoever the manager is.
pub fn always(repo: &Repo, args: &Args) -> Result<()> {
    let words = standing(repo, args)?;
    let said = repo.change(|book| {
        let count = book.list_mut("always").len();
        if let Some(number) = args.drop {
            if number < 1 || number as usize > count {
                return stop("Which one? See the numbers: agent task always");
            }
            book.list_mut("always").remove(number as usize - 1);
        }
        not_to_match(book, &words)?;
        let kept = book.list_mut("always");
        if !words.is_empty() && !kept.iter().any(|each| each.as_str() == Some(&words)) {
            kept.push(words.as_str().into());
        }
        Ok(kept.iter().enumerate().map(|(at, each)| format!("{}. {}", at + 1, each.as_str().unwrap_or(""))).collect::<Vec<_>>().join("\n"))
    })?;
    repo.caller.say(if said.is_empty() { "Nothing yet." } else { &said });
    Ok(())
}

fn standing(repo: &Repo, args: &Args) -> Result<String> {
    let Some(words) = args.words.first() else { return Ok(String::new()) };
    if repo.worker_slot().is_some() {
        return stop("Only the manager writes down what the user wants.");
    }
    let words = words_from(repo.caller, words)?;
    if words.chars().count() > MOST_STANDING {
        return stop(format!("Every manager reads this each time, so at most {MOST_STANDING} characters. Details belong in tasks."));
    }
    if !repo.known.get() {
        init(repo, &Args::default())?;
    }
    Ok(words)
}

pub fn told(repo: &Repo, args: &Args) -> Result<()> {
    repo.change(|book| {
        for key in &args.ids {
            let task = find_mut(book, key)?;
            if task.str("state") != "accepted" {
                return stop(format!("Task {key} is {}, not accepted. Do not tell the user it is done.", task.str("state")));
            }
            task["told"] = true.into();
        }
        let mut seen = args.ids.is_empty();
        for key in &args.ids {
            seen = seen || flow(find(book, key)?).result != "words";
        }
        if seen {
            book["reported"] = now().into();
        }
        Ok(())
    })?;
    repo.caller.say("Noted. Now run: agent task");
    Ok(())
}

pub fn show(repo: &Repo, args: &Args) -> Result<()> {
    let caller = repo.caller;
    let book = repo.glance()?;
    if args.id.is_empty() {
        let mut said = String::new();
        for task in tasks(&book).iter().filter(|task| !finished(task)) {
            let failed = failures(task).len();
            let failed = if failed == 0 { " ".into() } else { failed.to_string() };
            said += &format!(
                "{:>4} {:8} {failed} {}{}\n",
                task.text("id"),
                task.str("state"),
                short(task.strs("words").first().copied().unwrap_or(""), 100),
                waiting_for(&book, task)?
            );
        }
        let done: Vec<String> = tasks(&book).iter().filter(|task| task.str("state") == "accepted").map(|task| task.text("id")).collect();
        let done = last(&done, 40).join(", ");
        said += &format!("Accepted: {}\nPictures and results: {}", if done.is_empty() { "none" } else { &done }, repo.home.join("results.html").display());
        caller.say(said);
        return Ok(());
    }
    let task = find(&book, &args.id)?;
    let waits = if finished(task) { String::new() } else { waiting_for(&book, task)? };
    let starts = if waits.is_empty() { String::new() } else { format!("\n  Starts{waits}") };
    caller.say(format!("{}\n{}{starts}", task.str("state").to_uppercase(), evidence(task)));
    for why in failures(task) {
        caller.say(format!("  Failed: {why}"));
    }
    let id = task.text("id");
    let (own, tried) = (format!("agent-work/{id}"), format!("agent-work/{id}-"));
    let old = git(caller, &["branch", "--list", "--format=%(refname:short)"], &repo.home)?;
    let mine: Vec<&str> = old.split('\n').filter(|name| *name == own || name.starts_with(&tried)).collect();
    if !mine.is_empty() {
        caller.say(format!("  Unfinished work: {}", mine.join(" ")));
    }
    if task.is("checked") {
        caller.say(format!("  The judge looked at: {}", task.text("checked")));
    }
    Ok(())
}

// ---------------------------------------------------------------- repairing the way of working itself

/// A new project: how it is built is settled before any code, when a change still costs nothing.
fn research() -> String {
    format!(
        "Research before any code: how this project is built so that it stays clean and quick when it is large. Go as deep as it needs: a small script gets a few lines and no trial.
- What it will be when large, going by what the user wants, and how good projects of that kind and size are divided. Look that up, not from memory.
- Its parts, what each may use of the others, and where new things go, so that a change touches one part and many workers do not meet in the same files.
- How a small change is built and tested in seconds, also at a hundred times the size: only the changed part, one cache for all copies, a quick build for tests, the optimized one for a release only.
- Tried, not believed: the two or three best ways as small skeletons in your scratch folder, filled with made-up code to that size, one changed file timed to its test in each. The numbers decide.
The result is a short {PAGE} with the parts, the rules between them, the chosen way with its numbers, and a line \"Small change: N seconds\". The first code task builds that skeleton with its check, so say so in `done`. Ask the user only what nobody else can decide."
    )
}

/// The seconds that the project's own page allows a small change, or 0.
fn small_change(repo: &Repo) -> Result<f64> {
    let said = git_fine(repo.caller, &["show", &format!("{}:{PAGE}", repo.main)], &repo.home)?.stdout;
    let pattern = regex::Regex::new(r"(?im)^\W*small change\D{0,40}?(\d+) *(s|min)").expect("a fixed pattern");
    Ok(pattern.captures(&String::from_utf8_lossy(&said)).map_or(0.0, |found| {
        found[1].parse::<f64>().unwrap_or(0.0) * if found[2].eq_ignore_ascii_case("min") { 60.0 } else { 1.0 }
    }))
}

/// The seconds from which a check is late. It may cover many files of several tasks, so the page's time for one small change counts twice, never under a minute.
fn too_slow(repo: &Repo) -> Result<f64> {
    let said = small_change(repo)?;
    Ok(if said > 0.0 { (2.0 * said).max(60.0) } else { SLOW_CHECK })
}

/// The usual seconds of a check that passes, or of a proof, the longer of the two. 0 while fewer than three of each are known.
fn slowness(book: &Value, kinds: &[&str]) -> f64 {
    let since = now() - DAY;
    let usual = |kind: &&str| {
        let passed: Vec<f64> = book
            .list("events")
            .iter()
            .filter(|each| each.num("at") > since && each.str("kind") == *kind && !each.is("code"))
            .map(|each| each.num("seconds"))
            .collect();
        let mut passed = last(&passed, 5).to_vec();
        passed.sort_by(f64::total_cmp);
        if passed.len() >= 3 { passed[passed.len() / 2] } else { 0.0 }
    };
    kinds.iter().map(usual).fold(0.0, f64::max)
}

/// Whether a project's file is no code. A project with any other file has code, also when in doubt.
fn no_code(files: &str) -> bool {
    let pattern = regex::Regex::new(r"(^|/)\.|\.(md|rst)$|(^|/)(README|LICEN[CS]E|COPYING|NOTICE)(\.txt)?$").expect("a fixed pattern");
    files.lines().all(|name| pattern.is_match(name))
}

/// What is wrong with the way of working, from the record alone: (name, what to do about it).
fn faults(repo: &Repo, book: &Value) -> Result<Vec<(&'static str, String)>> {
    let since = now() - DAY;
    let recent: Vec<&Value> = book.list("events").iter().filter(|each| each.num("at") > since).collect();
    let of = |kind: &str| recent.iter().copied().filter(|each| each.str("kind") == kind).collect::<Vec<_>>();
    let checks = of("check");
    let all_judged = of("judged");
    let judged = last(&all_judged, 10);
    let check = slowness(book, &["check"]);
    let late = check > too_slow(repo)?;
    let usual = if late { check } else { slowness(book, &["proof"]) };
    let mut found = Vec::new();
    // Its first code brings the check.
    if no_code(&git(repo.caller, &["ls-tree", "-r", "--name-only", &repo.main], &repo.home)?) {
        if !git_fine(repo.caller, &["cat-file", "-e", &format!("{}:{PAGE}", repo.main)], &repo.home)?.status.success() {
            found.push(("new project", research()));
        }
    } else if repo.config().check.is_empty() {
        found.push(("no check", format!("This project has no check, so nothing is tested. Find how it is tested, and put that command in {CONFIG}.")));
    }
    if let Some(first) = of("main fails").last() {
        found.push(("main fails", format!("{} fails its own check, so every worker meets problems they did not cause. First: {}", repo.main, first.text("text"))));
    }
    if late || usual > SLOW_CHECK || checks.iter().filter(|each| each.int("code") == TIMED_OUT as i64).count() >= 2 {
        let what = if usual == check { "The check" } else { "A proof" };
        let long = if usual == 0.0 {
            "The check runs out of time".into()
        } else if usual < 120.0 {
            format!("{what} takes {usual:.0} seconds")
        } else {
            format!("{what} takes {:.0} minutes", usual / 60.0)
        };
        found.push(("slow check", format!("{long}, which slows every task. Find the slow part, and build and test only what {{files}} can affect.")));
    }
    if of("flaky").len() >= 2 {
        found.push(("flaky check", "The check failed and then passed on the same code. Find the test that does this and make it reliable.".into()));
    }
    let conflicts = of("conflict").len();
    if conflicts >= 4 {
        found.push(("conflicts", format!("Workers keep changing the same lines ({conflicts} conflicts in a day). Split the shared file.")));
    }
    let silent = of("silent").len();
    if silent >= 3 {
        found.push(("silent workers", format!("{silent} workers disappeared in a day. Find out why: allowance used up, crashes, or tasks that are too large.")));
    }
    if judged.len() >= 6 && judged.iter().filter(|each| !each.is("yes")).count() * 2 > judged.len() {
        found.push(("often rejected", "More than half of the finished work is rejected. Read the issues, and add the rule or proof that would have caught them earlier.".into()));
    }
    Ok(found)
}

/// Turn the worst fault into a task. One at a time, so improving never crowds out the work itself.
/// A main that fails its own check does not wait its turn, as all work meets that until it is repaired.
fn improve(repo: &Repo, book: &mut Value) -> Result<()> {
    let flows: Vec<&Value> = tasks(book).iter().filter(|task| task.get("fault").is_some_and(|fault| !fault.is_null() && fault != "daily")).collect();
    let unfinished: Vec<&str> = flows.iter().filter(|task| !finished(task)).map(|task| task.str("fault")).collect();
    let mut worst = None;
    for (name, text) in faults(repo, book)? {
        if unfinished.contains(&name) || !unfinished.is_empty() && name != "main fails" {
            continue;
        }
        let last = flows.iter().rev().find(|task| task.str("fault") == name);
        if last.is_some_and(|task| task.str("state") == "dropped" || name == "new project") || name == "no check" && repo.unsaved.get() {
            continue;
        }
        let slow = if name == "slow check" { slowness(book, &["check", "proof"]) } else { 0.0 };
        if let Some(last) = last {
            // It was said once. Again only when it got much slower.
            if name == "slow check" && slow < 1.5 * last.num("usual").max(too_slow(repo)?) {
                continue;
            }
            let again = book.list("events").iter().any(|each| each.str("kind") == name && each.num("at") > last.num("closed"));
            if now() - last.num("closed") < DAY && !again {
                continue;
            }
        }
        worst = Some((name, text, slow));
        break;
    }
    match worst {
        Some(("new project", text, _)) => {
            new_task(book, &text, "", true, json!({"fault": "new project", "kind": "answer"}));
        }
        Some((name, text, slow)) => fault_task(book, name, &text)["usual"] = if slow == 0.0 { 0.into() } else { slow.into() },
        None => {}
    }
    Ok(())
}

// ---------------------------------------------------------------- the manager's screen

pub fn manage(repo: &Repo, args: &Args) -> Result<()> {
    let caller = repo.caller;
    protect(repo)?;
    let known = usage::left(caller);
    let mut said = Vec::new();
    let mut lead = String::new();
    let screen = repo.change(|book| {
        let who = me(caller, book);
        let slot = repo.worker_slot();
        let own = tasks(book)
            .iter()
            .find(|task| {
                task.str("state") == "running"
                    && match slot {
                        Some(slot) => task.get("slot").is_some_and(|it| same(it, slot)),
                        None => !who.is_empty() && task.list("tries").last().is_some_and(|last| last.str("who") == who),
                    }
            })
            .map(|task| (task.id(), task.list("tries").last().map_or(String::new(), |last| last.str("who").to_string())));
        if let Some((id, by)) = &own {
            if !who.is_empty() && !by.is_empty() && *by != who {
                said.push(format!("Another worker has task {id} now. Stop here, and change nothing more in this folder."));
                return Ok(None);
            }
            let task = find_mut(book, id)?;
            task["read"] = task.list("words").len().into();
        }
        if own.is_some() || slot.is_some() {
            match &own {
                Some((id, _)) => said.push(brief(repo, book, find(book, id)?)?),
                None => said.push("Your task is finished or was given back. Stop.".into()),
            }
            if own.is_some() && slot.is_none() {
                said.push("\nYou did not start this task, but a helper of yours did? Then all of you share one ID. Say so once: agent task init --shared".into());
            }
            return Ok(None);
        }
        lead = who.split(':').next().unwrap_or("").to_string();
        book["manager"] = who.into();
        // The hooks know it by these.
        book["sessions"] = json!(["CLAUDE_CODE_SESSION_ID", "CODEX_THREAD_ID"].iter().map(|name| caller.var(name)).filter(|key| !key.is_empty()).collect::<Vec<_>>());
        if repo.known.get() {
            improve(repo, book)?;
        }
        let held: Vec<i64> = tasks(book).iter().filter(|task| task.str("state") == "held").map(|task| task.id()).collect();
        for id in held {
            let waits: Vec<String> = find(book, id)?.strs("waits").iter().map(|name| name.to_string()).collect();
            let (unsaved, busy) = in_the_way(repo, &waits)?;
            if unsaved.is_empty() && busy.is_empty() {
                let task = find_mut(book, id)?;
                let queue = repo.config().queue && !task.is("files"); // Then it needs no worker any more.
                task["state"] = if queue { "queued" } else { "open" }.into();
                task["sent"] = 0.into();
                task["queued"] = now().into();
                first_in_line(book, id);
            }
        }
        let put: Vec<String> = tasks(book)
            .iter()
            .filter(|task| task.str("state") == "asking" && task.is("only") && now() - task.num("put") < DAY)
            .map(|task| format!("  {}: {}", task.text("id"), short(&task.text("question"), 200)))
            .collect();
        let mut steps = next_steps(repo, book, &known)?;
        steps.extend(stay_awake(repo, book));
        let mut running = Vec::new();
        for task in tasks(book).iter().filter(|task| task.str("state") == "running") {
            let how = if repo.finishing(task) { "in its last check".into() } else { format!("active {} ago", ago(last_sign(repo, task)?)) };
            running.push(format!("{} ({how})", task.text("id")));
        }
        let states: Vec<String> = tasks(book).iter().filter(|task| !task.is("told")).map(|task| task.str("state").to_string()).collect();
        Ok(Some(Screen {
            steps,
            running,
            states,
            put,
            any: !tasks(book).is_empty(),
            goal: if book.is("goal") { book.text("goal") } else { String::new() },
            always: book.strs("always").iter().map(|each| format!("  - {each}")).collect(),
            paused: book.text("paused"),
        }))
    })?;
    for line in said {
        caller.say(line);
    }
    let Some(Screen { mut steps, running, states, put, any, goal, always, paused }) = screen else { return Ok(()) };
    caller.say(concat!(
        "Told to start or judge a task? Run only that. Otherwise YOU ARE THE MANAGER: turn the user's words into what agents can work with, and doubt every result. ",
        "Read all you need for that, but never edit, build or test.\n\n",
        "Did the user write? First save it in their words, then run `agent task` again:\n",
        "  new:  agent task add \"...\" \"...\" --as KIND     (one per result. KIND: agent task as)\n",
        "  about a task, an answer, \"still wrong\":  agent task tell ID \"...\"\n",
        "  no longer wanted:  agent task drop ID \"...\"\n",
        "  stop everything:  agent task pause \"...\"\n",
        "  the end goal, or /goal:  agent task goal \"...\"   how they always want it:  agent task always \"...\"\n",
        "  a picture only for the feel:  agent task feel PICTURE\n",
        "  \"you are the manager\":  save nothing, just begin\n",
        "  \"open the editor\":  agent task open \"THEIR WORDS\" -- COMMAND\n",
        "  Words with $, quotes or backticks: agent task tell ID - <<'EOF'   or: agent task add - --as KIND <<'EOF'"
    ));
    start_daily(repo)?;
    let cut_off = start_builder(repo)?;
    if !cut_off.is_empty() {
        steps.push(format!("The builder stopped in the middle, and was started again. It said:\n{cut_off}"));
    }
    let has = |state: &str| states.iter().any(|each| each == state);
    if running.is_empty() && steps.is_empty() && (has("queued") || has("building")) {
        steps.push("Nobody works now, but the builder does. Run this in the background, as it ends when there is something for you: agent task wait".into());
    }
    // No work stops because of it.
    if caller.var_os("AGENT_ID").is_none_or(|id| id.is_empty()) {
        match problems::step(repo, &lead) {
            Ok(step) => steps.extend(step),
            // Also the note of it may fail, as on a full disk.
            Err(why) => {
                let _ = problems::crashed(caller, "agent task", &["problems.rs".into(), format!("{:?}", why.kind())]);
            }
        }
    }
    let counts: Vec<String> = ["running", "queued", "building", "judging", "open", "asking", "held", "accepted"]
        .iter()
        .filter(|state| has(state))
        .map(|state| format!("{} {state}", states.iter().filter(|each| each == state).count()))
        .collect();
    if states.iter().all(|state| state == "accepted" || state == "dropped") {
        caller.say(format!("\nHow each kind of work is done differs, so you choose the KIND:\n{}", menu()));
    }
    let counts = counts.join(", ");
    caller.say(format!("\nNow: {}", if !counts.is_empty() { &counts } else if any { "nothing open" } else { "no tasks yet" }));
    if !goal.is_empty() {
        caller.say(format!("GOAL: {goal}"));
    }
    if !always.is_empty() {
        caller.say(format!("ALWAYS, for you and everyone you start:\n{}", always.join("\n")));
    }
    if repo.unsaved.get() {
        caller.say(format!("{CONFIG} has edits that are not on {}, so they do not count yet. Ask the user to commit them.", repo.main));
    }
    if !paused.is_empty() {
        caller.say(if paused.contains("init --main") {
            "PAUSED until step 1 is done. Start no workers.".into()
        } else {
            format!("PAUSED: {paused}\nStart no workers. Finish the steps below, then stop. They want to go on? agent task resume")
        });
    }
    if !put.is_empty() {
        caller.say(format!("The user was asked this already, so do not repeat it. All else goes on without the answer. When it comes: agent task tell ID \"ANSWER\"\n{}", put.join("\n")));
    }
    if !running.is_empty() {
        if overloaded(running.len()) {
            caller.say("The computer's memory is full, so no new workers now. Those that run finish sooner.");
        }
        caller.say(format!(
            "Running: {}\n  One stopped without `done`, `stuck` or `ask`? Tell it to run one. Is it gone? agent task stuck ID \"WHY\" --ended",
            running.join(", ")
        ));
    }
    for (number, step) in steps.iter().enumerate() {
        caller.say(format!("\n{}. {step}", number + 1));
    }
    let so = if steps.is_empty() { "Nothing for you to do. So" } else { "Do all steps now, then" };
    caller.say(format!(
        "\n{so} end your turn. Never poll or wait. Write no text between tool calls. Nothing to tell the user, and they wrote nothing? Then reply only `Working`. Run `agent task` again when a worker, the judge or the user writes."
    ));
    Ok(())
}

/// What the manager's screen shows of the list.
struct Screen {
    steps: Vec<String>,
    running: Vec<String>,
    /// Of all the user was not told about.
    states: Vec<String>,
    put: Vec<String>,
    any: bool,
    goal: String,
    always: Vec<String>,
    paused: String,
}

fn first_words(task: &Value, limit: usize) -> String {
    short(task.strs("words").first().copied().unwrap_or(""), limit)
}

/// What the manager does now. `known` is what each provider has left.
fn next_steps(repo: &Repo, book: &mut Value, known: &Value) -> Result<Vec<String>> {
    let folder = quote(&repo.checkout().unwrap_or_else(|| repo.here.clone()).to_string_lossy());
    let mut steps = Vec::new();
    let paused = book.text("paused");
    if paused.contains("init --main") {
        steps.push(paused.clone());
    }
    let news = summary(repo, book)?;
    let (unknown, bare, stuck, starting, more) = what_can_begin(repo, book)?;
    {
        let all = tasks(book);
        let by = |state: &str| all.iter().filter(|task| task.str("state") == state).collect::<Vec<_>>();
        let ids = |some: &[&Value]| some.iter().map(|task| task.text("id")).collect::<Vec<_>>().join(", ");
        let tries = |task: &Value| task.list("tries").len() as i64;
        let looked = |task: &Value| task.get("looked").is_some_and(|looked| same(looked, tries(task)));
        let judging = by("judging");
        if !judging.is_empty() && judging.iter().all(|task| looked(task)) {
            steps.push(format!("The judge is looking at {}. Only if that judge is gone, start a new one:\n     Do what this prints: cd {folder} && agent task judge", ids(&judging)));
        } else if !judging.is_empty() {
            let makers: HashSet<&str> = judging.iter().map(|task| usage::provider(task.list("tries").last().map_or("", |last| last.str("model")))).collect();
            let other = usage::best(repo.caller, known, &makers.into_iter().collect::<Vec<_>>());
            let many = judging.len() > 5; // A judge gets five at a time.
            let second: Vec<&Value> = judging.iter().copied().filter(|task| task.list("agreed").first().is_some_and(|first| same(first, tries(task)))).collect();
            if !second.is_empty() {
                steps.push(format!("One judge said yes to {}, but a picture needs two. The second is a NEW agent that has not judged it. Do not say that the first one agreed.", ids(&second)));
            }
            steps.push(format!(
                "{} waiting for the judge. Send this to {} a new one (a middle model such as Sonnet or Terra, medium effort, {}, new after 20 tasks):\n     Do what this prints: cd {folder} && agent task judge",
                judging.len(),
                if many { "two judges, the one you have and" } else { "the judge you have, or to" },
                if other.is_empty() { "another provider than the workers".into() } else { format!("on {other}") }
            ));
        }
        let fresh: Vec<&Value> = by("accepted").into_iter().filter(|task| !task.is("told")).collect();
        let found: Vec<String> = fresh.iter().filter(|task| flow(task).result == "words").take(5).map(|task| told_line(task, &short(&task.text("message"), 2000), &[])).collect();
        if !found.is_empty() {
            steps.push(format!(
                "Accepted by the judge, results in words. They say what to make next? Add those not on the list yet, each with its kind. Did the user ask this themselves? Then give them the answer in a line or two. After that: agent task told ID...\n{}",
                found.join("\n")
            ));
        }
        if let Some((lines, ready)) = news {
            steps.push(format!(
                "The user wants to see every 20 minutes how it goes. Your reply at the end of this turn is that summary, made from this. At most 10 short lines in plain words, for someone who does not program: what each thing is now, and what is still wrong with it. Open each picture first, and say so when it does not look good yet. Show the pictures as they stand here. No task numbers, and nothing about how. Then: agent task told {}\n{}",
                ready.iter().map(i64::to_string).collect::<Vec<_>>().join(" "),
                lines.join("\n")
            ));
        }
        let mut refused = Vec::new();
        for each in book.list("events").iter().filter(|each| each.str("kind") == "judge refused") {
            refused.push((find(book, each.text("task"))?, each.num("at")));
        }
        if !book.is("shared")
            && refused.iter().any(|(task, at)| task.str("state") == "judging" && !looked(task) && *at > task.list("tries").last().map_or(0.0, |last| last.num("at")))
        {
            steps.push("A judge was refused, as it had the same ID as the worker. Was it a separate agent that did none of the work? Then all of you share one ID. Say so once, and send it again: agent task init --shared\n     Otherwise let another agent judge.".into());
        }
        let asking = by("asking");
        let yours: Vec<String> = asking.iter().filter(|task| !task.is("only")).map(|task| format!("     {}: {}", task.text("id"), task.text("question"))).collect();
        if !yours.is_empty() {
            let only = ONLY.iter().map(|(name, why)| format!("{name} ({why})")).collect::<Vec<_>>().join(", ");
            steps.push(format!(
                "These questions are for YOU, not for the user. Look at what they rest on, then decide each: agent task tell ID \"DECISION\"\n     Choose what gives the user their whole wish: known faults are repaired before it counts as done, no part is put off, nothing gets simpler.\n     Only these go to the user: {only}. Then: agent task ask ID \"QUESTION\" --only NAME\n{}",
                yours.join("\n")
            ));
        }
        let held = by("held");
        if !held.is_empty() {
            steps.push(format!(
                "Tell the user once: finished work waits until this is committed or cleared up. Ask them to write to you then. Then only run `agent task`, without `tell`.\n{}",
                held.iter().map(|task| format!("     {}: {}", task.text("id"), task.text("reason"))).collect::<Vec<_>>().join("\n")
            ));
        }
        if !unknown.is_empty() {
            let mut lines = Vec::new();
            for &id in unknown.iter().take(20) {
                lines.push(format!("     {id}: {}", first_words(find(book, id)?, 110)));
            }
            let over = if unknown.len() > 20 { format!("\n     and {} more after that", unknown.len() - 20) } else { String::new() };
            steps.push(format!("Choose how each of these is worked on. They start only then: agent task as KIND ID [ID...]\n{}{over}\n   The kinds:\n{}", lines.join("\n"), menu()));
        }
        if !bare.is_empty() {
            let mut lines = Vec::new();
            for &id in bare.iter().take(10) {
                lines.push(format!("     {id}: {}", first_words(find(book, id)?, 300)));
            }
            let over = if bare.len() > 10 { format!("\n     and {} more after that", bare.len() - 10) } else { String::new() };
            steps.push(format!("Go deeper into these. They start only then. {}\n     agent task brief ID - <<'EOF'\n{}{over}", deeper(), lines.join("\n")));
        }
        for &id in &stuck {
            let task = find(book, id)?;
            steps.push(format!(
                "Task {id} failed {} times, so another try will not help: {}\n     Read why: agent task show {id}\n     Then add what is missing as smaller tasks: agent task add \"PART\" --as KIND --before {id}\n     Or change what is wanted, within the user's words: agent task brief {id}",
                failures(task).len(),
                first_words(task, 110)
            ));
        }
    }
    if !starting.is_empty() {
        let right = usage::best(repo.caller, known, &[]);
        let mut lines = Vec::new();
        for &id in &starting {
            lines.push(start_line(find_mut(book, id)?, &folder));
        }
        let on = if right.is_empty() { String::new() } else { format!("On {right}, others are refused. Left of the week: {}. ", usage::told(known)) };
        let waiting = if more > 0 { format!("\n     {more} more wait for a free place.") } else { String::new() };
        let lead = if repo.config().workers > 6 {
            "\n     Start them yourself. A large system without small tasks? Then let a lead split it: an agent that adds the tasks and ends. None stays to pass messages on, as that can cost more than the work, and two agents never start workers from the same list."
        } else {
            ""
        };
        steps.push(format!(
            "Start a new worker for each task. Its whole message: `Do what this prints: ...` Workers and judges only run commands: pass on results, never their words.\n     {on}Choose model and effort by how hard this one task is, never by its kind. Deleting, moving, running, a simple edit: the cheapest, low effort. Normal code: one step up. It failed? First remove the cause. Opus and Astra are refused until a middle model failed for real.\n{}{waiting}{lead}\n     (No agents? Run it yourself, and let another judge.)",
            lines.join("\n")
        ));
    }
    let all = tasks(book);
    if !book.is("paused") && book.is("goal") && all.iter().all(|task| task.str("state") == "dropped" || task.str("state") == "accepted" && task.is("told")) {
        steps.push("The list is empty, but the goal may not be reached. See what is missing: agent task add \"Compare the project with the goal, and give the next tasks: ...\" --as plan --new\n     The last such plan found nothing missing? Tell the user, then: agent task goal --reached".into());
    } else if all.is_empty() {
        steps.push("Nothing is asked for yet. The user said nothing either? Ask them once what they want to have in the end.".into());
    }
    let mut theirs = Vec::new();
    let mut lines = Vec::new();
    for task in all.iter().filter(|task| task.str("state") == "asking" && task.is("only") && now() - task.num("put") >= DAY) {
        theirs.push(task.id());
        let about = if task.is("about") { format!("\n{}", either(task)) } else { String::new() };
        lines.push(format!("     {}: {}{about}", task.text("id"), task.text("question")));
    }
    if !theirs.is_empty() {
        steps.push(format!(
            "Only the user can decide these. Put them into one message, last of all, and go on with everything else: nothing waits for it but the task itself. The answer comes later: agent task tell ID \"ANSWER\"\n{}",
            lines.join("\n")
        ));
        for id in theirs {
            find_mut(book, id)?["put"] = now().into();
        }
    }
    Ok(steps)
}

fn told_line(task: &Value, now_so: &str, pictures: &[String]) -> String {
    let words = task.strs("words");
    let mut line = format!("     {}: {}", task.text("id"), first_words(task, 110));
    if words.len() > 1 {
        line += &format!("\n        and later: {}", short(words[words.len() - 1], 110));
    }
    if !now_so.is_empty() {
        line += &format!("\n        now: {now_so}");
    }
    for each in pictures {
        line += &format!(" ![]({each})");
    }
    line
}

/// The pictures of this task that were made for showing how it is now, newer than this.
fn drawn(repo: &Repo, names: &[String], task: &Value, since: f64) -> Vec<String> {
    let start = format!("{}-now-", task.text("id"));
    let folder = repo.home.join("pictures");
    names
        .iter()
        .filter(|name| name.starts_with(&start))
        .map(|name| folder.join(name))
        .filter(|file| fs::metadata(file).and_then(|it| it.modified()).is_ok_and(|at| at.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64() > since))
        .map(|file| file.to_string_lossy().into_owned())
        .collect()
}

/// What changed since the user last heard of it, also work on its way: (lines, accepted tasks). Nothing when it is too early or nothing changed.
fn summary(repo: &Repo, book: &Value) -> Result<Option<(Vec<String>, Vec<i64>)>> {
    let all = tasks(book);
    let reported = if book.is("reported") { book.num("reported") } else { all.iter().map(|task| task.num("added")).min_by(f64::total_cmp).unwrap_or(0.0) };
    let since = reported.max(now() - DAY);
    let ready: Vec<&Value> = all.iter().filter(|task| task.str("state") == "accepted" && !task.is("told") && flow(task).result != "words").collect();
    let works = all.iter().any(|task| matches!(task.str("state"), "running" | "queued" | "building" | "judging"));
    if works && now() - since < TELL_EVERY {
        return Ok(None);
    }
    let made: Vec<&Value> = all.iter().filter(|task| matches!(task.str("state"), "queued" | "building" | "judging") && task.num("queued") > since).collect();
    let back: HashSet<String> = book.list("events").iter().filter(|each| each.str("kind") == "judged" && !each.is("yes") && each.num("at") > since).map(|each| each.text("task")).collect();
    let mut names: Vec<String> = fs::read_dir(repo.home.join("pictures")).map_or(Vec::new(), |found| found.flatten().map(|each| each.file_name().to_string_lossy().into_owned()).collect());
    names.sort();
    let mut lines = Vec::new();
    let mut shown = 0;
    let proven = |task: &Value| task.get("after").map_or(Vec::new(), |after| after.strs("pictures").iter().map(|each| each.to_string()).collect());
    let mut add = |title: &str, some: &[&Value], says: &dyn Fn(&Value) -> String, pictures: &dyn Fn(&Value) -> Vec<String>| {
        if !some.is_empty() {
            lines.push(format!("   {title}:"));
        }
        for task in some.iter().take(10) {
            let mut mine = pictures(task);
            mine.truncate(if shown < 8 { 2 } else { 0 });
            shown += mine.len();
            lines.push(told_line(task, &says(task), &mine));
        }
    };
    let message = |task: &Value| short(&task.text("message"), 200);
    add("Ready, the judge accepted it", &ready, &message, &proven);
    add("Made, and still being checked", &made, &|task| short(&if task.is("finished") { task.text("finished") } else { task.text("message") }, 200), &proven);
    let sent_back: Vec<&Value> = all.iter().filter(|task| back.contains(&task.text("id")) && task.is("issues") && matches!(task.str("state"), "open" | "running")).collect();
    let issues = |task: &Value| {
        let last = task.list("issues").last().and_then(Value::as_array);
        short(&last.map_or(String::new(), |some| some.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("; ")), 300)
    };
    add("Sent back by the judge", &sent_back, &issues, &proven);
    let working: Vec<&Value> = all.iter().filter(|task| task.str("state") == "running" && !back.contains(&task.text("id")) && !drawn(repo, &names, task, since).is_empty()).collect();
    add("Being worked on", &working, &|_| "not finished".into(), &|task| drawn(repo, &names, task, since));
    Ok((!lines.is_empty()).then(|| (lines, ready.iter().take(10).map(|task| task.id()).collect())))
}

/// Open tasks without a kind, without a brief, failed too often, those to start now, and how many wait for a free place.
#[allow(clippy::type_complexity)]
fn what_can_begin(repo: &Repo, book: &Value) -> Result<(Vec<i64>, Vec<i64>, Vec<i64>, Vec<i64>, usize)> {
    let (mut unknown, mut bare, mut stuck, mut ready) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for task in tasks(book).iter().filter(|task| task.str("state") == "open") {
        if !waits_for(book, task)?.is_empty() {
            continue;
        }
        if kind(task).is_empty() {
            unknown.push(task.id());
        } else if thin(task) {
            bare.push(task.id());
        } else if locked(book, task)? {
            stuck.push(task.id());
        } else {
            ready.push(task);
        }
    }
    let running: Vec<&Value> = tasks(book).iter().filter(|task| task.str("state") == "running").collect();
    let mut starting = Vec::new();
    if !book.is("paused") {
        for task in &running {
            if now() - last_sign(repo, task)? > SILENT {
                starting.push(task.id());
            }
        }
    }
    // A repair of the way of working is first until a worker has it: all other work meets its fault until then.
    // Of the others, those just asked for keep their place. One that nobody started after that waits behind the rest, or it would block them.
    // One that only is to come after others goes behind the rest, and takes a place that none of them wants.
    let mut order = Vec::new();
    for task in ready {
        let mut key = (false, false, false, false, 0.0);
        if !repairing(book, task) {
            let mut later = false;
            for other in task.list("order") {
                if !finished(find(book, other.as_i64().unwrap_or_default())?) {
                    later = true;
                    break;
                }
            }
            let old = now() - task.num("sent") >= JUST_ASKED;
            key = (true, old, old && task.is("sent"), later, if old { task.num("sent") } else { 0.0 });
        }
        order.push((key, task.id()));
    }
    order.sort_by(|(a, _), (b, _)| (a.0, a.1, a.2, a.3).cmp(&(b.0, b.1, b.2, b.3)).then(a.4.total_cmp(&b.4)));
    let first = |id: i64| find(book, id).is_ok_and(|task| repairing(book, task));
    let mut free = 0;
    if !book.is("paused") && !overloaded(running.len()) {
        free = (repo.config().workers - running.iter().filter(|task| !repo.finishing(task)).count() as i64).max(0) as usize;
    }
    if running.len() >= 3 {
        free = free.min(8); // What they need shows only after a while. So some at a time, until the memory is full.
    }
    let more = order.len().saturating_sub(free);
    starting.extend(order.into_iter().take(free).map(|(_, id)| id));
    starting.sort_by_key(|&id| !first(id));
    Ok((unknown, bare, stuck, starting, more))
}

/// The user may be away for hours, and an app tells an agent only of its own workers. So the app writes to the manager now and then.
fn stay_awake(repo: &Repo, book: &Value) -> Option<String> {
    let who = me(repo.caller, book);
    let mine = who.split(':').next().unwrap_or(""); // The app wakes a thread.
    let empty = json!({});
    let has = if book.is("awake") { &book["awake"] } else { &empty };
    let idle = tasks(book).iter().all(finished) && !book.is("goal");
    if idle && has.is("id") {
        return Some(format!("All is done, so stop what wakes you: call the tool `delete_scheduled_task` with {}, then: agent task awake off", has.text("id")));
    }
    if idle || mine.is_empty() || book.is("paused") || has.get("who").and_then(Value::as_str) == Some(mine) {
        return None;
    }
    let before = if has.is("id") { format!("\n     and `delete_scheduled_task` with {}, which woke the manager before you", has.text("id")) } else { String::new() };
    Some(format!(
        "The user may be away for many hours, and the work goes on all that time. So let the app wake you. Once, call the tool `schedule_task` with {{\"title\": \"Go on\", \"prompt\": \"agent task\", \"bindToCurrentThread\": true, \"sendMode\": \"queue\", \"schedule\": {{\"type\": \"interval\", \"everyMs\": {}}}}}{before}\n     Then: agent task awake THE_ID_IT_GAVE   (no such tool? agent task awake none)",
        (WAKE * 1000.0) as i64
    ))
}

pub fn awake(repo: &Repo, args: &Args) -> Result<()> {
    repo.change(|book| {
        let who = me(repo.caller, book);
        let who = who.split(':').next().unwrap_or("");
        book["awake"] = if args.key == "off" { Value::Null } else { json!({"who": who, "id": if args.key == "none" { "" } else { &args.key }}) };
        Ok(())
    })?;
    repo.caller.say("Noted. Now run: agent task");
    Ok(())
}

/// Little memory left makes everything crawl. A busy processor does not: workers mostly think, and builds have a line of their own.
fn overloaded(running: usize) -> bool {
    if running < 3 {
        return false;
    }
    let memory = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let of = |name: &str| memory.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix(':')?.split_whitespace().next()?.parse::<f64>().ok());
    if let (Some(left), Some(all)) = (of("MemAvailable"), of("MemTotal")) {
        if left < 0.33 * all {
            return true;
        }
    }
    let mut load = [0f64; 1];
    let processors = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) };
    unsafe { libc::getloadavg(load.as_mut_ptr(), 1) };
    load[0] > (6 * processors) as f64
}

fn either(task: &Value) -> String {
    let (about, id) = (task.text("about"), task.text("id"));
    format!("     Repair it: agent task tell {about} \"THEIR WORDS\"\n     Drop it:   agent task drop {id} \"THEIR WORDS\"")
}

fn start_line(task: &mut Value, folder: &str) -> String {
    let tries = if task.is("finished") { 0 } else { failures(task).len() };
    let hard = tries >= 2;
    let knows = task.is("issues") && !hard && !task.is("sent_back");
    let again = now() - task.num("sent") < JUST_ASKED;
    if !again {
        task["sent"] = now().into();
    }
    let id = task.text("id");
    format!(
        "{}     Task {id} ({}){}{}{}: {}\n       Do what this prints: cd {folder} && agent task start {id}{}",
        if hard { format!("     Task {id} failed {tries} times. Work out why first: agent task show {id}\n") } else { String::new() },
        kind(task),
        if task.str("fault") == "new project" {
            ", first: code waits for it"
        } else if task.is("fault") {
            ", first: all work meets this fault until then"
        } else {
            ""
        },
        if knows { ". The worker that made it is still there? Send it to that one, as it knows the work" } else { "" },
        if again { ", asked for before, so skip it if already started" } else { "" },
        first_words(task, 80),
        if hard { " --why \"...\"" } else { "" }
    )
}
