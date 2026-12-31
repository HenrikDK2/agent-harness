//! What is off: edges that miss the lines the rest shares, and like things that are not treated alike. Grid quality is what
//! the Aalto Interface Metrics count of shared block edges (Oulasvirta et al. 2018, https://doi.org/10.1145/3266037.3266087,
//! after Miniukovich and De Angeli 2015, https://doi.org/10.1145/2702123.2702575); here the edges that miss are named.

use crate::blocks::{Block, Kind};

pub struct Fault {
    /// How much it is seen.
    pub weight: i32,
    pub text: String,
    /// What is off, and the lines it would have to be on.
    pub marks: Vec<Block>,
    pub guides: Vec<i32>,
}

const HEADER: i32 = 2000;
const STICKS: i32 = 800;
const LIST: i32 = 600;
const ROW: i32 = 400;

struct Screen<'a> {
    w: i32,
    h: i32,
    blocks: &'a [Block],
    /// The smallest box around each that is not as wide as the screen.
    home: Vec<Option<usize>>,
    faults: Vec<Fault>,
}

fn name(block: &Block) -> &'static str {
    match block.kind {
        Kind::Text => "text",
        Kind::Picture => "picture",
        Kind::Rule => "rule",
        Kind::Box if block.h() <= 56 && block.w() >= 20 * block.h() => "bar",
        Kind::Box if block.h() <= 56 && block.w() >= 3 * block.h() => "field",
        Kind::Box if block.h() <= 48 => "button",
        Kind::Box => "panel",
    }
}

fn median(values: impl Iterator<Item = i32>) -> i32 {
    let mut values: Vec<i32> = values.collect();
    values.sort_unstable();
    values.get(values.len() / 2).copied().unwrap_or(0)
}

fn around(blocks: &[Block]) -> Block {
    blocks.iter().skip(1).fold(blocks[0], |a, b| Block::new(a.x0.min(b.x0), a.y0.min(b.y0), a.x1.max(b.x1), a.y1.max(b.y1), Kind::Box))
}

/// Where a line really is: where most of what is by it begins or ends, and what is drawn counts for more than a letter.
fn exactly<'a>(blocks: impl Iterator<Item = &'a Block> + Clone, left: bool, about: i32) -> i32 {
    let edge = |b: &Block| if left { b.x0 } else { b.x1 };
    let votes = |x: i32| blocks.clone().filter(|b| edge(b) == x).map(|b| if b.kind == Kind::Text { 1 } else { 3 }).sum::<i32>();
    (about - 2..=about + 2).max_by_key(|&x| (votes(x), -(x - about).abs())).unwrap_or(about)
}

