//! Small readings of the task list.

use serde_json::Value;

use super::repo::Fields;

pub(crate) fn tasks(book: &Value) -> &[Value] {
    book.list("tasks")
}

pub(crate) fn finished(task: &Value) -> bool {
    matches!(task.str("state"), "accepted" | "dropped")
}

/// A field that Python's list holds as a number, matched against one.
pub(crate) fn same(value: &Value, number: i64) -> bool {
    value.as_i64() == Some(number)
}

pub(crate) fn holds(task: &Value, key: &str, number: i64) -> bool {
    task.list(key).iter().any(|each| same(each, number))
}

pub(crate) fn joined(ids: &[i64]) -> String {
    ids.iter().map(i64::to_string).collect::<Vec<_>>().join(", ")
}

/// The last `count` of these.
fn last<T>(all: &[T], count: usize) -> &[T] {
    &all[all.len().saturating_sub(count)..]
}
