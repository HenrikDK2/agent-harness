//! The command of a judge.

use crate::outline::Outlines;
use crate::Caller;
use super::printed;
use super::titles;
use std::collections::HashSet;
use serde_json::{json, Value};

use super::builder::start_builder;
use super::checks::keep_pictures;
use super::give_back::{tool_described, tool_first, tool_missing};
use super::copies::tail;
use super::real::shown as pictures_of;
use super::repo::{beside, dearest, event, find, find_mut, first_in_line, me, model, new_task, notes, now, opened, short, unopened, Fields, Repo};
use super::results::page;
use super::workflows::{of_stage, pictured, ORDER};
use super::workflows::{flow, kind, names, Flow};
use super::wishes::for_judge;
use super::{stop, usage, Args, Result};

pub(crate) const RULE: &str = "Only stop for failure in normal use, a build failure, lost work or a regression (`broke:`), an unmet request quoted in the user's own words (`said:`), or a required match that is off (`match:` or `tool:`). Other findings go on the bug list.";

pub fn judge(repo: &Repo, args: &Args) -> Result<()> {
    if !args.id.is_empty() {
        return verdict(repo, args);
    }
    let caller = repo.caller;
    let (book, waiting, had, job) = repo.change(|book| {
        let who = me(caller, book);
        let used = model(caller);
        if let Some(mine) = usage::switched(caller) {
            // Not who made it, where one of those that are left did not.
            let judging = book.list("tasks").iter().filter(|task| task.str("state") == "judging");
            let makers: Vec<&str> = judging.map(|task| usage::provider(task.list("tries").last().map_or("", |last| last.str("model")))).collect();
            let other = usage::instead(caller, &makers);
            let other = if other.is_empty() { usage::instead(caller, &[]) } else { other };
            return stop(format!("{mine} is switched off by the user. Look at nothing. Report exactly this and stop: send the same to a new judge on {other}."));
        }
        if dearest(&used) && !who.is_empty() && book.get("manager").is_some_and(|manager| manager.as_str() != Some(&who)) {
            return stop(format!(
                "You are {used}, and judging needs no more than a middle model. Look at nothing. Report exactly this and stop: send the same to a new judge on a middle model ({}).",
                usage::middles(caller).join(", ")
            ));
        }
        let outlines = Outlines::of(&book);
        let waiting: Vec<&Value> = book.list("tasks").iter().filter(|task| task.str("state") == "judging" && !agreed(&who, task) && !outlines.held(task)).collect();
        // Another judge has the others, unless that one is gone.
        let fresh: Vec<&Value> = waiting.iter().copied().filter(|task| !looked(task)).collect();
        let ids: Vec<i64> = if fresh.is_empty() { waiting } else { fresh }.iter().take(5).map(|task| task.id()).collect();
        let mut taken = Vec::new();
        for id in ids {
            let task = find_mut(book, id)?;
            task["looked"] = task.list("tries").len().into();
            task["looked_by"] = who.as_str().into();
            task["reworded"] = false.into(); // They read the words as they are now.
            taken.push(task.clone());
            event(book, "judging", json!({"task": id}));
        }
        // A judge that shares its ID with the lead, or has none, cannot be told from a new one.
        let known = !who.is_empty() && book.str("manager") != who;
        let mut names = vec!["judge".to_string()];
        if taken.iter().any(seen) {
            names.push("judge picture".into());
        }
        names.extend(taken.iter().map(|task| format!("judge kind {} {}", kind(task), has_match(task))));
        names.extend(taken.iter().map(shown_name));
        names.sort();
        names.dedup();
        let mut had = HashSet::new();
        if !taken.is_empty() {
            for name in names {
                if printed::had(caller, book, &name) && known {
                    had.insert(name);
                }
            }
        }
        let ids: Vec<i64> = taken.iter().map(|task| task.id()).collect();
        let job = taken.first().and_then(|first| titles::take(caller, book, &ids, titles::judge_title(first), true));
        Ok((book.clone(), taken, had, job))
    })?;
    if let Some(job) = job {
        titles::apart(job);
    }
    if waiting.is_empty() {
        caller.say("Nothing to judge. Stop.");
        return Ok(());
    }
    if had.contains("judge") {
        caller.say("Next to judge, by the same rules as your first list.\n");
    } else {
        caller.say("You are the judge: trust pictures, output and the running result, never the report, and judge only what is listed. Only commands: what must be said goes into `judge`, and your last message is one short line at most.\n");
    }
    if !had.contains("judge") && waiting.iter().any(|task| task["after"].is("pictures")) {
        caller.say(format!("{EACH}.\n"));
    }
    if let Some(wishes) = for_judge(&book, &waiting) {
        caller.say(wishes);
    }
    if !had.contains("judge") {
        caller.say(RULE);
    }
    for task in &waiting {
        caller.say(evidence(task));
        if task.is("group") {
            caller.say(crate::group::hand_in::brief(&book, task, true)?.join("\n"));
        }
        if let Some(wish) = crate::parts::for_judge(task) {
            caller.say(format!("  {wish}"));
        }
        if task.str("fault") == "main fails" {
            caller.say(format!(
                "  It repairs part of a failing {}. The remaining failures return on their own.",
                repo.main
            ));
        }
        if !task.is("enough_left") && seen(task) {
            let others = beside(&book, task);
            if !others.is_empty() {
                caller.say(format!(
                    "  Accepted here before: {}\n  Open these too and compare the look.",
                    others.join(" ")
                ));
            }
        }
        caller.say("");
    }
    let mut kinds: Vec<(String, &Flow, bool)> = Vec::new();
    for task in waiting.iter().filter(|task| !task.is("enough_left")) {
        let name = kind(task);
        let few = has_match(task);
        if !kinds.iter().any(|(known, _, each)| *known == name && *each == few) {
            kinds.push((name, flow(task), few));
        }
    }
    for (name, how, few) in kinds {
        if had.contains(&format!("judge kind {name} {few}")) {
            continue;
        }
        if !how.judge.is_empty() {
            let points: Vec<String> = how.judge.iter().map(|each| format!("  - {each}")).collect();
            caller.say(format!("How to judge {} work:\n{}", how.name, points.join("\n")));
        }
        if !how.stages.is_empty() {
            let listed: Vec<&str> = how.stages.iter().map(|(name, _)| name.as_str()).collect();
            caller.say(format!("  Judge the stage marked NOW ({}). For earlier damage use \"broke: STAGE: WHAT\".", listed.join(", ")));
            if few {
                caller.say("  Put its name before `match:`, at most three mismatches, largest first. For a later stage use --worst \"STAGE: WHAT\" with yes.");
            }
        } else if few {
            caller.say(format!("  Compare in this order: {ORDER}. Name three mismatches at most, the worst first."));
        }
        caller.say("");
    }
    // The program sees what was opened, where the app keeps a session file and the result is no picture.
    let asked = notes(caller).is_empty() || waiting.iter().any(by_hand);
    let checked = if asked { " --checked \"everything you looked at\"" } else { "" };
    if had.contains("judge") {
        caller.say(format!("  agent task judge ID yes|no ...{checked}"));
    } else {
        caller.say("Long runs were made by the computer: read them, try only single things, never a whole check, test run or measurement again.\n");
        if !repo.config().quick.is_empty() {
            caller.say("A program checked format, lint and lengths at `done`, and the worker mended them. Look at those last, only for what slipped through.\n");
        }
        caller.say(format!(
            "  agent task judge ID yes{checked}\n  agent task judge ID no \"ISSUE\"{checked}"
        ));
    }
    if waiting.iter().any(|task| has_match(task) && seen(task)) && !had.contains("judge picture") {
        caller.say("In a picture that has to match, everything counts, whoever made it. A yes names its weakest spot in --worst.");
    }
    Ok(())
}

