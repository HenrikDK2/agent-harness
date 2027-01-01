//! A proven part lands at once, and the same task goes on with what is left. Landing and going on are for any kind;
//! when something is left that is worth it, each kind says for itself.

use serde_json::{json, Value};

use super::repo::{closed, event, find_mut, git_fine, names, new_task, now, short, Fields, Repo};
use super::{stop, Result};

/// What a line of the worker's words says behind `Left:`, `Tried:` or `Wish:`, with the lines under it.
fn said(message: &str, name: &str) -> String {
    let heads = ["Left:", "Tried:", "Wish:"];
    let mut lines = message.lines().skip_while(|line| !line.trim_start().starts_with(name));
    let Some(first) = lines.next() else { return String::new() };
    let mut found = vec![first.trim_start()[name.len()..].trim()];
    found.extend(lines.map(str::trim).take_while(|line| !line.is_empty() && !heads.iter().any(|head| line.starts_with(head))));
    found.retain(|line| !line.is_empty());
    found.join("; ")
}

/// What the worker says is still missing.
pub(crate) fn left_over(message: &str) -> Option<String> {
    Some(said(message, "Left:")).filter(|left| !nothing(left))
}

fn nothing(left: &str) -> bool {
    let left = left.to_lowercase();
    left.is_empty() || left.starts_with("nothing") || left.starts_with("none")
}

/// How much the best number got better, as a part of what it was. Not measured is nothing gained.
fn gain(task: &Value) -> f64 {
    let rows = task["measure"]["rows"].as_array().map(Vec::as_slice).unwrap_or_default();
    let better = rows.iter().filter(|row| row.str("verdict") == "better" && row.num("before") > 0.0);
    better.map(|row| (row.num("before") - row.num("after")) / row.num("before")).fold(0.0, f64::max)
}

/// What speed work lacks in its words: always the wish, and what is left when the program measures it.
pub fn lacking(task: &Value, message: &str) -> Option<String> {
    let measured = super::measure::due(task) && task.is("measures");
    let wish = said(message, "Wish:").is_empty();
    if measured && (wish || said(message, "Left:").is_empty()) {
        return Some("End your words with `Left: ENTRY, COST; ...` (each still worth 5 % of the whole, largest first) or `Left: nothing`, with `Tried: ...`, and with `Wish: reached`, `Wish: not reached: NOW, WISHED` or `Wish: none`.".into());
    }
    (wish && crate::workflows::kind(task) == "speed").then(|| "End your words with `Wish: reached`, `Wish: not reached: NOW, WISHED` (with units) or `Wish: none`.".into())
}

/// A wish that a hand-in did not reach: both numbers as written, and in seconds, bytes, percent or plain.
struct Missed {
    now: String,
    wished: String,
    unit: &'static str,
    at: f64,
    goal: f64,
}

/// The first number of the words, with its unit. None when there is none, or when a comma leaves open which it is.
fn number(words: &str) -> Option<(&'static str, f64)> {
    let pattern = r"(?i)(?:^|[^\w.,])(\d+(?:\.\d+)?)\s*(?:(ms|s|secs?|seconds?|min|mins|minutes?|b|kb|mb|gb)\b|(%))?(,\d)?";
    let found = regex::Regex::new(pattern).expect("a fixed pattern").captures(words)?;
    if found.get(4).is_some() {
        return None;
    }
    let (unit, times) = match found.get(2).or_else(|| found.get(3)).map(|unit| unit.as_str().to_lowercase()).as_deref() {
        None => ("", 1.0),
        Some("%") => ("%", 1.0),
        Some("ms") => ("s", 0.001),
        Some("b") => ("b", 1.0),
        Some("kb") => ("b", 1e3),
        Some("mb") => ("b", 1e6),
        Some("gb") => ("b", 1e9),
        Some(time) => ("s", if time.starts_with('m') { 60.0 } else { 1.0 }),
    };
    Some((unit, found[1].parse::<f64>().ok()? * times))
}

