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
use super::repo::{beside, dearest, event, find, find_mut, first_in_line, follow, git_fine, me, model, new_task, notes, now, opened, quote, short, unopened, Fields, Repo, PAGE};
use super::results::page;
use super::workflows::{by_look, of_stage, pictured, to_match, ORDER};
use super::workflows::{always, flow, judge_research, kind, names, Flow};
use super::wishes::for_judge;
use super::{stop, usage, Args, Result};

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
        if taken.iter().any(|task| flow(task).stages.is_empty()) {
            names.push("judge plain".into());
        }
        if taken.iter().any(by_look) {
            names.push("judge look".into());
        }
        names.extend(taken.iter().filter(|task| pictured(task)).map(|task| format!("judge pictured {}", to_match(task))));
        if taken.iter().any(|task| by_look(task) && crate::workflows::numbered_good(task)) {
            names.push("judge pictured Good".into());
        }
        if taken.iter().any(|task| task.is("issues") && !to_match(task)) {
            names.push("judge again".into());
        }
        names.extend(taken.iter().map(|task| format!("judge kind {} {}", kind(task), to_match(task))));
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
    if git_fine(caller, &["cat-file", "-e", &format!("{}:{PAGE}", repo.main)], &repo.home)?.status.success() {
        caller.say(format!("Work that breaks the rules in {PAGE} is a no. {}\n", follow()));
    }
    let mut researched = HashSet::new();
    for task in &waiting {
        let mut shown = evidence(task);
        if let Some(text) = judge_research(task).filter(|text| !researched.insert(text.clone())) {
            shown = shown.replace(&text, "  What is said above on research counts for this task too.");
        }
        caller.say(shown);
        if let Some(wish) = crate::parts::for_judge(task) {
            caller.say(format!("  {wish}"));
        }
        if task.str("fault") == "main fails" {
            caller.say(format!(
                "  It repairs a failing {}, and a part counts: yes when what it changes is right and breaks or weakens nothing. That {0} still fails, or did so before this change, is no issue: what is left comes back by itself.",
                repo.main
            ));
        }
        if !task.is("enough_left") && seen(task) {
            let others = beside(&book, task);
            if !others.is_empty() {
                caller.say(format!(
                    "  Accepted here before: {}\n  Open these too. Ours has to look as if the same hand made it for the same place: same light, scale, materials, colours and care. Does it stand out? Then it is a no: \"wish: ...\"",
                    others.join(" ")
                ));
            }
        }
        caller.say("");
    }
    let mut kinds: Vec<(String, &Flow, bool)> = Vec::new();
    for task in waiting.iter().filter(|task| !task.is("enough_left")) {
        let name = kind(task);
        let few = to_match(task);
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
            let listed: Vec<String> = how.stages.iter().map(|(name, _)| format!("\"{name}: ...\"")).collect();
            let many = match (few, waiting.iter().any(|task| kind(task) == name && crate::workflows::numbered_good(task))) {
                (true, true) => "Name the three largest picture mismatches at most, plus every failed Good line",
                (true, false) => "Name the three largest issues of that one stage at most",
                (false, _) => "Name EVERY issue of that one stage now, as one you leave out cannot hold it back later",
            };
            caller.say(format!(
                "  - It is made in stages, from large to small: {}. Look only at the one named above as NOW, and at whether an earlier one broke (\"broke: ...\", damage by this change, at any time). \
                 {many}, the largest first, each with where and how much; one from last time: its number after the stage, \"part: 2. ...\". \
                 Nothing of a later stage: `yes` means that this stage is right, and you are asked again after the next one. A fault for a later one goes with the yes: --worst \"STAGE: WHAT; ...\", and reaches it.",
                listed.join(", ")
            ));
        }
        caller.say("");
    }
    if !had.contains("judge") && waiting.iter().any(|task| !always(&kind(task)).is_empty()) {
        caller.say("Is there a second system now for a job that one did already, or is much paid for what nobody could notice? Then it is a no. A difference that nobody could notice (5 %) is no issue.\n");
    }
    let staged = |task: &Value| !flow(task).stages.is_empty();
    if waiting.iter().any(|task| task.is("issues") && !staged(task) && to_match(task)) {
        caller.say("Is there a list of issues from last time, and are there no stages? Begin each issue you still see with its number there, and new damage with `broke:`.\n");
    }
    if !had.contains("judge again") && waiting.iter().any(|task| task.is("issues") && !task.is("enough_left") && !to_match(task) && !only_proof(task)) {
        caller.say("Issues listed from last time? Then only those still there (each with its number first) and new damage that people meet in normal use (`broke: ...`) are a no. All else you see: --left \"WHAT, WHERE; ...\" with your yes or no. It is kept and holds nothing back.\n");
    }
    for task in waiting.iter().filter(|task| task.is("fresh") && !to_match(task)) {
        caller.say(format!("Task {}: the user said more since its last look. Not done as they said? That is a no too: `said: ...`, with the stage behind it where it has stages.\n", task.id()));
    }
    if !had.contains("judge") && waiting.iter().any(|task| task.is("proof")) {
        caller.say("Only the proof wrong? Begin each issue `proof:`.\n");
    }
    if !had.contains("judge look") && waiting.iter().any(by_look) {
        caller.say("Speed, memory and timing come after the look: while a fault of the look is open, name no issue about them or a missing measurement. Under 5 % against main is never an issue, also where main misses a target.\n");
    }
    for few in [true, false] {
        let looked_first: Vec<String> = waiting.iter().filter(|task| !task.is("enough_left") && pictured(task) && to_match(task) == few && !crate::workflows::numbered_good(task)).map(|task| task.id().to_string()).collect();
        if looked_first.is_empty() || had.contains(&format!("judge pictured {few}")) {
            continue;
        }
        let (many, rest) = match few {
            true => ("Name three issues at most, all of the first step in that order that is not right yet, the worst first", "Later steps wait, and may be named then."),
            false => ("Name EVERY issue of its look now, as one you leave out cannot hold it back later, the worst first", "Speed waits for the look: `speed: ...`, once."),
        };
        caller.say(format!(
            "Task {}, judged by its look: hold it against every word they said. Order: {ORDER}. {many} \
             (how much of the screen it fills x how often people see it x how wrong it looks). {rest}\n",
            looked_first.join(", ")
        ));
    }
    let plain: Vec<String> = waiting.iter().filter(|task| !task.is("enough_left") && !staged(task) && !pictured(task) && !crate::workflows::numbered_good(task)).map(|task| task.id().to_string()).collect();
    if !plain.is_empty() && !had.contains("judge plain") {
        caller.say(format!(
            "Task {}, without stages: hold it against every word they said, then look for what the change could have broken. Find EVERY issue now, as one you leave out cannot be raised later.\n",
            plain.join(", ")
        ));
    }
    let numbered: Vec<String> = waiting.iter().filter(|task| !task.is("enough_left") && by_look(task) && crate::workflows::numbered_good(task)).map(|task| task.id().to_string()).collect();
    if !numbered.is_empty() && !had.contains("judge pictured Good") {
        caller.say(format!("Task {}, judged by its look: hold it against every word they said. Order: {ORDER}. Name visual faults as `match:` or `seen:`, largest first. Speed waits for the look.\n", numbered.join(", ")));
    }
    if waiting.iter().any(|task| kind(task) == "plan") && !had.contains("judge kind plan") {
        caller.say(
            "A plan: what one command repairs, repair yourself, then say yes and name it in --checked. A missing wait: agent task after ID OTHER... --needs \"WHAT\" (name all it waits for). \
             A brief that is wrong, repeats another task or misses a rule: agent task brief ID - <<'EOF' (the whole new brief). No is for what needs the planner: something asked for is missing, or the work is cut wrong.\n",
        );
    }
    // The program sees what was opened, where the app keeps a session file and the result is no picture.
    let asked = notes(caller).is_empty() || waiting.iter().any(by_hand);
    let checked = if asked { " --checked \"everything you looked at\"" } else { "" };
    if had.contains("judge") {
        caller.say(format!("  agent task judge ID yes|no ...{checked}"));
    } else {
        caller.say("Long runs were made by the computer: read them, try only single things, never a whole check, test run or measurement again.\n");
        caller.say(format!(
            "You are the last one who looks before the user does. Be their critic: open the change{}, and the proof. Then, once per task:\n\
             \x20 agent task judge ID yes{checked}\n\
             \x20 agent task judge ID no \"issue\" \"issue\" \"issue\"{checked}\n\
             No tool here can make it well and cheaply? One issue: \"TOOL MISSING: what it must be able to do, what was tried, what it cost\". Brute force counts, good look or not.\n\
             Not an issue: taste, extra wishes, and problems that were there before.\n\
             Missing only on paper while the result can be judged without it? Say yes and name it: --worst \"WHAT\".",
            if asked { "" } else { " (the program records that)" }
        ));
    }
    if waiting.iter().any(|task| !task.is("enough_left") && seen(task)) && !had.contains("judge picture") {
        caller.say(
            "But in a finished PICTURE everything counts, whoever made it and however long it has been there, as the user sees all of it. Does anything in it go against what the user always wants, or look cheaper than the reference? \
             Then it is a no: \"wish: WHAT, WHERE\". The right change in a bad picture is a no. \"Better than before\" is a no. When in doubt it is a no.\n\
             A yes to a finished picture also names the weakest thing in it: --worst \"what gives it away first, and why the user would still accept it\"",
        );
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
    let (id, refused, said, reworded, left) = repo.change(|book| {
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
            said = answer(repo, book, id, args)?;
        }
        let who = me(caller, book);
        let left = book
            .list("tasks")
            .iter()
            .filter(|each| each.str("state") == "judging" && !agreed(&who, each) && (!looked(each) || each["looked_by"].as_str() == Some(&who)))
            .count();
        Ok((id, refused, said, reworded, left))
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
    caller.say(format!("Task {id}: {}. {next}", args.verdict.as_deref().unwrap_or("")));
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
fn answer(repo: &Repo, book: &mut Value, id: i64, args: &Args) -> Result<Option<String>> {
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
    let yes = verdict == "yes";
    let since = task.list("tries").last().map_or(0.0, |each| each.num("at"));
    // Where there are no pictures, the program sees for itself what was opened.
    let checked = &if by_hand { checked.to_string() } else { looked_at(caller, &task, since, yes, checked)? };
    let closer = args.closer.as_deref().unwrap_or("").trim();
    if !closer.is_empty() && (yes || !refused_before(&task)) {
        return stop("`--closer` goes with a no only, on work a judge said no to before: it says what is better than then. Answer without it.");
    }
    let reference = task.strs("reference");
    let mut pictures = owned(&reference[reference.len().saturating_sub(6)..]);
    pictures.extend(owned(&task["after"].strs("pictures")));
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
    let issues: Vec<String> = args.issues.iter().map(|issue| issue.trim()).filter(|issue| !issue.is_empty()).map(String::from).collect();
    if (verdict == "no") == issues.is_empty() {
        return stop("`no` needs every issue, each in its own quotes. `yes` takes none: with an open issue it is a no.");
    }
    if task.is("enough_left") {
        return crate::parts::judge_enough(repo, book, task, checked, &issues);
    }
    // What no tool here can do is not for the next worker to repair: its tool is made first.
    let (missing, mut issues): (Vec<String>, Vec<String>) = issues.into_iter().partition(|issue| tool_missing(issue));
    for each in &missing {
        tool_described(each)?;
    }
    let stages: Vec<&str> = flow(&task).stages.iter().map(|(name, _)| name.as_str()).collect();
    let earlier: Vec<String> = if task.is("issues") { to_fix(&task).into_iter().map(String::from).collect() } else { Vec::new() };
    let is_wish = |issue: &String| issue.get(..5).is_some_and(|start| start.eq_ignore_ascii_case("wish:"));
    let wished: Vec<String> = issues.iter().filter(|issue| is_wish(issue)).cloned().collect();
    let looks = seen(&task);
    if !wished.is_empty() && !looks {
        return stop("`wish:` is for finished pictures. This one is not at its last stage, or has no picture. Name what is wrong in another way.");
    }
    if yes && looks && worst.trim().chars().count() < 20 {
        return stop(
            "Look once more, as someone who wants to prove that it is not good enough. What is the weakest thing in the picture? Would the user be angry to see it? Then it is a no. \
             Else the same yes with: --worst \"WHAT, and why the user would still accept it\"",
        );
    }
    issues.retain(|issue| !wished.contains(issue));
    let waits = crate::outline::waiting(book, &task);
    if !waits.is_empty() {
        let waits: Vec<String> = waits.iter().map(i64::to_string).collect();
        return stop(format!("Task {id} waits for the outline of task {} to be approved. Judge it after that; say nothing of it now.", waits.join(", ")));
    }
    if !args.fixes.is_empty() {
        if !yes || flow(&task).result != "words" {
            return stop("`--fix` goes with a yes on a result in words. A correction that changes the advice is no small one: that is a no.");
        }
        crate::answer::correct(&mut task, &args.fixes)?;
    }
    let trades: Vec<String> = issues.iter().filter(|issue| stages.is_empty() && crate::faults::is_trade(issue)).cloned().collect();
    if trades.len() > 1 {
        return stop("One question at a time: the largest trade first.");
    }
    let question = trades.first().map(|trade| crate::faults::trade(trade)).transpose()?;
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
    let first_good = first_good(&task);
    if first_good {
        check_good_verdict(&task, &stages, &issues, checked)?;
    }
    if yes && !stages.is_empty() {
        carry(&mut task, &stages, worst);
    }
    if yes && (looks || outline) && task.list("agreed").first().and_then(Value::as_u64).unwrap_or(0) != tries as u64 {
        task["agreed"] = json!([tries, me(caller, book)]);
        task["looked"] = Value::Null;
        task["checked"] = checked.as_str().into();
        keep_finds(book, &task, args);
        *find_mut(book, id)? = task;
        event(book, "agreed", json!({"task": id}));
        page(repo, book)?;
        return Ok(Some("Yours is the first yes. A second judge has to say yes too.".into()));
    }
    let mut further = "";
    let mut form_passed = false;
    let free = to_match(&task);
    if free && pictured(&task) && issues.iter().filter(|issue| !first_good || good_number(issue_body(&stages, issue)).is_none()).count() > 3 {
        return stop("Name three at most, the worst first, all of the first step that is not right. Answer again.");
    }
    let proof_only = !yes && wished.is_empty() && !issues.is_empty() && issues.iter().all(|issue| of_proof(issue));
    // Of a wrong proof the numbers say nothing.
    if !proof_only {
        crate::parts::handed(&mut task);
    }
    if !stages.is_empty() {
        let wrong = if issues.is_empty() || proof_only { None } else { first_wrong(&stages, &issues, free && !first_good)? };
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
    // Who saw a wrong proof has not seen the work yet: the look after it is a first one.
    if task.is("issues") && !free && !only_proof(&task) {
        let rest: Vec<String> = wished.iter().chain(&issues).filter(|issue| !trades.contains(issue) && !of_proof(issue)).cloned().collect();
        only_known(&task, &stages, &rest)?;
    }
    task["fresh"] = false.into();
    let strict = !stages.is_empty() || pictured(&task);
    let listed = crate::faults::listed(&task);
    for issue in issues.iter_mut().filter(|issue| !trades.contains(issue)) {
        *issue = in_full(&stages, issue, &earlier, strict, listed);
    }
    // What names no stage is of this one, and says so when it is read at another.
    for issue in issues.iter_mut().filter(|issue| !proof_only && !stages.is_empty() && place(&stages, issue).is_none()) {
        *issue = format!("broke: {}: {}", stages[task.int("stage") as usize], issue.split_once(':').map_or("", |(_, rest)| rest.trim()));
    }
    let issues: Vec<String> = wished.into_iter().chain(issues).collect();
    let weakest = if worst.is_empty() { String::new() } else { format!(". The weakest: {}", worst.trim()) };
    task["checked"] = format!("{checked}{weakest}").into();
    // For the worker of the next stage only; the next verdict takes it away.
    let here: Vec<&str> = worst.split(';').map(str::trim).filter(|each| place(&stages, each).is_none_or(|at| stages[at] == further)).collect();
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
        crate::parts::judged(&mut task, args.more.as_deref().unwrap_or("").trim());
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
        let issues: Vec<String> = issues.into_iter().filter(|issue| !trades.contains(issue)).collect();
        // Nothing but the question, or faults that pass, is no failed try.
        let undecided = !passed.is_empty() || question.is_some();
        if issues.is_empty() && missing.is_empty() {
        } else if missing.is_empty() {
            let failed = format!("the judge said: {}", issues.join("; "));
            // A stage that passed is progress too.
            let passed = !stages.is_empty() && task.int("stage") as usize == stage && refused_before(&task) && passed_last(&task);
            let closer = if closer.is_empty() && passed { "the stage before it passed" } else { closer };
            // The worst was there last time too: other settings did not do it, so nearer or not, it is a failure.
            let again = issues.iter().find(|issue| !is_wish(issue)).is_some_and(|issue| returned(issue));
            let way = way(&task);
            let branch = if task.is("see") {
                super::repo::git(caller, &["rev-parse", &format!("refs/heads/agent-work/{id}")], &repo.home)?
            } else {
                String::new()
            };
            task.list_mut("issues").push(issues.clone().into());
            if let Some(last) = task.list_mut("tries").last_mut().filter(|_| !undecided) {
                last["failed"] = failed.into();
                last["handed_branch"] = branch.into();
                last["proof_only"] = proof_only.into();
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
            task["trade"] = question.into();
        } else {
            task["state"] = "open".into();
            task["see"] = "".into();
            task["finished"] = "".into();
            first = question.is_none();
            if let Some(question) = question {
                crate::parts::ask(&mut task, &question);
            } else if missing.is_empty() {
                first = !crate::parts::slowed(&mut task, false);
            }
        }
    }
    *find_mut(book, id)? = task.clone();
    keep_finds(book, &task, args);
    crate::outline::judged(book, &task, stage);
    if first {
        first_in_line(book, id);
    }
    if !missing.is_empty() {
        tool_first(book, id, &missing.join(" "))?;
    }
    page(repo, book)?;
    Ok(None)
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

fn first_good(task: &Value) -> bool {
    if !crate::workflows::numbered_good(task) || task.is("enough_left") {
        return false;
    }
    let stages = names(task);
    !task.is("issues") || only_proof(task) || !stages.is_empty() && !to_fix(task).iter().any(|issue| place(&stages, issue) == Some(task.int("stage") as usize))
}

fn issue_body<'a>(stages: &[&str], issue: &'a str) -> &'a str {
    issue.split_once(':').filter(|(head, _)| stages.iter().any(|stage| head.eq_ignore_ascii_case(stage))).map_or(issue, |(_, body)| body.trim_start())
}

fn good_number(issue: &str) -> Option<usize> {
    let (number, words) = issue.split_once(':')?;
    if words.trim().is_empty() {
        return None;
    }
    number.strip_prefix("good ")?.parse().ok()
}

fn check_good_verdict(task: &Value, stages: &[&str], issues: &[String], checked: &str) -> Result<()> {
    if !issues.is_empty() && issues.iter().all(|issue| of_proof(issue)) {
        return Ok(());
    }
    let lines: Vec<_> = crate::workflows::good_now(task).collect();
    let mut failed = HashSet::new();
    let mut left = Vec::new();
    for issue in issues {
        let body = issue_body(stages, issue);
        if let Some(number) = good_number(body) {
            if !lines.iter().any(|(at, _)| *at == number) || !stages.is_empty() && place(stages, issue) != Some(task.int("stage") as usize) {
                return stop(format!("Good {number} is not a line of this stage, or needs the stage in front."));
            }
            failed.insert(number);
        } else if !of_proof(issue) && !matches!(named(issue).as_str(), "broke" | "said") && !matches!(named(body).as_str(), "seen" | "rule") && !(to_match(task) && named(body) == "match") {
            left.push(issue.as_str());
        }
    }
    if !left.is_empty() {
        return stop(format!("Outside Good, name breakage (`broke:`), the user's words (`said:`), a reference mismatch (`match:`), what people notice at once (`seen:`), or a broken project or standing rule (`rule:`). Other finds go in --left {}", quote(&left.join("; "))));
    }
    let passed: HashSet<_> = checked.split([';', '\n']).filter_map(|line| good_number(issue_body(stages, line.trim()))).collect();
    let missing: Vec<_> = lines.into_iter().filter(|(number, line)| crate::faults::command(line).is_none() && !failed.contains(number) && !passed.contains(number)).map(|(number, _)| number.to_string()).collect();
    if !missing.is_empty() {
        return stop(format!("Check every Good line. Missing {}. Say what passed in --checked \"good 1: WHAT; ...\" and name every failure in the no.", missing.join(", ")));
    }
    Ok(())
}

/// The stage that an issue names. `broke: outline:` is damage to an approved stage: it goes back there.
pub(crate) fn place(stages: &[&str], issue: &str) -> Option<usize> {
    let name = named(issue);
    let inner = if matches!(name.as_str(), "broke" | "said") { issue.split_once(':').map(|(_, rest)| named(rest.trim_start())) } else { None };
    let name = inner.unwrap_or(name);
    stages.iter().position(|stage| stage.eq_ignore_ascii_case(&name))
}

/// Whether an issue belongs to a stage after this one, and so to nobody who works or judges there: it is found again.
pub(crate) fn later(stages: &[&str], stage: usize, issue: &str) -> bool {
    place(stages, issue).is_some_and(|at| at > stage) || named(issue) == "wish" && stage + 1 < stages.len()
}

/// What is still to be fixed at the stage it is at now: of the judge's last no, or of the one before the user's last words.
pub(crate) fn to_fix(task: &Value) -> Vec<&str> {
    let last = task.list("issues").last().or_else(|| task.get("still")).and_then(Value::as_array);
    let (stages, stage) = (names(task), task.int("stage") as usize);
    last.into_iter().flatten().filter_map(Value::as_str).filter(|issue| !later(&stages, stage, issue)).collect()
}

/// The number of the stage these issues belong to. Later ones wait, so nobody works on details while the whole is wrong.
fn first_wrong(stages: &[&str], issues: &[String], few: bool) -> Result<Option<usize>> {
    let names: Vec<String> = issues.iter().map(|issue| place(stages, issue).map_or_else(|| named(issue), |at| stages[at].into())).collect();
    if let Some((_, odd)) = names.iter().zip(issues).find(|(name, _)| *name != "broke" && !stages.contains(&name.as_str())) {
        let listed: Vec<String> = stages.iter().map(|name| format!("`{name}:`")).collect();
        return stop(format!("Begin each issue with its stage, {} or `broke:`. Not so: {}", listed.join(", "), short(odd, 100)));
    }
    let mut found: Vec<usize> = names.iter().filter(|name| *name != "broke").filter_map(|name| stages.iter().position(|stage| stage == name)).collect();
    found.sort_unstable();
    found.dedup();
    if found.len() > 1 {
        return stop(format!("Name only the `{}:` issues now. Later ones wait until that is right. Answer again without them.", stages[found[0]]));
    }
    if few && issues.len() > 3 {
        return stop("Name the three largest only, the largest first. The next look finds what is left. Answer again.");
    }
    Ok(found.first().copied())
}

/// How many finds one task takes before the next begins.
const FINDS: usize = 12;

/// What a judge saw beside the verdict goes into one task for all of them, behind everything else, and not into one each.
/// With a yes, speed work keeps its own: what is left of it is its next part.
fn keep_finds(book: &mut Value, task: &Value, args: &Args) {
    let left = args.more.as_deref().unwrap_or("").trim();
    if left.is_empty() || kind(task) == "speed" && args.verdict.as_deref() == Some("yes") {
        return;
    }
    let new: Vec<String> = left.split(';').map(str::trim).filter(|each| !each.is_empty()).map(|each| format!("{each} (seen at task {})", task.id())).collect();
    let taken = |each: &Value| each.is("finds") && each.str("state") == "open" && !each.is("tries") && each.list("finds").len() < FINDS;
    let at = book.list("tasks").iter().position(taken);
    let own = match at {
        Some(at) => &mut book["tasks"][at],
        None => new_task(book, "Small things that judges saw beside what they judged", "", false, json!({"kind": "fix", "name": "Small finds of the judges", "finds": []})),
    };
    for each in new {
        let known = own.strs("finds").contains(&each.as_str());
        if !known {
            own.list_mut("finds").push(each.into());
        }
    }
    let listed: Vec<String> = own.strs("finds").iter().enumerate().map(|(at, each)| format!("{}. {each}", at + 1)).collect();
    own["brief"] = format!(
        "Goal: repair these small faults, each by itself, in one go.\nParts: {}\nNow: each was seen by a judge; main may have changed since, so look first. Gone already? Say so and go on.\n\
         Good: each is gone where it was seen, and nothing around it changed.\nKeep: nothing beyond these. One that turns out large: leave it out and say so.",
        listed.join("\n")
    )
    .into();
}

/// The digits an issue begins with.
fn digits(issue: &str) -> &str {
    &issue[..issue.len() - issue.trim_start_matches(|c: char| c.is_ascii_digit()).len()]
}

/// An issue with what shows the work, not with the work.
fn of_proof(issue: &str) -> bool {
    named(issue.trim_start_matches(|c: char| c.is_ascii_digit() || ". ".contains(c))) == "proof"
}

/// Whether the last no was to the proof alone.
pub fn only_proof(task: &Value) -> bool {
    let issues = to_fix(task);
    !issues.is_empty() && issues.into_iter().all(of_proof)
}

/// On a second look, only earlier issues and new damage count. So the list cannot grow round after round. Each stage has
/// a first look of its own, and so has the speed of what is judged by its look.
fn only_known(task: &Value, stages: &[&str], issues: &[String]) -> Result<()> {
    let earlier = to_fix(task);
    let stage = task.int("stage") as usize;
    if !stages.is_empty() && !earlier.iter().any(|was| place(stages, was) == Some(stage)) {
        return Ok(());
    }
    let (count, listed) = (earlier.len(), crate::faults::listed(task));
    let bare = |issue: &str| match issue.split_once(':') {
        Some((_, rest)) if place(stages, issue).is_some() || named(issue) == "wish" => rest.trim_start().to_string(),
        _ => issue.to_string(),
    };
    let speed = pictured(task) && !task.list("issues").iter().flat_map(|each| each.as_array().into_iter().flatten()).filter_map(Value::as_str).any(|was| named(was) == "speed");
    let known = |issue: &str| match listed {
        true => crate::faults::number(issue).is_some_and(|number| earlier.iter().any(|was| crate::faults::number(was) == Some(number))),
        false => {
            let bare = bare(issue);
            let number = digits(&bare);
            // `3 px too low` is no third issue.
            let alone = stages.is_empty() && !pictured(task) || stands_alone(&bare[number.len()..]);
            alone && number.parse::<usize>().is_ok_and(|number| (1..=count).contains(&number))
        }
    };
    let late: Vec<&str> = issues.iter().map(String::as_str).filter(|issue| named(issue) != "broke" && !(task.is("fresh") && named(issue) == "said") && !(speed && named(issue) == "speed") && !known(issue)).collect();
    if late.is_empty() {
        return Ok(());
    }
    let numbers = if listed { "of its fault".to_string() } else { format!("(1 to {count})") };
    stop(format!(
        "This is a second look. An earlier issue that is still there? Begin it with its number {numbers}. Did the new change \
         cause damage that people meet in normal use? Begin it with `broke:`. What is neither holds nothing back. Nothing else wrong? Then it is a yes. \
         Answer again, with this behind it:\n  --left {}",
        quote(&late.join("; "))
    ))
}

/// Whether the number before this names an issue, and measures nothing.
fn stands_alone(after: &str) -> bool {
    after.is_empty() || after.starts_with(['.', ':', ')']) || after.trim_start().starts_with("still")
}

/// `2 is still there` says nothing to the next worker, so add what 2 was. `strict`: the number stands alone, as `3 mm` does not.
/// In a list of faults the number is the fault's own, and stays. The command that shows an issue stays at the end.
fn in_full(stages: &[&str], issue: &str, earlier: &[String], strict: bool, listed: bool) -> String {
    let split = |text: &str| match crate::faults::command(text) {
        Some(command) => (text.rsplit_once(" $ ").map_or("", |(said, _)| said).to_string(), format!(" $ {command}")),
        None => (text.to_string(), String::new()),
    };
    let (said, now) = split(issue);
    let (head, body) = match said.split_once(": ") {
        Some((name, body)) if stages.iter().any(|stage| stage.eq_ignore_ascii_case(name)) => (&said[..name.len() + 2], body.trim_start()),
        _ => ("", said.as_str()),
    };
    let number = digits(body);
    let was = match listed {
        true => earlier.iter().find(|was| crate::faults::number(was) == crate::faults::number(body)),
        false => number.parse::<usize>().ok().and_then(|number| number.checked_sub(1)).and_then(|at| earlier.get(at)),
    };
    let after = &body[number.len()..];
    let alone = listed || stands_alone(after);
    let Some(was) = was.filter(|_| alone || !strict) else { return issue.to_string() };
    let (was, then) = split(was);
    let was = match was.split_once(": ") {
        Some((name, rest)) if listed && name == number || stages.iter().any(|stage| stage.eq_ignore_ascii_case(name)) => rest,
        _ => &was,
    };
    let rest = after.trim_start_matches(|c: char| c.is_whitespace() || ".:)-".contains(c));
    let start = if listed { format!("{number}: ") } else { head.to_string() };
    format!("{start}{} (was: {was}){}", if rest.is_empty() { "still wrong" } else { rest }, if now.is_empty() { then } else { now })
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
        lines.push("  (The manager's words help the worker. Alone they are no reason for a no.)".into());
    }
    if task.is("brief") {
        let later = if how.stages.is_empty() { "" } else { ", or it belongs to a later stage" };
        if first_good(task) {
            let form = names(task).get(task.int("stage") as usize).map_or(String::new(), |stage| format!("{stage}: "));
            let matched = if to_match(task) { format!(", `{form}match:` for reference differences") } else { String::new() };
            lines.push(format!("  Check every Good line. Commands passed. --checked `good N: WHAT` for other passes. Name every failure as `{form}good N: WHAT`. Else `broke:`, `said:`/`wish:`, `{form}seen:` (obvious in use){matched}, or `{form}rule:` (project or standing rules). Other finds: --left."));
            if how.stages.is_empty() && !pictured(task) {
                lines.push("  Look for what the change could have broken.".into());
            }
        } else if crate::workflows::numbered_good(task) {
            lines.push("  Brief:".into());
        } else {
            lines.push(format!("  Brief (a part missing without good reason is an issue, unless the user's words say otherwise{later}):"));
        }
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
        lines.push(format!("  Came twice in a row, so other settings of the same way are a no. Said to be new, check it: {}", if new.is_empty() { "nothing".into() } else { short(&new.join("; "), 500) }));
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
        lines.push("  Set apart: a matched thing looks as before. A change of its form or look is a no.".into());
    }
    let finish = how.stages.is_empty() || task.int("stage") as usize + 1 == how.stages.len() || task.int("stage") == 0 && task.is("formed");
    if task.is("photos") && finish {
        lines.push("  First: is that really a photo of such a thing? A drawing or a render is a `tool:` issue. Then ours beside it for ONE second: would a stranger know which of the two is not real? Then it is a no, and say what gave it away.".into());
    }
    lines.extend(judge_research(task).filter(|_| !task.is("scope")));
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
    if !task.is("proof") && !(task.is("empty") && how.result == "words") {
        lines.push("  No proof was given. Look at the change itself, and run it if you can.".into());
    }
    if task.is("check_changed") {
        lines.push(format!("  It changes how all work is checked: {}. Reject it if checking became weaker.", task.strs("check_changed").join(", ")));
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
