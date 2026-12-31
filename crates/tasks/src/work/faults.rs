//! A list of faults in one `fix` task, each judged and landed by itself, and what a judge may still say of them.
//! The program knows which change is which fault's by the worker's commits: `fault 2: WHAT`, or `fault 2+3: WHAT` for
//! what cannot be separated, with a line `proof: COMMAND` that fails without it.

use regex::Regex;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;

use super::checks::{self, CANNOT_RUN, TIMED_OUT};
use super::copies::{git_ok, prepare, unused};
use super::repo::{find, find_mut, git, git_fine, now, quote, short, Fields, Repo};
use super::workflows::{flow, kind};
use super::{stop, Args, Result};

const HOW: &str = "git commit -m \"fault N: WHAT\" -m \"proof: COMMAND\"";

fn numbers_in(found: &str) -> Vec<u64> {
    found.split('+').filter_map(|number| number.trim().parse().ok()).collect()
}

/// (commit, its faults, its proofs) of each commit of the copy, oldest first. What merges bring is not listed.
fn commits(repo: &Repo, path: &Path) -> Result<Vec<(String, Vec<u64>, Vec<String>)>> {
    let range = format!("{}..HEAD", repo.main);
    let log = git(repo.caller, &["log", "--first-parent", "--no-merges", "--reverse", "--format=%H%x1f%B%x1e", &range], path)?;
    let subject = Regex::new(r"(?i)^\s*fault\s+(\d+(?:\s*\+\s*\d+)*)\s*:").expect("a fixed pattern");
    let proof = Regex::new(r"(?m)^proof:[ \t]*(.+?)[ \t\r]*$").expect("a fixed pattern");
    let commits = log.split('\x1e').filter_map(|each| each.trim_start().split_once('\x1f'));
    Ok(commits
        .map(|(commit, message)| {
            let numbers = subject.captures(message).map_or_else(Vec::new, |found| numbers_in(&found[1]));
            (commit.to_string(), numbers, proof.captures_iter(message).map(|found| found[1].to_string()).collect())
        })
        .collect())
}

/// Commits that share a fault are one group, in the order they were made.
fn groups(commits: Vec<(String, Vec<u64>, Vec<String>)>) -> Vec<(Vec<u64>, Vec<String>, Vec<String>)> {
    let mut groups: Vec<(Vec<u64>, Vec<String>, Vec<String>)> = Vec::new();
    for (commit, numbers, proofs) in commits {
        let mut group = (numbers, vec![commit], proofs);
        let mut at = groups.len();
        for index in (0..groups.len()).rev() {
            if groups[index].0.iter().any(|number| group.0.contains(number)) {
                let earlier = groups.remove(index);
                group = ([earlier.0, group.0].concat(), [earlier.1, group.1].concat(), [earlier.2, group.2].concat());
                at = index;
            }
        }
        group.0.sort_unstable();
        group.0.dedup();
        groups.insert(at.min(groups.len()), group);
    }
    groups
}

/// At `done`, before the program commits what is left: notes which commit repairs which fault. Once one commit names a
/// fault, all work must be in commits that do.
pub fn handed(repo: &Repo, task: &mut Value, path: &Path) -> Result<()> {
    if kind(task) != "fix" {
        return Ok(());
    }
    let found = commits(repo, path)?;
    let list = task.is("fixed") || found.iter().any(|(_, numbers, _)| !numbers.is_empty());
    let mut faults = Vec::new();
    if list {
        let made = task.strs("made");
        let unsaved: Vec<String> = super::repo::dirty(repo.caller, path, &[])?.into_iter().filter(|name| !made.contains(&name.as_str())).collect();
        let merging = git_ok(repo.caller, &["rev-parse", "-q", "--verify", "MERGE_HEAD"], path)?;
        if !merging && !unsaved.is_empty() {
            return stop(format!("Each fault is committed by itself, and these are in no commit yet: {}. {HOW}\nThen `done` again.", short(&unsaved.join(", "), 300)));
        }
        if let Some((commit, ..)) = found.iter().find(|(_, numbers, proofs)| numbers.is_empty() || proofs.is_empty()) {
            return stop(format!(
                "Commit {} does not say its fault and proof. Make each as `{HOW}` (`fault 2+3:` for what cannot be separated). Change it with `git rebase` or `git commit --amend`, then `done` again.",
                &commit[..commit.len().min(12)]
            ));
        }
        faults = groups(found).into_iter().map(|(numbers, commits, proofs)| json!({"numbers": numbers, "commits": commits, "proofs": proofs})).collect();
    }
    let faults = if faults.is_empty() { Value::Null } else { faults.into() };
    if task.get("faults").unwrap_or(&Value::Null) != &faults {
        repo.change(|book| {
            find_mut(book, task.id())?["faults"] = faults.clone();
            Ok(())
        })?;
        task["faults"] = faults;
    }
    Ok(())
}

