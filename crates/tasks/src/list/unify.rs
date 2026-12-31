//! What a refactor asks the user, and the tasks that make two of one into one.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use agent_walls::lookup::outline::definitions;
use serde_json::{json, Value};

use crate::doubles::Index;
use crate::repo::{new_task, Fields, Repo};
use crate::{stop, Args, Result};

/// The groups a scout looks at.
const SHOWN: usize = 20;

pub const DOCS: &str = "Refactor: correct or remove what documents and rules for agents say that contradicts the harness, the code or each other";

/// Writes the likely doubles among the refactor's files where a scout can read them: the file, and how many groups.
pub fn groups(repo: &Repo, inside: impl Fn(&str) -> bool) -> Result<Option<(String, usize)>> {
    let index = Index::of_main(repo)?;
    let groups: Vec<String> = index
        .groups()
        .into_iter()
        .filter(|group| group.iter().filter(|def| inside(&def.file)).count() > 1)
        .take(SHOWN)
        .enumerate()
        .map(|(at, group)| format!("{}.\n  {}\n", at + 1, group.iter().filter(|def| inside(&def.file)).map(|def| def.place()).collect::<Vec<_>>().join("\n  ")))
        .collect();
    if groups.is_empty() {
        return Ok(None);
    }
    let path = repo.home.join("refactor-doubles.txt");
    fs::create_dir_all(&repo.home)?;
    fs::write(&path, format!("CANDIDATES for one job done twice, found by names alone: most are not. Open the code before you say anything of one.\n\n{}", groups.concat()))?;
    Ok(Some((path.to_string_lossy().into_owned(), groups.len())))
}

/// What the lead does between measuring and the first wave. `push`: the branches to ask about, on a machine that is
/// thrown away.
pub fn round(refactor: &Value, push: &[String]) -> String {
    let limit = refactor.int("limit");
    let file = refactor.str("doubles");
    let mut said = String::from("Refactor: before the first wave, ask the user everything you are unsure of, in ONE message.\n");
    if !file.is_empty() {
        said += &format!(
            "  1. {file} lists CANDIDATES, found by names alone, most of them wrong. Send ONE scout: it opens the code of each and says whether it is one job, what differs, which is better. Ask the user about no pair that nobody opened.\n  2. For each pair that the code shows to be one job: agent task add \"WHAT THE TWO ARE\" --as refactor --files KEPT_FILE OLD_FILE:NAME...\n"
        );
    }
    said += &format!("  3. Ask, each question short, for someone who does not read code, with your recommendation: each pair the code showed to be one job (make it one? which stays?), folders to leave out, what may change, how speed is measured, the lines a file may have ({limit})");
    if !push.is_empty() {
        said += &format!(", may you push {} to origin after each wave", push.join(", "));
    }
    said += ". Ask nothing you can find out.\n  4. Then, without waiting: agent task speed \"COMMAND\"|none [--limit N], as you recommend. The waves begin; what hangs on an answer waits.\n  Answers: yes: agent task tell ID \"...\", no: agent task drop ID \"...\", a folder: agent task skip PATH \"why\", speed or limit: that line again";
    if !push.is_empty() {
        said += ", push: agent task push yes|no";
    }
    said.push('.');
    said
}

