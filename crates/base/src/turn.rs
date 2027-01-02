//! The line for builds and tests: all projects of this computer together run one or two at a time. Seven at once put the
//! memory on the disk, and each then took many times as long. Writing code never waits.

use crate::sys::{lock, lock_file};
use std::fs::{self, File};
use std::path::Path;
use std::thread::sleep;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Set for all that runs in a turn, so that it does not wait for itself.
pub const HAS: &str = "AGENT_BUILD_TURN";
/// An app ends a command after 10 minutes, and the build itself needs most of them.
#[cfg(not(feature = "for-tests"))]
pub const PATIENCE: Duration = Duration::from_secs(180);
#[cfg(feature = "for-tests")]
pub const PATIENCE: Duration = Duration::from_secs(1);
/// Milliseconds that a place is kept for who went on writing meanwhile.
const KEPT: u128 = 20 * 60_000;
/// A second one only starts with this part of the memory free, and on so many processors.
const ROOM: f64 = 0.35;
const WIDE: usize = 8;

fn now() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis())
}

pub fn room_for_two() -> bool {
    // What else runs on the computer of the tests must not change what they see.
    #[cfg(feature = "for-tests")]
    if let Ok(said) = std::env::var("AGENT_TEST_ROOM") {
        return said == "1";
    }
    let said = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let of = |name: &str| said.lines().find_map(|line| line.strip_prefix(name)?.split_whitespace().next()?.parse::<f64>().ok()).unwrap_or(0.0);
    std::thread::available_parallelism().is_ok_and(|all| all.get() >= WIDE) && of("MemAvailable:") > ROOM * of("MemTotal:")
}

/// Whether anybody stands in the line.
pub fn others_wait(folder: &Path) -> bool {
    let names = fs::read_dir(folder).into_iter().flatten().flatten().filter(|each| each.file_name().to_string_lossy().starts_with("wait-"));
    names.into_iter().any(|each| File::open(each.path()).is_ok_and(|file| !lock(&file, false)))
}

/// Waits for a turn, which lasts until the file is closed. `who` keeps its place when it gives up after `patience` and comes
/// back; without a name it goes first. Err: so many are ahead. Without a folder to wait in there is no line.
pub fn take(folder: &Path, who: &str, patience: Option<Duration>) -> Result<Option<File>, usize> {
    let (began, place) = (now(), folder.join(format!("place-{who}")));
    let asked = if who.is_empty() {
        0
    } else {
        fs::read_to_string(&place).ok().and_then(|said| said.parse().ok()).filter(|at| (began.saturating_sub(KEPT)..=began).contains(at)).unwrap_or(began)
    };
    let _ = fs::create_dir_all(folder);
    let mine = format!("wait-{asked:020}-{began:020}-{:010}", std::process::id());
    let Some(held) = lock_file(&folder.join(&mine), true) else { return Ok(None) };
    let leave = |kept: bool| {
        let _ = if kept { fs::write(&place, asked.to_string()) } else { fs::remove_file(&place) };
        let _ = fs::remove_file(folder.join(&mine));
    };
    loop {
        let mut ahead = 0;
        for name in fs::read_dir(folder).into_iter().flatten().flatten().filter_map(|each| each.file_name().into_string().ok()) {
            if name.starts_with("wait-") && name < mine {
                // Who was killed while waiting holds it no more.
                match File::open(folder.join(&name)) {
                    Ok(file) if lock(&file, false) => drop(fs::remove_file(folder.join(&name))),
                    Ok(_) => ahead += 1,
                    Err(_) => {}
                }
            }
        }
        if ahead == 0 {
            let turn = lock_file(&folder.join("turn-1"), false).or_else(|| room_for_two().then(|| lock_file(&folder.join("turn-2"), false)).flatten());
            if turn.is_some() {
                leave(false);
                drop(held);
                return Ok(turn);
            }
        }
        if patience.is_some_and(|most| now().saturating_sub(began) >= most.as_millis()) {
            leave(!who.is_empty());
            return Err(ahead + 1);
        }
        sleep(Duration::from_millis(200));
    }
}
