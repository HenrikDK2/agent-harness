//! JSON read and written as Python's `json` does it: the same things are accepted, keys keep their order, and the
//! text that comes out is the same byte for byte. Strings are bytes, so that a lone `\udxxx` survives.

/// How deep values may lie in each other before the text counts as broken.
const DEEPEST: usize = 500;

#[derive(Clone, Debug)]
pub enum Value {
    Null,
    Bool(bool),
    /// A whole number, as written.
    Int(String),
    Float(f64),
    Str(Vec<u8>),
    Arr(Vec<Value>),
    Obj(Vec<(Vec<u8>, Value)>),
}

use Value::{Arr, Bool, Float, Int, Null, Obj, Str};

impl Value {
    pub fn text(text: impl AsRef<[u8]>) -> Value {
        Str(text.as_ref().to_vec())
    }

    pub fn object<const N: usize>(pairs: [(&str, Value); N]) -> Value {
        Obj(pairs.into_iter().map(|(key, value)| (key.as_bytes().to_vec(), value)).collect())
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Obj(pairs) => pairs.iter().find(|(name, _)| name == key.as_bytes()).map(|(_, value)| value),
            _ => None,
        }
    }

    /// In its old place when the key is there, else at the end.
    pub fn set(&mut self, key: &str, value: Value) {
        if let Obj(pairs) = self {
            match pairs.iter_mut().find(|(name, _)| name == key.as_bytes()) {
                Some((_, held)) => *held = value,
                None => pairs.push((key.as_bytes().to_vec(), value)),
            }
        }
    }

    pub fn str(&self) -> Option<&[u8]> {
        match self {
            Str(text) => Some(text),
            _ => None,
        }
    }

    pub fn truthy(&self) -> bool {
        match self {
            Null => false,
            Bool(value) => *value,
            Int(raw) => raw.bytes().any(|c| c.is_ascii_digit() && c != b'0'),
            Float(value) => *value != 0.0,
            Str(text) => !text.is_empty(),
            Arr(items) => !items.is_empty(),
            Obj(pairs) => !pairs.is_empty(),
        }
    }

    fn number(&self) -> Option<f64> {
        match self {
            Bool(value) => Some(*value as u8 as f64),
            Int(raw) => raw.parse().ok(),
            Float(value) => Some(*value),
            _ => None,
        }
    }

    /// As `==` in Python: the order of keys does not count, and 1, 1.0 and true are one.
    pub fn same(&self, other: &Value) -> bool {
        match (self, other) {
            (Null, Null) => true,
            (Str(a), Str(b)) => a == b,
            (Arr(a), Arr(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.same(b)),
            (Obj(a), Obj(b)) => a.len() == b.len() && a.iter().all(|(key, value)| b.iter().any(|(other, held)| other == key && value.same(held))),
            _ => self.number().is_some() && self.number() == other.number(),
        }
    }
}

struct Reader<'a> {
    text: &'a [u8],
    at: usize,
    depth: usize,
    /// The only keys that are held, when they are named.
    only: Option<&'a [&'a str]>,
    /// In a value that nobody asked for: it is read by the same rules, and nothing of it is held.
    passing: bool,
}

/// Nothing when `json.loads` would fail.
pub fn parse(text: &[u8]) -> Option<Value> {
    read(text, None)
}

/// As `parse`, but the objects hold only these keys, at every depth. For a long text of which little is wanted.
pub fn parse_only(text: &[u8], keys: &[&str]) -> Option<Value> {
    read(text, Some(keys))
}

fn read(text: &[u8], only: Option<&[&str]>) -> Option<Value> {
    std::str::from_utf8(text).ok()?;
    let mut reader = Reader { text, at: 0, depth: 0, only, passing: false };
    reader.space();
    let value = reader.value()?;
    reader.space();
    (reader.at == text.len()).then_some(value)
}

