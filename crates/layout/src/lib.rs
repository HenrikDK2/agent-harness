//! `agent layout`: alignment and spacing faults, measured on the picture of a screen, so that nobody has to see them.
//! Web page, game, window or terminal: all are pictures. What has no rows and columns, a photo or a 3D view, is let be.

mod blocks;
mod pixels;
mod rules;

use std::path::{Path, PathBuf};

pub use blocks::SCRIPT;
use pixels::Picture;
use rules::Fault;

/// As many lines as anyone reads and repairs in one go.
pub const MOST: usize = 8;

pub struct Measured {
    picture: Picture,
    faults: Vec<Fault>,
}

impl Measured {
    pub fn lines(&self) -> Vec<String> {
        self.faults.iter().map(|fault| fault.text.clone()).collect()
    }

    /// How much each is seen, in the order of the lines.
    pub fn weights(&self) -> Vec<i32> {
        self.faults.iter().map(|fault| fault.weight).collect()
    }

    /// The picture with the lines drawn thin over it and each fault framed, numbered from `first` on. Only those `shown`.
    pub fn mark(mut self, to: &Path, numbers: &[Option<usize>]) -> Result<(), String> {
        const GUIDE: [u8; 3] = [0, 170, 255];
        const FAULT: [u8; 3] = [255, 45, 135];
        let shown: Vec<(&Fault, usize)> = self.faults.iter().zip(numbers).filter_map(|(fault, number)| Some((fault, (*number)?))).collect();
        for (fault, _) in &shown {
            for &x in &fault.guides {
                self.picture.guide(x, GUIDE);
            }
        }
        for (fault, _) in &shown {
            for mark in &fault.marks {
                self.picture.frame(mark.x0, mark.y0, mark.x1, mark.y1, FAULT);
            }
        }
        // Tags last, and one beside another where two name the same.
        let mut taken: Vec<(i32, i32)> = Vec::new();
        for (fault, number) in &shown {
            let Some(mark) = fault.marks.first() else { continue };
            let (mut x, y) = (mark.x0 - 14, mark.y0 - 14);
            while taken.iter().any(|&(tx, ty)| (tx - x).abs() < 16 && (ty - y).abs() < 14) {
                x += 16;
            }
            taken.push((x, y));
            self.picture.tag(x, y, *number, FAULT);
        }
        if let Some(folder) = to.parent() {
            std::fs::create_dir_all(folder).map_err(|error| format!("{}: {error}", folder.display()))?;
        }
        self.picture.write(to)
    }
}

/// `boxes` is what a page said of itself (`SCRIPT`), in place of what is found in the picture.
pub fn measure(path: &Path, boxes: Option<&str>) -> Result<Measured, String> {
    let picture = Picture::read(path)?;
    let (w, h) = (picture.w as i32, picture.h as i32);
    let faults = match boxes {
        Some(text) => rules::check(w, h, &blocks::given(text)?),
        None => {
            let found = blocks::find(&picture);
            // Hardly any flat ground: a photo or a 3D view.
            if found.ground < 0.25 {
                Vec::new()
            } else {
                rules::check(w, h, &found.blocks)
            }
        }
    };
    Ok(Measured { picture, faults })
}

pub struct Report {
    /// Numbered, the most seen first, at most `MOST` of all pictures together.
    pub lines: Vec<String>,
    /// The marked copies of those pictures that have a line.
    pub marked: Vec<PathBuf>,
    pub unread: Vec<String>,
}

/// All pictures of one run. `marked(n, picture)` says where the marked copy of the n-th goes.
pub fn report(pictures: &[PathBuf], boxes: Option<&str>, marked: impl Fn(usize, &Path) -> PathBuf) -> Report {
    let mut report = Report { lines: Vec::new(), marked: Vec::new(), unread: Vec::new() };
    let mut measured = Vec::new();
    for picture in pictures {
        match measure(picture, boxes) {
            Ok(found) => measured.push((picture, found)),
            Err(why) => report.unread.push(why),
        }
    }
    let mut all: Vec<(i32, usize, usize)> = measured.iter().enumerate().flat_map(|(at, (_, found))| found.weights().into_iter().enumerate().map(move |(line, weight)| (weight, at, line))).collect();
    all.sort_by_key(|each| (-each.0, each.1, each.2));
    all.truncate(MOST);
    let mut numbers: Vec<Vec<Option<usize>>> = measured.iter().map(|(_, found)| vec![None; found.faults.len()]).collect();
    for (number, &(_, at, line)) in all.iter().enumerate() {
        numbers[at][line] = Some(number + 1);
        let of = if pictures.len() > 1 { format!("{}: ", measured[at].0.file_name().unwrap_or_default().to_string_lossy()) } else { String::new() };
        report.lines.push(format!("{} {of}{}", number + 1, measured[at].1.faults[line].text));
    }
    for (at, ((picture, found), numbers)) in measured.into_iter().zip(numbers).enumerate() {
        if numbers.iter().any(Option::is_some) {
            let to = marked(at, picture);
            match found.mark(&to, &numbers) {
                Ok(()) => report.marked.push(to),
                Err(why) => report.unread.push(why),
            }
        }
    }
    report
}

const HELP: &str = "agent layout PICTURE... [--boxes FILE] [--out FOLDER]
Alignment and spacing faults of a screen, measured on its PNG, and a marked copy of it to show.
  --boxes FILE   take the blocks a page said of itself, not those found in the picture: print what
                 `agent layout --script` gives, evaluated in that page, into FILE
  Example: agent layout wide.png phone.png";

/// The command line. 2 for what it cannot take, 1 for what it cannot read.
pub fn command(args: &[String]) -> i32 {
    let (mut pictures, mut boxes, mut out) = (Vec::new(), None, None);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                println!("{HELP}");
                return 0;
            }
            "--script" => {
                println!("{SCRIPT}");
                return 0;
            }
            "--boxes" => boxes = args.next(),
            "--out" => out = args.next(),
            _ => pictures.push(PathBuf::from(arg)),
        }
    }
    if pictures.is_empty() || boxes.is_some() && pictures.len() > 1 {
        eprintln!("{HELP}");
        return 2;
    }
    let boxes = match boxes.map(std::fs::read_to_string).transpose() {
        Ok(boxes) => boxes,
        Err(why) => {
            eprintln!("boxes: {why}");
            return 1;
        }
    };
    let folder = out.map_or_else(|| std::env::temp_dir().join(format!("agent-layout-{}", std::process::id())), PathBuf::from);
    let found = report(&pictures, boxes.as_deref(), |at, picture| {
        let stem = picture.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        folder.join(format!("{stem}-layout-{}.png", at + 1))
    });
    for why in &found.unread {
        eprintln!("{why}");
    }
    if found.lines.is_empty() && found.unread.len() < pictures.len() {
        println!("layout: nothing off");
    }
    for line in &found.lines {
        println!("{line}");
    }
    if !found.marked.is_empty() {
        let marked: Vec<String> = found.marked.iter().map(|path| path.display().to_string()).collect();
        println!("Marked, show it to the user: {}", marked.join(" "));
    }
    i32::from(!found.unread.is_empty())
}
