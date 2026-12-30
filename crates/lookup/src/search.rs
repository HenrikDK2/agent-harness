//! Which lines of a file match, as rg finds them: a match never crosses a line, a BOM is taken off and UTF-16 turned
//! into UTF-8, and a file with a NUL byte is only named. Beside it, the small filter that lets a file be skipped.

use regex_automata::meta::Regex;
use regex_automata::Input;
use regex_syntax::hir::{Capture, Class, ClassBytes, ClassBytesRange, ClassUnicode, ClassUnicodeRange, Hir, HirKind, Look, Repetition};

pub struct Matcher {
    regex: Regex,
    need: Need,
}

/// What a file must hold to hold a match: runs of three bytes, lower case.
enum Need {
    Any,
    These(Vec<u32>),
    All(Vec<Need>),
    Either(Vec<Need>),
}

/// Longer than a row may be: what a file says is cut to this before it is kept.
pub const WIDE: usize = 300;
pub const THIN: usize = 240;
pub const ROWS: usize = super::MAX_MATCHES;
const CHUNK: usize = 64 << 10;

const NEWLINE: &str = "the literal \"\\n\" is not allowed in a regex\n\nConsider enabling multiline mode with the --multiline flag (or -U for short).\nWhen multiline mode is enabled, new line characters can be matched.";

fn escape(text: &str) -> String {
    regex_syntax::escape(text)
}

/// Takes the line feed out of every class, so that no match spans lines.
fn strip(hir: Hir) -> Result<Hir, String> {
    Ok(match hir.into_kind() {
        HirKind::Empty => Hir::empty(),
        HirKind::Literal(literal) => {
            if literal.0.contains(&b'\n') {
                return Err(NEWLINE.into());
            }
            Hir::literal(literal.0)
        }
        HirKind::Class(Class::Unicode(mut class)) => {
            class.difference(&ClassUnicode::new([ClassUnicodeRange::new('\n', '\n')]));
            Hir::class(Class::Unicode(class))
        }
        HirKind::Class(Class::Bytes(mut class)) => {
            class.difference(&ClassBytes::new([ClassBytesRange::new(b'\n', b'\n')]));
            Hir::class(Class::Bytes(class))
        }
        HirKind::Look(look) => Hir::look(look),
        HirKind::Repetition(Repetition { min, max, greedy, sub }) => Hir::repetition(Repetition { min, max, greedy, sub: Box::new(strip(*sub)?) }),
        HirKind::Capture(Capture { index, name, sub }) => Hir::capture(Capture { index, name, sub: Box::new(strip(*sub)?) }),
        HirKind::Concat(parts) => Hir::concat(parts.into_iter().map(strip).collect::<Result<_, _>>()?),
        HirKind::Alternation(parts) => Hir::alternation(parts.into_iter().map(strip).collect::<Result<_, _>>()?),
    })
}

/// rg's words for a pattern that is not UTF-8.
const NOT_TEXT: &str = "error parsing flag -e: value is not valid UTF-8";

impl Matcher {
    /// The error is what rg says after "rg: ".
    pub fn new(patterns: &[Vec<u8>], fixed: bool, ignore_case: bool, word: bool) -> Result<Matcher, String> {
        let mut parts = Vec::new();
        for pattern in patterns {
            let pattern = std::str::from_utf8(pattern).map_err(|_| NOT_TEXT)?;
            if pattern.contains('\n') {
                return Err(NEWLINE.into());
            }
            let pattern = if fixed { escape(pattern) } else { pattern.to_string() };
            parts.push(format!("(?:{pattern})"));
        }
        let mut parser = regex_syntax::ParserBuilder::new();
        parser.utf8(false).multi_line(true).case_insensitive(ignore_case);
        let mut hir = parser.build().parse(&parts.join("|")).map_err(|why| why.to_string())?;
        hir = strip(hir)?;
        if word {
            hir = Hir::concat(vec![Hir::look(Look::WordStartHalfUnicode), hir, Hir::look(Look::WordEndHalfUnicode)]);
        }
        let config = Regex::config().utf8_empty(false).nfa_size_limit(Some(100 << 20)).hybrid_cache_capacity(8 << 20);
        let regex = regex_automata::meta::Builder::new().configure(config).build_from_hir(&hir).map_err(|why| why.to_string())?;
        Ok(Matcher { regex, need: need(&hir) })
    }

    /// False only when no line of the file that the filter was made of can match.
    pub fn may_match(&self, filter: &Filter) -> bool {
        holds(filter, &self.need)
    }
}

