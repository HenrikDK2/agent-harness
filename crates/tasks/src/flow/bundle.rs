//! Which bundle a wish goes to. The lead says of each wish how large it is and what it is about, and the program does the
//! rest: small ones about the same thing together, a large one alone, and all anew with each wish that comes in.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

use super::book::{add_items, also_after, find, find_mut, held_by, joinable, name_of, new_bundle, MOST};
use crate::repo::{event, Fields, Repo};
use crate::{stop, Result};

/// How much of a bundle a wish takes, of `MOST`.
const SIZES: [(&str, usize); 3] = [("small", 1), ("medium", 4), ("large", MOST)];
/// What has nothing in common shares a bundle only up to here: beyond, two workers are faster than one.
const MIXED: usize = 4;
const HOW: &str = "Each wish begins with its size and what it is about: agent task add \"small doors: The handles are too dark\" \"large hair: ...\"\n\
small: minutes. medium: up to an hour. large: more, or several systems. About: one or two words, the same ones for the same thing.";

/// A wish as the lead gives it: \"SIZE AREA: WORDS\".
pub(super) struct Wish {
    size: &'static str,
    area: String,
    words: String,
}

impl Wish {
    fn read(given: &str) -> Option<Wish> {
        let (label, words) = given.split_once(':')?;
        let (size, area) = label.trim().split_once(char::is_whitespace)?;
        let size = SIZES.iter().map(|(name, _)| *name).find(|name| name.eq_ignore_ascii_case(size))?;
        let (area, words) = (area.trim().to_lowercase(), words.trim().to_string());
        ((1..=3).contains(&area.split_whitespace().count()) && !words.is_empty()).then_some(Wish { size, area, words })
    }

    fn label(&self, item: &mut Value) {
        item["size"] = self.size.into();
        item["area"] = self.area.as_str().into();
    }

    pub fn words(&self) -> &str {
        &self.words
    }
}

pub(super) fn read(book: &Value, given: &[String]) -> Result<Vec<Wish>> {
    let wishes: Vec<Wish> = given.iter().filter_map(|each| Wish::read(each)).collect();
    if wishes.len() == given.len() {
        return Ok(wishes);
    }
    let areas = areas(book);
    let known = if areas.is_empty() { String::new() } else { format!("\nOpen now: {}", areas.join(", ")) };
    stop(format!("Nothing was added. {HOW}{known}"))
}

/// What the open work is about.
pub(super) fn areas(book: &Value) -> Vec<String> {
    let open = book.list("tasks").iter().filter(|task| !matches!(task.str("state"), "accepted" | "dropped"));
    open.flat_map(wanted).map(|item| item.str("area").to_string()).filter(|area| !area.is_empty()).collect::<BTreeSet<_>>().into_iter().collect()
}

fn wanted(task: &Value) -> impl Iterator<Item = &Value> {
    task.list("items").iter().filter(|item| matches!(item.str("state"), "open" | "done"))
}

/// One without a size is from before there were any, and fills its bundle.
fn weight(size: &str) -> usize {
    SIZES.iter().find(|(name, _)| *name == size).map_or(MOST, |(_, much)| *much)
}

fn load<'a>(items: impl IntoIterator<Item = &'a Value>) -> usize {
    items.into_iter().map(|item| weight(item.str("size"))).sum()
}

/// "door" and "doors", or "hair" and "character hair", are the same.
fn alike(one: &str, other: &str) -> bool {
    let words = |area: &str| area.split(|letter: char| !letter.is_alphanumeric()).filter(|word| !word.is_empty()).map(|word| word.strip_suffix('s').unwrap_or(word).to_string()).collect::<BTreeSet<_>>();
    let (one, other) = (words(one), words(other));
    !one.is_empty() && !other.is_empty() && (one.is_subset(&other) || other.is_subset(&one))
}

