//! How `find` answers: rows are held to the end so that every matching file is named when a cap applies.
//! Lines are cut to 300 bytes around the match, or 240 if the result would not fit.

use super::search::{window, Row, THIN};
use super::view::View;
use super::{Out, MAX_BYTES, MAX_MATCHES};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader};

const MOST: u64 = 20000;
const KEPT: usize = 5000;
const LIMIT: usize = MAX_BYTES - 130; // Room for the trailer.

struct Named {
    name: Vec<u8>,
    low: bool,
    count: u64,
    rows: Vec<Row>,
}

#[derive(Default)]
pub struct Format {
    single: bool,
    counts: bool,
    before: u64,
    after: u64,
    files: Vec<Named>,
    seen: HashMap<Vec<u8>, ()>,
    opaque: Vec<Vec<u8>>,
    opaque_seen: HashSet<Vec<u8>>,
    total: u64,
    regular_total: u64,
    kept: [usize; 2],
}

fn low(plain: &[u8]) -> bool {
    const LOCKS: [&[u8]; 9] = [b"Cargo.lock", b"package-lock.json", b"pnpm-lock.yaml", b"yarn.lock", b"flake.lock", b"poetry.lock", b"uv.lock", b"Gemfile.lock", b"composer.lock"];
    let base = plain.rsplit(|&c| c == b'/').next().unwrap_or_default();
    LOCKS.contains(&base) || [&b".min.js"[..], b".min.css", b".map"].iter().any(|end| plain.ends_with(end))
}

/// The order of rg --sort=path: folder by folder, so "/" sorts before any other byte.
fn path_order(name: &[u8]) -> Vec<u8> {
    name.iter().map(|&c| if c == b'/' { 1 } else { c }).collect()
}

fn source(name: &[u8]) -> Vec<u8> {
    if name.first() == Some(&b'/') {
        name.to_vec()
    } else {
        [b"./", name].concat()
    }
}

/// What has been put so far.
#[derive(Default)]
struct Page {
    text: Vec<u8>,
    bytes: usize,
    printed: usize,
    shown: usize,
    listed: usize,
}

impl Page {
    fn put(&mut self, text: &[u8]) {
        self.text.extend_from_slice(text);
        self.text.push(b'\n');
        self.bytes += text.len() + 1;
    }
}

/// A name as it is printed: without the `./` before it, unless it would then read as an option.
pub(crate) fn shown(name: &[u8]) -> &[u8] {
    let short = plain(name);
    if short.is_empty() || short.starts_with(b"-") {
        name
    } else {
        short
    }
}

fn head(name: &[u8]) -> Vec<u8> {
    [b"@ ", name].concat()
}

fn numbered(row: &Row, text: &[u8]) -> Vec<u8> {
    let mut out = format!("{}:", row.line).into_bytes();
    out.extend_from_slice(text);
    out
}

impl Format {
    pub fn new(single: Option<&[u8]>, counts: bool, before: u64, after: u64) -> Format {
        let mut format = Format { single: single.is_some(), counts, before, after, ..Format::default() };
        if let Some(name) = single {
            let printed = if counts { name } else { shown(name) };
            format.files.push(Named { name: printed.to_vec(), low: low(plain(name)), count: 0, rows: Vec::new() });
        }
        format
    }

    fn context(&self) -> bool {
        self.before + self.after > 0
    }

    pub fn binary(&mut self, path: &[u8]) {
        if self.opaque_seen.insert(path.to_vec()) {
            self.opaque.push(path.to_vec());
        }
    }