/// The name under which a task's evidence is noted as printed to a judge.
pub(crate) fn shown_name(task: &Value) -> String {
    format!("shown {}.{}", task.id(), task.list("tries").len())
}

/// Whether a judge has looked at this try.
fn looked(task: &Value) -> bool {
    task["looked"].as_u64() == Some(task.list("tries").len() as u64)
}

fn verdict(repo: &Repo, args: &Args) -> Result<()> {
    let caller = repo.caller;
    crate::faults::look(repo, args)?; // Runs commands, so not with the list held.
    let (id, refused, said, reworded, left, changed) = repo.change(|book| {
        let task = find(book, &args.id)?;
        let id = task.id();
        if task.str("state") != "judging" {
            return stop(format!("Task {id} is {}, not waiting for a judge.", task.str("state")));
        }
        let who = me(caller, book);
        let worked = !who.is_empty() && task.list("tries").iter().any(|each| each.str("who") == who);
        let refused = repo.worker_slot().is_some_and(|slot| slot != 0) || worked || agreed(&who, task);
        let mut said = None;
        let mut reworded = None;
        let mut changed = false;
        if !refused && task.is("reworded") {
            // The verdict was made on the old words.
            reworded = Some(task.text("message"));
            find_mut(book, id)?["reworded"] = false.into();
        } else if refused {
            event(book, "judge refused", json!({"task": id}));
            let task = find_mut(book, id)?;
            if !who.is_empty() && task["looked_by"].as_str() == Some(&who) {
                task["looked"] = Value::Null; // Nobody is judging it now.
            }
        } else {
            (said, changed) = answer(repo, book, id, args)?;
        }
        let who = me(caller, book);
        let left = book
            .list("tasks")
            .iter()
            .filter(|each| each.str("state") == "judging" && !agreed(&who, each) && (!looked(each) || each["looked_by"].as_str() == Some(&who)))
            .count();
        Ok((id, refused, said, reworded, left, changed))
    })?;
    if let Some(words) = reworded {
        return stop(format!("The worker replaced the words since you looked, so your verdict is not taken. Claimed now: {words}\nThen give your verdict again."));
    }
    if let Some(said) = said {
        caller.say(said);
    }
    start_builder(repo)?; // What was only waiting for this yes.
    if refused {
        return stop("Someone who worked on it, or who said yes already, cannot judge it. Say that in one line and stop.");
    }
    let next = if left > 0 { format!("{left} still to judge. Not seen yet? agent task judge") } else { "None left. Stop.".into() };
    let verdict = if changed { "yes (findings filed on the bug list)" } else { args.verdict.as_deref().unwrap_or("") };
    caller.say(format!("Task {id}: {verdict}. {next}"));
    Ok(())
}

/// How pictures are looked at: on a sheet of many, each is too small to see what is wrong with it.
pub const EACH: &str = "Open each picture itself, by its own path: a sheet you made of several does not count";

/// Whether only the judge can say what was looked at: pictures, and views compared one by one.
fn by_hand(task: &Value) -> bool {
    task["after"].is("pictures") || !super::real::matched(task).is_empty() && crate::outline::at(task) == Some(task.int("stage") as usize)
}

/// The command that shows the whole change, or None where the result is only words.
fn whole(task: &Value) -> Option<String> {
    let landed = task.strs("landed");
    match () {
        _ if task.is("see") => Some(task.text("see")),
        _ if !landed.is_empty() => Some(format!("git show {}", landed[landed.len().saturating_sub(10)..].join(" "))),
        _ => None,
    }
}

/// What the judge looked at, as far as the program can tell. Refused where it was not the change and nothing else is said.
fn looked_at(caller: &Caller, task: &Value, since: f64, yes: bool, said: &str) -> Result<String> {
    let Some(command) = whole(task) else {
        return Ok(if said.is_empty() { "the result as printed".into() } else { said.into() });
    };
    let mut needles: Vec<String> = task.strs("landed").iter().map(|hash| hash.chars().take(7).collect()).collect();
    if task.is("see") {
        needles.push(format!("agent-work/{}", task.id()));
    }
    match opened(caller, &needles, since) {
        Some(true) if said.is_empty() => Ok("opened the change".into()),
        Some(false) if yes || said.is_empty() => stop(format!("You did not open the change since it was handed in. Do that, and only then answer: {command}")),
        None if said.is_empty() => stop("The program cannot see what you opened, so say what you looked at: the same command with --checked \"everything you looked at\""),
        _ => Ok(said.into()),
    }
}

