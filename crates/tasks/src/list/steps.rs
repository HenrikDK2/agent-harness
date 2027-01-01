//! What the manager does next: the steps on the screen.

use serde_json::Value;
use std::collections::HashSet;
use std::fs;
use std::time::UNIX_EPOCH;

/// A worker that was asked for this recently may still be starting.
const JUST_ASKED: f64 = 10.0 * 60.0;

use super::copies::last_sign;
use super::repo::{ago, dearest, failures, find, find_mut, mends_main, now, quote, repairing, short, unlimited, waits_among, Fields, Repo, DAY, ONLY};
use super::usage;
use super::workflows::{deeper, flow, kind, menu, thin};
use super::{Caller, Result};
use super::start::{awaited, locked, returning_try};
use super::screen::{summary, first_words};
use super::read::{finished, holds, tasks, same};
use super::claim::SILENT;
use super::climb;
use super::printed;
use super::titles;
use super::slim;
use super::control::{left, not_begun};
use agent_base::provider::Provider;

/// What the manager does now. `known` is what each provider has left.
pub(crate) fn next_steps(repo: &Repo, book: &mut Value, known: &Value) -> Result<(Vec<String>, bool)> {
    let folder = quote(&repo.checkout().unwrap_or_else(|| repo.here.clone()).to_string_lossy());
    let mut steps = Vec::new();
    let paused = book.text("paused");
    if paused.contains("init --main") {
        steps.push(paused.clone());
    }
    steps.extend(crate::wrap::step(book));
    steps.extend(crate::copies::disk::said(repo));
    let news = summary(repo, book)?;
    let (unknown, bare, stuck, starting, left_over) = what_can_begin(repo, book)?;
    let more = left_over.len();
    steps.extend(came_in(book, news.is_some()));
    steps.extend(waits_behind(book, &left_over, &starting));
    let judged_before = printed::has(repo.caller, book, "judging");
    let mut judge_sent = false;
    let drawn_now: Vec<i64>;
    {
        let all = tasks(book);
        let by = |state: &str| all.iter().filter(|task| task.str("state") == state).collect::<Vec<_>>();
        let ids = |some: &[&Value]| some.iter().map(|task| task.text("id")).collect::<Vec<_>>().join(", ");
        let tries = |task: &Value| task.list("tries").len() as i64;
        let looked = |task: &Value| task.get("looked").is_some_and(|looked| same(looked, tries(task)));
        let outlines = crate::outline::Outlines::of(book);
        let judging: Vec<&Value> = by("judging").into_iter().filter(|task| !outlines.held(task)).collect();
        if !judging.is_empty() && judging.iter().all(|task| looked(task)) {
            steps.push(format!("The judge is looking at {}. Only if that judge is gone, start a new one:\n     Do what this prints: cd {folder} && agent task judge", ids(&judging)));
        } else if !judging.is_empty() {
            let makers: HashSet<&str> = judging.iter().map(|task| usage::provider(task.list("tries").last().map_or("", |last| last.str("model")))).collect();
            let makers: Vec<&str> = makers.into_iter().collect();
            let gone = usage::switched_off(repo.caller);
            let other = usage::best(repo.caller, known, &makers);
            // Not who made it, though the numbers name none: made by all that are left, a new agent will do.
            let other = if other.is_empty() && !gone.is_empty() { usage::instead(repo.caller, &makers) } else { other };
            let middle = usage::middles(repo.caller).into_iter().take(2).collect::<Vec<_>>().join(" or ");
            let many = judging.len() > 5; // A judge gets five at a time.
            let second: Vec<&Value> = judging.iter().copied().filter(|task| task.list("agreed").first().is_some_and(|first| same(first, tries(task)))).collect();
            if !second.is_empty() {
                steps.push(format!("One judge said yes to {}, but a picture needs two. The second is a NEW agent that has not judged it. Do not say that the first one agreed.", ids(&second)));
            }
            let named = if titles::listed(repo.caller) { format!("\n     title of a new one: \"{}\"", titles::judge_title(judging[0])) } else { String::new() };
            let who = if other.is_empty() && gone.is_empty() { "another provider than the workers".into() } else if other.is_empty() { format!("a NEW agent that did not work on it, on {}", usage::instead(repo.caller, &[])) } else if let Some(entry) = Provider::named(&other).filter(|_| titles::listed(repo.caller)).and_then(|app| slim::on(repo.caller, app)) { format!("on {other}: delegate_task on {entry}") } else { format!("on {other}") };
            let (count, two) = (judging.len(), if many { "two judges, the one you have and" } else { "the judge you have, or to" });
            let how = if judged_before {
                format!("{count} for the judge. {} a new one (middle model, {who}):", if many { "Two judges, yours and" } else { "Yours, or" })
            } else {
                format!("{count} waiting for the judge. Send this to {two} a new one (a middle model such as {middle}, medium effort, {who}, new after 20 tasks):")
            };
            judge_sent = true;
            steps.push(format!("{how}\n     Do what this prints: cd {folder} && agent task judge{named}"));
        }
        drawn_now = all.iter().filter(|task| task.is("first_look") && !task.is("first_shown")).map(Fields::id).collect();
        if !drawn_now.is_empty() {
            let mut lines = Vec::new();
            for &id in &drawn_now {
                let task = find(book, id)?;
                lines.push(format!("     First picture of the new screen, {}: ![]({})", first_words(task, 60), task.str("first_look")));
            }
            steps.push(format!("Paste to the user now, and go on:\n{}", lines.join("\n")));
        }
        let fresh: Vec<&Value> = by("accepted").into_iter().filter(|task| !task.is("told")).collect();
        // An answer has its own lines for the user. What does not fit here comes when these are told.
        let (mut answers, mut length) = (Vec::new(), 0);
        for task in fresh.iter().filter(|task| kind(task) == "answer") {
            let lines = crate::answer::shown(task, told_line(task, "", &[]));
            length += lines.chars().count();
            if !answers.is_empty() && length > 900 {
                break;
            }
            answers.push(lines);
        }
        if !answers.is_empty() {
            steps.push(format!(
                "Answers the judge accepted. Pass the user their lines as they stand. Numbered finds become tasks only so: agent task told ID --add all|1,2  None: agent task told ID\n{}",
                answers.join("\n")
            ));
        }
        let found: Vec<String> = fresh.iter().filter(|task| flow(task).result == "words" && kind(task) != "answer").take(5).map(|task| told_line(task, &short(&task.text("message"), 2000), &[])).collect();
        if !found.is_empty() {
            steps.push(format!(
                "Accepted by the judge, results in words. They say what to make next? Add those not on the list yet, each with its kind. Did the user ask this themselves? Then give them the answer in a line or two. After that: agent task told ID...\n{}",
                found.join("\n")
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
        let asking: Vec<_> = by("asking").into_iter().filter(|task| !crate::unify::ours(book, task)).collect();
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
                let why = crate::outline::refused(book, find(book, id)?).map_or(String::new(), |why| format!("\n       {}", why.replace('\n', "\n       ")));
                lines.push(format!("     {id}: {}{why}", first_words(find(book, id)?, 110)));
            }
            let over = if unknown.len() > 20 { format!("\n     and {} more after that", unknown.len() - 20) } else { String::new() };
            steps.push(format!("Choose how each of these is worked on. They start only then: agent task as KIND ID [ID...]\n{}{over}\n   The kinds:\n{}", lines.join("\n"), menu()));
        }
        if !bare.is_empty() {
            let (mut lines, mut of) = (Vec::new(), Vec::new());
            for &id in bare.iter().take(10) {
                of.push(kind(find(book, id)?));
                lines.push(format!("     {id}: {}", first_words(find(book, id)?, 300)));
            }
            let over = if bare.len() > 10 { format!("\n     and {} more after that", bare.len() - 10) } else { String::new() };
            steps.push(format!("Go deeper into these. They start only then. {}\n     agent task brief ID - <<'EOF'\n{}{over}", deeper(&of), lines.join("\n")));
        }
        if !stuck.is_empty() {
            // The ways are the same for all, so they are said once.
            let mut lines = Vec::new();
            for &id in stuck.iter().take(SHOWN_STUCK) {
                let task = find(book, id)?;
                let times = failures(task).len();
                let how = if times == 0 { "follows tools that fell short".to_string() } else { format!("failed {times} times") };
                let enough = crate::parts::enough_reason(book, task).map_or(String::new(), |why| format!(" (--enough: {why})"));
                let method = if task.is("another_method") { " (method used)" } else { "" };
                lines.push(format!("Task {id} {how}, so another try will not help: {}{enough}{method}", first_words(task, 70)));
            }
            if stuck.len() > SHOWN_STUCK {
                lines.push(format!("and {} more after that", stuck.len() - SHOWN_STUCK));
            }
            let id = if let [one] = stuck[..] { one.to_string() } else { "ID".into() };
            steps.push(format!(
                "{}\n     Read why: agent task show {id}. Then:\n     Put what works online, file the rest: agent task tell {id} \"WHY\" --enough\n     Cut it smaller: agent task add \"PART\" --as KIND --before {id}\n     Try another method once: agent task brief {id} (new brief with Method: what changes)\n     Ask the user ONE question: agent task ask {id} \"QUESTION\" --only wish\n     Only the user decides to drop it: agent task drop {id} \"WHY\"",
                lines.join("\n     ")
            ));
        }
    }
    if judge_sent {
        printed::had(repo.caller, book, "judging");
    }
    // Shown is told: the program wrote it down, so nobody types it in or says that they did.
    if let Some((lines, ready)) = news {
        let summary = lines.join("\n");
        for &id in &ready {
            find_mut(book, id)?["told"] = true.into();
        }
        book["reported"] = now().into();
        book["summary"] = summary.as_str().into();
        super::results::page(repo, book)?;
        steps.push(format!(
            "The user wants to see every 20 minutes how it goes. End this turn with this as your reply, in plain words for someone who does not program, at most 10 short lines: what each thing is now and what is still wrong with it, nothing about how. Open each picture first, and say so when it does not look good yet. It is on the results page too: {}\n{summary}",
            repo.home.join("results.html").display()
        ));
    }
    if !starting.is_empty() {
        let right = usage::best(repo.caller, known, &[]);
        let mut lines = Vec::new();
        let mut new_workers = false;
        let mut returning = false;
        let titled = titles::listed(repo.caller);
        let (mut climbs, mut stronger, mut grouped) = (false, false, false);
        for &id in &starting {
            let big = climb::big(book, find(book, id)?);
            let task = find_mut(book, id)?;
            // One of the strongest that had it goes on itself.
            let goes_on = !task.is("group") && task.list("tries").last().is_some_and(|last| dearest(last.str("model")));
            let step = if task.is("finished") { climb::Step::default() } else { climb::step(task) };
            if let Some(thread) = return_to(repo.caller, task, &step, known, &right).filter(|_| !big || goes_on) {
                if now() - task.num("sent") >= JUST_ASKED {
                    lines.push(format!("     t3_thread_send (thread ID {thread}, mode auto): \"agent task start {id}\""));
                    task["sent"] = now().into();
                    returning = true;
                }
                continue;
            }
            new_workers = true;
            if big {
                let (app, strongest) = usage::for_group(repo.caller, known, &right);
                let model = climb::group_start(repo.caller, task, app, strongest);
                lines.push(start_line(repo.caller, task, &folder, titled, app.name(), Some(model)));
                grouped = true;
                continue;
            }
            climbs |= step.level > 0;
            stronger |= step.level >= climb::STRONGER && !step.nearer && !climb::top(&step.model);
            lines.push(start_line(repo.caller, task, &folder, titled, usage::after(known, usage::provider(&step.model), &right), None));
        }
        let but = if climbs { " (a failed task: as its line says)" } else { "" };
        let gone = usage::switched_off(repo.caller);
        let on = if !right.is_empty() {
            let except = if grouped { ", except as named for big jobs" } else { "" };
            format!("On {right}, others are refused{but}{except}. Left of the week: {}. ", usage::told(known))
        } else if !gone.is_empty() {
            format!("{} off by the user: use {}. ", gone.join(" and "), usage::instead(repo.caller, &[]))
        } else {
            String::new()
        };
        let unlimited = unlimited(repo.caller);
        let all = if unlimited { " and all of them now" } else { "" };
        let waiting = if more == 0 {
            String::new()
        } else if starting.iter().any(|&id| find(book, id).is_ok_and(|task| mends_main(book, task))) {
            format!("\n     {more} more come once the repair of {} has its worker.", repo.main)
        } else {
            format!("\n     {more} more wait for a free place.")
        };
        let lead = if unlimited || repo.config().workers > 6 {
            "\n     Start them yourself. A large system without small tasks? Then let a lead split it: an agent whose message says to add the tasks with `agent task add` and end. None stays to pass messages on, as that can cost more than the work, and two agents never start workers from the same list."
        } else {
            ""
        };
        let mut lines = lines.join("\n");
        if stronger {
            lines.push_str("\n     No stronger one? Not the same again: split the task or change the way; only if neither can be done, ask the user.");
        }
        let give = if titled { "Where the call takes a title or description, give the one shown. " } else { "" };
        let app = Provider::named(&right).unwrap_or_else(|| climb::mine(repo.caller));
        let slim = slim::on(repo.caller, app).filter(|_| titled && !gone.contains(&app.name()));
        let give = match slim {
            Some(entry) => format!("A {} model: delegate_task on {entry}. {give}", app.name()),
            None => give.to_string(),
        };
        if !new_workers {
            if !lines.is_empty() {
                steps.push(format!("Send each worker this message once.\n{lines}{waiting}"));
            }
        } else if returning {
            steps.push(format!("Send each thread its message once. Start new workers for the other lines. {on}{give}\n{lines}{waiting}{lead}"));
            printed::had(repo.caller, book, "start");
        } else {
            steps.push(if printed::had(repo.caller, book, "start") {
                let on = if on.is_empty() { String::new() } else { format!("\n     {}", on.trim_end()) };
                format!("A new worker per task{all}, its whole message the line under it. {give}{on}\n{lines}{waiting}{lead}")
            } else {
                format!("Start a new worker for each task{all}. Its whole message: `Do what this prints: ...` Workers and judges only run commands: pass on results, never their words.\n     {on}{give}Failed? Fix the cause; obey its line.\n{lines}{waiting}{lead}\n     (No agents? Run it yourself, and let another judge.)")
            });
        }
    }
    let twice = book.list("events").iter().filter(|each| each.str("kind") == "main fails" && each.num("at") > now() - DAY).count();
    let waiting = tasks(book).iter().find(|each| each.str("fault") == "main fails" && matches!(each.str("state"), "open" | "asking"));
    if let Some(repair) = waiting.filter(|_| twice > 0) {
        let checks = if twice == 1 { "check" } else { "checks" };
        steps.push(format!("{} fails its own check: {twice} {checks} today ran twice, until task {} is done.", repo.main, repair.text("id")));
    }
    let all = tasks(book);
    if !book.is("paused") && !book.is("finish") && book.is("goal") && all.iter().all(|task| task.str("state") == "dropped" || task.str("state") == "accepted" && task.is("told")) {
        steps.push("The list is empty, but the goal may not be reached. See what is missing: agent task add \"Compare the project with the goal, and give the next tasks: ...\" --as plan --new\n     The last such plan found nothing missing? Tell the user, then: agent task goal --reached".into());
    } else if all.is_empty() {
        steps.push("Nothing is asked for yet. The user said nothing either? Ask them once what they want to have in the end.".into());
    }
    let mut theirs = Vec::new();
    let mut lines = Vec::new();
    for task in all.iter().filter(|task| task.str("state") == "asking" && task.is("only") && now() - task.num("put") >= DAY && !crate::unify::ours(book, task)) {
        theirs.push(task.id());
        let about = if task.is("about") { format!("\n{}", either(task)) } else { choices(task) };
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
    for id in drawn_now {
        find_mut(book, id)?["first_shown"] = true.into();
    }
    if !book.is("paused") && book.is("finish") && !book["finish"].is("told") && left(book).is_empty() {
        book["finish"]["told"] = true.into();
        let all = if book["finish"].is("these") { "All of the one goal" } else { "All that was begun" };
        steps.push(format!("{all} is finished. Tell the user, and that the rest waits for their word (then: agent task resume).{}", if crate::unjudged::noted(book).is_empty() { "" } else { " Faults known of it: agent task judges" }));
    }
    Ok((steps, !stuck.is_empty()))
}

pub(crate) fn told_line(task: &Value, now_so: &str, pictures: &[String]) -> String {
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
pub(crate) fn drawn(repo: &Repo, names: &[String], task: &Value, since: f64) -> Vec<String> {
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

/// So many stopped tasks are named at once.
const SHOWN_STUCK: usize = 5;

/// Whether a worker had it, or begun work cannot end without it.
fn begun(book: &Value, task: &Value) -> bool {
    started(book, task) || tasks(book).iter().any(|each| !finished(each) && holds(each, "needs", task.id()) && begun(book, each))
}

pub(crate) fn started(book: &Value, task: &Value) -> bool {
    task.is("tries") || (task.is("group") && task.list("group").iter().any(|id| find(book, id).is_ok_and(|member| member.is("tries"))))
}

/// The begun tasks that a worker for this new one would take the place of. Only the user's own word puts a new one before
/// them, and only work that nobody took when it was offered lets others pass.
pub(crate) fn begun_before(repo: &Repo, book: &Value, task: &Value) -> Result<Vec<i64>> {
    if begun(book, task) || task.is("first") || task.is("top") || repairing(book, task) {
        return Ok(Vec::new());
    }
    let offered = |task: &&&Value| !(task.is("sent") && now() - task.num("sent") >= JUST_ASKED);
    let waiting: Vec<i64> = ready(repo, book)?.3.iter().filter(offered).filter(|each| begun(book, each)).map(|each| each.id()).collect();
    Ok(if waiting.len() < repo.free_places(book) { Vec::new() } else { waiting })
}

/// Open tasks without a kind, without a brief, failed too often, and those that a worker can begin.
#[allow(clippy::type_complexity)]
fn ready<'a>(repo: &Repo, book: &'a Value) -> Result<(Vec<i64>, Vec<i64>, Vec<i64>, Vec<&'a Value>)> {
    let (mut unknown, mut bare, mut stuck, mut ready) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let outlines = crate::outline::Outlines::of(book);
    for task in tasks(book).iter().filter(|task| task.str("state") == "open") {
        if !waits_among(&outlines, task)?.is_empty() || crate::group::blocked(book, task)? || crate::wrap::held(book, task) || not_begun(book, task) {
            continue;
        }
        if locked(book, task)? {
            stuck.push(task.id());
        } else if awaited(repo, task) {
            continue;
        } else if kind(task).is_empty() || crate::outline::refused(book, task).is_some() {
            unknown.push(task.id());
        } else if thin(task) {
            bare.push(task.id());
        } else {
            ready.push(task);
        }
    }
    Ok((unknown, bare, stuck, ready))
}

/// The same, with those to start now and those that got no place.
#[allow(clippy::type_complexity)]
fn what_can_begin(repo: &Repo, book: &Value) -> Result<(Vec<i64>, Vec<i64>, Vec<i64>, Vec<i64>, Vec<i64>)> {
    let (unknown, bare, stuck, ready) = ready(repo, book)?;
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
    // Then what the user's own words just called first in line, the newest first, and a new wish of theirs put on top with
    // `--top`. Then what a worker had already or such work needs, or half done work piles up: first what the user spoke of since, then what was
    // left longest. Of each kind, one that was asked for and that nobody started waits behind the rest, or it would
    // block them. Just after asking it only keeps its place in the list, so what is put above it is offered first.
    // One that only is to come after others goes behind the rest, and takes a place that none of them wants.
    let mut order = Vec::new();
    for task in ready {
        let mut key = (false, false, false, false, false, false, 0.0);
        if !repairing(book, task) {
            let started = started(book, task);
            let mut later = false;
            // Not one that had a worker: sent back by a judge, it waited behind all that was added since.
            if !started {
                for other in task.list("order") {
                    if !finished(find(book, other.as_i64().unwrap_or_default())?) {
                        later = true;
                        break;
                    }
                }
            }
            let stale = task.is("sent") && now() - task.num("sent") >= JUST_ASKED;
            let unspoken = started && task.num("helped") <= task.list("tries").last().map_or(0.0, |last| last.num("at"));
            let since = if stale { task.num("sent") } else if started { touched(book, task) } else { 0.0 };
            key = if task.is("first") && !later && !stale {
                (true, false, false, false, false, false, -task.num("first"))
            } else if task.is("top") && !started && !later {
                (true, false, false, false, false, false, 0.0)
            } else {
                (true, true, !begun(book, task), stale, later, unspoken, since)
            };
        }
        order.push((key, task.id()));
    }
    order.sort_by(|(a, _), (b, _)| (a.0, a.1, a.2, a.3, a.4, a.5).cmp(&(b.0, b.1, b.2, b.3, b.4, b.5)).then(a.6.total_cmp(&b.6)));
    let first = |id: i64| find(book, id).is_ok_and(|task| repairing(book, task));
    let mut free = 0;
    if !book.is("paused") {
        free = repo.free_places(book);
    }
    if running.len() >= 3 && !unlimited(repo.caller) {
        free = free.min(8); // What they need shows only after a while. So some at a time, until the memory is full.
    }
    let waiting = order.len();
    // While the repair of main has no worker, nothing else new starts: every check is paid for until it lands. And a
    // busy computer starts nothing new, but that repair.
    let mends = |id: i64| find(book, id).is_ok_and(|task| mends_main(book, task));
    if order.iter().any(|&(_, id)| mends(id)) || overloaded(repo.caller, running.len()).is_some() {
        order.retain(|&(_, id)| mends(id));
    }
    // Held back for the repair or a busy computer, or behind all that got a place.
    let held = waiting - order.len();
    let mut left_over: Vec<i64> = order.split_off(order.len().min(free)).into_iter().map(|(_, id)| id).collect();
    left_over.extend(vec![0; held]);
    starting.extend(order.into_iter().map(|(_, id)| id));
    starting.sort_by_key(|&id| !first(id));
    Ok((unknown, bare, stuck, starting, left_over))
}

/// What workers and judges brought since the lead last looked, all together, so that no other command has to be asked.
/// `told`: the summary for the user lists it already.
fn came_in(book: &mut Value, told: bool) -> Option<String> {
    // A project from before would tell of all it ever did.
    let first_look = book.get("led_since").is_none();
    book["led_since"] = true.into();
    let mut lines = Vec::new();
    for task in book.list_mut("tasks").iter_mut().filter(|task| task.is("tries")) {
        let last = task.list("tries").last().map_or("", |each| each.str("failed"));
        let what = match task.str("state") {
            "accepted" => "accepted".to_string(),
            "open" if last.starts_with("the judge said: ") => format!("sent back: {}", short(last["the judge said: ".len()..].split("; ").next().unwrap_or(""), 70)),
            "open" if !last.is_empty() => format!("not done: {}", short(last, 70)),
            _ => continue,
        };
        let seen = format!("{what}.{}", task.list("tries").len());
        if task.str("led") != seen {
            lines.push(format!("     {} {what}: {}", task.text("id"), first_words(task, 40)));
            task["led"] = seen.into();
        }
    }
    let more = lines.len().saturating_sub(4);
    lines.truncate(4);
    if more > 0 {
        lines.push(format!("     and {more} more: agent task show"));
    }
    (!told && !first_look && !lines.is_empty()).then(|| format!("Came in (one line to the user, if it matters):\n{}", lines.join("\n")))
}

/// A new wish that got no place while begun work has one: the user hears it once, and may want it now.
fn waits_behind(book: &mut Value, left_over: &[i64], starting: &[i64]) -> Option<String> {
    let has_place = |task: &&Value| task.is("tries") && (task.str("state") == "running" || starting.contains(&task.id()));
    if !tasks(book).iter().any(|task| has_place(&task)) {
        return None;
    }
    let mut waiting = Vec::new();
    for task in book.list_mut("tasks").iter_mut() {
        let wish = !task.is("tries") && !task.is("waits_said") && task.get("planned_by").is_none() && task.get("asked_by").is_none() && !task.is("fault");
        if wish && left_over.contains(&task.id()) {
            task["waits_said"] = true.into();
            waiting.push(task.text("id"));
        }
    }
    let first = waiting.first()?;
    Some(format!("Tell the user in one line: task {} waits until begun work has its workers. They say now? agent task tell {first} \"now\"", waiting.join(", ")))
}

/// When a worker last had this, or its work landed.
fn touched(book: &Value, task: &Value) -> f64 {
    let own = task.list("tries").last().map_or(0.0, |last| last.num("at")).max(task.num("seen"));
    if own > 0.0 || !task.is("group") {
        return own;
    }
    crate::group::members(task).into_iter().filter_map(|id| find(book, id).ok())
        .map(|each| touched(book, each)).filter(|&at| at > 0.0).min_by(f64::total_cmp).unwrap_or_default()
}

/// How much is started and not finished, the one left longest, and those that will not go on by themselves, which
/// else get old unseen. Nothing where all that was started is finished.
pub(crate) fn unfinished(book: &Value) -> Result<Option<String>> {
    let (mut count, mut oldest, mut stopped) = (0, None::<(f64, i64)>, Vec::new());
    for task in tasks(book).iter().filter(|task| started(book, task) && !task.is("grouped") && !matches!(task.str("state"), "accepted" | "dropped")) {
        count += 1;
        let at = touched(book, task);
        if task.str("state") != "running" && oldest.is_none_or(|(least, _)| at < least) {
            oldest = Some((at, task.id()));
        }
        let why = match task.str("state") {
            "asking" => "asks",
            "held" => "held",
            "open" if locked(book, task)? => "locked",
            _ => continue,
        };
        stopped.push(format!("{} {why}", task.id()));
    }
    if count == 0 {
        return Ok(None);
    }
    let mut line = format!("Unfinished: {count} started");
    if let Some((at, id)) = oldest {
        line += &format!(", oldest task {id} ({})", ago(at));
    }
    if !stopped.is_empty() {
        let more = if stopped.len() > 6 { format!(" and {} more", stopped.len() - 6) } else { String::new() };
        stopped.truncate(6);
        line += &format!(". Cannot go on alone: {}{more}", stopped.join(", "));
    }
    Ok(Some(line))
}

/// How the user's answer to a task that slowed down is passed on.
pub(crate) fn choices(task: &Value) -> String {
    let id = task.text("id");
    if !task.is("choose") {
        return String::new();
    }
    format!("\n       Go on: agent task tell {id} \"THEIR WORDS\"   Online as it is, or enough: agent task tell {id} \"THEIR WORDS\" --enough")
}

/// Something that only the lead can do now: a worker or a judge to start, or a worker's question to decide.
pub(crate) fn owed(repo: &Repo, book: &Value) -> Result<bool> {
    let (unknown, bare, stuck, starting, _) = what_can_begin(repo, book)?;
    let outlines = crate::outline::Outlines::of(book);
    let waits = tasks(book).iter().any(|task| match task.str("state") {
        "judging" => !outlines.held(task) && !task.get("looked").is_some_and(|looked| same(looked, task.list("tries").len() as i64)),
        "asking" => !task.is("only"),
        _ => false,
    });
    Ok(waits || [unknown, bare, stuck, starting].iter().any(|some| !some.is_empty()))
}

/// What a test says in place of a file of this computer, in the build that the tests run. While it says anything, nothing
/// else of this computer counts.
#[cfg(feature = "for-tests")]
fn said_by_test(name: &str) -> Option<std::io::Result<String>> {
    let set = |name: &str| std::env::var_os(name);
    (set("AGENT_TEST_PRESSURE").is_some() || set("AGENT_TEST_CPU").is_some()).then(|| set(name).map_or_else(|| Ok(String::new()), fs::read_to_string))
}

/// The average that the kernel gives in a line of /proc/pressure, such as `some` and `avg300`.
fn average(said: &str, line: &str, name: &str) -> Option<f64> {
    let found = said.lines().find_map(|each| each.strip_prefix(line)?.strip_prefix(' '))?;
    found.split(' ').find_map(|each| each.strip_prefix(name)?.strip_prefix('='))?.parse().ok()
}

/// Whether all programs stood still for memory for more than 3 % of the last minute, which the free memory does not say
/// while swapping: it was 29 % free with 5 % standing still when the computer lagged.
fn starved(said: &str) -> bool {
    average(said, "full", "avg60").is_some_and(|each| each > 3.0)
}

/// Percent of the last five minutes in which some program waited for a processor, above which no new worker starts.
/// At 75, with 12 workers on 12 threads and a load of 45, a type-check took 15 minutes and 88 of 100 hours of work were
/// waiting. Half is where somebody waits more often than not; what 3 to 6 building workers give was not measured alone.
const BUSY: f64 = 50.0;

/// Where the kernel does not say who waits, the load of the last five minutes: twice the processors.
fn busy(said: std::io::Result<String>) -> bool {
    if let Ok(said) = said {
        return average(&said, "some", "avg300").is_some_and(|each| each > BUSY);
    }
    let mut load = [0f64; 3];
    let processors = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) };
    unsafe { libc::getloadavg(load.as_mut_ptr(), 3) };
    load[1] > (2 * processors) as f64
}

const NO_MEMORY: &str = "The computer's memory is full";
const NO_PROCESSOR: &str = "Programs wait for the computer's processors";

/// Why no new worker starts now. Little memory left makes everything crawl, and so do more builds and tests than there
/// are processors. Those that run go on, three may always run, and a machine without a limit is never too busy.
pub(crate) fn overloaded(caller: &Caller, running: usize) -> Option<&'static str> {
    if running < 3 || unlimited(caller) {
        return None;
    }
    #[cfg(feature = "for-tests")]
    if let (Some(memory), Some(processor)) = (said_by_test("AGENT_TEST_PRESSURE"), said_by_test("AGENT_TEST_CPU")) {
        return if starved(&memory.unwrap_or_default()) { Some(NO_MEMORY) } else { busy(processor).then_some(NO_PROCESSOR) };
    }
    if starved(&fs::read_to_string("/proc/pressure/memory").unwrap_or_default()) {
        return Some(NO_MEMORY);
    }
    let memory = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let of = |name: &str| memory.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix(':')?.split_whitespace().next()?.parse::<f64>().ok());
    if let (Some(left), Some(all)) = (of("MemAvailable"), of("MemTotal")) {
        if left < 0.33 * all {
            return Some(NO_MEMORY);
        }
    }
    // The tests run on a computer that is busy with them: only what a test says counts there.
    if cfg!(feature = "for-tests") {
        return None;
    }
    busy(fs::read_to_string("/proc/pressure/cpu")).then_some(NO_PROCESSOR)
}

