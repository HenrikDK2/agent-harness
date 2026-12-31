//! The blocks of a screen: text lines, pictures, boxes (fields, buttons, panels) and rules. Flat areas are found first, as
//! what a screen is drawn on; what is left over is ink, joined to glyphs, lines and pictures (as UIED does without a model,
//! Chen et al. 2020, https://arxiv.org/abs/2008.05132). Or they are given as JSON, where a page can say them itself.

use crate::pixels::Picture;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Text,
    Picture,
    Box,
    Rule,
}

/// `x1` and `y1` are just past it. `base` is the baseline of a text, the bottom of everything else.
#[derive(Clone, Copy, Debug)]
pub struct Block {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
    pub base: i32,
    pub kind: Kind,
}

impl Block {
    pub fn new(x0: i32, y0: i32, x1: i32, y1: i32, kind: Kind) -> Block {
        Block { x0, y0, x1, y1, base: y1, kind }
    }
    pub fn w(&self) -> i32 {
        self.x1 - self.x0
    }
    pub fn h(&self) -> i32 {
        self.y1 - self.y0
    }
    /// Whether `other` lies in it, and is smaller.
    pub fn holds(&self, other: &Block) -> bool {
        other.x0 >= self.x0 - 1 && other.x1 <= self.x1 + 1 && other.y0 >= self.y0 - 1 && other.y1 <= self.y1 + 1 && (other.w() + 2 < self.w() || other.h() + 2 < self.h())
    }
}

/// Runs of pixels, joined into areas.
struct Areas {
    /// (first, past the last, row) of each run.
    runs: Vec<(u32, u32, u32)>,
    parent: Vec<u32>,
}

impl Areas {
    fn root(&mut self, mut at: u32) -> u32 {
        while self.parent[at as usize] != at {
            let up = self.parent[self.parent[at as usize] as usize];
            self.parent[at as usize] = up;
            at = up;
        }
        at
    }
    fn join(&mut self, a: u32, b: u32) {
        let (a, b) = (self.root(a), self.root(b));
        if a != b {
            self.parent[a.max(b) as usize] = a.min(b);
        }
    }

    /// `starts(x, y)`: whether a run can begin there; `goes(first, x, y)`: whether it goes on; `meets`: whether two runs on
    /// neighbouring rows are one area, also over a corner where `corners`.
    fn find(w: usize, h: usize, corners: bool, starts: impl Fn(usize) -> bool, goes: impl Fn(usize, usize) -> bool) -> Areas {
        let mut areas = Areas { runs: Vec::new(), parent: Vec::new() };
        let mut above = 0..0;
        let reach = u32::from(corners);
        for y in 0..h {
            let from = areas.runs.len();
            let mut x = 0;
            while x < w {
                let first = y * w + x;
                if !starts(first) {
                    x += 1;
                    continue;
                }
                let begin = x;
                x += 1;
                while x < w && goes(first, y * w + x) {
                    x += 1;
                }
                let id = areas.runs.len() as u32;
                areas.runs.push((begin as u32, x as u32, y as u32));
                areas.parent.push(id);
            }
            let mut old = above.start;
            for id in from..areas.runs.len() {
                let (begin, end, _) = areas.runs[id];
                while old < above.end && areas.runs[old].1 + reach <= begin {
                    old += 1;
                }
                let mut at = old;
                while at < above.end && areas.runs[at].0 < end + reach {
                    let (other, past, row) = areas.runs[at];
                    let a = row as usize * w + other.max(begin).min(past - 1) as usize;
                    let b = y * w + begin.max(other).min(end - 1) as usize;
                    if goes(a, b) {
                        areas.join(at as u32, id as u32);
                    }
                    at += 1;
                }
            }
            above = from..areas.runs.len();
        }
        areas
    }

    /// The box around each area, the number of its pixels, and the area of each run.
    fn boxes(&mut self) -> (Vec<(Block, usize, usize)>, Vec<u32>) {
        let mut of = vec![u32::MAX; self.runs.len()];
        let mut found: Vec<(Block, usize, usize)> = Vec::new();
        for id in 0..self.runs.len() {
            let root = self.root(id as u32) as usize;
            let (begin, end, y) = self.runs[id];
            let (begin, end, y) = (begin as i32, end as i32, y as i32);
            if of[root] == u32::MAX {
                of[root] = found.len() as u32;
                found.push((Block::new(begin, y, end, y + 1, Kind::Text), 0, id));
            }
            of[id] = of[root];
            let entry = &mut found[of[id] as usize];
            entry.0.x0 = entry.0.x0.min(begin);
            entry.0.x1 = entry.0.x1.max(end);
            entry.0.y1 = entry.0.y1.max(y + 1);
            entry.0.base = entry.0.y1;
            entry.1 += (end - begin) as usize;
        }
        (found, of)
    }
}