/// `not reached: NOW, WISHED` with two numbers of one unit.
fn missed(line: &str) -> Option<Missed> {
    if !line.to_lowercase().starts_with("not reached") {
        return None;
    }
    let rest = line.get("not reached".len()..)?.trim_start_matches([':', ' ']);
    let (now, wished) = rest.split_once(", ").or_else(|| rest.split_once(','))?;
    let wished = wished.split(';').next()?.trim().trim_end_matches('.').trim_start_matches("wished ");
    let ((unit, at), (other, goal)) = (number(now)?, number(wished)?);
    (unit == other).then(|| Missed { now: short(now.trim(), 40), wished: short(wished, 40), unit, at, goal })
}

/// The wish line of the last words handed in, when it says that the wish was not reached.
pub fn unreached(task: &Value) -> Option<String> {
    let mut wish = said(task.str("message"), "Wish:");
    if wish.is_empty() {
        wish = task.str("unreached").into();
    }
    wish.to_lowercase().starts_with("not reached").then_some(wish)
}

/// A judge answered this hand-in: what it said of the wish stays with its try.
pub fn handed(task: &mut Value) {
    let wish = said(task.str("message"), "Wish:");
    if let Some(last) = task.list_mut("tries").last_mut().filter(|_| !wish.is_empty()) {
        last["wish"] = wish.into();
    }
}

/// What the judge is told of the wish of this task.
pub fn for_judge(task: &Value) -> Option<String> {
    if task.is("enough_left") {
        return Some("One look at what can go online. Only breakage (lost work, crash, wrong result) is a no: `broke: ...`. On yes the last issues become one task.".into());
    }
    if task.is("enough") {
        return Some("The user takes the number reached. Only breakage is a no (lost work, crash, wrong result); the target and its measurements are not.".into());
    }
    let missed = missed(&said(task.str("message"), "Wish:"))?;
    Some(format!("Missed target ({}, wished {}) is no issue: right and better than main is a yes, it lands and the rest goes on.", missed.now, missed.wished))
}

/// The issues at the last no, including any that belong to a different stage.
fn last_no(task: &Value) -> &[Value] {
    task.list("issues").last().or_else(|| task.get("still")).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn breakage(issue: &str) -> bool {
    issue.trim_start().split_once(':').is_some_and(|(first, _)| first.eq_ignore_ascii_case("broke"))
}

pub fn enough_reason(book: &Value, task: &Value) -> Option<&'static str> {
    if task.is("enough_stopped") {
        Some("this way already ended in breakage")
    } else if last_no(task).iter().filter_map(Value::as_str).any(|issue| breakage(issue) && crate::judge::place(&crate::workflows::names(task), issue).is_none()) {
        // `broke: layout: ...` is a stage that suffered: whether it stops anybody, the next look says.
        Some("the last no found breakage")
    } else if crate::workflows::to_match(task) {
        Some("it does not match its reference yet")
    } else if crate::outline::at(task).is_some_and(|outline| task.int("stage") as usize <= outline) {
        Some("its outline still needs approval")
    } else if !crate::outline::waiting(book, task).is_empty() || crate::outline::refused(book, task).is_some() {
        Some("its reference needs an approved outline")
    } else if last_no(task).is_empty() || !task.is("message") {
        Some("nothing was handed in")
    } else {
        None
    }
}