/// How many bytes from here on stand for themselves in a string. Eight are looked at together: a list is mostly such text.
fn plain(text: &[u8]) -> usize {
    const ONES: u64 = u64::MAX / 255;
    // The lowest byte that is marked is below `limit`; those above it may be marked wrongly.
    let below = |word: u64, limit: u64| word.wrapping_sub(ONES * limit) & !word & (ONES << 7);
    let mut at = 0;
    for eight in text.chunks_exact(8) {
        let word = u64::from_le_bytes(eight.try_into().unwrap_or_default());
        let ends = below(word, 0x20) | below(word ^ (ONES * b'"' as u64), 1) | below(word ^ (ONES * b'\\' as u64), 1);
        if ends != 0 {
            return at + ends.trailing_zeros() as usize / 8;
        }
        at += 8;
    }
    at + text[at..].iter().take_while(|&&c| c != b'"' && c != b'\\' && c >= 0x20).count()
}

impl Reader<'_> {
    fn space(&mut self) {
        while matches!(self.text.get(self.at), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn eat(&mut self, word: &[u8]) -> bool {
        let found = self.text[self.at..].starts_with(word);
        if found {
            self.at += word.len();
        }
        found
    }

    fn value(&mut self) -> Option<Value> {
        match *self.text.get(self.at)? {
            b'"' => self.string().map(Str),
            b'{' | b'[' => {
                self.depth += 1;
                if self.depth > DEEPEST {
                    return None;
                }
                let value = if self.eat(b"{") {
                    self.object()
                } else {
                    self.at += 1;
                    self.array()
                };
                self.depth -= 1;
                value
            }
            _ => {
                for (word, value) in [(&b"null"[..], Null), (b"true", Bool(true)), (b"false", Bool(false)), (b"NaN", Float(f64::NAN)), (b"Infinity", Float(f64::INFINITY)), (b"-Infinity", Float(f64::NEG_INFINITY))] {
                    if self.eat(word) {
                        return Some(value);
                    }
                }
                self.digits_value()
            }
        }
    }

    fn digits(&mut self) -> usize {
        let from = self.at;
        while self.text.get(self.at).is_some_and(u8::is_ascii_digit) {
            self.at += 1;
        }
        self.at - from
    }

    fn digits_value(&mut self) -> Option<Value> {
        let from = self.at;
        self.eat(b"-");
        if !self.eat(b"0") && self.digits() == 0 {
            return None;
        }
        let mut whole = true;
        let mark = self.at;
        if self.eat(b".") && self.digits() > 0 {
            whole = false;
        } else {
            self.at = mark;
        }
        let mark = self.at;
        if self.eat(b"e") || self.eat(b"E") {
            let _ = self.eat(b"+") || self.eat(b"-");
            if self.digits() > 0 {
                whole = false;
            } else {
                self.at = mark;
            }
        }
        let raw = std::str::from_utf8(&self.text[from..self.at]).ok()?;
        Some(if whole { Int(if raw == "-0" { "0".into() } else { raw.into() }) } else { Float(raw.parse().ok()?) })
    }

    fn hex(&mut self) -> Option<u32> {
        let digits = self.text.get(self.at..self.at + 4)?;
        if !digits.iter().all(u8::is_ascii_hexdigit) {
            return None;
        }
        self.at += 4;
        u32::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()
    }

    fn string(&mut self) -> Option<Vec<u8>> {
        self.at += 1;
        let mut out = Vec::new();
        loop {
            let from = self.at;
            self.at += plain(&self.text[self.at..]);
            if !self.passing {
                out.extend_from_slice(&self.text[from..self.at]);
            }
            match *self.text.get(self.at)? {
                b'"' => {
                    self.at += 1;
                    return Some(out);
                }
                b'\\' => {
                    self.at += 2;
                    let c = match *self.text.get(self.at - 1)? {
                        c @ (b'"' | b'\\' | b'/') => c,
                        b'b' => 8,
                        b'f' => 12,
                        b'n' => b'\n',
                        b'r' => b'\r',
                        b't' => b'\t',
                        b'u' => {
                            let mut code = self.hex()?;
                            if (0xd800..0xdc00).contains(&code) && self.text[self.at..].starts_with(b"\\u") {
                                let mark = self.at;
                                self.at += 2;
                                let low = self.hex()?;
                                if (0xdc00..0xe000).contains(&low) {
                                    code = 0x10000 + ((code - 0xd800) << 10) + (low - 0xdc00);
                                } else {
                                    self.at = mark;
                                }
                            }
                            if !self.passing {
                                encode(code, &mut out);
                            }
                            continue;
                        }
                        _ => return None,
                    };
                    if !self.passing {
                        out.push(c);
                    }
                }
                _ => return None,
            }
        }
    }

    fn array(&mut self) -> Option<Value> {
        let mut items = Vec::new();
        self.space();
        if self.eat(b"]") {
            return Some(Arr(items));
        }
        loop {
            self.space();
            let value = self.value()?;
            if !self.passing {
                items.push(value);
            }
            self.space();
            if self.eat(b"]") {
                return Some(Arr(items));
            }
            if !self.eat(b",") {
                return None;
            }
        }
    }

    fn object(&mut self) -> Option<Value> {
        let mut pairs: Vec<(Vec<u8>, Value)> = Vec::new();
        // Where each key is, once there are so many that looking through them would add up.
        let mut places = std::collections::HashMap::new();
        self.space();
        if self.eat(b"}") {
            return Some(Obj(pairs));
        }
        loop {
            self.space();
            if self.text.get(self.at) != Some(&b'"') {
                return None;
            }
            let key = self.string()?;
            self.space();
            if !self.eat(b":") {
                return None;
            }
            self.space();
            let outer = self.passing;
            self.passing |= self.only.is_some_and(|only| !only.iter().any(|name| name.as_bytes() == key));
            let value = self.value()?;
            let passed = std::mem::replace(&mut self.passing, outer);
            let held = if pairs.len() < 16 {
                pairs.iter().position(|(name, _)| *name == key)
            } else {
                if places.is_empty() {
                    places.extend(pairs.iter().enumerate().map(|(at, (name, _))| (name.clone(), at)));
                }
                places.get(&key).copied()
            };
            // A key said twice: the last value, in the first place.
            match held {
                _ if passed => {}
                Some(at) => pairs[at].1 = value,
                None => {
                    if !places.is_empty() {
                        places.insert(key.clone(), pairs.len());
                    }
                    pairs.push((key, value));
                }
            }
            self.space();
            if self.eat(b"}") {
                return Some(Obj(pairs));
            }
            if !self.eat(b",") {
                return None;
            }
        }
    }
}

/// One code point as UTF-8, also a lone half of a pair.
fn encode(code: u32, out: &mut Vec<u8>) {
    match char::from_u32(code) {
        Some(c) => out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
        None => out.extend_from_slice(&[0xe0 | (code >> 12) as u8, 0x80 | ((code >> 6) & 0x3f) as u8, 0x80 | (code & 0x3f) as u8]),
    }
}

/// As `json.dumps` with its own settings: one line, or indented by two.
pub fn dump(value: &Value, indented: bool) -> Vec<u8> {
    let mut out = Vec::new();
    write(value, indented.then_some(0), &mut out);
    out
}

fn quoted(text: &[u8], out: &mut Vec<u8>) {
    out.push(b'"');
    let mut at = 0;
    while at < text.len() {
        let first = text[at];
        let size = match first {
            0..=0x7f => 1,
            0xc0..=0xdf => 2,
            0xe0..=0xef => 3,
            _ => 4,
        };
        let part = &text[at..(at + size).min(text.len())];
        at += part.len();
        match first {
            b'"' => out.extend_from_slice(b"\\\""),
            b'\\' => out.extend_from_slice(b"\\\\"),
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\r' => out.extend_from_slice(b"\\r"),
            b'\t' => out.extend_from_slice(b"\\t"),
            8 => out.extend_from_slice(b"\\b"),
            12 => out.extend_from_slice(b"\\f"),
            0x20..=0x7e => out.push(first),
            _ => {
                let mut code = if size == 1 { first as u32 } else { (first & (0x7f >> size)) as u32 };
                for &next in &part[1..] {
                    code = (code << 6) | (next & 0x3f) as u32;
                }
                let units = if code < 0x10000 { vec![code] } else { vec![0xd800 + ((code - 0x10000) >> 10), 0xdc00 + ((code - 0x10000) & 0x3ff)] };
                for unit in units {
                    out.extend_from_slice(format!("\\u{unit:04x}").as_bytes());
                }
            }
        }
    }
    out.push(b'"');
}

/// As Python writes a float: the shortest digits, with an exponent only for very large and very small ones.
fn float(value: f64) -> String {
    if value.is_nan() {
        return "NaN".into();
    }
    if value.is_infinite() {
        return if value > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    let short = format!("{value:e}");
    let (digits, exponent) = short.split_once('e').unwrap_or((&short, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    if value != 0.0 && !(-4..16).contains(&exponent) {
        return format!("{digits}e{}{:02}", if exponent < 0 { '-' } else { '+' }, exponent.abs());
    }
    let plain = format!("{value}");
    if plain.contains('.') {
        plain
    } else {
        plain + ".0"
    }
}

fn write(value: &Value, level: Option<usize>, out: &mut Vec<u8>) {
    match value {
        Null => out.extend_from_slice(b"null"),
        Bool(value) => out.extend_from_slice(if *value { b"true" } else { b"false" }),
        Int(raw) => out.extend_from_slice(raw.as_bytes()),
        Float(value) => out.extend_from_slice(float(*value).as_bytes()),
        Str(text) => quoted(text, out),
        Arr(items) => list(b"[]", items.iter().map(|item| (None, item)), level, out),
        Obj(pairs) => list(b"{}", pairs.iter().map(|(key, item)| (Some(key), item)), level, out),
    }
}

fn list<'a>(ends: &[u8; 2], items: impl ExactSizeIterator<Item = (Option<&'a Vec<u8>>, &'a Value)>, level: Option<usize>, out: &mut Vec<u8>) {
    out.push(ends[0]);
    let empty = items.len() == 0;
    let inner = level.map(|level| level + 1);
    let line = |level: usize, out: &mut Vec<u8>| {
        out.push(b'\n');
        out.resize(out.len() + 2 * level, b' ');
    };
    for (nth, (key, item)) in items.enumerate() {
        if nth > 0 {
            out.extend_from_slice(if level.is_some() { b"," } else { b", " });
        }
        if let Some(inner) = inner {
            line(inner, out);
        }
        if let Some(key) = key {
            quoted(key, out);
            out.extend_from_slice(b": ");
        }
        write(item, inner, out);
    }
    if let (Some(level), false) = (level, empty) {
        line(level, out);
    }
    out.push(ends[1]);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `parse_only` holds is what `parse` holds without the other keys, and it refuses the same texts.
    #[test]
    fn only_some_keys() {
        fn pruned(value: Value) -> Value {
            match value {
                Arr(items) => Arr(items.into_iter().map(pruned).collect()),
                Obj(pairs) => Obj(pairs.into_iter().filter(|(key, _)| key == b"a" || key == b"b").map(|(key, value)| (key, pruned(value))).collect()),
                other => other,
            }
        }
        let whole = br#" {"x": [1, {"a": "\u00e9\ud83d\ude00\udc80"}], "a": [{"b": -0, "y": {"b": 1}}, 2.5e3, NaN, null], "z": "q\"\\", "b": {"b": [], "x": {}}, "a": [true, {"\u0062": "\n"}]} "#;
        for text in (0..=whole.len()).map(|end| &whole[..end]).chain([&b"{\"x\": 01}"[..], b"{\"x\": tru, \"a\": 1}", b"{\"x\": \"\\q\"}", b"{\"x\": [1,]}", b"{\"x\": {\"a\" 1}}", b"{\"x\": \"\t\"}", b"[{\"x\": 1, \"a\": 2}]", b"\"a\""]) {
            let (all, some) = (parse(text), parse_only(text, &["a", "b"]));
            assert_eq!(format!("{:?}", all.map(pruned)), format!("{some:?}"), "{}", String::from_utf8_lossy(text));
        }
        let deep = |depth: usize| format!("{{\"x\": {}{}}}", "[".repeat(depth), "]".repeat(depth));
        for depth in [DEEPEST - 1, DEEPEST] {
            assert_eq!(parse(deep(depth).as_bytes()).is_some(), parse_only(deep(depth).as_bytes(), &["a"]).is_some());
        }
    }
}