/// Into this one bundle, as the user wants it.
pub(super) fn into(repo: &Repo, book: &mut Value, id: i64, wishes: &[Wish]) -> Result<()> {
    let task = find(book, id)?;
    if !joinable(repo, task) || load(wanted(task)) + wishes.iter().map(|wish| weight(wish.size)).sum::<usize>() > MOST {
        return stop(format!("Bundle {} takes no more: it is handed in, or full. Nothing was added. Leave --to out, and the program finds a place.", super::book::called(task)));
    }
    let task = find_mut(book, id)?;
    for wish in wishes {
        put(task, wish);
    }
    task["fixed"] = true.into();
    Ok(())
}

fn put(task: &mut Value, wish: &Wish) {
    add_items(task, std::slice::from_ref(&wish.words));
    if let Some(item) = task.list_mut("items").last_mut() {
        wish.label(item);
    }
}

/// Whether nobody knows this bundle yet but the program, so that its wishes can still go elsewhere.
fn loose(task: &Value) -> bool {
    let untouched = task.str("state") == "waiting" && ["quick", "tries", "after", "fixed", "found", "notes", "fault", "fails"].iter().all(|key| !task.is(key));
    untouched && task.list("items").iter().all(|item| item.str("state") == "open" && item.is("size"))
}

/// A wish on its way to a bundle: its item, the bundle it was in, and its place among those that came in now.
struct Part {
    item: Value,
    from: i64,
    new: Option<usize>,
}

/// Puts each wish where it belongs, and says where. What no worker has begun is put together anew. With a name, or after
/// others, the wishes get bundles of their own, apart from all there are.
pub(super) fn place(repo: &Repo, book: &mut Value, wishes: &[Wish], name: Option<&str>, after: &[i64]) -> Result<(Vec<i64>, Vec<String>)> {
    let mut went = vec![0; wishes.len()];
    let apart = name.is_some() || !after.is_empty();
    let mut parts = Vec::new();
    if !apart {
        for task in book.list("tasks").iter().filter(|task| loose(task)) {
            parts.extend(task.list("items").iter().map(|item| Part { item: item.clone(), from: task.id(), new: None }));
        }
    }
    for (at, wish) in wishes.iter().enumerate() {
        let home = if apart { None } else { begun(repo, book, wish) };
        if let Some(id) = home {
            put(find_mut(book, id)?, wish);
            went[at] = id;
            continue;
        }
        let mut item = json!({});
        add_items(&mut item, std::slice::from_ref(&wish.words));
        let mut item = item["items"][0].take();
        wish.label(&mut item);
        parts.push(Part { item, from: 0, new: Some(at) });
    }
    let was: Vec<i64> = parts.iter().map(|part| part.from).filter(|id| *id != 0).collect::<BTreeSet<_>>().into_iter().collect();
    let groups = group(parts, name.is_some());
    // A bundle keeps its number where most of it stays, as a worker may be on its way to it.
    let mut taken: BTreeSet<i64> = BTreeSet::new();
    let mut ids = Vec::new();
    for group in &groups {
        let mut votes: BTreeMap<i64, usize> = BTreeMap::new();
        for part in group.iter().filter(|part| part.from != 0 && !taken.contains(&part.from)) {
            *votes.entry(part.from).or_default() += 1;
        }
        let id = votes.into_iter().max_by_key(|(id, much)| (*much, -id)).map(|(id, _)| id);
        taken.extend(id);
        ids.push(id);
    }
    let mut moved: BTreeMap<i64, BTreeSet<i64>> = BTreeMap::new();
    for (at, (group, id)) in groups.into_iter().zip(ids).enumerate() {
        let id = id.unwrap_or_else(|| new_bundle(book, "", &[], false));
        for part in &group {
            if let Some(new) = part.new {
                went[new] = id;
            } else if part.from != id {
                moved.entry(part.from).or_default().insert(id);
            }
        }
        if !was.contains(&id) {
            event(book, "added", json!({"task": id}));
        }
        let task = find_mut(book, id)?;
        task["name"] = match name {
            Some(name) if at == 0 => name_of(name),
            _ => named(&group),
        }
        .into();
        if apart {
            task["after"] = after.into();
            task["fixed"] = name.is_some().into();
        }
        task["items"] = group.into_iter().enumerate().map(|(n, mut part)| {
            part.item["n"] = (n + 1).into();
            part.item
        }).collect::<Vec<_>>().into();
    }
    let mut said = Vec::new();
    for (from, to) in moved {
        let to: Vec<i64> = to.into_iter().collect();
        also_after(book, from, &to);
        if !taken.contains(&from) {
            let to = to.iter().map(i64::to_string).collect::<Vec<_>>().join(", ");
            let old = find_mut(book, from)?;
            old["state"] = "dropped".into();
            old["dropped"] = format!("Its wishes are in bundle {to} now").into();
            old["items"] = json!([]);
            said.push(format!("  Bundle {from} is part of bundle {to} now"));
        }
    }
    Ok((went, said))
}