/// Reopen the last refused hand-in for one look, without starting a worker or resetting any counts.
pub fn take_enough(repo: &Repo, book: &Value, task: &mut Value) -> Result<()> {
    let id = task.id();
    let refuse = |why| stop(format!("Task {id}: --enough cannot put work online because {why}."));
    if let Some(why) = enough_reason(book, task) {
        return refuse(why);
    }
    let missing = "there is no hand-in that can go online by itself";
    let Some(last) = task.list("tries").iter().rev().find(|each| each.str("failed").starts_with("the judge said")) else {
        return refuse(missing);
    };
    let branch = format!("refs/heads/agent-work/{id}");
    let words_only = crate::workflows::flow(task).result == "words";
    let old_branch = task["copy"][2].as_f64() == last["at"].as_f64() && task["copy"][2].is_number()
        || task["copy"].is_null() && !words_only && !task.is("landed") && task.list("tries").last() == Some(last);
    let branch_seen = last.is("handed_branch") || last.get("handed_branch").is_none() && old_branch;
    let files = if branch_seen {
        let tip = git_fine(repo.caller, &["rev-parse", "--verify", &branch], &repo.home)?;
        let expected = last.get("handed_branch").and_then(Value::as_str).filter(|tip| !tip.is_empty()).or_else(|| task["copy"][1].as_str());
        if !tip.status.success() || expected.is_some_and(|expected| String::from_utf8_lossy(&tip.stdout).trim() != expected) {
            return refuse(missing);
        }
        let range = format!("{}...{branch}", repo.main);
        let files = names(repo.caller, &["diff", "--name-only", &range], &repo.home)?;
        if files.is_empty() {
            return refuse(missing);
        }
        task["see"] = format!("git diff {}...agent-work/{id}", repo.main).into();
        task["finished"] = task["message"].clone();
        files
    } else {
        let commits = task.strs("landed");
        if (task.is("empty") || commits.is_empty()) && !words_only {
            return refuse(missing);
        }
        let mut files = std::collections::BTreeSet::new();
        for commit in commits {
            let on_main = git_fine(repo.caller, &["merge-base", "--is-ancestor", commit, &repo.main], &repo.home)?;
            if !on_main.status.success() {
                return refuse(missing);
            }
            files.extend(names(repo.caller, &["show", "--format=", "--name-only", commit], &repo.home)?);
        }
        files.into_iter().collect()
    };
    task["enough_left"] = last_no(task).to_vec().into();
    task["enough_files"] = files.into();
    task["unreached"] = unreached(task).unwrap_or_default().into();
    task["rest"] = "".into();
    task["split"] = Value::Null;
    task["enough"] = true.into();
    task["fresh"] = false.into();
    task["passed"] = false.into();
    task["state"] = "judging".into();
    task["read"] = task.list("words").len().into(); // The decision to take this hand-in calls for no more work.
    task["looked"] = Value::Null;
    task["agreed"] = Value::Null;
    task["question"] = "".into();
    task["only"] = "".into();
    Ok(())
}

pub fn judge_enough(repo: &Repo, book: &mut Value, mut task: Value, checked: &str, issues: &[String]) -> Result<Option<String>> {
    let id = task.id();
    if let Some(why) = enough_reason(book, &task) {
        return stop(format!("Task {id} cannot go online because {why}."));
    }
    if issues.iter().any(|issue| !breakage(issue) || !issue.split_once(':').is_some_and(|(_, why)| why.chars().any(char::is_alphanumeric))) {
        return stop("Only breakage is a no here. Begin each issue with `broke:` and say what stopped working.");
    }
    let yes = issues.is_empty();
    task["checked"] = checked.into();
    task["judged"] = task.list("landed").len().into();
    if !yes {
        let mut open = last_no(&task).to_vec();
        open.extend(issues.iter().cloned().map(Value::from));
        task.list_mut("issues").push(open.into());
        task["state"] = "open".into();
        task["see"] = "".into();
        task["finished"] = "".into();
        refuse_enough(&mut task);
    } else if task.is("see") {
        task["state"] = "queued".into();
        task["passed"] = true.into();
        task["queued"] = now().into();
        task["see"] = "".into();
    } else {
        task["state"] = "accepted".into();
        task["told"] = false.into();
        task["issues"] = json!([]);
        task["still"] = json!([]);
        closed(&mut task);
        file_enough(book, &mut task);
    }
    event(book, "judged", json!({"task": id, "yes": yes}));
    let follow_up = task.get("follow_up").and_then(Value::as_i64);
    *find_mut(book, id)? = task;
    crate::results::page(repo, book)?;
    Ok(follow_up.map(|next| format!("Task {next} takes what is left from task {id}.")))
}