/// Screens are flat where nothing is, to within this.
const FLAT: i32 = 3;

fn near(a: [u8; 3], b: [u8; 3]) -> bool {
    (0..3).all(|c| (a[c] as i32 - b[c] as i32).abs() <= FLAT)
}

/// The share of its four sides, without their ends, where `on` holds: what a box, with round corners too, has all around.
fn around(area: &Block, w: usize, on: impl Fn(usize) -> bool) -> f32 {
    let (mut least, inset_x, inset_y) = (1.0f32, area.w() / 6, area.h() / 6);
    for side in 0..4 {
        let (mut hit, mut all) = (0, 0);
        let (from, to) = if side < 2 { (area.x0 + inset_x, area.x1 - inset_x) } else { (area.y0 + inset_y, area.y1 - inset_y) };
        for at in from..to {
            let (x, y) = match side {
                0 => (at, area.y0),
                1 => (at, area.y1 - 1),
                2 => (area.x0, at),
                _ => (area.x1 - 1, at),
            };
            all += 1;
            hit += i32::from(on(y as usize * w + x as usize));
        }
        least = least.min(hit as f32 / all.max(1) as f32);
    }
    least
}

pub struct Found {
    pub blocks: Vec<Block>,
    /// The share of the picture that is flat ground.
    pub ground: f32,
}

pub fn find(picture: &Picture) -> Found {
    let (w, h) = (picture.w, picture.h);
    let rgb = &picture.rgb;
    let mut flat = Areas::find(w, h, false, |_| true, |a, b| near(rgb[a], rgb[b]));
    let (areas, of) = flat.boxes();
    let mut label = vec![0u32; w * h];
    for (run, &(begin, end, y)) in flat.runs.iter().enumerate() {
        let row = y as usize * w;
        label[row + begin as usize..row + end as usize].fill(of[run]);
    }
    // Ground: a large flat area, or a smaller one that is a rectangle.
    let mut ground = vec![false; areas.len()];
    let mut grounded = 0;
    let mut surfaces = Vec::new();
    for (id, (area, count, run)) in areas.iter().enumerate() {
        let large = *count * 33 >= w * h;
        let sized = *count >= 500 && area.w() >= 16 && area.h() >= 12;
        let square = sized && around(area, w, |at| label[at] == id as u32) >= 0.85;
        if large || square {
            ground[id] = true;
            grounded += count;
            if square {
                let (begin, _, y) = flat.runs[*run];
                surfaces.push((*area, rgb[y as usize * w + begin as usize]));
            }
        }
    }
    let mut blocks = Vec::new();
    // A box is a ground that differs from what lies around it: a strip between two rules does not.
    for (area, color) in surfaces {
        let (mx, my) = ((area.x0 + area.x1) / 2, (area.y0 + area.y1) / 2);
        let beside: Vec<bool> = [(mx, area.y0 - 4), (mx, area.y1 + 3), (area.x0 - 4, my), (area.x1 + 3, my)]
            .into_iter()
            .filter(|&(x, y)| x >= 0 && y >= 0 && x < w as i32 && y < h as i32)
            .map(|(x, y)| !near(color, rgb[y as usize * w + x as usize]))
            .collect();
        // At the edge of the window fewer sides are there to tell.
        let differ = beside.iter().filter(|&&each| each).count();
        if differ >= 2 || differ == 1 && beside.len() == 1 {
            blocks.push(Block { kind: Kind::Box, ..area });
        }
    }

    let ink: Vec<bool> = label.iter().map(|&each| !ground[each as usize]).collect();
    let mut marks = Areas::find(w, h, true, |at| ink[at], |_, b| ink[b]);
    let (pieces, of) = marks.boxes();
    let mut owner = vec![u32::MAX; w * h];
    for (run, &(begin, end, y)) in marks.runs.iter().enumerate() {
        let row = y as usize * w;
        owner[row + begin as usize..row + end as usize].fill(of[run]);
    }
    let mut glyphs = Vec::new();
    for (id, (area, count, _)) in pieces.into_iter().enumerate() {
        let (wide, high) = (area.w(), area.h());
        // Borders that touch are one piece of ink, and no picture: its lines are taken one by one.
        if wide >= 40 && high >= 24 && count * 8 < (wide * high) as usize && around(&area, w, |at| owner[at] == id as u32) < 0.85 {
            blocks.extend(strokes(&area, w, |at| owner[at] == id as u32));
        } else if high <= 3 && wide >= 24 {
            blocks.push(Block { kind: Kind::Rule, ..area });
        } else if wide <= 3 && high >= 24 {
            blocks.push(Block { kind: Kind::Rule, ..area });
        } else if wide >= 16 && high >= 14 && around(&area, w, |at| owner[at] == id as u32) >= 0.85 {
            let filled = count * 2 > (wide * high) as usize;
            if !filled {
                blocks.push(Block { kind: Kind::Box, ..area });
            } else if wide >= 28 && high >= 28 {
                blocks.push(Block { kind: Kind::Picture, ..area });
            } else {
                glyphs.push(area);
            }
        } else if wide >= 40 && high >= 40 && (high > 90 || wide < 3 * high) {
            blocks.push(Block { kind: Kind::Picture, ..area });
        } else if wide > 1 || high > 1 {
            glyphs.push(area);
        }
    }
    // What lies in a picture belongs to it.
    let pictures: Vec<Block> = blocks.iter().filter(|each| each.kind == Kind::Picture).copied().collect();
    blocks.retain(|each| !pictures.iter().any(|picture| picture.holds(each)));
    glyphs.retain(|each| !pictures.iter().any(|picture| picture.holds(each)));
    if glyphs.len() < 30_000 {
        blocks.extend(lines(glyphs, &blocks));
    }
    // A box drawn and filled is found twice.
    blocks.sort_by_key(|each| (-(each.w() as i64 * each.h() as i64), each.y0, each.x0));
    let mut kept: Vec<Block> = Vec::with_capacity(blocks.len());
    for block in blocks {
        let twice = block.kind != Kind::Text
            && kept.iter().any(|old| old.kind != Kind::Text && (old.x0 - block.x0).abs() <= 3 && (old.y0 - block.y0).abs() <= 3 && (old.x1 - block.x1).abs() <= 3 && (old.y1 - block.y1).abs() <= 3);
        if !twice {
            kept.push(block);
        }
    }
    // The border of a field, found once more as lines of its own.
    let boxes: Vec<Block> = kept.iter().filter(|each| each.kind == Kind::Box).copied().collect();
    kept.retain(|each| {
        each.kind != Kind::Rule
            || each.h() > 3
            || !boxes.iter().any(|b| {
                let touches = (each.y0 - b.y0).abs() <= 2 || (each.y1 - b.y1).abs() <= 2;
                let border = each.x0 >= b.x0 - 2 && each.x1 <= b.x1 + 2 && each.w() * 10 >= b.w() * 7;
                // One line along several fields that stand as one.
                let shared = b.h() <= 56 && b.x0 >= each.x0 - 2 && b.x1 <= each.x1 + 2 && b.w() * 10 >= each.w();
                touches && (border || shared)
            })
    });
    Found { blocks: kept, ground: grounded as f32 / (w * h) as f32 }
}

