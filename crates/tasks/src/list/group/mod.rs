//! A group takes one place in the task list and leaves its members' branches alone.

mod areas;
mod title;
pub(crate) mod hand_in;

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

use crate::outline::Outlines;
use crate::read::tasks;
use crate::repo::{event, failures, find, find_mut, new_task, now, repairing, waits_among, Fields, Repo, DAY};
use crate::workflows::{flow, kind, thin};
use crate::{stop, Args, Result};

use areas::Similarity;

pub(crate) const MIN: usize = 5;
const MAX: usize = 10;

pub(crate) fn is_group(task: &Value) -> bool {
    task["group"].is_array()
}

pub(crate) fn members(task: &Value) -> Vec<i64> {
    task.list("group").iter().filter_map(Value::as_i64).collect()
}

fn eligible(book: &Value, task: &Value, state: &str) -> bool {
    task.str("state") == state && !task.is("grouped") && !task.is("group") && !task.is("top")
        && !task.is("style_cleanup") && !task.is("fault") && !task.is("question") && !task.is("about")
        && !crate::wrap::away::is_away(task)
        && !crate::control::not_begun(book, task)
        && !repairing(book, task) && !crate::wrap::held(book, task)
        && flow(task).result != "words"
        && flow(task).stages.is_empty()
}

fn open(repo: &Repo, book: &Value, task: &Value) -> Result<bool> {
    Ok(!kind(task).is_empty() && !thin(task) && crate::outline::refused(book, task).is_none()
        && !crate::start::awaited(repo, task) && !crate::start::locked(book, task)?)
}

pub(crate) fn order(book: &Value, ids: &[i64]) -> Result<Vec<i64>> {
    let outlines = Outlines::of(book);
    let mut left = ids.iter().map(|&id| {
        let task = find(book, id)?;
        let at = task.list("tries").first().map_or(f64::MAX, |first| first.num("at"));
        Ok((id, at, waits_among(&outlines, task)?))
    }).collect::<Result<Vec<_>>>()?;
    left.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
    let mut ordered = Vec::new();
    while let Some(at) = left.iter().position(|(_, _, waits)| waits.iter().all(|id| ordered.contains(id))) {
        ordered.push(left.remove(at).0);
    }
    Ok(ordered)
}

pub(crate) fn included(task: &Value) -> impl Iterator<Item = i64> + '_ {
    task.list("group").iter().filter_map(Value::as_i64)
        .filter(|id| task["group_left"].get(id.to_string()).is_none())
}

pub(crate) fn mark_look(book: &Value, task: &mut Value) -> Result<()> {
    let look = included(task).try_fold(false, |look, id| Ok::<_, crate::Error>(look || flow(find(book, id)?).look != "none"))?;
    task["group_look"] = look.into();
    Ok(())
}

pub(crate) fn blocked(book: &Value, task: &Value) -> Result<bool> {
    if !is_group(task) {
        return Ok(false);
    }
    let ids = members(task);
    Ok(order(book, &ids)?.len() != ids.len())
}

fn attach(book: &mut Value, group: i64, ids: &[i64]) -> Result<()> {
    for &id in ids {
        let member = find_mut(book, id)?;
        member["state"] = "grouped".into();
        member["grouped"] = group.into();
    }
    let mut task = find(book, group)?.clone();
    task["group"] = json!(ids);
    // Work that came back goes first, so a group with some of it does too.
    task["first"] = ids.iter().filter_map(|&id| find(book, id).ok()).map(|member| member.num("first")).fold(0.0, f64::max).into();
    mark_look(book, &mut task)?;
    let own = find_mut(book, group)?;
    *own = task;
    own["sent"] = 0.into();
    Ok(())
}

fn make(book: &mut Value, ids: &[i64], name: Option<&str>) -> Result<i64> {
    let name = name.map(str::to_string).unwrap_or_else(|| title::of(book, ids));
    let group = new_task(book, &name, "", false, json!({
        "kind": "group", "name": name, "brief": "Complete the grouped tasks. Use their briefs and proof commands.",
        "dearest": true, "group": ids
    })).id();
    attach(book, group, ids)?;
    event(book, "grouped", json!({"task": group, "members": ids}));
    Ok(group)
}

struct Batch {
    group: Option<i64>,
    ids: Vec<i64>,
}