fn need(hir: &Hir) -> Need {
    match hir.kind() {
        HirKind::Capture(capture) => need(&capture.sub),
        HirKind::Repetition(repetition) if repetition.min > 0 => need(&repetition.sub),
        HirKind::Alternation(parts) => {
            let parts: Vec<Need> = parts.iter().map(need).collect();
            if parts.iter().any(|part| matches!(part, Need::Any)) {
                Need::Any
            } else {
                Need::Either(parts)
            }
        }
        HirKind::Concat(_) | HirKind::Literal(_) | HirKind::Class(_) => {
            let single = std::slice::from_ref(hir);
            let parts = match hir.kind() {
                HirKind::Concat(parts) => parts.as_slice(),
                _ => single,
            };
            let (mut all, mut run, mut these) = (Vec::new(), Vec::new(), Vec::new());
            for part in parts {
                match part.kind() {
                    HirKind::Literal(literal) => run.extend_from_slice(&literal.0),
                    // Between two bytes of a match nothing stands where the pattern only looks.
                    HirKind::Look(_) => {}
                    HirKind::Class(class) => match one_letter(class) {
                        Some(letter) => run.push(letter),
                        None => these.extend(trigrams(&std::mem::take(&mut run))),
                    },
                    _ => {
                        these.extend(trigrams(&std::mem::take(&mut run)));
                        let found = need(part);
                        if !matches!(found, Need::Any) {
                            all.push(found);
                        }
                    }
                }
            }
            these.extend(trigrams(&run));
            if !these.is_empty() {
                all.push(Need::These(these));
            }
            match all.len() {
                0 => Need::Any,
                1 => all.remove(0),
                _ => Need::All(all),
            }
        }
        _ => Need::Any,
    }
}

/// A class that is one letter in its two cases, as `-i` makes of most letters.
fn one_letter(class: &Class) -> Option<u8> {
    let ranges: Vec<(u32, u32)> = match class {
        Class::Unicode(class) => class.ranges().iter().map(|r| (r.start() as u32, r.end() as u32)).collect(),
        Class::Bytes(class) => class.ranges().iter().map(|r| (r.start() as u32, r.end() as u32)).collect(),
    };
    match ranges[..] {
        [(a, b), (c, d)] if a == b && c == d && a < 128 && c < 128 && (a as u8).to_ascii_lowercase() == (c as u8).to_ascii_lowercase() => Some(c as u8),
        _ => None,
    }
}

/// Only printable ASCII is kept in filters: it is what patterns are made of, and binary files are then cheap to filter.
const LETTERS: u32 = 95;

/// What each byte adds to the number of a trigram, by its place in it. Any other byte makes the sum too large to be one.
static PLACES: [[u32; 256]; 3] = [places(LETTERS * LETTERS), places(LETTERS), places(1)];
const OTHER: u32 = 1 << 28;

const fn places(times: u32) -> [u32; 256] {
    let mut table = [OTHER; 256];
    let mut byte = b' ';
    while byte <= b'~' {
        table[byte as usize] = (byte.to_ascii_lowercase() - b' ') as u32 * times;
        byte += 1;
    }
    table
}

fn trigrams(text: &[u8]) -> impl Iterator<Item = u32> + '_ {
    text.windows(3).map(|three| (0..3).map(|at| PLACES[at][three[at] as usize]).sum()).filter(|&sum| sum < OTHER)
}

pub struct Filter {
    bits: Box<[u64]>,
}

fn place(trigram: u32, bits: usize) -> usize {
    (trigram.wrapping_mul(0x9E37_79B1) >> 8) as usize & (bits - 1)
}

impl Filter {
    /// `seen` is scratch of `Filter::scratch()` words, all zero, and left all zero.
    pub fn new(data: &[u8], seen: &mut [u64]) -> Filter {
        let mut found = Vec::new();
        for trigram in trigrams(data) {
            if seen[trigram as usize / 64] & (1 << (trigram % 64)) == 0 {
                seen[trigram as usize / 64] |= 1 << (trigram % 64);
                found.push(trigram);
            }
        }
        // About one of five trigrams that are not there seems to be; with several asked for, almost none passes.
        let size = (found.len() * 4).next_power_of_two().clamp(64, 1 << 19);
        let mut bits = vec![0u64; size / 64].into_boxed_slice();
        for trigram in found {
            seen[trigram as usize / 64] = 0;
            let at = place(trigram, size);
            bits[at / 64] |= 1 << (at % 64);
        }
        Filter { bits }
    }

    pub fn scratch() -> Vec<u64> {
        vec![0; (LETTERS * LETTERS * LETTERS) as usize / 64 + 1]
    }

    fn has(&self, trigram: u32) -> bool {
        let at = place(trigram, self.bits.len() * 64);
        self.bits[at / 64] & (1 << (at % 64)) != 0
    }

    pub fn memory(&self) -> usize {
        self.bits.len() * 8 + 48
    }
}

fn holds(filter: &Filter, need: &Need) -> bool {
    match need {
        Need::Any => true,
        Need::These(these) => these.iter().all(|&trigram| filter.has(trigram)),
        Need::All(parts) => parts.iter().all(|part| holds(filter, part)),
        Need::Either(parts) => parts.iter().any(|part| holds(filter, part)),
    }
}