/// The long straight lines in a piece of ink.
fn strokes(area: &Block, w: usize, on: impl Fn(usize) -> bool) -> Vec<Block> {
    let mut found: Vec<Block> = Vec::new();
    for flat in [true, false] {
        let (lanes, along) = if flat { ((area.y0, area.y1), (area.x0, area.x1)) } else { ((area.x0, area.x1), (area.y0, area.y1)) };
        for lane in lanes.0..lanes.1 {
            let mut from = along.0;
            for at in along.0..=along.1 {
                let inked = at < along.1 && on(if flat { lane as usize * w + at as usize } else { at as usize * w + lane as usize });
                if inked {
                    continue;
                }
                if at - from >= 24 {
                    let line = if flat { Block::new(from, lane, at, lane + 1, Kind::Rule) } else { Block::new(lane, from, lane + 1, at, Kind::Rule) };
                    // The next row of a thicker line.
                    let same = found.iter_mut().find(|old| if flat { old.y1 == lane && (old.x0 - from).abs() <= 2 && (old.x1 - at).abs() <= 2 } else { old.x1 == lane && (old.y0 - from).abs() <= 2 && (old.y1 - at).abs() <= 2 });
                    match same {
                        Some(old) if flat => (old.y1, old.base) = (lane + 1, lane + 1),
                        Some(old) => old.x1 = lane + 1,
                        None => found.push(line),
                    }
                }
                from = at + 1;
            }
        }
    }
    found.retain(|line| line.w().min(line.h()) <= 3);
    found
}