/// Whether it has pictures of a finished thing. Before its last stage it may be plain, but the piece that shows what the tool can do is finished where it has to look real.
fn seen(task: &Value) -> bool {
    let pictures = task["after"].is("pictures");
    let piece = !task.is("stage") && task.is("photos") && (!in_parts(task) || task.is("formed"));
    pictures && (task.int("stage") + 1 >= flow(task).stages.len() as i64 || piece)
}

/// Whether this judge gave the first of the two yeses that a picture needs.
fn agreed(who: &str, task: &Value) -> bool {
    !who.is_empty() && task["agreed"] == json!([task.list("tries").len(), who])
}

fn owned(list: &[&str]) -> Vec<String> {
    list.iter().map(|each| each.to_string()).collect()
}

/// What the judge says, written to the task. Returns what to tell them beside the usual.
fn answer(repo: &Repo, book: &mut Value, id: i64, args: &Args) -> Result<(Option<String>, bool)> {
    let caller = repo.caller;
    let mut task = find(book, id)?.clone();
    if !looked(&task) {
        return stop("This work is new since you looked. See it first: agent task judge");
    }
    let verdict = args.verdict.as_deref().unwrap_or("");
    let checked = args.checked.as_deref().unwrap_or("").trim();
    let worst = args.worst.as_deref().unwrap_or("");
    let outline = !super::real::matched(&task).is_empty() && crate::outline::at(&task) == Some(task.int("stage") as usize);
    let by_hand = by_hand(&task);
    if !matches!(verdict, "yes" | "no") || by_hand && checked.is_empty() {
        return stop("Answer yes or no, and say what you looked at: agent task judge ID no \"issue\" \"issue\" --checked \"...\"");
    }
    let submitted: Vec<&str> = args.issues.iter().map(|issue| issue.trim()).filter(|issue| !issue.is_empty()).collect();
    if (verdict == "no") == submitted.is_empty() {
        return stop("`no` needs at least one issue, each in its own quotes. `yes` takes none.");
    }
    let stages = names(&task);
    let earlier = to_fix(&task);
    let (mut issues, mut finds) = (Vec::new(), Vec::new());
    for issue in submitted {
        let blocked = if task.is("group") {
            let (member, body) = group_issue(book, &task, issue)
                .ok_or_else(|| crate::Error::Stop(format!("Name an included member in each issue: \"MEMBER: broke: WHAT\". {issue}")))?;
            let previous: Vec<_> = earlier.iter().filter_map(|old| {
                let (old_member, old_body) = group_issue(book, &task, old)?;
                (old_member.id() == member.id()).then_some(old_body)
            }).collect();
            blocking(book, member, &names(member), &previous, body).map(|issue| format!("{}: {issue}", member.id()))
        } else {
            blocking(book, &task, &stages, &earlier, issue)
        };
        if let Some(issue) = blocked {
            issues.push(issue);
        } else {
            finds.push(issue.to_string());
        }
    }
    let yes = issues.is_empty();
    let changed = yes && verdict == "no";
    finds.extend(last_issues(&task).filter(|issue| !blocks(book, &task, &stages, issue)).map(String::from));
    let more = args.more.as_deref().unwrap_or("").trim();
    let next_part = verdict == "yes" && kind(&task) == "speed";
    if !next_part {
        finds.extend(more.split(';').map(str::trim).map(String::from));
    }
    let closer = args.closer.as_deref().unwrap_or("").trim();
    if !changed && !closer.is_empty() && (yes || !refused_before(&task)) {
        return stop("`--closer` goes with a no only, on work a judge said no to before: it says what is better than then. Answer without it.");
    }
    let closer = if changed { "" } else { closer };
    let since = task.list("tries").last().map_or(0.0, |each| each.num("at"));
    // Where there are no pictures, the program sees for itself what was opened.
    let checked = &if by_hand { checked.to_string() } else { looked_at(caller, &task, since, yes, checked)? };
    let reference = task.strs("reference");
    let mut pictures = owned(&reference[reference.len().saturating_sub(6)..]);
    pictures.extend(owned(&task["after"].strs("pictures")));
    if task.is("group") {
        for id in crate::group::included(&task) {
            let member = find(book, id)?;
            let images = member.strs("reference");
            pictures.extend(owned(&images[images.len().saturating_sub(6)..]));
        }
    }
    pictures.extend(task.list("report").iter().filter_map(|each| each[1].as_str()).map(String::from));
    // What stands beside it is needed to say that it fits there. A no stands without it.
    if yes && !task.is("enough_left") && seen(&task) {
        pictures.extend(beside(book, &task));
    }
    if !closer.is_empty() {
        pictures.extend(owned(&task.strs("last_pictures")));
    }
    let unseen = unopened(caller, &pictures, since).unwrap_or_default();
    if !unseen.is_empty() {
        return stop(format!("You did not look at these. {EACH}, hold them against each other, and only then answer:\n  {}", unseen.join("\n  ")));
    }
    if task.is("enough_left") {
        keep_finds(book, id, finds);
        return crate::parts::judge_enough(repo, book, task, checked, &issues).map(|said| (said, changed));
    }
    let (missing, mut issues): (Vec<_>, Vec<_>) = issues.into_iter().partition(|issue| tool_missing(issue));
    for each in &missing {
        tool_described(each)?;
    }
    let looks = seen(&task);
    if yes && !changed && looks && has_match(&task) && worst.trim().chars().count() < 20 {
        return stop("Look once more, as someone who wants to prove that it does not match. What is the weakest spot in the picture? Would the user be angry to see it? Then it is a no. Otherwise: --worst \"WHAT, and why the user would still accept it\".");
    }
    let waits = crate::outline::waiting(book, &task);
    if !waits.is_empty() {
        let waits: Vec<String> = waits.iter().map(i64::to_string).collect();
        return stop(format!("Task {id} waits for the outline of task {} to be approved. Judge it after that; say nothing of it now.", waits.join(", ")));
    }
    if !args.fixes.is_empty() {
        if verdict != "yes" || flow(&task).result != "words" {
            return stop("`--fix` goes with a yes on a result in words. Use it for small corrections.");
        }
        crate::answer::correct(&mut task, &args.fixes)?;
    }
    let tries = task.list("tries").len();
    // One pair of eyes lets too much through.
    if yes && outline {
        let marks = regex::Regex::new(r"(?:^|[;\n])\s*(\d+)\s*:").expect("a fixed pattern");
        let found: Vec<_> = marks.captures_iter(checked).filter_map(|each| Some((each.get(0)?, each.get(1)?.as_str().parse::<usize>().ok()?))).collect();
        for number in 1..=super::real::matched(&task).len() {
            let said = found.iter().position(|(_, n)| *n == number).map(|at| &checked[found[at].0.end()..found.get(at + 1).map_or(checked.len(), |next| next.0.start())]);
            if said.is_none_or(|said| said.split_whitespace().count() < 3) {
                return stop(format!("View {number} is not said. A yes says for each view what you compared: --checked \"{number}: silhouette, proportions, curves, gaps, transitions: ...; ...\". Any difference? Then it is a no."));
            }
        }
    }
    let stage = task.int("stage") as usize;
    if yes && has_match(&task) && !stages.is_empty() {
        carry(&mut task, &stages, worst);
    }
    if yes && (looks || outline) && task.list("agreed").first().and_then(Value::as_u64).unwrap_or(0) != tries as u64 {
        task["agreed"] = json!([tries, me(caller, book)]);
        task["looked"] = Value::Null;
        task["checked"] = checked.as_str().into();
        keep_finds(book, id, finds);
        *find_mut(book, id)? = task;
        event(book, "agreed", json!({"task": id}));
        page(repo, book)?;
        return Ok((Some("Yours is the first yes. A second judge has to say yes too.".into()), changed));
    }
    let mut further = "";
    let mut form_passed = false;
    let free = has_match(&task);
    if free && pictured(&task) && issues.iter().filter(|issue| issue_kind(&stages, issue) == "match").count() > 3 {
        return stop("Name three mismatches at most, the worst first, all of the first step that is not right.");
    }
    crate::parts::handed(&mut task);
    if !stages.is_empty() {
        let wrong = first_wrong(&stages, &issues, free)?;
        if let Some(wrong) = wrong {
            if wrong > stage {
                return stop(format!("This is only the {} yet. Is that right? Then answer yes, and `{}` gets its turn. Is it not? Then name what is wrong with it.", stages[stage.min(stages.len() - 1)], stages[wrong]));
            }
            task["stage"] = wrong.into();
        } else if yes && in_parts(&task) && !task.is("formed") {
            task["formed"] = true.into();
            form_passed = true;
            further = stages[stage];
        } else if yes && stage + 1 < stages.len() {
            // However sure the judge is, each stage gets a look of its own.
            task["stage"] = (stage + 1).into();
            further = stages[stage + 1];
        }
    }
    task["fresh"] = false.into();
    // What names no stage is of this one, and says so when it is read at another.
    for issue in issues.iter_mut().filter(|issue| !stages.is_empty() && place(&stages, issue).is_none()) {
        let stage = stages[task.int("stage") as usize];
        *issue = match issue.split_once(':').filter(|(head, _)| matches!(head.to_lowercase().as_str(), "broke" | "said" | "match" | "tool")) {
            Some((head, body)) => format!("{head}: {stage}: {}", body.trim()),
            None => format!("{stage}: {issue}"),
        };
    }
    let weakest = if worst.is_empty() { String::new() } else { format!(". The weakest: {}", worst.trim()) };
    task["checked"] = format!("{checked}{weakest}").into();
    // For the worker of the next stage only; the next verdict takes it away.
    let here: Vec<&str> = worst.split(';').map(str::trim).filter(|each| has_match(&task) && place(&stages, each).is_none_or(|at| stages[at] == further)).collect();
    task["named"] = if further.is_empty() { String::new() } else { here.join("; ") }.into();
    task["judged"] = task.list("landed").len().into();
    event(book, "judged", json!({"task": id, "yes": yes}));
    if yes && looks {
        let mut standard: Vec<Value> = book.list("standard").iter().filter(|each| each[0].as_i64() != Some(id)).cloned().collect();
        standard.push(json!([id, task["after"]["pictures"][0]]));
        standard.drain(..standard.len().saturating_sub(3));
        book["standard"] = standard.into();
    }
    let mut first = false;
    if !further.is_empty() {
        let ended = if form_passed { "All before its material and light is right: the form passed.".into() } else { format!("All before {further} is right. Now {further}.") };
        crate::parts::go_on(&mut task, ended);
        if let Some(last) = task.list_mut("tries").last_mut() {
            last["passed_stage"] = (2 * stage + if form_passed { 1 } else { 2 }).into();
        }
        first = true;
    } else if yes {
        task["issues"] = json!([]);
        task["still"] = json!([]);
        crate::parts::judged(&mut task, if next_part { more } else { "" });
        if task.is("see") {
            task["state"] = "queued".into();
            task["passed"] = true.into();
            task["queued"] = now().into();
            task["see"] = "".into();
        } else if crate::parts::landed(&mut task) {
            first = true;
        } else {
            task["state"] = "accepted".into();
            task["told"] = false.into();
            super::repo::closed(&mut task);
        }
    } else {
        if crate::workflows::numbered_good(&task) && !task.is("good_no") {
            task["good_no"] = now().into();
        }
        // In a list of faults, what has no issue lands now.
        let passed = if missing.is_empty() && stages.is_empty() && task.is("see") { crate::faults::passed(&task, &issues) } else { Vec::new() };
        if !issues.is_empty() && missing.is_empty() {
            let failed = format!("the judge said: {}", issues.join("; "));
            // A stage that passed is progress too.
            let passed_stage = !stages.is_empty() && task.int("stage") as usize == stage && refused_before(&task) && passed_last(&task);
            let closer = if closer.is_empty() && passed_stage { "the stage before it passed" } else { closer };
            // The worst was there last time too: other settings did not do it, so nearer or not, it is a failure.
            let again = issues.first().is_some_and(|issue| returned(issue));
            let way = way(&task);
            let branch = if task.is("see") {
                super::repo::git(caller, &["rev-parse", &format!("refs/heads/agent-work/{id}")], &repo.home)?
            } else {
                String::new()
            };
            task.list_mut("issues").push(issues.clone().into());
            if let Some(last) = task.list_mut("tries").last_mut().filter(|_| passed.is_empty()) {
                last["failed"] = failed.into();
                last["handed_branch"] = branch.into();
                last["again"] = again.into();
                last["way"] = way.into();
                if !closer.is_empty() {
                    last["closer"] = closer.into();
                }
            }
            keep_last(repo, &mut task)?;
        } else if !issues.is_empty() {
            task.list_mut("issues").push(issues.clone().into());
        }
        if !passed.is_empty() {
            crate::faults::split(&mut task, passed, &issues);
        } else {
            task["state"] = "open".into();
            task["see"] = "".into();
            task["finished"] = "".into();
            if missing.is_empty() {
                first = !crate::parts::slowed(&mut task, false);
            }
        }
    }
    *find_mut(book, id)? = task.clone();
    if !yes && task.is("group") {
        crate::group::failed(book, id)?;
    }
    keep_finds(book, id, finds);
    crate::outline::judged(book, &task, stage);
    if first {
        first_in_line(book, id);
    }
    if !missing.is_empty() {
        tool_first(book, id, &missing.join(" "))?;
    }
    page(repo, book)?;
    Ok((None, changed))
}