pub(crate) fn automatic(repo: &Repo, book: &mut Value) -> Result<()> {
    if book.is("paused") {
        return Ok(());
    }
    let list = tasks(book);
    let mut batches: Vec<_> = list.iter().filter(|task| editable(task) && !crate::control::not_begun(book, task) && task.list("group").len() < MAX)
        .map(|task| Batch { group: Some(task.id()), ids: members(task) }).collect();
    let mut candidates = Vec::new();
    let at = now();
    for task in list.iter().filter(|task| task.num("group_after") <= at && !crate::climb::big(book, task) && eligible(book, task, "open")) {
        if open(repo, book, task)? {
            candidates.push(task.id());
        }
    }
    if candidates.is_empty() || candidates.len() < MIN && batches.is_empty() {
        return Ok(());
    }
    let outlines = Outlines::of(book);
    let available: BTreeSet<_> = candidates.iter().chain(batches.iter().flat_map(|batch| &batch.ids)).copied().collect();
    let mut eligible = Vec::new();
    for id in candidates {
        if waits_among(&outlines, find(book, id)?)?.iter().all(|id| available.contains(id)) {
            eligible.push(id);
        }
    }
    let mut candidates = eligible;
    if candidates.is_empty() || candidates.len() < MIN && batches.is_empty() {
        return Ok(());
    }
    let root = repo.checkout().unwrap_or_else(|| repo.here.clone());
    let mut paths = BTreeMap::new();
    for &id in candidates.iter().chain(batches.iter().flat_map(|batch| &batch.ids)) {
        paths.insert(id, areas::paths(repo, &root, find(book, id)?)?);
    }
    let enough = candidates.len() >= MIN;
    candidates.retain(|id| !paths[id].paths.is_empty());
    let target = if enough { candidates.len().div_ceil(7) } else { candidates.len() };
    batches.extend(candidates.into_iter().map(|id| Batch { group: None, ids: vec![id] }));
    batches.sort_by_key(|batch| batch.ids.iter().min().copied());
    cluster(&mut batches, &Similarity::new(&paths), target);
    for batch in batches {
        let ordered = order(book, &batch.ids)?;
        if let Some(group) = batch.group {
            if ordered.len() > members(find(book, group)?).len() {
                attach(book, group, &ordered)?;
            }
        } else if ordered.len() >= 2 {
            make(book, &ordered, None)?;
        }
    }
    Ok(())
}

fn cluster(batches: &mut Vec<Batch>, similarity: &Similarity, target: usize) {
    loop {
        let room = batches.iter().filter(|batch| batch.group.is_none()).count() > target;
        let mut best = None;
        for (i, a) in batches.iter().enumerate() {
            for (j, b) in batches.iter().enumerate().skip(i + 1) {
                let size = a.ids.len() + b.ids.len();
                if size > MAX || a.group.is_some() && b.group.is_some() || !room && a.group.is_none() && b.group.is_none() {
                    continue;
                }
                let score = similarity.between(&a.ids, &b.ids);
                if score > 0.0 && best.is_none_or(|(old, _, _)| score > old) {
                    best = Some((score, i, j));
                }
            }
        }
        let Some((_, i, j)) = best else { break };
        let other = batches.remove(j);
        batches[i].group = batches[i].group.or(other.group);
        batches[i].ids.extend(other.ids);
    }
}

pub(crate) fn respect_finish(book: &mut Value) -> Result<()> {
    let groups: Vec<_> = tasks(book).iter().filter(|task| editable(task) && crate::control::not_begun(book, task)).map(members).collect();
    for ids in groups {
        for id in ids {
            let task = find(book, id)?;
            if !crate::control::not_begun(book, task) {
                remove(book, id)?;
            }
        }
    }
    Ok(())
}

pub(crate) fn editable(task: &Value) -> bool {
    task.is("group") && task.str("state") == "open" && task.list("tries").is_empty()
}