pub fn refuse_enough(task: &mut Value) {
    task["enough_stopped"] = now().into();
    task["passed"] = false.into();
    clear_enough(task);
}

pub fn clear_enough(task: &mut Value) {
    task["enough_left"] = Value::Null;
    task["enough_files"] = Value::Null;
    task["enough"] = false.into();
}

/// Called in the same list change that accepts the old task, after any required build.
pub fn file_enough(book: &mut Value, task: &mut Value) {
    if !task.is("enough_left") {
        return;
    }
    let id = task.id();
    let words = format!("Finish what is left from task {id}: {}", crate::titles::said(task));
    let files = task.strs("enough_files").join(", ");
    let brief = format!("Only the issues still open from task {id}, no others. Files from its hand-in: {files}");
    // As the judge's last no, they are all that a look at it may hold against it, beside new damage.
    let mut more = json!({"kind": task["kind"], "remainder_of": id, "behind": [id], "brief": brief, "issues": [task["enough_left"]]});
    for field in ["stage", "formed", "reference", "photos", "sent_pictures", "shows", "apart", "inside"] {
        if let Some(value) = task.get(field) {
            more[field] = value.clone();
        }
    }
    let follow_up = new_task(book, &words, task.str("proof"), false, more).id();
    task["follow_up"] = follow_up.into();
    clear_enough(task);
}

/// When the last hand-in missed the wish, and the work slows down: one question for the user. Slow is a hand-in that
/// closed less than a fifth of what was missing before it, twice in a row. `worn`: two parts that nobody could notice.
pub fn slowed(task: &mut Value, worn: bool) -> bool {
    if task.is("enough") {
        return false;
    }
    let tries = task.list("tries");
    let Some(last) = tries.last().and_then(|each| missed(each.str("wish"))) else { return false };
    // Since the user last said to go on. What could not land is handed in once more.
    let from = tries.iter().rposition(|each| each.is("anew")).unwrap_or(0);
    let all: Vec<Missed> = tries[from..].iter().filter(|each| !each.is("sent_back")).filter_map(|each| missed(each.str("wish"))).collect();
    let recent = &all[all.len().saturating_sub(3)..];
    let slow = recent.len() == 3
        && recent.windows(2).all(|two| {
            let missing = two[0].at - two[1].goal;
            two[0].unit == two[1].unit && (missing == 0.0 || (two[0].at - two[1].at) / missing < 0.2)
        });
    if !slow && !worn {
        return false;
    }
    let numbers: Vec<&str> = recent.iter().map(|each| each.now.as_str()).collect();
    let online = tries.iter().rev().find(|each| each.is("landed")).and_then(|each| missed(each.str("wish")));
    let online = online.map_or(String::new(), |each| format!(" {} is online.", each.now));
    let choice = if tries.last().is_some_and(|each| each.is("landed")) { "is that enough" } else { "put online what is there" };
    let question = format!("{}: you wished {}. The last tries reached {}.{online} Go on, or {choice}?", crate::titles::said(task), last.wished, numbers.join(", "));
    ask(task, &question);
    task["choose"] = true.into();
    true
}

/// A yes to speed work: notes this part, and says what is left for the same task. `more`: what the judge saw missing.
pub fn judged(task: &mut Value, more: &str) {
    if crate::workflows::kind(task) != "speed" {
        return;
    }
    let message = task.str("message").to_string();
    let mut left = said(&message, "Left:");
    if nothing(&left) {
        left.clear();
    }
    if !more.is_empty() {
        left = if left.is_empty() { more.into() } else { format!("{more}; {left}") };
    }
    let gained = gain(task);
    // Two parts in a row that nobody could notice: what is left is not worth it. With the wish open, the user says so.
    let small = gained < 0.05 && task.list("gains").last().is_some_and(|last| last.as_f64().unwrap_or(0.0) < 0.05);
    // Noted only once it is on main: a part that could not land is judged again.
    task["part"] = json!([gained, said(&message, "Tried:")]);
    let wish = said(&message, "Wish:");
    task["unreached"] = if wish.to_lowercase().starts_with("not reached") { wish.as_str() } else { "" }.into();
    // Without measured numbers nothing says that the parts were small: the numbers of an open wish decide, in `slowed`.
    let open = missed(&wish).is_some();
    let measured = !task["measure"]["rows"].is_null();
    task["worn"] = (small && open && measured && !left.is_empty()).into();
    task["rest"] = if task.is("enough") || small && !open { String::new() } else { left }.into();
}

