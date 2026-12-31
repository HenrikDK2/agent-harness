//! Which point of ours is which of theirs. This is the one place where the matcher plugs in, the same for every picture:
//! `pairs` is all the rest asks of it.
//!
//! None is built in yet. Until then the tests put made-up points beside ours, in NAME.points.txt.

use crate::pairs::Pair;
use crate::picture::Picture;
use std::path::Path;

/// The pairs, in pixels of theirs. `None`: nothing can say.
pub fn pairs(theirs: &Picture, ours: &Picture, our_name: &Path) -> Result<Option<Vec<Pair>>, String> {
    let file = our_name.with_extension("points.txt");
    if !file.is_file() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&file).map_err(|why| format!("{}: {why}", file.display()))?;
    let mut pairs = read(&text).map_err(|why| format!("{} {why}", file.display()))?;
    let by = theirs.w as f32 / ours.w as f32;
    for pair in &mut pairs {
        pair.ours = pair.ours.map(|v| v * by);
    }
    Ok(Some(pairs))
}

/// One pair to a line: `ours_x ours_y theirs_x theirs_y sure`, each position in the pixels of its own picture.
pub fn read(text: &str) -> Result<Vec<Pair>, String> {
    text.lines().enumerate().map(|(number, line)| {
        let values: Vec<f32> = line.split_whitespace().take(5).filter_map(|w| w.parse().ok()).filter(|v: &f32| v.is_finite()).collect();
        let &[ox, oy, tx, ty, sure] = &values[..] else { return Err(format!("line {}: want `ours_x ours_y theirs_x theirs_y sure`", number + 1)) };
        Ok(Pair { ours: [ox, oy], theirs: [tx, ty], sure })
    }).collect()
}