/// One that a worker has or that is fixed, and that is about the same. Not one that failed, which is with a dearer worker,
/// and not one that waits for another.
fn begun(repo: &Repo, book: &Value, wish: &Wish) -> Option<i64> {
    let fits = |task: &&Value| !loose(task) && task.int("fails") == 0 && joinable(repo, task) && held_by(book, task).is_none() && load(wanted(task)) + weight(wish.size) <= MOST;
    book.list("tasks").iter().filter(fits).find(|task| wanted(task).any(|item| alike(item.str("area"), &wish.area))).map(Fields::id)
}

fn group(parts: Vec<Part>, one: bool) -> Vec<Vec<Part>> {
    let much = |group: &[Part]| load(group.iter().map(|part| &part.item));
    let mut groups: Vec<Vec<Part>> = Vec::new();
    for part in parts {
        // One about two things brings together what is there of both.
        let weight = weight(part.item.str("size"));
        let same = |group: &[Part]| one || group.iter().any(|each| alike(each.item.str("area"), part.item.str("area")));
        let (mut with, mut rest, mut place) = (Vec::new(), Vec::new(), None);
        for group in groups {
            if same(&group) && much(&with) + much(&group) + weight <= MOST {
                place.get_or_insert(rest.len());
                with.extend(group);
            } else {
                rest.push(group);
            }
        }
        with.push(part);
        rest.insert(place.unwrap_or(rest.len()), with);
        groups = rest;
    }
    // The little that is left over shares a worker.
    let mut all: Vec<Vec<Part>> = Vec::new();
    for group in groups {
        match all.iter_mut().find(|each| much(each) + much(&group) <= MIXED) {
            Some(each) => each.extend(group),
            None => all.push(group),
        }
    }
    all
}

fn named(group: &[Part]) -> String {
    if let [one] = group {
        return name_of(one.item.str("words"));
    }
    let mut areas: Vec<&str> = Vec::new();
    for part in group {
        let area = part.item.str("area");
        if !areas.contains(&area) {
            areas.push(area);
        }
    }
    let said = areas.join(", ");
    let mut letters = said.chars();
    name_of(&letters.next().map_or(String::new(), |first| first.to_uppercase().chain(letters).collect()))
}

/// What is left of a large item, once a first part of it works: one bundle after another, as each rests on the one before.
pub(super) fn rest(book: &mut Value, id: i64, number: i64, steps: &[String]) -> Result<Vec<i64>> {
    let task = find(book, id)?.clone();
    let area = task.list("items").iter().find(|item| item.int("n") == number).map_or("", |item| item.str("area")).to_string();
    let mut made: Vec<i64> = Vec::new();
    for step in steps {
        let new = new_bundle(book, &name_of(step), std::slice::from_ref(step), false);
        let piece = find_mut(book, new)?;
        piece["items"][0]["area"] = area.as_str().into();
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