/// `add "..." --as refactor --files KEPT OLD[:NAME]...`: the question whether two are made one, and its task.
pub fn add(repo: &Repo, args: &Args) -> Result<()> {
    let there: HashSet<String> = crate::refactor::sources(repo)?.into_iter().map(|each| each.name).collect();
    let mut gone = Vec::new();
    let mut files = Vec::new();
    for (at, each) in args.scope.iter().enumerate() {
        let (file, name) = each.split_once(':').unwrap_or((each, ""));
        if !there.contains(file) {
            return stop(format!("No source file is {file}."));
        }
        files.push(file.to_string());
        if at > 0 {
            gone.push(json!([file, name]));
        }
    }
    let keep = files.first().cloned().unwrap_or_default();
    let what: Vec<String> = gone.iter().map(|each| format!("{} {}", each[0].as_str().unwrap_or(""), each[1].as_str().unwrap_or("")).trim_end().to_string()).collect();
    let words = format!("Refactor: make one of two: keep {keep}, move what uses it there and remove {}", what.join(", "));
    let merge = json!({"keep": keep, "gone": gone});
    let detail = args.text().trim().to_string();
    let id = repo.change(|book| {
        if let Some(asked) = book.list("tasks").iter().find(|task| task.get("merge") == Some(&merge)) {
            return stop(format!("That was asked already: task {} ({}). The user is not asked twice.", asked.id(), asked.str("state")));
        }
        let more = json!({"kind": "refactor", "scope": [], "merge": merge, "state": "asking", "question": words, "only": "wish", "brief": detail, "put": crate::repo::now(),
            "wave": book["refactor"]["wave"], "listed": true});
        Ok(new_task(book, &words, "", false, more).id())
    })?;
    repo.caller.say(format!("Task {id} waits for the user's answer. Ask it with your other questions."));
    Ok(())
}

/// The files of the two-into-one tasks that are not finished: no wave takes them meanwhile.
pub fn held(book: &Value) -> HashSet<String> {
    let open = book.list("tasks").iter().filter(|task| !matches!(task.str("state"), "accepted" | "dropped"));
    let mut found = HashSet::new();
    for task in open {
        found.extend(task.strs("scope").into_iter().filter(|_| task.str("state") == "asking").map(str::to_string));
        if let Some(merge) = task.get("merge") {
            found.extend(merge["keep"].as_str().map(str::to_string));
            found.extend(merge["gone"].as_array().into_iter().flatten().filter_map(|each| each[0].as_str().map(str::to_string)));
        }
    }
    found
}

/// What of the old is still there, for `done`.
pub fn still_there(task: &Value, folder: &Path) -> Vec<String> {
    let Some(gone) = task.get("merge").and_then(|merge| merge["gone"].as_array()) else { return Vec::new() };
    gone.iter()
        .filter_map(|each| {
            let (file, name) = (each[0].as_str()?, each[1].as_str()?);
            let content = fs::read(folder.join(file)).ok()?;
            if name.is_empty() {
                return Some(format!("  the old one is still there: {file}"));
            }
            definitions(file.as_bytes(), &content).iter().find(|def| def.name == name).map(|def| format!("  the old one is still there: {name} {file}:{}", def.line))
        })
        .collect()
}

/// A question of a running refactor is not shown with the others: it waits for the end of its wave.
pub fn ours(book: &Value, task: &Value) -> bool {
    task.str("kind") == "refactor" && book.get("refactor").is_some_and(|refactor| refactor.is_object() && !refactor.is("closed"))
}

/// Once no task of the wave is worked on, the questions that came up in it, together and once.
pub fn gathered(book: &mut Value) -> Option<String> {
    let busy = |task: &Value| !matches!(task.str("state"), "accepted" | "dropped" | "asking");
    if book.list("tasks").iter().any(|task| ours(book, task) && busy(task)) {
        return None;
    }
    let ids: Vec<i64> = book.list("tasks").iter().filter(|task| ours(book, task) && task.str("state") == "asking" && !task.is("listed")).map(|task| task.id()).collect();
    let mut lines = Vec::new();
    for task in book.list_mut("tasks").iter_mut().filter(|task| ids.contains(&task.id())) {
        lines.push(format!("     {}: {}", task.id(), task.str("question")));
        task["listed"] = true.into();
    }
    (!lines.is_empty()).then(|| {
        format!(
            "Questions from this wave. Decide what you can find out; ask the user the rest in ONE message, each with your recommendation: agent task tell ID \"ANSWER\"\n{}",
            lines.join("\n")
        )
    })
}