pub(crate) fn either(task: &Value) -> String {
    let (about, id) = (task.text("about"), task.text("id"));
    format!("     Repair it: agent task tell {about} \"THEIR WORDS\"\n     Drop it:   agent task drop {id} \"THEIR WORDS\"")
}

fn start_line(caller: &Caller, task: &mut Value, folder: &str, titled: bool, right: &str, model: Option<String>) -> String {
    let tries = if task.is("finished") { 0 } else { failures(task).len() };
    let nearer = !task.is("finished") && climb::step(task).nearer;
    let hard = tries >= 2 && !nearer;
    let climbs = if task.is("finished") || model.is_some() { None } else { climb::line(caller, task, right) };
    let head = match &climbs {
        Some(line) if hard => format!("     {line} Work out why first: agent task show {}\n", task.text("id")),
        Some(line) => format!("     {line}\n"),
        None if hard => format!("     Task {} failed {tries} times. Work out why first: agent task show {0}\n", task.text("id")),
        None => String::new(),
    };
    let again = now() - task.num("sent") < JUST_ASKED;
    if !again {
        task["sent"] = now().into();
    }
    let id = task.text("id");
    let named = if titled { format!("\n       title of this call: \"{}\"", titles::title(task)) } else { String::new() };
    let with = model.unwrap_or_else(|| climb::start_with(caller, task, right, titled));
    format!(
        "{}     Task {id} ({}){}{}: {}\n       Do what this prints: cd {folder} && agent task start {id}{}{named}{with}",
        head,
        kind(task),
        if task.str("fault") == "new project" {
            ", first: code waits for it"
        } else if task.is("fault") {
            ", first: all work meets this fault until then"
        } else {
            ""
        },
        if again { ", asked for before, so skip it if already started" } else { "" },
        if task.str("name").is_empty() { first_words(task, 80) } else { task.text("name") },
        if hard { " --why \"...\"" } else { "" }
    )
}

fn return_to<'a>(caller: &Caller, task: &'a Value, step: &climb::Step, known: &Value, right: &str) -> Option<&'a str> {
    if !titles::listed(caller) {
        return None;
    }
    let last = returning_try(task)?;
    let who = last.str("who");
    let thread = who.strip_prefix("thread:").filter(|thread| !thread.is_empty())?;
    let model = last.str("model");
    let mine = usage::provider(model);
    if who == caller.var("T3CODE_THREAD_ID")
        || super::repo::never(model)
        || climb::stronger_due(task, step) && (step.model.is_empty() || step.model == model)
        || usage::off(caller, mine)
        || known.get(mine).is_some_and(usage::rests)
        || !right.is_empty() && !mine.is_empty() && usage::after(known, mine, right) != mine
    {
        return None;
    }
    if titles::threads(caller) {
        let available = titles::with_server(caller, |server| match server.thread(who) {
            Ok(thread) => Ok(!["archived", "settled"].iter().any(|key| thread[*key] == true)
                && !matches!(thread.str("status"), "interrupted" | "failed" | "cancelled")),
            Err(titles::Fail::Refused) => Ok(false),
            Err(why) => Err(why),
        });
        if available == Some(false) {
            return None;
        }
    }
    Some(thread)
}