    /// Takes the matching lines of one file. False when enough has been seen and the search can stop.
    pub fn file(&mut self, name: Option<&[u8]>, rows: Vec<Row>, count: u64) -> bool {
        let at = match name {
            None => 0,
            Some(name) => {
                // Overlapping operands such as "bin ." reach a file twice; it is listed once.
                let plain = plain(name);
                if self.seen.insert(plain.to_vec(), ()).is_some() {
                    return true;
                }
                let printed = if self.counts { name } else { shown(name) };
                self.files.push(Named { name: printed.to_vec(), low: low(plain), count: 0, rows: Vec::new() });
                self.files.len() - 1
            }
        };
        let file = &mut self.files[at];
        let taken = if file.low { count } else { count.min(MOST + 1 - self.regular_total.min(MOST)) };
        self.total += taken;
        file.count += taken;
        if !file.low {
            self.regular_total += taken;
        }
        if !self.counts {
            let class = file.low as usize;
            for row in rows.into_iter().take(taken as usize) {
                if file.rows.len() >= MAX_MATCHES || self.kept[class] >= KEPT {
                    break;
                }
                self.kept[class] += 1;
                file.rows.push(row);
            }
        }
        self.regular_total <= MOST
    }

    fn binary_note(&self, names: &[u8], out: &mut Out) {
        if !self.opaque.is_empty() {
            let more = if self.opaque.len() > 3 { format!(", +{} more", self.opaque.len() - 3) } else { String::new() };
            out.line([b"... [binary files also match, not shown: ", names, more.as_bytes(), b"]"].concat());
        }
    }

    /// Writes the answer. True when something matched.
    pub fn finish(self, view: &View, out: &mut Out) -> bool {
        let mut opaque = self.opaque.clone();
        if !self.single {
            opaque.sort_by_cached_key(|name| path_order(name));
        }
        let mut names = Vec::new();
        for (i, path) in opaque.iter().take(3).enumerate() {
            if i > 0 {
                names.extend_from_slice(b", ");
            }
            if path.len() > 60 {
                names.extend_from_slice(b"...");
                // Not into the middle of a letter.
                let mut from = path.len() - 57;
                while from < path.len() && path[from] & 0xC0 == 0x80 {
                    from += 1;
                }
                names.extend_from_slice(&path[from..]);
            } else {
                names.extend_from_slice(path);
            }
        }
        let limit = if self.opaque.is_empty() { LIMIT } else { LIMIT - (names.len() + 60).min(LIMIT) };
        if self.total == 0 {
            self.binary_note(&names, out);
            return !self.opaque.is_empty();
        }
        // In a search of folders, a file stands here only if it matched; they arrive in order, or by the order given.
        let rank: Vec<usize> = (0..self.files.len()).collect();
        let order = rank.clone();
        let mut low_files = false;
        let mut priority_needed = false;
        for &f in &rank {
            if self.files[f].low {
                low_files = true;
            } else if low_files {
                priority_needed = true;
            }
        }
        let prioritized = || -> Vec<usize> {
            let mut order: Vec<usize> = rank.iter().copied().filter(|&f| !self.files[f].low).collect();
            order.extend(rank.iter().copied().filter(|&f| self.files[f].low));
            order
        };
        if self.counts {
            let row = |f: usize| [format!("{} ", self.files[f].count).as_bytes(), &self.files[f].name].concat();
            let size: usize = (0..self.files.len()).map(|f| row(f).len() + 1).sum();
            let order = if !self.single && size > limit { prioritized() } else { order };
            let mut bytes = 0;
            let mut put = 0;
            for &f in &order {
                let row = row(f);
                if bytes + row.len() + 1 > limit {
                    break;
                }
                bytes += row.len() + 1;
                put += 1;
                out.line(row);
            }
            if put < order.len() || self.regular_total > MOST {
                let more = if self.regular_total > MOST { "+" } else { "" };
                out.line(format!("... [truncated: {put} of {}{more} files]", self.files.len()));
            }
            self.binary_note(&names, out);
            return true;
        }
        if self.context() {
            let (mut page, cut) = self.around(view, &order, limit);
            if cut && !self.single && priority_needed {
                page = self.around(view, &prioritized(), limit).0;
            }
            out.raw(&page.text);
            self.binary_note(&names, out);
            return true;
        }
        let narrow = self.total > MAX_MATCHES as u64 || self.cost(true, MAX_MATCHES, &order, limit).0 > limit;
        let mut page = Page::default();
        if narrow && !self.single {
            // Give ordinary files the largest even share before spending the rest.
            let order = prioritized();
            let regular = order.iter().filter(|&&f| !self.files[f].low).count();
            if regular > 0 {
                let share = self.allocate(&mut page, &order[..regular], limit);
                self.matches(&mut page, &order[..regular], share, true, limit);
            }
            if regular < order.len() && page.printed < MAX_MATCHES {
                let share = self.allocate(&mut page, &order[regular..], limit);
                self.matches(&mut page, &order[regular..], share, true, limit);
            }
        } else {
            self.matches(&mut page, &order, MAX_MATCHES, narrow, limit);
        }
        out.raw(&page.text);
        if (page.printed as u64) < self.total {
            let more = if self.total > MOST { "+" } else { "" };
            let all = if self.total > MOST { MOST } else { self.total };
            if !self.single {
                let listed = if page.listed == 0 { String::new() } else { page.listed.to_string() };
                let files = self.files.len();
                out.line(format!("... [truncated: {} of {all}{more} matches, {listed} of {files}{more} files; narrow pattern or path]", page.printed));
            } else {
                let cap = if page.printed < MAX_MATCHES { format!("{MAX_BYTES} bytes") } else { format!("{MAX_MATCHES} matches") };
                out.line(format!("... [truncated: capped at {cap}; {} of {all}{more} shown]", page.printed));
            }
        }
        self.binary_note(&names, out);
        true
    }

