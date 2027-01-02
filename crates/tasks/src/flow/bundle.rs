//! Which bundle a wish goes to. The program puts small ones about the same thing together and gives a large one a bundle of
//! its own, so that no lead has to think about it, and no worker gets more than it can finish.

use std::collections::BTreeSet;

use serde_json::Value;

use super::book::{add_items, find, find_mut, held_by, joinable, name_of, new_bundle, MOST};
use crate::repo::{event, Fields, Repo};
use crate::Result;

/// A wish of up to so many letters counts as one. A longer one names several things, and counts for more.
const SHORT: usize = 120;
const LETTERS: usize = 30;
/// What has nothing in common shares a bundle only up to here: beyond, two workers are faster than one.
const MIXED: usize = 4;
/// So much has to be shared. A word that many bundles have says little about any of them.
const ALIKE: f64 = 0.5;
/// Words of any wish, which say nothing about where it belongs.
const COMMON: &str = "able about actual add added after again agent all also always another anything automatic automatically bad because been before being best better both build cannot change check code could create current different does doesn don done down each easy every everything fast faster feature file find fix from game give good great have help here implement improve into instead issue just keep less like little look lot make makes making many maybe more most much must need never nice only other please possible problem project properly really remove replace right same see should show simple since slow small some something still such support sure system take than that the their them then there these they thing this those time tool update use used user uses using very want way well were what when where which while will with without work works would wrong your";

fn topics(text: &str) -> BTreeSet<String> {
    let lower = text.to_lowercase();
    let words = lower.split(|letter: char| !letter.is_alphanumeric()).filter(|word| word.chars().count() > 3 && !COMMON.split(' ').any(|each| each == *word));
    // "models" and "modeling" are about a model.
    words.map(|word| ["ing", "ed", "es", "s"].iter().find_map(|end| word.strip_suffix(end).filter(|stem| stem.chars().count() > 3)).unwrap_or(word).to_string()).collect()
}

fn open(task: &Value) -> impl Iterator<Item = &Value> {
    task.list("items").iter().filter(|item| matches!(item.str("state"), "open" | "done"))
}

fn weight_of(words: &str, large: bool) -> usize {
    let letters = words.chars().count();
    if large { MOST } else if letters <= SHORT { 1 } else { (letters / LETTERS).min(MOST) }
}

/// How full a bundle is, of `MOST`.
pub(super) fn load(task: &Value) -> usize {
    open(task).map(|item| weight_of(item.str("words"), item.is("large"))).sum()
}

pub(super) fn fits(task: &Value, wishes: &[String], large: bool) -> bool {
    load(task) + wishes.iter().map(|wish| weight_of(wish, large)).sum::<usize>() <= MOST
}

/// Puts each wish where it belongs, and says where. With a name they get bundles of their own, apart from all there are.
pub(super) fn place(repo: &Repo, book: &mut Value, wishes: &[String], large: bool, name: Option<&str>, after: &[i64]) -> Result<Vec<i64>> {
    let (mut made, mut went) = (Vec::new(), Vec::new());
    for wish in wishes {
        let id = match home(repo, book, wish, large, &made, name.is_some(), !after.is_empty()) {
            Some(id) => id,
            None => {
                let called = name.filter(|_| made.is_empty()).unwrap_or(wish);
                let id = new_bundle(book, &name_of(called), &[], false);
                find_mut(book, id)?["after"] = after.into();
                event(book, "added", serde_json::json!({"task": id}));
                made.push(id);
                id
            }
        };
        let task = find_mut(book, id)?;
        add_items(task, std::slice::from_ref(wish));
        if let (true, Some(item)) = (large, task.list_mut("items").last_mut()) {
            item["large"] = true.into();
        }
        went.push(id);
    }
    Ok(went)
}

fn home(repo: &Repo, book: &Value, wish: &str, large: bool, made: &[i64], named: bool, waits: bool) -> Option<i64> {
    let all: Vec<(&Value, BTreeSet<String>)> = book.list("tasks").iter().filter(|task| !matches!(task.str("state"), "accepted" | "dropped")).map(|task| (task, open(task).flat_map(|item| topics(item.str("words"))).collect())).collect();
    // One that failed is with a dearer worker, and one that waits for another would hold the wish up.
    let free = |task: &Value| made.contains(&task.id()) || (!named && !waits && task.int("fails") == 0 && held_by(book, task).is_none());
    let room: Vec<&(&Value, BTreeSet<String>)> = all.iter().filter(|(task, _)| free(task) && joinable(repo, task) && load(task) + weight_of(wish, large) <= MOST).collect();
    let mine = topics(wish);
    let alike = |theirs: &BTreeSet<String>| mine.intersection(theirs).map(|word| 1.0 / all.iter().filter(|(_, words)| words.contains(word)).count() as f64).sum::<f64>();
    let best = room.iter().map(|(task, words)| (alike(words), task.id())).filter(|(much, _)| *much >= ALIKE).max_by(|one, two| one.0.total_cmp(&two.0).then(two.1.cmp(&one.1)));
    let most = if named { MOST } else { MIXED };
    best.map(|(_, id)| id).or_else(|| room.iter().find(|(task, _)| task.str("state") == "waiting" && load(task) + weight_of(wish, large) <= most).map(|(task, _)| task.id()))
}

/// What is left of a large item, once a first part of it works: one bundle after another, as each rests on the one before.
pub(super) fn rest(book: &mut Value, id: i64, number: i64, steps: &[String]) -> Result<Vec<i64>> {
    let task = find(book, id)?.clone();
    let mut made: Vec<i64> = Vec::new();
    for step in steps {
        let new = new_bundle(book, &name_of(step), std::slice::from_ref(step), false);
        let piece = find_mut(book, new)?;
        for key in ["notes", "app"] {
            piece[key] = task[key].clone();
        }
        piece["after"] = vec![made.last().copied().unwrap_or(id)].into();
        piece["found"] = format!("This is the rest of \"{}\", of which a first part works.", task.list("items").iter().find(|item| item.int("n") == number).map_or("", |item| item.str("words"))).into();
        made.push(new);
    }
    super::book::also_after(book, id, &made);
    Ok(made)
}