/// The same task again, with what a judge passed behind it.
pub fn go_on(task: &mut Value, ended: String) {
    if let Some(last) = task.list_mut("tries").last_mut() {
        last["ended"] = ended.into();
    }
    task["state"] = "open".into();
    for key in ["see", "finished", "sent_back"] {
        task[key] = "".into();
    }
    task["issues"] = json!([]);
    task["still"] = json!([]);
}

/// After a part is on main: the same task goes on, if something is left. Its proof is of the next part.
pub fn landed(task: &mut Value) -> bool {
    if !task.is("rest") && !task.is("split") {
        return false;
    }
    // Some faults of a list passed: what was said of the others stays.
    let (keep, question) = (task["keep"].take(), task["trade"].take());
    let fixed = crate::faults::numbers(task.list("split"));
    go_on(task, "A part landed. Now what is left.".into());
    // What landed is proven, so the judge's noes before it no longer count towards stopping the task.
    if let Some(last) = task.list_mut("tries").last_mut() {
        last["landed"] = true.into();
    }
    if !fixed.is_empty() {
        task.list_mut("fixed").extend(fixed);
        task["split"] = Value::Null;
        task["faults"] = Value::Null;
    }
    if keep.as_array().is_some_and(|keep| !keep.is_empty()) {
        task["issues"] = json!([keep]);
    }
    if let Some(question) = question.as_str() {
        ask(task, question);
    }
    let (gained, tried) = (task["part"][0].clone(), task["part"][1].clone());
    if !gained.is_null() {
        task.list_mut("gains").push(gained);
    }
    if tried.as_str().is_some_and(|tried| !tried.is_empty()) {
        task.list_mut("tried").push(tried);
    }
    task["passed"] = false.into();
    task["proven"] = false.into();
    task["before"] = Value::Null;
    task["measure"] = Value::Null;
    let worn = task["worn"].take() == true;
    if task.str("state") != "asking" {
        slowed(task, worn);
    }
    true
}

/// One question for the user, instead of another try.
pub fn ask(task: &mut Value, question: &str) {
    if let Some(last) = task.list_mut("tries").last_mut() {
        last["ended"] = "Waits for the user's choice.".into();
    }
    task["state"] = "asking".into();
    task["only"] = "wish".into();
    task["put"] = 0.into();
    task["question"] = question.into();
}

