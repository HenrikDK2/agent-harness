//! The list's file in Python's form.

use serde::de::{DeserializeSeed, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};
use crate::Result;
use super::*;

/// One Python literal: a string, a whole number, True, False or a list of these. A comment may follow.
pub(super) fn literal(at: &mut std::iter::Peekable<std::str::Chars>, last: bool) -> Option<Value> {
    fn space(at: &mut std::iter::Peekable<std::str::Chars>) {
        while at.next_if(|c| c.is_whitespace()).is_some() {}
    }
    space(at);
    let found = match *at.peek()? {
        '[' => {
            at.next();
            let mut list = Vec::new();
            loop {
                space(at);
                if at.next_if_eq(&']').is_some() {
                    break;
                }
                list.push(literal(at, false)?);
                space(at);
                if at.next_if_eq(&',').is_none() {
                    at.next_if_eq(&']')?;
                    break;
                }
            }
            Value::Array(list)
        }
        '"' | '\'' => {
            let mut words = String::new();
            // Strings side by side are one.
            while let Some(quote) = at.next_if(|&c| c == '"' || c == '\'') {
                loop {
                    match at.next()? {
                        c if c == quote => break,
                        '\\' => match at.next()? {
                            'n' => words.push('\n'),
                            't' => words.push('\t'),
                            'r' => words.push('\r'),
                            c @ ('\\' | '"' | '\'') => words.push(c),
                            c => words.extend(['\\', c]),
                        },
                        c => words.push(c),
                    }
                }
                space(at);
            }
            Value::String(words)
        }
        _ => {
            let mut word = String::new();
            while let Some(c) = at.next_if(|&c| c.is_alphanumeric() || "_+-.".contains(c)) {
                word.push(c);
            }
            match word.as_str() {
                "True" => Value::Bool(true),
                "False" => Value::Bool(false),
                _ => Value::from(word.replace('_', "").parse::<i64>().ok()?),
            }
        }
    };
    space(at);
    (!last || matches!(at.peek(), None | Some('#'))).then_some(found)
}

/// The list from the file's bytes. None when it is damaged.
pub(super) fn parse_list(bytes: Vec<u8>, lean: bool) -> Option<Map<String, Value>> {
    let mut list = String::from_utf8(bytes).ok()?;
    if list.contains("\\udc") {
        list = own_escapes(&list);
    }
    if !lean {
        return serde_json::from_str(&list).ok();
    }
    let mut reader = serde_json::Deserializer::from_str(&list);
    let found = Lean::List.deserialize(&mut reader).ok()?;
    reader.end().ok()?;
    match found {
        Value::Object(found) => Some(found),
        _ => None,
    }
}

/// Reads the list and passes over what `glance` leaves out.
#[derive(Clone, Copy)]
enum Lean {
    List,
    Tasks,
    Task,
}

impl<'de> DeserializeSeed<'de> for Lean {
    type Value = Value;
    fn deserialize<D: Deserializer<'de>>(self, from: D) -> std::result::Result<Value, D::Error> {
        match self {
            Lean::Tasks => from.deserialize_seq(self),
            _ => from.deserialize_map(self),
        }
    }
}

impl<'de> Visitor<'de> for Lean {
    type Value = Value;
    fn expecting(&self, out: &mut std::fmt::Formatter) -> std::fmt::Result {
        out.write_str("the list of tasks")
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> std::result::Result<Value, A::Error> {
        let mut found = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            match (self, key.as_str()) {
                (Lean::List, "events" | "known") | (Lean::Task, "live" | "live_now") => {
                    map.next_value::<IgnoredAny>()?;
                }
                (Lean::List, "tasks") => {
                    let tasks = map.next_value_seed(Lean::Tasks)?;
                    found.insert(key, tasks);
                }
                _ => {
                    let value = map.next_value()?;
                    found.insert(key, value);
                }
            }
        }
        Ok(Value::Object(found))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut list: A) -> std::result::Result<Value, A::Error> {
        let mut found = Vec::new();
        while let Some(task) = list.next_element_seed(Lean::Task)? {
            found.push(task);
        }
        Ok(Value::Array(found))
    }
}

/// Python writes a byte that is not UTF-8 as half a pair, which serde refuses. It becomes its character here.
fn own_escapes(list: &str) -> String {
    let mut out = String::with_capacity(list.len());
    let (mut rest, mut first_half) = (list, false);
    while let Some(at) = rest.find('\\') {
        first_half &= at == 0;
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let code = rest.get(1..6).and_then(|escape| u32::from_str_radix(escape.strip_prefix('u')?, 16).ok());
        let length = if code.is_some() { 6 } else { 1 + rest[1..].chars().next().map_or(0, char::len_utf8) };
        match code {
            Some(code @ 0xDC80..=0xDCFF) if !first_half => out.extend(char::from_u32(ESCAPED + code - 0xDC00)),
            _ => out.push_str(&rest[..length]),
        }
        first_half = matches!(code, Some(0xD800..=0xDBFF));
        rest = &rest[length..];
    }
    out.push_str(rest);
    out
}

/// As Python's `json.dump(book, indent=1)` writes it: ASCII only.
pub fn list_bytes(book: &Value) -> Result<Vec<u8>> {
    let mut pretty = Vec::new();
    let format = serde_json::ser::PrettyFormatter::with_indent(b" ");
    serde::Serialize::serialize(book, &mut serde_json::Serializer::with_formatter(&mut pretty, format))?;
    Ok(ascii(&String::from_utf8_lossy(&pretty)).into_bytes())
}

/// JSON with all beyond ASCII escaped. Such characters are only ever inside strings.
pub fn ascii(json: &str) -> String {
    let mut out = String::with_capacity(json.len() + json.len() / 8);
    let mut from = 0;
    for (at, c) in json.char_indices().filter(|&(_, c)| c >= '\x7f') {
        out.push_str(&json[from..at]);
        from = at + c.len_utf8();
        match escaped(c) {
            Some(b) => out.push_str(&format!("\\udc{b:02x}")),
            None => c.encode_utf16(&mut [0; 2]).iter().for_each(|unit| out.push_str(&format!("\\u{unit:04x}"))),
        }
    }
    out.push_str(&json[from..]);
    out
}