/// What the judge said of the tries before this one.
fn before(task: &Value) -> impl DoubleEndedIterator<Item = &Value> {
    let tries = task.list("tries");
    tries[..tries.len().saturating_sub(1)].iter()
}

fn refused_before(task: &Value) -> bool {
    before(task).any(|each| each.str("failed").starts_with("the judge said"))
}

/// Whether the last verdict before this one passed a stage.
fn passed_last(task: &Value) -> bool {
    before(task)
        .rev()
        .find(|each| each.str("failed").starts_with("the judge said") || each.str("ended").starts_with("All before "))
        .is_some_and(|each| each.str("failed").is_empty())
}

/// The pictures of the try that was just refused, kept for the next judge to put beside the new ones: those, and no older.
fn keep_last(repo: &Repo, task: &mut Value) -> Result<()> {
    for old in task.strs("last_pictures") {
        let _ = std::fs::remove_file(old);
    }
    let shown = task["after"].strs("pictures").join(" ");
    let kept = keep_pictures(repo, &shown, &repo.home, &format!("{}-last", task.id()), &|_| true)?;
    task["last_pictures"] = kept.into();
    Ok(())
}

/// The word before the colon at the start of an issue, in small letters.
fn named(issue: &str) -> String {
    match issue.split_once(':') {
        Some((word, _)) if !word.is_empty() && word.chars().all(|c| c.is_alphanumeric() || c == '_') => word.to_lowercase(),
        _ => String::new(),
    }
}