/// Glyphs that stand side by side are one line of text. Its baseline is where most of them end.
fn lines(mut glyphs: Vec<Block>, others: &[Block]) -> Vec<Block> {
    glyphs.sort_by_key(|each| each.x0);
    let boxes: Vec<&Block> = others.iter().filter(|each| each.kind == Kind::Box).collect();
    let home: Vec<usize> = glyphs
        .iter()
        .map(|glyph| (0..boxes.len()).filter(|&at| boxes[at].holds(glyph)).min_by_key(|&at| boxes[at].w() as i64 * boxes[at].h() as i64).map_or(0, |at| at + 1))
        .collect();
    let mut joined = Areas { runs: Vec::new(), parent: (0..glyphs.len() as u32).collect() };
    for i in 0..glyphs.len() {
        let a = glyphs[i];
        for j in i + 1..glyphs.len() {
            let b = glyphs[j];
            if b.x0 > a.x1 + 14 {
                break;
            }
            if home[i] != home[j] {
                continue;
            }
            let over = a.y1.min(b.y1) - a.y0.max(b.y0);
            let gap = b.x0 - a.x1;
            let high = a.h().max(b.h());
            let beside = over * 2 >= a.h().min(b.h()) && gap <= (high * 7 / 10).clamp(5, 14);
            // The dot of a letter, an accent.
            let on_top = gap < 0 && -over <= 4 && a.h().min(b.h()) <= 4;
            if beside || on_top {
                joined.join(i as u32, j as u32);
            }
        }
    }
    let mut sets: Vec<Vec<Block>> = vec![Vec::new(); glyphs.len()];
    for (at, glyph) in glyphs.iter().enumerate() {
        sets[joined.root(at as u32) as usize].push(*glyph);
    }
    let mut found = Vec::new();
    for set in sets.into_iter().filter(|set| !set.is_empty()) {
        let mut line = set.iter().fold(set[0], |a, b| Block::new(a.x0.min(b.x0), a.y0.min(b.y0), a.x1.max(b.x1), a.y1.max(b.y1), Kind::Text));
        // Quote marks and dashes end where no letter stands.
        let mut ends: Vec<i32> = set.iter().filter(|each| each.h() * 5 >= line.h() * 3).map(|each| each.y1).collect();
        ends.sort_unstable();
        line.base = ends.chunk_by(|a, b| a == b).max_by_key(|same| (same.len(), std::cmp::Reverse(same[0]))).map_or(line.y1, |same| same[0]);
        // A dot, a comma or a stray mark is no line.
        if line.h() >= 5 && line.w() >= 3 {
            line.kind = if line.h() > 64 { Kind::Picture } else { Kind::Text };
            found.push(line);
        }
    }
    found
}

/// Blocks given as JSON: `[{"x":0,"y":0,"w":10,"h":10,"kind":"text|box|picture|rule","base":8}]`.
pub fn given(text: &str) -> Result<Vec<Block>, String> {
    let list: Vec<serde_json::Value> = serde_json::from_str(text.trim()).map_err(|error| format!("boxes: {error}"))?;
    let mut blocks = Vec::new();
    for each in list {
        let at = |key: &str| each[key].as_f64().map(|value| value.round() as i32);
        let (Some(x), Some(y), Some(w), Some(h)) = (at("x"), at("y"), at("w"), at("h")) else {
            return Err("boxes: each needs x, y, w, h and kind".into());
        };
        let kind = match each["kind"].as_str() {
            Some("text") => Kind::Text,
            Some("picture") => Kind::Picture,
            Some("rule") => Kind::Rule,
            _ => Kind::Box,
        };
        if w > 0 && h > 0 {
            let mut block = Block::new(x, y, x + w, y + h, kind);
            block.base = at("base").unwrap_or(block.y1);
            blocks.push(block);
        }
    }
    Ok(blocks)
}

/// What a page's own headless run calls to say its blocks itself.
pub const SCRIPT: &str = r#"(() => {
  const out = [], r = devicePixelRatio || 1;
  const add = (b, kind) => { if (b.width > 1 && b.height > 0) out.push({x: (b.left + scrollX) * r, y: (b.top + scrollY) * r, w: b.width * r, h: Math.max(1, b.height * r), kind}); };
  for (const e of document.body.querySelectorAll('*')) {
    const s = getComputedStyle(e), b = e.getBoundingClientRect();
    if (s.visibility != 'visible' || s.opacity == '0') continue;
    if (/^(IMG|VIDEO|CANVAS|svg)$/.test(e.tagName)) add(b, 'picture');
    else if (e.tagName == 'HR') add(b, 'rule');
    else {
      if (s.backgroundColor != 'rgba(0, 0, 0, 0)' || parseFloat(s.borderLeftWidth) && parseFloat(s.borderRightWidth)) add(b, 'box');
      else for (const [side, at] of [['Top', b.top], ['Bottom', b.bottom - 1]])
        if (parseFloat(s['border' + side + 'Width'])) add(new DOMRect(b.left, at, b.width, 1), 'rule');
      for (const n of e.childNodes) if (n.nodeType == 3 && n.textContent.trim()) {
        const range = document.createRange(); range.selectNodeContents(n);
        for (const c of range.getClientRects()) add(c, 'text');
      }
    }
  }
  return JSON.stringify(out);
})()"#;