/// For the next worker's start: short, however many parts came before.
pub fn start(task: &Value) -> Vec<String> {
    if task.is("fixed") {
        let fixed: Vec<String> = task.list("fixed").iter().map(Value::to_string).collect();
        let mut lines = vec![format!("Faults {} of this task are on main. Left is only what the judge listed below; commit each under its number.", fixed.join(", "))];
        if task.is("stayed") {
            let each = |at: usize| task["stayed"][at].as_array().into_iter().flatten().map(|each| each.as_str().map_or_else(|| each.to_string(), String::from)).collect::<Vec<_>>();
            lines.push(format!("What was made for faults {} so far: git cherry-pick {}", each(0).join(", "), each(1).join(" ")));
        }
        return lines;
    }
    if task.is("enough") {
        return vec!["The user takes the number reached: make nothing faster. Repair only what breaks something (lost work, crash, wrong result), then `done`.".into()];
    }
    if !task.is("gains") {
        return Vec::new();
    }
    let gains: Vec<String> = task.list("gains").iter().map(|each| format!("{:.0} %", each.as_f64().unwrap_or(0.0) * 100.0)).collect();
    let mut lines = vec![format!("Parts of this task are on main (gained {}). Go on with what is left, the largest entry first:", gains.join(", "))];
    lines.push(format!("  {}", short(task.str("rest"), 500)));
    let tried: Vec<&str> = task.strs("tried");
    if !tried.is_empty() {
        lines.push(format!("Tried already, not again: {}", short(&tried.join("; "), 400)));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lines_of_the_words() {
        let words = "Cut the load.\nLeft: parse, 2 s\n  draw, 1 s\nTried: a cache\n\nWish: not reached: 3 s, 1 s";
        assert_eq!(said(words, "Left:"), "parse, 2 s; draw, 1 s");
        assert_eq!(said(words, "Tried:"), "a cache");
        assert_eq!(said(words, "Wish:"), "not reached: 3 s, 1 s");
        assert!(nothing("Nothing worth it") && !nothing("parse, 2 s"));
    }

    /// A task after hand-ins with these numbers, each wished under 1 s.
    fn after(numbers: &[&str]) -> Value {
        let tries: Vec<Value> = numbers.iter().map(|now| json!({"wish": format!("not reached: {now}, under 1 s")})).collect();
        json!({"kind": "speed", "name": "Project opening", "state": "open", "tries": tries})
    }

    #[test]
    fn the_numbers_of_a_wish() {
        for (words, unit, value) in [("1.33 s", "s", 1.33), ("under 1s", "s", 1.0), ("< 900 ms", "s", 0.9), ("2 min", "s", 120.0), ("3 MB", "b", 3e6), ("40 %", "%", 40.0), ("12 draws", "", 12.0)] {
            assert_eq!(number(words), Some((unit, value)), "{words}");
        }
        assert_eq!(number("1,330 ms"), None);
        assert_eq!(number("fast"), None);
        assert!(missed("not reached: 1330 ms, < 1 s").is_some());
        assert_eq!(missed("not reached: game leaf 14.795 s, wished under 10 s across samples.").map(|each| each.wished).as_deref(), Some("under 10 s across samples"));
        assert!(missed("not reached: 1.3 s, 2 MB").is_none());
        assert!(missed("not reached: still slow").is_none());
        assert!(missed("reached").is_none());
    }

    #[test]
    fn two_slow_hand_ins_in_a_row_ask() {
        let mut task = after(&["1.33 s", "1300 ms", "0.0215 min"]);
        assert!(slowed(&mut task, false));
        assert_eq!(task["question"], "Project opening: you wished under 1 s. The last tries reached 1.33 s, 1300 ms, 0.0215 min. Go on, or put online what is there?");
        for numbers in [&["1.33 s", "1.30 s"][..], &["2 s", "1.95 s", "1.5 s"], &["2 s", "1.5 s", "1.49 s"], &["1.3 s", "fast", "1.29 s"], &["1.3 s", "1.29 s", "fast"]] {
            assert!(!slowed(&mut after(numbers), false), "{numbers:?}");
        }
        // Worse counts as slow.
        assert!(slowed(&mut after(&["1.3 s", "1.4 s", "1.4 s"]), false));
    }

    #[test]
    fn to_go_on_counts_anew() {
        let mut task = after(&["1.33 s", "1.32 s", "1.31 s", "1.30 s"]);
        task["tries"][2]["anew"] = true.into();
        assert!(!slowed(&mut task, false));
    }

    #[test]
    fn two_small_parts_end_it() {
        let mut task = json!({"kind": "speed", "message": "x\nLeft: parse, 2 s"});
        judged(&mut task, "");
        judged(&mut task, ""); // Judged again, as it could not land.
        assert!(landed(&mut task));
        judged(&mut task, "");
        assert!(!landed(&mut task));
    }
}