fn issue_body<'a>(stages: &[&str], issue: &'a str) -> &'a str {
    issue.split_once(':').filter(|(head, _)| stages.iter().any(|stage| head.eq_ignore_ascii_case(stage))).map_or(issue, |(_, body)| body.trim_start())
}

/// The stage that an issue names. `broke: outline:` is damage to an approved stage: it goes back there.
pub(crate) fn place(stages: &[&str], issue: &str) -> Option<usize> {
    let name = named(issue);
    let at = |name: &str| stages.iter().position(|stage| stage.eq_ignore_ascii_case(name));
    at(&name).or_else(|| {
        matches!(name.as_str(), "broke" | "said" | "wish" | "match" | "tool")
            .then(|| issue.split_once(':').and_then(|(_, rest)| at(&named(rest.trim_start()))))
            .flatten()
    })
}

/// Whether an issue belongs to a stage after this one, and so to nobody who works or judges there: it is found again.
pub(crate) fn later(stages: &[&str], stage: usize, issue: &str) -> bool {
    place(stages, issue).is_some_and(|at| at > stage) || named(issue) == "wish" && stage + 1 < stages.len()
}

pub(crate) fn last_issues(task: &Value) -> impl Iterator<Item = &str> {
    let last = task.list("issues").last().or_else(|| task.get("still")).and_then(Value::as_array);
    last.into_iter().flatten().filter_map(Value::as_str)
}

/// What is still to be fixed at this stage, also after the user's last words.
pub(crate) fn to_fix(task: &Value) -> Vec<&str> {
    let (stages, stage) = (names(task), task.int("stage") as usize);
    last_issues(task).filter(|issue| !later(&stages, stage, issue)).collect()
}

/// The number of the stage these issues belong to. Later ones wait, so nobody works on details while the whole is wrong.
fn first_wrong(stages: &[&str], issues: &[String], few: bool) -> Result<Option<usize>> {
    let mut found: Vec<usize> = issues.iter().filter_map(|issue| place(stages, issue)).collect();
    found.sort_unstable();
    found.dedup();
    if found.len() > 1 {
        return stop(format!("Name only the `{}:` issues now. Later ones wait until that is right. Answer again without them.", stages[found[0]]));
    }
    if few && issues.iter().filter(|issue| issue_kind(stages, issue) == "match").count() > 3 {
        return stop("Name the three largest only, the largest first. The next look finds what is left. Answer again.");
    }
    Ok(found.first().copied())
}

/// How many finds one task takes before the next begins.
const FINDS: usize = 12;

/// Keep the same list for verdicts and for work handed in while judges are off.
pub(crate) fn keep_finds(book: &mut Value, id: i64, mut finds: Vec<String>) {
    finds.sort_by_key(|issue| find_order(issue));
    for issue in finds.iter().map(|issue| issue.trim()).filter(|issue| !issue.is_empty()) {
        let entry = format!("{issue} (seen at task {id})");
        if book.list("tasks").iter().any(|task| task.strs("finds").contains(&entry.as_str())) {
            continue;
        }
        let at = book.list("tasks").iter().position(|task| task.is("finds") && task.str("state") == "open" && !task.is("tries") && task.list("finds").len() < FINDS);
        let own = match at {
            Some(at) => &mut book["tasks"][at],
            None => new_task(book, "Small things that judges saw beside what they judged", "", false, json!({"kind": "fix", "name": "Small finds of the judges", "finds": []})),
        };
        let kept = own.list_mut("finds");
        kept.push(entry.into());
        kept.sort_by_key(|each| find_order(each.as_str().unwrap_or("")));
        let listed: Vec<String> = own.strs("finds").iter().enumerate().map(|(at, each)| format!("{}. {each}", at + 1)).collect();
        own["brief"] = format!(
            "Goal: repair these small faults, each by itself, in one go.\nParts: {}\nNow: main may have changed, so look first. Gone already? Go on.\n\
             Good: each is gone where it was seen, and nothing around it changed.\nKeep: one that turns out large, leave it out and say so.",
            listed.join("\n")
        ).into();
    }
}