/// Whether the issues of this task are numbered by its faults.
pub fn listed(task: &Value) -> bool {
    task.is("faults") || task.is("fixed")
}

/// The number an issue begins with.
pub fn number(issue: &str) -> Option<u64> {
    issue[..issue.len() - issue.trim_start_matches(|c: char| c.is_ascii_digit()).len()].parse().ok()
}

/// The command that shows an issue, behind ` $ ` at its end.
pub fn command(issue: &str) -> Option<&str> {
    issue.rsplit_once(" $ ").map(|(_, command)| command.trim()).filter(|command| !command.is_empty())
}

fn starts(issue: &str, word: &str) -> bool {
    issue.get(..word.len()).is_some_and(|start| start.eq_ignore_ascii_case(word))
}

/// Without the number before it.
fn words(issue: &str) -> &str {
    issue.trim_start_matches(|c: char| c.is_ascii_digit() || c == '+').trim_start_matches([':', '.', ')', ' '])
}

pub fn is_trade(issue: &str) -> bool {
    starts(words(issue), "trade:")
}

/// The question for the user that `trade: A, PRICE | B, PRICE | recommend: ...` comes to.
pub fn trade(issue: &str) -> Result<String> {
    let parts: Vec<&str> = words(issue)["trade:".len()..].split('|').map(str::trim).collect();
    let priced = |choice: &str| choice.split_whitespace().count() >= 2 && choice.chars().any(|c| c.is_ascii_digit());
    match parts[..] {
        [one, two, advice] if priced(one) && priced(two) && starts(advice, "recommend:") => {
            Ok(format!("One gets worse when the other gets better. Which? (1) {one}  (2) {two}  Advice: {}", advice["recommend:".len()..].trim()))
        }
        _ => stop("One question, two choices, each with its price in numbers or pictures, and what you would take: \"trade: A, PRICE | B, PRICE | recommend: A, WHY\""),
    }
}

/// The groups of faults that the judge named no issue of. None when the change broke something, as that is nobody's.
pub fn passed(task: &Value, issues: &[String]) -> Vec<Value> {
    if issues.iter().any(|issue| starts(issue, "broke:")) {
        return Vec::new();
    }
    let named: Vec<u64> = issues.iter().flat_map(|issue| numbers_in(&issue[..issue.len() - issue.trim_start_matches(|c: char| c.is_ascii_digit() || c == '+').len()])).collect();
    let free = |group: &&Value| !group["numbers"].as_array().into_iter().flatten().filter_map(Value::as_u64).any(|number| named.contains(&number));
    task.list("faults").iter().filter(free).cloned().collect()
}

fn run(repo: &Repo, command: &str, path: &Path) -> Result<i32> {
    let logs = repo.home.join("logs");
    fs::create_dir_all(&logs)?;
    let key = format!("fault-{}", repo.caller.pid);
    let command = checks::in_this_copy(repo, command, path)?;
    let (code, _, _) = checks::run(repo.caller, &command, path, repo.config().timeout_minutes as f64, &logs.join(&key), &key, None)?;
    let _ = fs::remove_file(logs.join(&key));
    git(repo.caller, &["reset", "-q", "--hard"], path)?;
    git(repo.caller, &["clean", "-qfd"], path)?;
    Ok(code)
}

/// Whether the command succeeds at this commit, or None when it cannot run there.
fn passes(repo: &Repo, copy: &str, commit: &str, command: &str) -> Result<Option<bool>> {
    crate::measure::at(repo, copy, commit, |path| {
        let code = run(repo, command, path)?;
        Ok((code != TIMED_OUT && !CANNOT_RUN.contains(&code)).then_some(code == 0))
    })
}