impl Screen<'_> {
    fn add(&mut self, weight: i32, by: i32, text: String, marks: Vec<Block>, guides: Vec<i32>) {
        self.faults.push(Fault { weight: weight + by.abs().min(150), text, marks, guides });
    }

    fn wide(&self, block: &Block) -> bool {
        block.w() * 20 >= self.w * 19
    }

    /// Those in a band at the top or the bottom that frames the page, and where it ends.
    fn band(&self, top: bool) -> Option<(i32, Vec<usize>)> {
        // A banner over the header, with one thing in its middle, frames nothing: the band after it does.
        let first = self.band_from(0, top)?;
        let apart = first.1.iter().any(|&a| first.1.iter().any(|&b| self.blocks[b].x0 - self.blocks[a].x1 > self.w / 4));
        let middle = first.1.iter().all(|&at| ((self.blocks[at].x0 + self.blocks[at].x1) / 2 - self.w / 2).abs() < self.w / 10);
        if top && !apart && middle && !first.1.is_empty() {
            if let Some(next) = self.band_from(first.0, top) {
                return Some(next);
            }
        }
        Some(first)
    }

    fn band_from(&self, from: i32, top: bool) -> Option<(i32, Vec<usize>)> {
        let limit = (self.h / 4).min(160);
        let depth = |block: &Block| if top { block.y1 - from } else { self.h - block.y0 };
        // Drawn as one: a ground or a rule across.
        let mut end = self
            .blocks
            .iter()
            .filter(|each| matches!(each.kind, Kind::Box if self.wide(each)) || each.kind == Kind::Rule && each.w() * 5 >= self.w * 4)
            .map(depth)
            .filter(|depth| (24..=limit).contains(depth))
            .min();
        if end.is_none() && top {
            // Or set apart by room alone.
            let mut all: Vec<&Block> = self.blocks.iter().filter(|each| !self.wide(each) && each.y0 >= from).collect();
            all.sort_by_key(|each| each.y0);
            end = [16, 10].into_iter().find_map(|room| {
                let start = all.first()?.y0;
                let mut reach = all.first()?.y1;
                for each in &all {
                    if each.y0 >= reach + room {
                        break;
                    }
                    reach = reach.max(each.y1);
                }
                let row: Vec<&&Block> = all.iter().filter(|each| each.y0 < reach).collect();
                let apart = row.iter().any(|a| row.iter().any(|b| b.x0 - a.x1 > self.w / 4));
                (start - from <= 48 && reach - from <= limit.min(100) && apart).then_some(reach - from)
            });
        }
        let end = end?;
        let inside = |block: &Block| {
            let middle = (block.y0 + block.y1) / 2;
            if top { middle >= from && middle < from + end } else { middle > self.h - end }
        };
        let members = (0..self.blocks.len()).filter(|&at| !self.wide(&self.blocks[at]) && inside(&self.blocks[at])).collect();
        Some((if top { from + end } else { self.h - end }, members))
    }

    /// The outermost edge that the body really has: shared by several, or drawn by something broad.
    fn line(&self, body: &[usize], left: bool) -> Option<(i32, usize)> {
        let edge = |at: usize| if left { self.blocks[at].x0 } else { self.blocks[at].x1 };
        let inward = |at: usize| if left { edge(at) } else { -edge(at) };
        // Shared by things one under the other: a button that floats over the page and the sign on it are one thing.
        let shared = |at: usize| {
            let mut on: Vec<&Block> = body.iter().map(|&other| &self.blocks[other]).filter(|b| ((if left { b.x0 } else { b.x1 }) - edge(at)).abs() <= 2).collect();
            on.sort_by_key(|b| b.y0);
            let mut reach = i32::MIN;
            let apart = on.iter().filter(|b| {
                let new = b.y0 >= reach;
                reach = reach.max(b.y1);
                new
            });
            apart.count() >= if left || self.blocks[at].kind != Kind::Text { 2 } else { 3 }
        };
        let within = |at: usize| self.blocks[at].x0 > 1 && self.blocks[at].x1 < self.w - 1;
        let lines: Vec<usize> = body.iter().copied().filter(|&at| within(at) && shared(at)).collect();
        body.iter()
            .copied()
            .filter(|&at| within(at))
            // A broad one alone counts too, unless it only sticks out of a line just inside it.
            .filter(|&at| shared(at) || self.blocks[at].kind != Kind::Text && self.blocks[at].w() >= 100 && !lines.iter().any(|&line| (1..=16).contains(&(inward(line) - inward(at)))))
            .min_by_key(|&at| inward(at))
            .map(|at| (exactly(body.iter().map(|&each| &self.blocks[each]), left, edge(at)), at))
    }

    fn frames(&mut self) {
        let header = self.band(true);
        let floats = |b: &Block| b.kind == Kind::Box && b.w() <= 72 && b.h() <= 72 && self.w - b.x1 <= 40 && self.h - b.y1 <= 60;
        let floating: Vec<Block> = self.blocks.iter().filter(|b| floats(b)).copied().collect();
        let afloat = |at: &usize| floating.iter().any(|f| f.holds(&self.blocks[*at])) || floats(&self.blocks[*at]);
        let footer = self.band(false).map(|(end, members)| (end, members.into_iter().filter(|at| !afloat(at)).collect::<Vec<_>>()));
        let body: Vec<usize> = (0..self.blocks.len())
            .filter(|&at| !self.wide(&self.blocks[at]))
            .filter(|at| !afloat(at) && !header.iter().chain(&footer).any(|band| band.1.contains(at)))
            .collect();
        // What stands above the header, a banner, is no part of what it has to line up with.
        let body: Vec<usize> = match &header {
            Some((_, members)) => {
                let top = members.iter().map(|&at| self.blocks[at].y0).min().unwrap_or(0);
                body.into_iter().filter(|&at| self.blocks[at].y0 >= top).collect()
            }
            None => body,
        };
        for (what, band) in [("header", &header), ("footer", &footer)] {
            if let Some((_, members)) = band {
                self.framed(what, members, &body);
            }
        }
        // A header under a banner: a bar right across, with something at both of its ends.
        let bars: Vec<Block> = self.blocks.iter().filter(|b| b.kind == Kind::Box && self.wide(b) && (32..=100).contains(&b.h()) && b.y0 > 8 && b.y0 < self.h / 2).copied().collect();
        self.stick_out();
        for bar in bars {
            let members: Vec<usize> = (0..self.blocks.len()).filter(|&at| !self.wide(&self.blocks[at]) && bar.holds(&self.blocks[at])).collect();
            let known = header.as_ref().is_some_and(|band| members.iter().any(|at| band.1.contains(at)));
            let ends = members.iter().any(|&a| members.iter().any(|&b| self.blocks[b].x0 - self.blocks[a].x1 > self.w / 4));
            if !known && ends {
                let rest: Vec<usize> = body.iter().copied().filter(|at| !members.contains(at)).collect();
                self.framed("bar", &members, &rest);
            }
        }
    }

    fn framed(&mut self, what: &str, members: &[usize], body: &[usize]) {
            let members: Vec<usize> = members.iter().copied().filter(|&at| self.blocks[at].kind != Kind::Box || self.blocks[at].x0 > 1 && self.blocks[at].x1 < self.w - 1).collect();
            let (left, right) = (self.line(body, true), self.line(body, false));
            if members.is_empty() {
                return;
            }
            let outer = |sign: i32| members.iter().copied().max_by_key(|&at| if sign > 0 { self.blocks[at].x1 } else { -self.blocks[at].x0 }).unwrap_or(0);
            let (first, last) = (self.blocks[outer(-1)], self.blocks[outer(1)]);
            let (from, to) = (first.x0, last.x1);
            // What the body's edge is, or what a panel there keeps inside.
            let fits = |x: i32, (line, by): (i32, usize), leftward: bool, kind: Kind| {
                let holder = self.blocks[by];
                let slack = if kind == Kind::Text || holder.kind == Kind::Text { 3 } else { 2 };
                if (x - line).abs() <= slack {
                    return true;
                }
                // Or a column just inside, that much keeps to: a rule may run further out than the words do.
                let edge = |b: &Block| if leftward { b.x0 } else { b.x1 };
                let column = body.iter().filter(|&&at| (edge(&self.blocks[at]) - x).abs() <= 1).count() >= 6;
                if column && (0..=32).contains(&if leftward { x - line } else { line - x }) {
                    return true;
                }
                let inner = body.iter().map(|&at| self.blocks[at]).filter(|each| holder.kind == Kind::Box && holder.holds(each));
                let inner = if leftward { inner.map(|each| each.x0).min() } else { inner.map(|each| each.x1).max() };
                inner.is_some_and(|inner| (x - inner).abs() <= 3)
            };
            let span = match (left, right) {
                (Some(left), Some(right)) => (left.0, right.0),
                _ => (from, to),
            };
            let middle = |from: i32, to: i32| ((from + to) - self.w).abs() <= 24;
            let centred = from > span.0 && to < span.1 && (((from - span.0) - (span.1 - to)).abs() <= 8 || middle(from, to)) && (to - from) * 10 < (span.1 - span.0) * 7;
            // Nor has the header a line to share with content that is all set in the middle.
            // Row by row, as a line of words may be found in several parts.
            let mut things: Vec<Block> = body.iter().map(|&at| self.blocks[at]).collect();
            things.sort_by_key(|b| b.y0);
            let mut rows: Vec<Vec<Block>> = Vec::new();
            for thing in things {
                match rows.last_mut().filter(|row| row.iter().any(|b| thing.y0 + 2 < b.y1)) {
                    Some(row) => row.push(thing),
                    None => rows.push(vec![thing]),
                }
            }
            // Short lines of one piece, each with its middle on the page's and none beginning where another does: two columns
            // side by side are balanced too, but apart, and a column's lines all begin at its edge.
            let set: Vec<Block> = rows
                .into_iter()
                .filter_map(|mut row| {
                    row.sort_by_key(|b| b.x0);
                    let mut reach = row[0].x1;
                    let whole = row.iter().all(|b| {
                        let near = b.x0 - reach <= 40;
                        reach = reach.max(b.x1);
                        near
                    });
                    let all = around(&row);
                    (whole && all.w() * 2 < self.w && middle(all.x0, all.x1)).then_some(all)
                })
                .collect();
            let ragged = set.iter().map(|row| row.x0).max().unwrap_or(0) - set.iter().map(|row| row.x0).min().unwrap_or(0) > 40;
            let count = body.iter().map(|&at| self.blocks[at].y0 / 24).collect::<std::collections::BTreeSet<_>>().len();
            let loose = ragged && set.len() >= 3 && set.len() * 2 >= count;
            if centred || loose {
                return;
            }
            if let Some(line) = left {
                let by = from - line.0;
                // Under 5 px can be the shape of a sign or a letter.
                if !fits(from, line, true, first.kind) && by.abs() >= 5 && by.abs() * 2 < self.w {
                    let text = format!(
                        "{what}'s left edge ({} at {},{}) is at x={from}, the content begins at x={}: move it {} px {}",
                        name(&first), first.x0, first.y0, line.0, by.abs(), if by > 0 { "left" } else { "right" }
                    );
                    self.add(HEADER + 1, by, text, vec![first], vec![line.0]);
                }
            }
            if let Some(line) = right {
                let by = to - line.0;
                // One that only ends early has nothing on the right that could line up.
                let short = by < 0 && (-by > 96 || (to - from) * 10 < (line.0 - span.0) * 6);
                let reached = body.iter().map(|&at| self.blocks[at].x1).filter(|&x1| x1 < self.w - 1).max().unwrap_or(line.0);
                let short = short || by > 0 && to <= reached + 3;
                if !fits(to, line, false, last.kind) && !short && by.abs() >= 5 && by.abs() * 2 < self.w {
                    let text = format!(
                        "{what}'s right edge ({} at {},{}) is at x={to}, the content ends at x={}: move it {} px {}",
                        name(&last), last.x0, last.y0, line.0, by.abs(), if by > 0 { "left" } else { "right" }
                    );
                    self.add(HEADER, by, text, vec![last], vec![line.0]);
                }
            }
    }

    /// What pokes out of the side of a bar.
    fn stick_out(&mut self) {
        let bars: Vec<Block> = self.blocks.iter().filter(|b| b.kind == Kind::Box && !self.wide(b) && (20..=100).contains(&b.h()) && b.w() * 2 >= self.w && b.y0 < self.h / 2).copied().collect();
        for bar in bars {
            let odd = self.blocks.iter().filter(|b| b.kind == Kind::Text && b.y0 >= bar.y0 && b.y1 <= bar.y1 && b.x0 < bar.x1 + 80 && b.x1 > bar.x1 + 1).max_by_key(|b| b.x1).copied();
            if let Some(odd) = odd {
                let by = odd.x1 - bar.x1;
                let text = format!("text at {},{} sticks {by} px out of the right side of the {} at {},{}: keep it inside", odd.x0, odd.y0, name(&bar), bar.x0, bar.y0);
                self.add(STICKS, by, text, vec![odd], vec![bar.x1]);
            }
        }
    }

    fn siblings(&self) -> Vec<(Option<usize>, Vec<usize>)> {
        let mut groups: Vec<(Option<usize>, Vec<usize>)> = Vec::new();
        for at in 0..self.blocks.len() {
            if self.wide(&self.blocks[at]) {
                continue;
            }
            match groups.iter_mut().find(|group| group.0 == self.home[at]) {
                Some(group) => group.1.push(at),
                None => groups.push((self.home[at], vec![at])),
            }
        }
        groups
    }

    /// A panel, picture or rule that misses by a few px a line that others beside it share.
    fn near_misses(&mut self, group: &[usize]) {
        for &at in group {
            let this = self.blocks[at];
            // What runs to the edge of the window is not placed by a column.
            // A rule may stop short where a box has round corners.
            if matches!(this.kind, Kind::Text | Kind::Rule) || this.w() < 80 || this.h() > this.w() * 3 || this.x0 <= 1 || this.x1 >= self.w - 1 {
                continue;
            }
            let miss = |left: bool| -> Option<i32> {
                let edge = |block: &Block| if left { block.x0 } else { block.x1 };
                let others: Vec<&Block> = group.iter().filter(|&&other| other != at).map(|&other| &self.blocks[other]).collect();
                if others.iter().any(|other| (edge(other) - edge(&this)).abs() <= 1) {
                    return None;
                }
                others
                    .iter()
                    .filter(|line| (3..=12).contains(&(edge(line) - edge(&this)).abs()))
                    .map(|line| {
                        let on: Vec<&&Block> = others.iter().filter(|other| (edge(other) - edge(line)).abs() <= 1).collect();
                        let drawn = on.iter().filter(|other| other.kind != Kind::Text && other.w() >= 80).count();
                        // Letters alone make no column that a panel has to keep to.
                        (drawn >= 2 || left && drawn == 1 && on.len() >= 3, on.len(), edge(line))
                    })
                    .filter(|found| found.0)
                    .max_by_key(|found| found.1)
                    .map(|found| exactly(others.iter().copied(), left, found.2))
            };
            let (left, right) = (miss(true), miss(false));
            let said = |line: i32, edge: i32, outward: bool| format!("{} px {}", (edge - line).abs(), if outward { "out" } else { "in" });
            let mut parts = Vec::new();
            let mut guides = Vec::new();
            let mut by = 0;
            if let Some(line) = left {
                parts.push(format!("left edge {} (begin at x={line}, not {})", said(line, this.x0, this.x0 < line), this.x0));
                guides.push(line);
                by += (line - this.x0).abs();
            }
            if let Some(line) = right {
                parts.push(format!("right edge {} (end at x={line}, not {})", said(line, this.x1, this.x1 > line), this.x1));
                guides.push(line);
                by += (line - this.x1).abs();
            }
            if !parts.is_empty() {
                let text = format!("{} at {},{} {}x{} misses the column: {}", name(&this), this.x0, this.y0, this.w(), this.h(), parts.join(", "));
                self.add(STICKS, by, text, vec![this], guides);
            }
        }
    }

    /// Boxes and pictures of one size side by side or one under the other.
    fn like(&mut self, group: &[usize], across: bool) {
        let along = |b: &Block| if across { (b.x0, b.x1) } else { (b.y0, b.y1) };
        let cross = |b: &Block| if across { (b.y0, b.h()) } else { (b.x0, b.w()) };
        let mut things: Vec<Block> = group.iter().map(|&at| self.blocks[at]).filter(|b| matches!(b.kind, Kind::Box | Kind::Picture) && b.w() >= 24 && b.h() >= 16).collect();
        things.sort_by_key(|b| (along(b).0, cross(b).0));
        let mut rows: Vec<Vec<Block>> = Vec::new();
        for thing in things {
            let joins = |row: &&mut Vec<Block>| {
                let last = row[row.len() - 1];
                let gap = along(&thing).0 - along(&last).1;
                let between = Block::new(
                    if across { last.x1 } else { thing.x0 },
                    if across { thing.y0 } else { last.y1 },
                    if across { thing.x0 } else { thing.x1 },
                    if across { thing.y1 } else { thing.y0 },
                    Kind::Box,
                );
                let blocked = group.iter().map(|&at| &self.blocks[at]).any(|b| b.kind == Kind::Text && b.x0 < between.x1 && b.x1 > between.x0 && b.y0 < between.y1 && b.y1 > between.y0);
                (!across || thing.w() * 2 <= last.w() * 3 && last.w() * 2 <= thing.w() * 3) && (cross(&thing).0 - cross(&last).0).abs() <= 12 && (cross(&thing).1 - cross(&last).1).abs() <= 24 && (0..=48).contains(&gap) && !blocked
            };
            match rows.iter_mut().find(joins) {
                Some(row) => row.push(thing),
                None => rows.push(vec![thing]),
            }
        }
        let (side, way) = if across { ("top", "row") } else { ("left edge", "stack") };
        for row in rows {
            let gaps: Vec<i32> = row.windows(2).map(|pair| along(&pair[1]).0 - along(&pair[0]).1).collect();
            if gaps.len() >= 2 {
                let usual = median(gaps.iter().copied());
                // With two, the smaller one is taken as meant.
                let usual = if gaps.len() == 2 { *gaps.iter().min().unwrap_or(&usual) } else { usual };
                if let Some(at) = (0..gaps.len()).filter(|&at| (gaps[at] - usual).abs() >= 3).max_by_key(|&at| (gaps[at] - usual).abs()) {
                    let next = row[at + 1];
                    let text = format!(
                        "gap before the {} at {},{} is {} px, the others in its {way} {usual}: make it {usual}",
                        name(&next), next.x0, next.y0, gaps[at]
                    );
                    self.add(LIST, (gaps[at] - usual) * 4, text, vec![row[at], next], vec![]);
                }
            }
            if across && row.len() >= 2 {
                let usual = median(row.iter().map(|b| b.y0));
                let height = median(row.iter().map(Block::h));
                let odd = row.iter().find(|b| (2..=12).contains(&(b.y0 - usual).abs()) && (b.h() - height).abs() <= 2);
                if let Some(odd) = odd {
                    let by = odd.y0 - usual;
                    let text = format!("{} at {},{}: its {side} is {} px off its row: begin it at y={usual}", name(odd), odd.x0, odd.y0, by.abs());
                    self.add(LIST, by * 4, text, vec![*odd], vec![]);
                } else if let Some(odd) = row.iter().find(|b| (b.y0 - usual).abs() <= 1 && (3..=8).contains(&(b.h() - height).abs()) && row.len() >= 3) {
                    let text = format!("{} at {},{} is {} px high, the others in its row {height}: make them equal", name(odd), odd.x0, odd.y0, odd.h());
                    self.add(ROW, (odd.h() - height) * 4, text, vec![*odd], vec![]);
                }
            }
        }
    }

    /// Lists with a rule or a panel between their rows.
    fn ruled(&mut self, group: &[usize]) {
        let rules: Vec<Block> = group.iter().map(|&at| self.blocks[at]).filter(|b| b.kind == Kind::Rule && b.w() >= 100 && b.h() <= 3).collect();
        let mut done: Vec<Block> = Vec::new();
        for rule in &rules {
            if done.iter().any(|old| (old.x0 - rule.x0).abs() <= 2 && (old.x1 - rule.x1).abs() <= 2) {
                continue;
            }
            done.push(*rule);
            let spans = |b: &&Block| (b.x0 - rule.x0).abs() <= 16 && (b.x1 - rule.x1).abs() <= 16;
            let mut ends: Vec<(i32, i32)> = rules.iter().filter(|b| (b.x0 - rule.x0).abs() <= 2 && (b.x1 - rule.x1).abs() <= 2).map(|b| (b.y0, b.y1)).collect();
            let panels: Vec<Block> = group.iter().map(|&at| self.blocks[at]).filter(|b| b.kind == Kind::Box && b.h() >= 24).filter(|b| spans(&b)).collect();
            ends.extend(panels.iter().flat_map(|b| [(b.y0, b.y0), (b.y1, b.y1)]));
            ends.sort_unstable();
            ends.dedup_by(|next, old| {
                let close = next.0 - old.1 <= 4;
                if close {
                    old.1 = old.1.max(next.1);
                }
                close
            });
            // (top, bottom, room above, room below, lines of text)
            let mut rows: Vec<(i32, i32, i32, i32, usize)> = Vec::new();
            for pair in ends.windows(2) {
                let (top, bottom) = (pair[0].1, pair[1].0);
                let inside: Vec<&Block> = self
                    .blocks
                    .iter()
                    .filter(|b| b.kind != Kind::Rule && b.y0 >= top - 1 && b.y1 <= bottom + 1 && b.x0 >= rule.x0 - 16 && b.x1 <= rule.x1 + 16)
                    .filter(|b| !(b.kind == Kind::Box && spans(b)))
                    .collect();
                if inside.is_empty() || bottom - top > 400 {
                    continue;
                }
                let above = inside.iter().map(|b| b.y0).min().unwrap_or(top) - top;
                let below = bottom - inside.iter().map(|b| b.base).max().unwrap_or(bottom);
                let mut bases: Vec<i32> = inside.iter().filter(|b| b.kind == Kind::Text).map(|b| b.base).collect();
                bases.sort_unstable();
                bases.dedup_by(|a, b| *a - *b <= 4);
                rows.push((top, bottom, above, below, bases.len()));
            }
            let drawn = rules.iter().filter(|b| (b.x0 - rule.x0).abs() <= 2 && (b.x1 - rule.x1).abs() <= 2).count();
            if rows.len() < 3 || drawn < 3 {
                continue;
            }
            let row = |r: &(i32, i32, i32, i32, usize)| Block::new(rule.x0, r.0, rule.x1, r.1, Kind::Box);
            let told = |screen: &mut Screen, what: &str, at_least: i32, value: fn(&(i32, i32, i32, i32, usize)) -> i32, like: bool, weight: i32| {
                let mut odd = Vec::new();
                for (number, this) in rows.iter().enumerate() {
                    let peers: Vec<i32> = rows.iter().filter(|other| !like || other.4 == this.4).map(value).collect();
                    let usual = median(peers.iter().copied());
                    if peers.len() >= 3 && (value(this) - usual).abs() >= at_least {
                        odd.push((number, value(this), usual));
                    }
                }
                // Where most differ, there is no usual one.
                if odd.is_empty() || odd.len() * 2 > rows.len() {
                    return;
                }
                let usual = odd[0].2;
                let each: Vec<String> = odd.iter().take(3).map(|&(number, value, _)| format!("row {} (y={}) {value}", number + 1, rows[number].0)).collect();
                let text = format!("list at x={}..{}, {} rows: {what} differs: {} px, the others {usual}: make them equal", rule.x0, rule.x1, rows.len(), each.join(", "));
                let by = odd.iter().map(|each| (each.1 - usual).abs()).max().unwrap_or(0);
                screen.add(weight, by, text, odd.iter().map(|each| row(&rows[each.0])).collect(), vec![]);
            };
            told(self, "row height", 5, |r| r.1 - r.0, true, LIST + 3);
            told(self, "room above the first line", 4, |r| r.2, false, LIST + 2);
            told(self, "room below the last line", 6, |r| r.3, false, LIST + 1);
        }
    }

    /// Lines of one list, one under the other, with one step unlike the rest.
    fn steps(&mut self, group: &[usize]) {
        let mut texts: Vec<Block> = group.iter().map(|&at| self.blocks[at]).filter(|b| b.kind == Kind::Text).collect();
        texts.sort_by_key(|b| (b.y0, b.x0));
        let mut runs: Vec<Vec<Block>> = Vec::new();
        for text in texts {
            let joins = |run: &&mut Vec<Block>| {
                let last = run[run.len() - 1];
                (text.x0 - last.x0).abs() <= 3 && (text.h() - last.h()).abs() <= 5 && (1..=64).contains(&(text.base - last.base))
            };
            match runs.iter_mut().find(joins) {
                Some(run) => run.push(text),
                None => runs.push(vec![text]),
            }
        }
        for run in runs.into_iter().filter(|run| run.len() >= 4) {
            let steps: Vec<i32> = run.windows(2).map(|pair| pair[1].base - pair[0].base).collect();
            // Unlike the two steps on each side of it, which are alike among themselves.
            // At either end stands what heads or closes a list.
            let odd = (1..steps.len().saturating_sub(1)).find_map(|at| {
                let beside: Vec<i32> = (at.saturating_sub(2)..(at + 3).min(steps.len())).filter(|&each| each != at).map(|each| steps[each]).collect();
                let usual = median(beside.iter().copied());
                let alike = beside.len() >= 2 && beside.iter().all(|step| (step - usual).abs() <= 1);
                (alike && (3..=7).contains(&(steps[at] - usual).abs())).then_some((at, usual))
            });
            let tops: Vec<i32> = run.windows(2).map(|pair| pair[1].y0 - pair[0].y0).collect();
            let top = median(tops.iter().copied());
            if let Some((at, usual)) = odd.filter(|&(at, usual)| (tops[at] - top) * (steps[at] - usual).signum() >= 2) {
                let next = run[at + 1];
                let text = format!("line at {},{} stands {} px from the one above, the others in its list {usual}: make it {usual}", next.x0, next.y0, steps[at]);
                self.add(LIST, (steps[at] - usual) * 4, text, vec![run[at], next], vec![]);
            }
        }
    }

    /// The room a panel leaves around what it holds.
    fn padding(&mut self, group: &[usize]) {
        for &at in group {
            let panel = self.blocks[at];
            if panel.kind != Kind::Box || panel.w() < 40 || panel.h() < 20 || panel.y0 <= 1 || panel.y1 >= self.h - 1 {
                continue;
            }
            let held: Vec<Block> = (0..self.blocks.len()).filter(|&each| self.home[each] == Some(at)).map(|each| self.blocks[each]).collect();
            // One divided by rules has its room in its parts.
            if held.is_empty() || held.iter().any(|b| b.kind == Kind::Rule) {
                continue;
            }
            let all = around(&held);
            let base = held.iter().map(|b| b.base).max().unwrap_or(all.y1);
            let (left, right, above, below) = (all.x0 - panel.x0, panel.x1 - all.x1, all.y0 - panel.y0, panel.y1 - base);
            let drawn_right = held.iter().any(|b| b.x1 == all.x1 && b.kind != Kind::Text);
            // Not a row of a table.
            let alone = !group.iter().any(|&other| other != at && (self.blocks[other].x0 - panel.x0).abs() <= 2 && (self.blocks[other].x1 - panel.x1).abs() <= 2 && (self.blocks[other].h() - panel.h()).abs() <= 8);
            let across = alone && panel.h() <= 72 && panel.w() * 2 >= self.w && held.iter().any(|a| held.iter().any(|b| b.x0 - a.x1 > panel.w() / 4));
            if across && left <= 96 && right <= 96 && (left - right).abs() >= 8 {
                let text = format!("bar at {},{}: {left} px of room at its left end, {right} at its right: make them equal", panel.x0, panel.y0);
                self.add(ROW, (left - right) * 4, text, vec![panel], vec![]);
            }
            if drawn_right && left > 1 && right > 1 && left <= 64 && right <= 64 && (left - right).abs() >= 4 {
                let text = format!("{} at {},{}: {left} px of room on the left, {right} on the right: make them equal", name(&panel), panel.x0, panel.y0);
                self.add(ROW, (left - right) * 4, text, vec![panel], vec![]);
            }
            let in_row = group.iter().any(|&other| other != at && (self.blocks[other].y0 - panel.y0).abs() <= 2 && (self.blocks[other].h() - panel.h()).abs() <= 2 && self.blocks[other].kind == Kind::Box);
            // Letters stand in a line higher than they are, the more so the larger.
            let of_text = |b: Option<&Block>, share: i32| b.filter(|b| b.kind == Kind::Text).map_or(0, |b| b.h() * share / 10);
            let least = (if panel.h() <= 56 { 6 } else { 7 }).max(of_text(held.iter().min_by_key(|b| b.y0), 5)).max(of_text(held.iter().max_by_key(|b| b.base), 6));
            let words = |b: Option<&Block>| b.is_some_and(|b| b.kind == Kind::Text);
            let alike = words(held.iter().min_by_key(|b| b.y0)) == words(held.iter().max_by_key(|b| b.base));
            if !in_row && alike && above > 2 && below > 2 && above <= 40 && below <= 40 && (above - below).abs() >= least {
                let text = format!("{} at {},{}: {above} px of room above, {below} below: make them equal", name(&panel), panel.x0, panel.y0);
                self.add(ROW, (above - below) * 4, text, vec![panel], vec![]);
            }
        }
    }

    /// The baselines of texts side by side in a bar.
    fn baselines(&mut self, bar: Block) {
        // Words, not single signs and icons.
        let mut texts: Vec<Block> = self.blocks.iter().filter(|b| b.kind == Kind::Text && b.w() >= 2 * b.h() && b.y0 >= bar.y0 && b.y1 <= bar.y1 && b.x0 >= bar.x0 && b.x1 <= bar.x1).copied().collect();
        texts.sort_by_key(|b| b.x0);
        if texts.len() < 3 {
            return;
        }
        let height = median(texts.iter().map(Block::h));
        let base = median(texts.iter().map(|b| b.base));
        let top = median(texts.iter().map(|b| b.y0));
        let row: Vec<&Block> = texts.iter().filter(|b| (b.base - base).abs() <= 8 && (b.h() - height).abs() <= 4).collect();
        let on = row.iter().filter(|b| (b.base - base).abs() <= 1).count();
        if let Some(odd) = row.iter().filter(|b| (3..=8).contains(&(b.base - base).abs()) && (b.y0 - top) * (b.base - base).signum() >= 2).max_by_key(|b| (b.base - base).abs()) {
            if on * 3 >= row.len() * 2 {
                let by = odd.base - base;
                let text = format!("text at {},{} sits {} px {} than the baseline of its row (y={base})", odd.x0, odd.y0, by.abs(), if by > 0 { "lower" } else { "higher" });
                self.add(ROW, by * 4, text, vec![**odd], vec![]);
            }
        }
    }
}