/// From here on it is about the project's own wishes and the papers, not about what people meet.
const OWN: u8 = 2;

/// Damage first, then what people meet, then the project's own wishes, and paper last.
fn find_order(issue: &str) -> u8 {
    match named(issue.trim()).as_str() {
        "broke" => 0,
        "proof" | "evidence" | "sources" | "wording" | "measurement" | "tests" => OWN + 1,
        "rule" | "good" => OWN,
        _ if issue.trim_start().starts_with("good ") => OWN,
        _ => 1,
    }
}

/// The digits an issue begins with.
fn digits(issue: &str) -> &str {
    &issue[..issue.len() - issue.trim_start_matches(|c: char| c.is_ascii_digit()).len()]
}

fn has_match(task: &Value) -> bool {
    task.is("photos") || !super::real::matched(task).is_empty() || in_parts(task)
}

fn issue_kind(stages: &[&str], issue: &str) -> String {
    let body = issue_body(stages, issue);
    let kind = named(body);
    // On what has to match, a difference is one, however it is written down.
    match kind.as_str() {
        "broke" | "said" | "wish" | "match" | "tool" | "speed" | "trade" => kind,
        _ if find_order(body) >= OWN => kind,
        _ if named(issue) == "tool" => "tool".into(),
        _ => "match".into(),
    }
}

/// Any quote counts, whatever its capitals and marks: also one of what the user always wants.
fn quotes_user(book: &Value, task: &Value, issue: &str) -> bool {
    static QUOTES: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    // An apostrophe within a word opens no quote.
    let quotes = QUOTES.get_or_init(|| regex::Regex::new(r#""([^"]+)"|“([^”]+)”|`([^`]+)`|(?:^|[\s(:])'(.+?)'(?:$|[\s).,;:])|‘(.+?)’(?:$|[\s).,;:])"#).expect("a fixed pattern"));
    let plain = |text: &str| format!(" {} ", text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|each| !each.is_empty()).collect::<Vec<_>>().join(" "));
    let quoted: Vec<String> = quotes.captures_iter(issue).filter_map(|quote| Some(plain(quote.iter().skip(1).flatten().next()?.as_str()))).filter(|quote| !quote.trim().is_empty()).collect();
    let holds = |words: &str| {
        let words = plain(words);
        quoted.iter().any(|quote| words.contains(quote))
    };
    if crate::wishes::for_task(book, task).into_iter().any(holds) {
        return true;
    }
    task.strs("words").iter().enumerate().any(|(at, words)| {
        if words.starts_with(crate::add::MANAGER) || at == 0 && (task.is("planned_by") || task.is("finds")) {
            return false;
        }
        let words = if words.starts_with("Asked: ") {
            words.split_once("\nThe ").and_then(|(_, answer)| answer.strip_prefix("user answered: ")).unwrap_or_default()
        } else {
            words
        };
        holds(words) && task["user_words"].get(at.to_string()).is_none_or(|typed| typed.as_array().into_iter().flatten().filter_map(Value::as_str).any(holds))
    })
}

fn group_issue<'a, 'b>(book: &'a Value, task: &Value, issue: &'b str) -> Option<(&'a Value, &'b str)> {
    let (id, body) = issue.split_once(':')?;
    let id: i64 = id.trim().parse().ok()?;
    let member = find(book, id).ok().filter(|_| crate::group::included(task).any(|each| each == id))?;
    Some((member, body.trim_start()))
}

pub(crate) fn blocks(book: &Value, task: &Value, stages: &[&str], mut issue: &str) -> bool {
    if task.is("group") {
        return group_issue(book, task, issue).is_some_and(|(member, body)| blocks(book, member, &names(member), body));
    }
    if crate::faults::listed(task) && crate::faults::number(issue).is_some_and(|number| {
        task.list("faults").iter().any(|group| group.list("numbers").contains(&json!(number)))
    }) {
        let detail = issue[digits(issue).len()..].trim_start_matches(['.', ':', ')', ' ']);
        let claim = detail.split_once(" $ ").map_or(detail, |(claim, _)| claim);
        if (!claim.contains(':') || claim.starts_with("normal use:")) && claim.chars().any(char::is_alphanumeric) {
            return true;
        }
        issue = detail;
    }
    let body = issue_body(stages, issue);
    let detail = body.split_once(':').map_or(body, |(_, rest)| issue_body(stages, rest.trim_start()));
    if !detail.chars().any(char::is_alphanumeric) {
        return has_match(task) && tool_missing(issue);
    }
    match issue_kind(stages, issue).as_str() {
        "broke" => true,
        "said" | "wish" => quotes_user(book, task, body),
        "match" | "tool" => has_match(task),
        _ => has_match(task) && tool_missing(issue),
    }
}

/// A number may repeat a blocking issue, carrying its reason forward to the next look.
pub(crate) fn blocking(book: &Value, task: &Value, stages: &[&str], earlier: &[&str], issue: &str) -> Option<String> {
    let body = issue_body(stages, issue);
    let number = digits(body);
    let old = number.parse::<usize>().ok().and_then(|number| number.checked_sub(1)).and_then(|at| earlier.get(at));
    let continuation = old.filter(|_| stands_alone(&body[number.len()..]) && !crate::faults::listed(task));
    let Some(old) = continuation else {
        return blocks(book, task, stages, issue).then(|| {
            if let Some((_, rest)) = issue.split_once(':').filter(|(head, _)| head.eq_ignore_ascii_case("wish")) {
                format!("said:{rest}")
            } else {
                issue.into()
            }
        });
    };
    if !blocks(book, task, stages, old) || tool_missing(old) {
        return None;
    }
    let rest = body[number.len()..].trim_start_matches(|c: char| c.is_whitespace() || ".:)-".contains(c));
    let rest = if rest.is_empty() { "still wrong" } else { rest };
    let (old, command) = match crate::faults::command(old) {
        Some(command) => (old.rsplit_once(" $ ").map_or(*old, |(said, _)| said), Some(command)),
        None => (*old, None),
    };
    let (rest, command) = match rest.rsplit_once(" $ ") {
        Some((rest, command)) => (rest, Some(command)),
        None => (rest, command),
    };
    let command = command.map_or(String::new(), |command| format!(" $ {command}"));
    let rest = format!("{rest} (was: {old}){command}");
    let prefix = issue_kind(stages, old);
    let stage = place(stages, issue).or_else(|| place(stages, old));
    let stage = stage.map_or(String::new(), |at| format!("{}: ", stages[at]));
    Some(match prefix.as_str() {
        "broke" | "said" | "wish" => format!("{}: {stage}{rest}", if prefix == "wish" { "said" } else { &prefix }),
        _ => format!("{stage}{prefix}: {rest}"),
    })
}

/// Whether the number before this names an issue, and measures nothing.
fn stands_alone(after: &str) -> bool {
    after.is_empty() || after.starts_with(['.', ':', ')']) || after.trim_start().starts_with("still")
}

/// Whether an issue was named in the verdict before too.
fn returned(issue: &str) -> bool {
    issue.contains(" (was: ")
}

/// The numbers, in the list a worker reads, of the faults named twice in a row.
pub(crate) fn came_back(task: &Value) -> Vec<usize> {
    let listed = crate::faults::listed(task); // There the worker reads each by its fault's number.
    to_fix(task).iter().enumerate().filter(|(_, issue)| returned(issue)).map(|(at, issue)| crate::faults::number(issue).filter(|_| listed).map_or(at + 1, |number| number as usize)).collect()
}

/// The lines of `done` that say what is different for such a fault.
pub(crate) fn news(message: &str) -> Vec<&str> {
    let line = regex::Regex::new(r"(?i)\bnew\s*\d+\s*:[^\n;]*").expect("a fixed pattern");
    line.find_iter(message).map(|found| found.as_str().trim()).collect()
}

/// What was tried in the try that is judged now, short.
fn way(task: &Value) -> String {
    let message = task.str("message");
    let news = news(message);
    short(&if news.is_empty() { message.to_string() } else { news.join("; ") }, 80)
}

/// What a yes names for a later stage is kept for it.
fn carry(task: &mut Value, stages: &[&str], worst: &str) {
    let stage = task.int("stage") as usize;
    let new: Vec<String> = worst.split(';').map(str::trim).filter(|each| place(stages, each).is_some_and(|at| at >= stage)).map(String::from).collect();
    let mut kept: Vec<Value> = task.list("carried").to_vec();
    for each in new {
        if !kept.iter().any(|old| old.as_str() == Some(&each)) {
            kept.push(each.into());
        }
    }
    task["carried"] = kept.into();
}

/// What was carried to the stage it is at.
pub(crate) fn carried(task: &Value) -> Vec<&str> {
    let (stages, stage) = (names(task), task.int("stage") as usize);
    task.strs("carried").into_iter().filter(|each| place(&stages, each) == Some(stage)).collect()
}

/// A piece that has to look real passes in two parts, its form and then its material and light, before the whole is begun.
pub(crate) fn in_parts(task: &Value) -> bool {
    let at = names(task).get(task.int("stage") as usize).copied();
    at == Some("tool") && super::real::matched(task).is_empty() && (task.is("photos") || task.strs("words").iter().any(|words| crate::people::real_in(words)))
}

/// What that means for the part it is at.
pub(crate) fn part_now(task: &Value) -> Option<&'static str> {
    in_parts(task).then(|| {
        if task.is("formed") {
            "The form of the piece passed: kept, and not judged again (damage is `broke:`). Now only its material and light, until it passes for a photo."
        } else {
            "Of the piece, only its form now, in one plain colour. Material and light come after that yes."
        }
    })
}