/// Before a judge's no is taken for a `fix` task, what a command can show is run. Not with the list held.
pub fn look(repo: &Repo, args: &Args) -> Result<()> {
    if args.verdict.as_deref() != Some("no") {
        return Ok(());
    }
    let book = repo.read()?;
    let Ok(task) = find(&book, &args.id) else { return Ok(()) };
    if kind(task) != "fix" || task.str("state") != "judging" || !flow(task).stages.is_empty() {
        return Ok(());
    }
    let id = task.id();
    let branch = format!("refs/heads/agent-work/{id}");
    let found = git_fine(repo.caller, &["rev-parse", "-q", "--verify", &branch], &repo.home)?;
    let main = git(repo.caller, &["rev-parse", &repo.main], &repo.home)?;
    let tip = if task.is("see") && found.status.success() { String::from_utf8_lossy(&found.stdout).trim().to_string() } else { main.clone() };
    let earlier: Vec<&str> = task.list("issues").last().and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
    for issue in args.issues.iter().map(|issue| issue.trim()).filter(|issue| !is_trade(issue)) {
        if starts(issue, "broke:") {
            damage(repo, id, issue, &main, &tip)?;
            continue;
        }
        let Some(number) = number(issue) else {
            if listed(task) {
                return stop(format!("Task {id} is a list of faults, each landing by itself. Begin each issue with its fault's number, or `broke:`. Not so: {}", short(issue, 100)));
            }
            continue;
        };
        let was = match listed(task) {
            true => earlier.iter().find(|was| self::number(was) == Some(number)),
            false => (number as usize).checked_sub(1).and_then(|at| earlier.get(at)),
        };
        let Some(was) = was else { continue };
        let group = task.list("faults").iter().find(|group| group["numbers"].as_array().is_some_and(|numbers| numbers.contains(&json!(number))));
        let proof = group.and_then(|group| group["proofs"][0].as_str());
        let Some(case) = command(was).or(proof) else { continue };
        if passes(repo, "judge", &tip, case)? != Some(true) {
            continue; // The same case still fails.
        }
        let met = issue.to_lowercase().contains("normal use:");
        if met {
            if let Some(shown) = command(issue) {
                if passes(repo, "judge", &tip, shown)? == Some(false) {
                    continue;
                }
            }
        }
        return stop(format!(
            "The case of issue {number} works now (`{case}` succeeds), so it is closed. A rarer case is a task of its own: add it, and answer about this one without it.\n  agent task add {} --as fix\n\
             Does the user meet it in the normal use this task is about? Then say so and show it failing: \"{number}: normal use: WHAT $ COMMAND\"",
            quote(words(issue))
        ));
    }
    Ok(())
}

/// `broke:` is for what worked before this change.
fn damage(repo: &Repo, id: i64, issue: &str, main: &str, tip: &str) -> Result<()> {
    if let Some(command) = command(issue) {
        let before = passes(repo, "base", main, command)?;
        if before == Some(false) {
            return stop(format!(
                "`{command}` fails on {} too, so this change broke nothing there. That is a task of its own: agent task add {} --as fix. Answer about this one without it.",
                repo.main,
                quote(issue.split_once(':').map_or(issue, |(_, rest)| rest.trim()))
            ));
        }
        if before == Some(true) {
            match passes(repo, "judge", tip, command)? {
                Some(true) => return stop(format!("`{command}` succeeds on this work, so it shows no damage. Answer about task {id} again.")),
                _ => return Ok(()),
            }
        }
    }
    if crate::people::once(repo, &format!("broke {id}\n{issue}"))? {
        return stop(
            "`broke:` is only for what worked before: \"broke: WHAT worked, HOW it fails now $ COMMAND\" (it succeeds on main, fails on the work). \
             Missing papers or reports are no damage. No command can show it? The same again.",
        );
    }
    Ok(())
}

/// The judge passed some of the faults: they are to land, and the task stays for the rest.
pub fn split(task: &mut Value, passed: Vec<Value>, issues: &[String]) {
    task["split"] = passed.into();
    task["keep"] = issues.to_vec().into();
    task["state"] = "queued".into();
    task["passed"] = true.into();
    task["queued"] = now().into();
    task["see"] = "".into();
}