/// The text of a file as it is searched.
pub fn decode(data: &mut Vec<u8>) {
    if data.starts_with(&[0xEF, 0xBB, 0xBF]) {
        data.drain(..3);
        return;
    }
    let little = data.starts_with(&[0xFF, 0xFE]);
    if little || data.starts_with(&[0xFE, 0xFF]) {
        let units = data[2..].chunks(2).map(|two| {
            let two = [two[0], two.get(1).copied().unwrap_or(0)];
            if little {
                u16::from_le_bytes(two)
            } else {
                u16::from_be_bytes(two)
            }
        });
        let text: String = char::decode_utf16(units).map(|c| c.unwrap_or('\u{fffd}')).collect();
        *data = text.into_bytes();
    }
}

#[derive(Default)]
pub struct Row {
    pub line: u64,
    /// The line cut to each width around the match.
    pub wide: Vec<u8>,
    pub thin: Vec<u8>,
}

#[derive(Default)]
pub struct Found {
    /// The first matching lines; `count` is how many there are.
    pub rows: Vec<Row>,
    pub count: u64,
    pub binary: bool,
}

fn tail(byte: u8) -> bool {
    byte & 0xC0 == 0x80
}

/// The part of a line around the byte `column` (from 1), at most `width` bytes, not ending inside a character.
pub fn window(text: &[u8], column: usize, width: usize) -> Vec<u8> {
    let size = text.len();
    if size <= width {
        return text.to_vec();
    }
    let from = column.saturating_sub(width / 2).min(size - width + 1).max(1);
    let mut part = &text[from - 1..from - 1 + width];
    if from > 1 {
        part = &part[part.iter().take_while(|&&c| tail(c)).count()..];
    }
    if text.get(from - 1 + width).is_some_and(|&c| tail(c)) {
        let ends = part.iter().rev().take_while(|&&c| tail(c)).count();
        if ends < part.len() && part[part.len() - ends - 1] >= 0xC0 {
            part = &part[..part.len() - ends - 1];
        }
    }
    let mut out = Vec::with_capacity(part.len() + 40);
    if from > 1 {
        out.extend_from_slice(b"...");
    }
    out.extend_from_slice(part);
    out.extend_from_slice(format!("... [line of {size} bytes]").as_bytes());
    out
}

/// Puts a line end in place of each NUL, eight bytes at once: such files are large.
fn end_lines(data: &mut [u8]) {
    const LOW: u64 = u64::MAX / 255 * 0x7F;
    let mut eights = data.chunks_exact_mut(8);
    for eight in &mut eights {
        let word = u64::from_ne_bytes((&*eight).try_into().unwrap_or_default());
        let zeros = !((word & LOW) + LOW | word | LOW);
        eight.copy_from_slice(&(word | (zeros >> 7) * u64::from(b'\n')).to_ne_bytes());
    }
    eights.into_remainder().iter_mut().filter(|c| **c == 0).for_each(|c| *c = b'\n');
}

impl Matcher {
    /// Calls `each` with the start of each matching line, its end and the place of the match, until it says no.
    fn lines(&self, data: &[u8], mut each: impl FnMut(usize, usize, usize) -> bool) {
        let mut at = 0;
        while at <= data.len() {
            let Some(found) = self.regex.search(&Input::new(data).range(at..)) else { return };
            let start = found.start();
            if start >= data.len() && data.last().is_none_or(|&c| c == b'\n') {
                return;
            }
            let from = memchr::memrchr(b'\n', &data[..start]).map_or(0, |cut| cut + 1);
            let to = memchr::memchr(b'\n', &data[start..]).map_or(data.len(), |cut| start + cut);
            if !each(from, to, start - from) {
                return;
            }
            at = to + 1;
        }
    }

    pub fn any(&self, data: &[u8]) -> bool {
        let mut any = false;
        self.lines(data, |_, _, _| {
            any = true;
            false
        });
        any
    }

    /// `direct` is how rg reads the files it was given by name, which decides where it notices a NUL. What is left of the
    /// data is of no use: in a binary file each NUL then ends a line.
    pub fn search(&self, data: &mut [u8], direct: bool) -> Found {
        let nul = memchr::memchr(0, data);
        // Lines from this place on are no longer shown.
        let shown = match nul {
            None => usize::MAX,
            Some(nul) if direct && nul >= CHUNK => usize::MAX,
            Some(nul) => nul / CHUNK * CHUNK,
        };
        let mut found = Found::default();
        let (mut line, mut counted, mut noticed) = (1u64, 0, false);
        let text = &*data;
        self.lines(text, |from, to, column| {
            noticed |= direct && nul.is_some() && memchr::memchr(0, &text[from..to]).is_some();
            if to >= shown || noticed {
                return false;
            }
            found.count += 1;
            if found.rows.len() < ROWS {
                line += memchr::memchr_iter(b'\n', &text[counted..from]).count() as u64;
                counted = from;
                let row = &text[from..to];
                found.rows.push(Row { line, wide: window(row, column + 1, WIDE), thin: window(row, column + 1, THIN) });
            }
            true
        });
        if let Some(nul) = nul {
            if !direct || nul < CHUNK || noticed {
                found.binary = found.count > 0 || noticed || {
                    end_lines(data);
                    self.any(data)
                };
            }
        }
        found
    }
}
