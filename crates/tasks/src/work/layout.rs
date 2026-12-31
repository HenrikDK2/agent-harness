//! The alignment and spacing of what a screen task shows, measured on its pictures (`agent layout`), so that nobody has to
//! see them: beneath the result of `proof`, once more at `done`, and for the judge what was left.

use serde_json::{json, Value};
use std::path::PathBuf;

use super::claim::last_try;
use super::repo::{find_mut, Fields, Repo};
use super::workflows::flow;
use super::{stop, Result};

/// Only for the kinds of work whose outline is a layout, and not for the pictures that lay ours beside a reference.
fn measure(repo: &Repo, task: &Value, pictures: &Value, views: &Value) -> Option<agent_layout::Report> {
    if flow(task).outline != "layout" {
        return None;
    }
    let views = views.as_array().map(Vec::as_slice).unwrap_or_default();
    let ours: Vec<PathBuf> = pictures.as_array()?.iter().filter(|each| !views.contains(each)).filter_map(Value::as_str).filter(|path| path.ends_with(".png")).map(PathBuf::from).collect();
    let folder = repo.home.join("pictures");
    let report = agent_layout::report(&ours, None, |at, _| folder.join(format!("layout-{}-{}.png", task.id(), at + 1)));
    (!report.lines.is_empty()).then_some(report)
}

fn listed(lines: &[&str], marked: &[&str]) -> String {
    format!("  {}\nMarked, show it to the user: {}", lines.join("\n  "), marked.join(" "))
}

fn marked(report: &agent_layout::Report) -> Vec<String> {
    report.marked.iter().map(|path| path.to_string_lossy().into_owned()).collect()
}

/// What `proof` adds beneath its result.
pub fn beneath(repo: &Repo, task: &Value, shown: &Value) -> Option<String> {
    let report = measure(repo, task, &shown["pictures"], &shown["views"])?;
    let lines: Vec<&str> = report.lines.iter().map(String::as_str).collect();
    let marked = marked(&report);
    Some(format!("Alignment and spacing, measured on your pictures; repair these:\n{}", listed(&lines, &marked.iter().map(String::as_str).collect::<Vec<_>>())))
}

/// `done` is refused once for what is still off. The second time it passes, and the judge is told.
pub fn refuse(repo: &Repo, task: &mut Value) -> Result<()> {
    let found = measure(repo, task, &task["shown"]["pictures"], &task["shown"]["views"]);
    if found.is_none() && !task.is("measured") {
        return Ok(());
    }
    let at = last_try(task)["at"].clone();
    let refused = task.is("measured") && task["measured"]["at"] == at;
    task["measured"] = found.as_ref().map_or(Value::Null, |report| json!({"at": at, "lines": report.lines, "marked": marked(report)}));
    let id = task.id();
    let kept = task["measured"].clone();
    repo.change(|book| {
        find_mut(book, id)?["measured"] = kept.clone();
        Ok(())
    })?;
    if kept.is_null() || refused {
        return Ok(());
    }
    stop(format!(
        "Alignment and spacing are off, measured on your pictures:\n{}\nRepair them, then: agent task proof {called}, and `done` again. Meant so? Run the same `done` again: the judge is shown them.",
        listed(&kept["lines"].as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>(), &kept["marked"].as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>()),
        called = task.str("called")
    ))
}

/// What the judge is told of it.
pub fn evidence(task: &Value) -> Vec<String> {
    if !task.is("measured") {
        return Vec::new();
    }
    let measured = &task["measured"];
    let strs = |key: &str| measured[key].as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join("\n    ");
    vec![format!("  Measured, the worker left these:\n    {}\n  Marked picture, show it to the user: {}", strs("lines"), measured["marked"].as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join(" "))]
}