/// In the builder's copy, on main: the passed faults alone, each proven there. The task's branch becomes that, and
/// the whole work is kept beside it. False when none holds alone.
pub fn pick(repo: &Repo, task: &mut Value, path: &Path) -> Result<bool> {
    let caller = repo.caller;
    prepare(repo, path, &repo.main, false)?;
    let start = git(caller, &["rev-parse", "HEAD"], path)?;
    let strs = |group: &Value, key: &str| -> Vec<String> { group[key].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect() };
    // A proof that succeeds on main already shows nothing.
    let mut shows = Vec::new();
    for group in task.list("split") {
        let mut fails = true;
        for proof in strs(group, "proofs") {
            fails &= run(repo, &proof, path)? != 0;
        }
        shows.push((group.clone(), fails));
    }
    let (mut picked, mut proofs) = (Vec::new(), Vec::new());
    for (group, _) in shows.into_iter().filter(|(_, fails)| *fails) {
        let before = git(caller, &["rev-parse", "HEAD"], path)?;
        let mut holds = true;
        for commit in strs(&group, "commits") {
            if holds && !git_fine(caller, &["cherry-pick", &commit], path)?.status.success() {
                git_fine(caller, &["cherry-pick", "--abort"], path)?;
                holds = false; // It stands on one that stays.
            }
        }
        let own = strs(&group, "proofs");
        for proof in proofs.iter().chain(&own) {
            holds = holds && run(repo, proof, path)? == 0;
        }
        if holds {
            proofs.extend(own);
            picked.push(group);
        } else {
            git(caller, &["reset", "-q", "--hard", &before], path)?;
        }
    }
    let head = git(caller, &["rev-parse", "HEAD"], path)?;
    if head == start {
        return Ok(false);
    }
    let branch = format!("agent-work/{}", task.id());
    stayed(repo, task, &picked, &branch, path)?;
    let whole = unused(caller, &format!("{branch}-try"), path)?;
    git(caller, &["branch", "-m", &branch, &whole], path)?;
    git(caller, &["branch", &branch, &head], path)?;
    task["split"] = picked.into();
    repo.change(|book| {
        let own = find_mut(book, task.id())?;
        for field in ["split", "stayed", "held_back"] {
            own[field] = task[field].clone();
        }
        Ok(())
    })?;
    Ok(true)
}

/// What was made for the faults that do not land, for the next worker to take over, in the order it was made. `held_back`:
/// those the judge passed, which did not hold without one of the others.
fn stayed(repo: &Repo, task: &mut Value, picked: &[Value], branch: &str, path: &Path) -> Result<()> {
    let left: Vec<Value> = task.list("faults").iter().filter(|group| !picked.contains(group)).cloned().collect();
    let made = git(repo.caller, &["rev-list", "--reverse", "--topo-order", &format!("{}..{branch}", repo.main)], path)?;
    let of_left = |commit: &str| left.iter().any(|group| group["commits"].as_array().is_some_and(|commits| commits.iter().any(|each| each == commit)));
    let commits: Vec<&str> = made.lines().filter(|commit| of_left(commit)).map(|commit| &commit[..commit.len().min(12)]).collect();
    let held_back = numbers(&task.list("split").iter().filter(|group| !picked.contains(group)).cloned().collect::<Vec<_>>());
    task["stayed"] = if commits.is_empty() { Value::Null } else { json!([numbers(&left), commits]) };
    task["held_back"] = held_back.into();
    Ok(())
}

/// The numbers of the faults in these groups.
pub fn numbers(groups: &[Value]) -> Vec<Value> {
    groups.iter().flat_map(|group| group["numbers"].as_array().cloned().unwrap_or_default()).collect()
}

/// For the judge: what lands alone.
pub fn evidence(task: &Value) -> Option<String> {
    let groups: Vec<String> = task.list("faults").iter().map(|group| numbers(std::slice::from_ref(group)).iter().map(Value::to_string).collect::<Vec<_>>().join("+")).collect();
    let held: Vec<String> = task.list("held_back").iter().filter(|number| !task.list("fixed").contains(number)).map(Value::to_string).collect();
    let before = if held.is_empty() { String::new() } else { format!("\n  A judge passed {} already; it only waited for a fault it stands on. Look at what changed since.", held.join(", ")) };
    (!groups.is_empty()).then(|| format!("  A list of faults, committed as: {}. Each lands by itself unless you name an issue of its number.{before}", groups.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_numbers_are_one_group() {
        let commit = |name: &str, numbers: &[u64]| (name.to_string(), numbers.to_vec(), Vec::new());
        let found = groups(vec![commit("a", &[1]), commit("b", &[2]), commit("c", &[3, 2]), commit("d", &[1])]);
        let shape: Vec<(Vec<u64>, usize)> = found.into_iter().map(|group| (group.0, group.1.len())).collect();
        assert_eq!(shape, [(vec![1], 2), (vec![2, 3], 2)]);
    }

    #[test]
    fn a_trade_needs_two_priced_choices_and_advice() {
        assert!(trade("2: trade: less light, 3 ms | faster, 1 ms | recommend: faster").is_ok());
        assert!(trade("trade: less light | faster | recommend: faster").is_err());
    }
}
