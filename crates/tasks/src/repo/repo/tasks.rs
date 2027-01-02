//! What happened, as the list remembers it.

use super::*;
use serde_json::{json, Value};

/// `more` is an object with the event's other fields.
pub fn event(book: &mut Value, kind: &str, more: Value) {
    let mut event = json!({"at": now(), "kind": kind});
    if let (Value::Object(event), Value::Object(more)) = (&mut event, more) {
        event.extend(more);
    }
    book.list_mut("events").push(event);
}