pub(crate) fn command(repo: &Repo, args: &Args) -> Result<()> {
    if repo.worker_slot().is_some() {
        return stop("Only the lead groups tasks.");
    }
    if let [off, id] = args.ids.as_slice() {
        if off == "off" {
            if !is_group(find(&repo.read()?, id)?) {
                return stop(format!("Task {id} is not a group."));
            }
            return crate::control::drop(repo, &Args { id: id.clone(), words: vec!["The lead dissolved the group".into()], ..Args::default() });
        }
    }
    let group = repo.change(|book| {
        let given = args.ids.iter().map(|id| find(book, id)).collect::<Result<Vec<_>>>()?;
        let existing: BTreeSet<_> = given.iter().filter_map(|task| {
            if is_group(task) { Some(task.id()) } else { task["grouped"].as_i64() }
        }).collect();
        if existing.len() > 1 {
            return stop("Name at most one existing group.");
        }
        let existing = existing.first().copied();
        let mut ids = match existing {
            Some(group) if editable(find(book, group)?) => {
                let selected: Vec<_> = given.iter().filter(|task| task["grouped"].as_i64() == Some(group)).map(|task| task.id()).collect();
                if selected.is_empty() { members(find(book, group)?) } else { selected }
            }
            Some(group) => return stop(format!("Group {group} has already started or closed.")),
            None => Vec::new(),
        };
        for task in given.into_iter().filter(|task| !is_group(task) && !task.is("grouped")) {
            if !eligible(book, task, "open") || !open(repo, book, task)? {
                return stop(format!("Task {} cannot be grouped.", task.id()));
            }
            ids.push(task.id());
        }
        ids.sort_unstable();
        ids.dedup();
        if !(2..=MAX).contains(&ids.len()) {
            return stop("Choose 2 to 10 tasks.");
        }
        let ordered = order(book, &ids)?;
        if ordered.len() != ids.len() {
            return stop("Every unfinished task that these tasks need must be in the group.");
        }
        let name = args.title.as_deref().map(|name| crate::add::named(book, name, existing)).transpose()?;
        if let Some(group) = existing {
            let removed: Vec<_> = members(find(book, group)?).into_iter().filter(|id| !ordered.contains(id)).collect();
            attach(book, group, &ordered)?;
            for id in removed {
                remove(book, id)?;
            }
            if let Some(name) = name {
                find_mut(book, group)?["name"] = name.into();
            }
            Ok(group)
        } else {
            make(book, &ordered, name.as_deref())
        }
    })?;
    repo.caller.say(format!("Grouped as task {group}."));
    Ok(())
}

pub(crate) fn remove(book: &mut Value, id: i64) -> Result<()> {
    let Some(group) = find(book, id)?["grouped"].as_i64() else { return Ok(()) };
    let member = find_mut(book, id)?;
    member["grouped"] = Value::Null;
    if member.str("state") == "grouped" {
        member["state"] = "open".into();
    }
    let mut task = find(book, group)?.clone();
    task.list_mut("group").retain(|member| member.as_i64() != Some(id));
    mark_look(book, &mut task)?;
    let too_small = task.str("state") == "open" && task.list("group").len() < 2 && task.list("tries").is_empty();
    *find_mut(book, group)? = task;
    if too_small {
        dissolve(book, group, "Fewer than two members remain")?;
    }
    Ok(())
}

pub(crate) fn dissolve(book: &mut Value, group: i64, why: &str) -> Result<()> {
    let ids = members(find(book, group)?);
    for id in ids {
        let task = find_mut(book, id)?;
        if task["grouped"].as_i64() == Some(group) {
            task["grouped"] = Value::Null;
            task["state"] = "open".into();
            task["finished"] = "".into();
            task["sent"] = 0.into();
            task["group_after"] = (now() + DAY).into();
        }
    }
    let task = find_mut(book, group)?;
    task["state"] = "dropped".into();
    task["dropped"] = why.into();
    event(book, "dissolved", json!({"task": group}));
    Ok(())
}

pub(crate) fn member_update(book: &mut Value, group: i64, words: &str, pictures: &[String]) -> Result<bool> {
    let task = find_mut(book, group)?;
    task.list_mut("words").push(words.into());
    task.list_mut("sent_pictures").extend(pictures.iter().cloned().map(Value::from));
    let state = task.str("state");
    if matches!(state, "queued" | "building" | "judging") {
        task["state"] = "open".into();
        task["slot"] = Value::Null;
        task["finished"] = "".into();
        task["passed"] = false.into();
        task["sent"] = 0.into();
    }
    Ok(task.str("state") == "running")
}

pub(crate) fn failed(book: &mut Value, id: i64) -> Result<()> {
    let task = find(book, id)?;
    if task.is("group") && failures(task).len() >= 2 {
        dissolve(book, id, "The group failed twice")?;
    }
    Ok(())
}

pub(crate) fn queue(book: &mut Value) -> Result<bool> {
    if book.is("paused") {
        return Ok(false);
    }
    let at = now();
    let ids: Vec<_> = tasks(book).iter().filter(|task| task.num("group_after") <= at && eligible(book, task, "queued") && task.is("finished") && !task.is("files"))
        .map(Fields::id).collect();
    let failed = book.list("joint_check_failed");
    if ids.len() < MIN || !failed.iter().any(|id| id.as_i64().is_some_and(|id| ids.contains(&id))) {
        return Ok(false);
    }
    let ordered = order(book, &ids)?;
    if ordered.len() < MIN {
        return Ok(false);
    }
    make(book, &ordered, None)?;
    book["joint_check_failed"] = false.into();
    Ok(true)
}
