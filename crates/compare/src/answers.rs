//! What was measured, kept: the same two pictures again are answered at once.

use crate::matcher::{Found, Note};
use crate::pairs::{Of, Point, Thing};
use std::fs::{self, File};
use std::path::PathBuf;

/// Goes up whenever the same two pictures would be measured differently.
const WAY: &str = "own 3";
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

    fn file(&self, pictures: &[&[u8]; 2], faces: bool) -> PathBuf {
        let mut key = sha1_smol::Sha1::from(if faces { WAY.into() } else { format!("{WAY}, no face looked for") });
        pictures.iter().for_each(|bytes| key.update(&sha1_smol::Sha1::from(bytes).digest().bytes()));
        self.folder.join(key.digest().to_string())
    }

    /// `faces`: what was measured with the face detector, or without. `view`: the size of theirs.
    pub fn of(&self, pictures: &[&[u8]; 2], faces: bool, view: (f32, f32)) -> Option<Found> {
        let text = fs::read_to_string(self.file(pictures, faces)).ok()?;
        let mut rows = text.lines().map(|line| line.split(' ').map(|v| v.parse::<f32>().ok()).collect::<Option<Vec<f32>>>());
        let &[count, note] = rows.next()??.as_slice() else { return None };
        // One that was cut off while it was written is none.
        let things = (0..count as usize).map(|_| {
            let &[of, size, l, t, r, b, sure, edge, shown, borne, partly, count] = rows.next()??.as_slice() else { return None };
            let points = (0..count as usize).map(|_| {
                let (row, across) = (rows.next()??, |x: f32, y: f32| (x != 0.0 || y != 0.0).then_some([x, y]));
                let &[a, b, c, d, risk, part, x, y, 0.0] = row.as_slice() else { return None };
                Some(Point { theirs: [a, b], ours: [c, d], risk, across: across(x, y), part: (part >= 0.0).then_some(part as u8) })
            }).collect::<Option<Vec<Point>>>()?;
            let of = match of as u8 { 0 => Of::All, 1 => Of::Face, _ => Of::Rest };
            Some(Thing { of, size, area: [l, t, r, b], sure: [sure, edge], shown: shown as u8, borne: borne as u8, partly: partly as u8, points, ..Thing::default() }.told(view))
        }).collect::<Option<Vec<Thing>>>()?;
        Some(Found { things, note: match note as u8 { 1 => Some(Note::TheirsOnly), 2 => Some(Note::Small), _ => None } })
    }

    /// Where it cannot be kept it is measured again next time.
    pub fn keep(&self, pictures: &[&[u8]; 2], faces: bool, found: &Found) {
        let note = match found.note { Some(Note::TheirsOnly) => 1, Some(Note::Small) => 2, _ => 0 };
        let mut text = format!("{} {note}\n", found.things.len());
        for thing in &found.things {
            let [l, t, r, b] = thing.area;
            text += &format!("{} {} {l} {t} {r} {b} {} {} {} {} {} {}\n", thing.of as u8, thing.size, thing.sure[0], thing.sure[1], thing.shown, thing.borne, thing.partly, thing.points.len());
            for p in &thing.points {
                let way = p.across.unwrap_or([0.0; 2]);
                // The last word shows that all of the row was written.
                text += &format!("{} {} {} {} {} {} {} {} 0\n", p.theirs[0], p.theirs[1], p.ours[0], p.ours[1], p.risk, p.part.map_or(-1, i32::from), way[0], way[1]);
            }
        }
        let _ = fs::write(self.file(pictures, faces), text);
        let mut all: Vec<_> = fs::read_dir(&self.folder).into_iter().flatten().flatten().filter(|e| e.file_name() != "lock").filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
        all.sort();
        for (_, old) in all.iter().rev().skip(MOST) {
            let _ = fs::remove_file(old);
        }
    }
}