    /// Bytes used by wide or narrow rows with at most `most` rows per file, and how many rows that is.
    fn cost(&self, wide: bool, most: usize, order: &[usize], room: usize) -> (usize, usize) {
        let (mut sum, mut shown) = (0, 0);
        for &f in order {
            let file = &self.files[f];
            if file.rows.is_empty() {
                continue;
            }
            sum += file.name.len() + 3;
            let taken = file.rows.len().min(most);
            for row in &file.rows[..taken] {
                let text = if wide { &row.wide } else { &row.thin };
                sum += digits(row.line) + 1 + text.len() + 1;
                shown += 1;
            }
            if file.count > taken as u64 && !self.single {
                sum += digits(file.count - taken as u64) + 7;
            }
            if sum > room {
                break;
            }
        }
        (sum, shown)
    }

    fn allocate(&self, page: &mut Page, order: &[usize], limit: usize) -> usize {
        let slots = MAX_MATCHES - page.printed;
        let room = limit.saturating_sub(page.bytes);
        let (mut low, mut high) = (0, slots);
        while low < high {
            let middle = (low + high + 1) / 2;
            let (sum, shown) = self.cost(false, middle, order, room);
            page.shown = shown;
            if sum <= room && shown <= slots {
                low = middle;
            } else {
                high = middle - 1;
            }
        }
        low.max(1)
    }

    fn matches(&self, page: &mut Page, order: &[usize], most: usize, narrow: bool, limit: usize) {
        for &f in order {
            if page.printed >= MAX_MATCHES {
                break;
            }
            let file = &self.files[f];
            if file.rows.is_empty() {
                continue;
            }
            let pick = |row: &Row| numbered(row, if narrow { &row.thin } else { &row.wide });
            let reserve = if !self.single && narrow && file.count > 1 { digits(file.count - 1) + 7 } else { 0 };
            if page.bytes + file.name.len() + 3 + pick(&file.rows[0]).len() + 1 + reserve > limit {
                break;
            }
            page.put(&head(&file.name));
            page.listed += 1;
            let mut i = 0;
            while i < file.rows.len() && i < most && page.printed < MAX_MATCHES {
                let row = pick(&file.rows[i]);
                let after = i as u64 + 1;
                let reserve = if !self.single && narrow && file.count > after { digits(file.count - after) + 7 } else { 0 };
                if page.bytes + row.len() + 1 + reserve > limit {
                    break;
                }
                page.put(&row);
                page.printed += 1;
                i += 1;
            }
            if !self.single && file.count > i as u64 {
                page.put(format!("+{} more", file.count - i as u64).as_bytes());
            }
        }
    }