/// What a judge gets to see of a task.
pub fn evidence(task: &Value) -> String {
    let how = flow(task);
    let name = kind(task);
    let mut lines = vec![format!("TASK {} ({}). The user said:", task.id(), if name.is_empty() { "no kind" } else { &name })];
    lines.extend(task.strs("words").iter().map(|words| format!("  {}", words.replace('\n', "\n  "))));
    if task.strs("words").iter().any(|words| words.starts_with(crate::add::MANAGER)) {
        lines.push("  (Manager notes are marked above.)".into());
    }
    if task.is("brief") {
        lines.push("  Brief:".into());
        lines.push(format!("    {}", of_stage(task).replace('\n', "\n    ")));
    }
    if let Some((stage, what)) = how.stages.get(task.int("stage") as usize) {
        lines.push(format!("  NOW, and only this: {}. {what}", stage.to_uppercase()));
        lines.extend(part_now(task).map(|part| format!("  {part}")));
        if task.int("stage") as usize + 1 == how.stages.len() {
            lines.push("  The last stage: hold the result against every word the user said.".into());
        }
    }
    lines.extend(carried(task).iter().map(|each| format!("  Named before for this stage, check it: {each}")));
    let landed = task.strs("landed");
    if !landed.is_empty() {
        lines.push(format!("  On main, oldest first. See all of it: git show {}", landed[landed.len().saturating_sub(10)..].join(" ")));
    }
    if task.is("see") {
        lines.push(format!("  Not built and not on main yet. See all of it: {}", task.str("see")));
        lines.push(format!("  To run it: F=$(mktemp -d) && git archive agent-work/{} | tar -x -C $F   and delete that folder after", task.id()));
    }
    let judged = task.int("judged") as usize;
    if 0 < judged && judged < landed.len() {
        lines.push(format!("  New since the last verdict: git show {}", landed[judged..].join(" ")));
    }
    if task.is("built_on") {
        lines.push("  Its parts, or what it waited for. What the user said there counts here too:".into());
        lines.extend(task.strs("built_on").iter().map(|part| format!("    {part}")));
    }
    // What it names in the scratch folder is gone by now, so it is named where it is kept.
    let mut claimed = task.str("message").to_string();
    let mut report: Vec<(&str, &str)> = task.list("report").iter().filter_map(|each| Some((each[0].as_str()?, each[1].as_str()?))).collect();
    report.sort_by_key(|each| std::cmp::Reverse(each.0.len()));
    for (name, kept) in report {
        claimed = claimed.replace(name, kept);
    }
    lines.push(format!("  Claimed: {}", short(&claimed, if how.result == "words" { crate::show::CUT } else { 1000 })));
    if !came_back(task).is_empty() {
        let new = news(&claimed);
        lines.push(format!("  Came twice in a row. Check what changed: {}", if new.is_empty() { "nothing".into() } else { short(&new.join("; "), 500) }));
    }
    lines.extend(crate::doubles::evidence(task));
    lines.extend(crate::faults::evidence(task));
    let matched = super::real::matched(task);
    if !matched.is_empty() {
        lines.push(format!("  Reference, to match, small details too: {}", matched.join(" ")));
        lines.push("  Ours beside it AND laid half see-through over a copy of it, same view and size, for EACH of these.".into());
        match crate::outline::at(task) {
            Some(at) if task.int("stage") as usize == at => lines.push(format!("  A yes says per view ({}): \"1: silhouette, proportions, curves, gaps, transitions: ...\"", matched.len())),
            Some(at) if task.int("stage") as usize > at => lines.push(format!("  A moved outline is `{}:`.", how.outline)),
            _ => {}
        }
    }
    lines.extend(pictures_of(task).iter().map(|line| format!("  {line}")));
    lines.extend(crate::layout::evidence(task));
    if task.is("apart") && crate::outline::at(task).is_none() {
        lines.push("  Set apart: check the matched thing against how it looked before.".into());
    }
    let finish = how.stages.is_empty() || task.int("stage") as usize + 1 == how.stages.len() || task.int("stage") == 0 && task.is("formed");
    if task.is("photos") && finish {
        lines.push("  First: is that really a photo of such a thing? A drawing or a render is a `tool:` issue. Then ours beside it for ONE second: would a stranger know which of the two is not real? Then it is a no, and say what gave it away.".into());
    }
    if task.is("proof") {
        lines.push(format!("  Proof: {}", task.str("proof")));
    }
    for (label, key) in [("Before", "before"), ("After", "after")] {
        if task.is(key) {
            let shown = &task[key];
            lines.push(format!("  {label}: exit {} {}", shown.text("code"), shown.strs("pictures").join(" ")));
            lines.push(tail(shown.str("text"), 12));
        }
    }
    let (before, after) = (&task["before"], &task["after"]);
    if task.is("gains") {
        lines.push("  Parts of this task landed before. Judge this one; what is left comes after it.".into());
    }
    if task.is("measure") {
        lines.push("  Measured by the program, main against this work:".into());
        lines.extend(task["measure"].str("table").lines().map(|line| format!("    {line}")));
    } else if task.is("proof") && !task.is("before") {
        lines.push("  Nobody showed how it was before. Is this proof really about what the user said?".into());
    } else if task.is("proof") && after.is("pictures") && !before.is("pictures") {
        lines.push("  No picture shows how it was before. Changed in place? Save the old one and look at it: git show COMMIT~1:FILE > /tmp/before.png (or its own ending)".into());
    }
    if before.is("late") && !task.is("measure") {
        lines.push("  `Before` was taken after the work had begun, so it proves nothing. Look at how it was yourself: git show COMMIT~1:FILE".into());
    }
    if before.is("live") {
        lines.push(format!("  `Before` already had live edits, by this worker or by others: {}", before.strs("live").join(", ")));
    }
    if task.is("shaky") {
        lines.push("  The proof failed first, and then passed on the same files. Run it several times.".into());
    }
    if task.is("mixed") {
        lines.push("  It may hold commits from before the task began. Did the user ask for those?".into());
    }
    let both: Vec<&str> = task.get("kept_both").and_then(Value::as_object).into_iter().flatten().map(|(name, _)| name.as_str()).collect();
    if !both.is_empty() {
        lines.push(format!("  These also hold others' edits from before the task, in the same lines. Those are no issue: {}", short(&both.join(", "), 300)));
    }
    if task.is("claimed_with") {
        let with: Vec<String> = task.list("claimed_with").iter().map(Value::to_string).collect();
        lines.push(format!("  The manager let it take live files whole, with what tasks {} may have left in them. That is no issue.", with.join(", ")));
    }
    if task.is("changed_proof") {
        let old = task.strs("changed_proof");
        lines.push(format!("  The proof was changed during the work. It was: {}", old[old.len().saturating_sub(3)..].join("; ")));
    }
    // A result in words is meant to change no file.
    if task.is("empty") && how.result != "words" {
        lines.push("  NO FILE WAS CHANGED in this round. Was it already right, or was the work done in the wrong place?".into());
    }
    if task.is("left_out") {
        lines.push(format!("  Not on main, as git ignores them or the check or proof wrote them: {}. Does anything need them?", task.strs("left_out").join(", ")));
    }
    if task.is("unchecked") {
        lines.push(format!("  {}", task.text("unchecked")));
    }
    if task.is("left") {
        lines.push(format!("  The worker says these unsaved files are not part of it: {}. Is something missing?", task.strs("left").join(", ")));
    }
    if task.is("check_changed") {
        lines.push(format!("  It changes how all work is checked: {}. Check whether it can now lose work or let breakage through.", task.strs("check_changed").join(", ")));
    }
    if refused_before(task) {
        let last = task.strs("last_pictures").join(" ");
        let beside = if last.is_empty() { String::new() } else { format!(" Its pictures: {last}") };
        lines.push(format!(
            "  Beside the last try: clearly nearer to what is wanted? Then add to a no: --closer \"WHAT is better\". Fewer words, new paperwork, another camera or a fault swapped for another as large is not.{beside}"
        ));
    }
    let issues = to_fix(task);
    if !issues.is_empty() && task.is("issues") {
        lines.push(if how.stages.is_empty() { "  Issues last time. Check that each is gone:" } else { "  Issues last time:" }.into());
        let listed = crate::faults::listed(task);
        lines.extend(issues.iter().enumerate().map(|(n, issue)| if listed { format!("    {issue}") } else { format!("    {}. {issue}", n + 1) }));
    } else if !issues.is_empty() {
        lines.push("  Issues before the user's last words. Check these too:".into());
        lines.extend(issues.iter().map(|issue| format!("    - {issue}")));
    }
    lines.retain(|line| !line.is_empty());
    lines.join("\n")
}
