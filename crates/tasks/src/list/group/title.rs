//! Name a group from the wishes in it.

use serde_json::Value;

use crate::read::{finished, tasks};
use crate::repo::{find, Fields};

fn wish(text: &str) -> String {
    text.split_whitespace()
        .filter(|word| !word.contains('/') && !word.trim_matches(|c: char| !c.is_alphanumeric()).contains('.'))
        .map(|word| word.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|word| !word.is_empty())
        .take(2)
        .collect::<Vec<_>>().join(" ")
}

pub(super) fn of(book: &Value, ids: &[i64]) -> String {
    let members: Vec<_> = ids.iter().filter_map(|id| find(book, id).ok()).collect();
    let mut names: Vec<_> = members.iter().map(|task| {
        task.str("name").split_whitespace().take(2).collect::<Vec<_>>().join(" ")
    }).filter(|name| !name.is_empty()).collect();
    if names.is_empty() {
        names = members.iter().filter_map(|task| task.strs("words").first().copied())
            .map(wish).filter(|name| !name.is_empty()).collect();
    }
    let unique = |name: &str| {
        let name = name.to_lowercase();
        !tasks(book).iter().any(|task| !finished(task) && task.str("name").to_lowercase() == name)
    };
    let mut name = names.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
    if name.is_empty() {
        name = "Grouped work".into();
    }
    for next in names.iter().skip(3) {
        if unique(&name) {
            return name;
        }
        name.push_str(", ");
        name.push_str(next);
    }
    if unique(&name) {
        return name;
    }
    (book.int("next")..).map(|id| format!("{name} ({id})")).find(|name| unique(name)).unwrap_or(name)
}
