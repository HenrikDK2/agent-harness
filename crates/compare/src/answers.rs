//! What was measured, kept: the same two pictures again are answered at once.

use crate::pairs::{Point, Thing};
use std::fs::{self, File};
use std::path::PathBuf;

/// Goes up whenever the same two pictures would be measured differently.
const WAY: &str = "own 1";
/// So many answers are kept, the newest.
const MOST: usize = 200;

pub struct Answers {
    folder: PathBuf,
}

impl Answers {
    /// In the first of these places that can be written to.
    pub fn open(homes: impl Iterator<Item = PathBuf>) -> Result<Answers, String> {
        homes.map(|home| home.join("answers")).find(|folder| fs::create_dir_all(folder).is_ok()).map(|folder| Answers { folder }).ok_or_else(|| "no folder to keep what was measured in".into())
    }

    /// Held as long as one compares, and whether it had to wait for it.
    pub fn turn(&self) -> Result<(File, bool), String> {
        let lock = self.folder.join("lock");
        if let Some(file) = agent_base::sys::lock_file(&lock, false) {
            return Ok((file, false));
        }
        eprintln!("agent compare: waiting, for another comparison runs and only one does at a time");
        agent_base::sys::lock_file(&lock, true).map(|file| (file, true)).ok_or_else(|| format!("{}: cannot be locked", lock.display()))
    }

    fn file(&self, pictures: &[&[u8]; 2]) -> PathBuf {
        let mut key = sha1_smol::Sha1::from(WAY);
        pictures.iter().for_each(|bytes| key.update(&sha1_smol::Sha1::from(bytes).digest().bytes()));
        self.folder.join(key.digest().to_string())
    }

    /// `view`: the size of theirs.
    pub fn of(&self, pictures: &[&[u8]; 2], view: (f32, f32)) -> Option<Thing> {
        let text = fs::read_to_string(self.file(pictures)).ok()?;
        let rows: Vec<Vec<f32>> = text.lines().map(|line| line.split(' ').map(|v| v.parse().ok()).collect::<Option<_>>()).collect::<Option<_>>()?;
        let (&[size, covered, l, t, r, b, count], rest) = (rows.first()?.as_slice(), &rows[1..]) else { return None };
        // One that was cut off while it was written is none.
        if rest.len() != count as usize {
            return None;
        }
        let points = rest.iter().map(|row| match row[..] {
            [a, b, c, d, risk] => Some(Point { theirs: [a, b], ours: [c, d], risk, across: None }),
            [a, b, c, d, risk, x, y] => Some(Point { theirs: [a, b], ours: [c, d], risk, across: Some([x, y]) }),
            _ => None,
        }).collect::<Option<Vec<Point>>>()?;
        Some(Thing::new(size, [l, t, r, b], covered, points, view))
    }

    /// Where it cannot be kept it is measured again next time.
    pub fn keep(&self, pictures: &[&[u8]; 2], thing: &Thing) {
        let [l, t, r, b] = thing.area;
        let mut text = format!("{} {} {l} {t} {r} {b} {}\n", thing.size, thing.covered, thing.points.len());
        for p in &thing.points {
            text += &format!("{} {} {} {} {}", p.theirs[0], p.theirs[1], p.ours[0], p.ours[1], p.risk);
            text += &p.across.map_or(String::new(), |way| format!(" {} {}", way[0], way[1]));
            text.push('\n');
        }
        let _ = fs::write(self.file(pictures), text);
        let mut all: Vec<_> = fs::read_dir(&self.folder).into_iter().flatten().flatten().filter(|e| e.file_name() != "lock").filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
        all.sort();
        for (_, old) in all.iter().rev().skip(MOST) {
            let _ = fs::remove_file(old);
        }
    }
}