    /// Matches with the lines around them, then plain rows once most of the room is used.
    fn around(&self, view: &View, order: &[usize], limit: usize) -> (Page, bool) {
        let mut page = Page::default();
        let mut short = false;
        let near = limit * 8 / 10;
        for &f in order {
            let file = &self.files[f];
            let held = file.rows.len();
            if held == 0 {
                continue;
            }
            if page.bytes + file.name.len() + 260 > limit || page.printed >= MAX_MATCHES {
                break;
            }
            page.put(&head(&file.name));
            let mut reader = view.open(&source(&file.name)).ok().filter(|open| open.metadata().is_ok_and(|m| m.is_file())).map(BufReader::new);
            let (mut n, mut last) = (0u64, 0u64);
            let mut i = 0;
            let mut line = Vec::new();
            while i < held && page.printed < MAX_MATCHES {
                let mut j = i;
                if page.bytes as f64 > limit as f64 * 0.7 {
                    let row = numbered(&file.rows[i], &file.rows[i].thin);
                    if page.bytes + row.len() + 12 > limit {
                        break;
                    }
                    page.put(&row);
                    page.printed += 1;
                    if file.count > i as u64 + 1 {
                        page.put(format!("+{} more", file.count - i as u64 - 1).as_bytes());
                    }
                    break;
                }
                let at = |j: usize| file.rows[j].line;
                let mut from = at(i).saturating_sub(self.before);
                if from <= last {
                    from = last + 1;
                }
                let mut to = at(i) + self.after;
                if last > 0 && from > last + 1 {
                    page.put(b"--");
                }
                let mut cut = false;
                while n < to {
                    line.clear();
                    let Some(reader) = reader.as_mut() else { break };
                    if !matches!(reader.read_until(b'\n', &mut line), Ok(1..)) {
                        break;
                    }
                    if line.last() == Some(&b'\n') {
                        line.pop();
                    }
                    n += 1;
                    if n < from {
                        continue;
                    }
                    // The lines above may not use up the room for the match itself.
                    if n < at(j) && page.bytes + line.len() > near {
                        short = true;
                        continue;
                    }
                    let held_line = if page.bytes + line.len() + 260 > limit { window(&line, 1, THIN) } else { std::mem::take(&mut line) };
                    if n == at(j) {
                        let row = numbered(&file.rows[j], &file.rows[j].thin);
                        if page.bytes + row.len() + 1 > limit {
                            cut = true;
                            break;
                        }
                        page.put(&row);
                        page.printed += 1;
                        if j + 1 < held && page.printed < MAX_MATCHES && at(j + 1) <= to + 1 + self.before {
                            j += 1;
                            to = at(j) + self.after;
                        }
                    } else {
                        let mut row = format!("{n}-").into_bytes();
                        row.extend_from_slice(&window(&held_line, 1, THIN));
                        if page.bytes + row.len() + 1 > near {
                            short = true;
                            if n > at(j) {
                                break;
                            }
                            continue;
                        }
                        page.put(&row);
                    }
                }
                last = n;
                if cut {
                    break;
                }
                i = j + 1;
            }
        }
        let printed = page.printed as u64;
        if printed < self.total {
            let (all, more) = if self.total > MOST { (MOST, "+") } else { (self.total, "") };
            page.put(format!("... [truncated: {printed} of {all}{more} matches; narrow pattern or path]").as_bytes());
        } else if short {
            page.put(format!("... [some lines around matches left out: capped at {MAX_BYTES} bytes]").as_bytes());
        }
        (page, printed < self.total || short)
    }
}

fn plain(mut name: &[u8]) -> &[u8] {
    while let Some(rest) = name.strip_prefix(b"./") {
        name = rest.strip_prefix(&[b'/'][..]).unwrap_or(rest);
    }
    name
}

fn digits(mut number: u64) -> usize {
    let mut digits = 1;
    while number >= 10 {
        number /= 10;
        digits += 1;
    }
    digits
}