/// The faults of a screen of `w` by `h` with these blocks, the most seen first. Nothing for what has no rows and columns.
pub fn check(w: i32, h: i32, blocks: &[Block]) -> Vec<Fault> {
    let texts = blocks.iter().filter(|b| b.kind == Kind::Text).count();
    let columns = blocks.iter().any(|a| blocks.iter().filter(|b| (a.x0 - b.x0).abs() <= 1).count() >= 3);
    if texts < 4 || !columns || blocks.len() > 4000 {
        return Vec::new();
    }
    let boxes: Vec<usize> = (0..blocks.len()).filter(|&at| blocks[at].kind == Kind::Box && blocks[at].w() * 20 < w * 19).collect();
    let home = blocks
        .iter()
        .map(|block| boxes.iter().copied().filter(|&at| blocks[at].holds(block)).min_by_key(|&at| blocks[at].w() as i64 * blocks[at].h() as i64))
        .collect();
    let mut screen = Screen { w, h, blocks, home, faults: Vec::new() };
    screen.frames();
    for (_, group) in screen.siblings() {
        screen.near_misses(&group);
        screen.like(&group, true);
        screen.like(&group, false);
        screen.ruled(&group);
        screen.steps(&group);
        screen.padding(&group);
    }
    let mut bars: Vec<Block> = blocks.iter().filter(|b| b.kind == Kind::Box && b.h() <= 72 && b.w() >= 200).copied().collect();
    if let Some((end, _)) = screen.band(true) {
        // Not where a side column runs on through it: its lines are not in one row with the header's.
        let crossed = blocks.iter().any(|b| b.kind == Kind::Box && b.y0 < end - 2 && b.y1 > end + 2);
        if !crossed && !bars.iter().any(|b| b.y0 <= 2 && b.y1 >= end - 2) {
            bars.push(Block::new(0, 0, w, end, Kind::Box));
        }
    }
    for bar in bars {
        screen.baselines(bar);
    }
    let mut faults = screen.faults;
    faults.sort_by_key(|fault| -fault.weight);
    // One thing is named once.
    let mut named: Vec<(i32, i32, i32, i32)> = Vec::new();
    faults.retain(|fault| {
        let [one] = fault.marks[..] else { return true };
        let this = (one.x0, one.y0, one.x1, one.y1);
        let new = !named.contains(&this);
        named.push(this);
        new
    });
    faults
}
