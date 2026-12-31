//! What finds the lines of a face: a small network and the head it knows the landmarks of, both by Google and under the
//! Apache License 2.0. They are fetched once from their publisher, kept in the caches, and run here; no picture goes anywhere.

use crate::heads::Finder;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{mpsc, Arc};
use std::time::Duration;

struct Piece {
    name: &'static str,
    address: &'static str,
    size: u64,
    sha256: &'static str,
}

const PIECES: [Piece; 2] = [
    Piece {
        name: "glr_head_small.tflite",
        address: "https://huggingface.co/google/glr-v4/resolve/e7139c988ea7c1c6f0fc481fc0a5d7198f0f217a/v4_0/tflite/glr_head_small/model.tflite",
        size: 33_359_088,
        sha256: "3bc19356b095dd4973e9781c771eb0838787f7dc5c3e1544b56c7670d01cb174",
    },
    Piece {
        name: "gnm_head.npz",
        address: "https://huggingface.co/google/gnm-v4/resolve/8d61589a34a9d2edbaf29a36bf280421f3aab632/v4_0/gnm_head.npz",
        size: 53_838_789,
        sha256: "89bfb586614cf9baf7afbbe552877d6e96ea9d1877117fb8d01ebca0b0a2fc44",
    },
];

/// The finder, once it is there: it is fetched and read beside all else.
pub struct Detector {
    hear: Receiver<Result<Finder, String>>,
    got: Option<Result<Arc<Finder>, String>>,
    there: Arc<AtomicU64>,
}

impl Detector {
    /// `folder`: where it is kept. `None` where there are no caches.
    pub fn begin(folder: Option<PathBuf>) -> Detector {
        let (say, hear) = mpsc::channel();
        let there = Arc::new(AtomicU64::new(0));
        let told = there.clone();
        std::thread::spawn(move || {
            let made = folder.ok_or_else(|| "there is no folder for caches, neither XDG_CACHE_HOME nor HOME is set".into()).and_then(|folder| finder(&folder, &told));
            let _ = say.send(made);
        });
        Detector { hear, got: None, there }
    }

    /// The finder, or in a few words why there is none. It is waited for no longer than this.
    pub fn ready(&mut self, wait: Duration) -> Result<Arc<Finder>, String> {
        if self.got.is_none() {
            match self.hear.recv_timeout(wait) {
                Ok(made) => self.got = Some(made.map(Arc::new)),
                Err(RecvTimeoutError::Timeout) => {
                    let all: u64 = PIECES.iter().map(|p| p.size).sum();
                    return Err(format!("the face detector is still being fetched, {} of {} MB are there; call it again", self.there.load(Ordering::Relaxed) / 1_000_000, all / 1_000_000));
                }
                Err(RecvTimeoutError::Disconnected) => self.got = Some(Err("the face detector could not be read".into())),
            }
        }
        self.got.clone().unwrap_or_else(|| Err("the face detector could not be read".into()))
    }
}

fn finder(folder: &Path, there: &AtomicU64) -> Result<Finder, String> {
    tidy(folder);
    let mut files = Vec::new();
    for piece in &PIECES {
        let before: u64 = files.iter().map(|f: &Vec<u8>| f.len() as u64).sum();
        files.push(read(folder, piece, |now| there.store(before + now, Ordering::Relaxed))?);
        there.store(before + piece.size, Ordering::Relaxed);
    }
    Finder::new(&files[0], &files[1]).map_err(|why| format!("the face detector could not be read: {why}"))
}

/// Held by the one that fetches.
const LOCK: &str = "lock";

/// The folder holds the pieces and nothing else: what older versions fetched into it is removed.
fn tidy(folder: &Path) {
    let ours = |name: &std::ffi::OsStr| name == LOCK || PIECES.iter().any(|p| Path::new(p.name) == name || Path::new(p.name).with_extension("part") == name);
    for old in fs::read_dir(folder).into_iter().flatten().flatten().filter(|e| !ours(&e.file_name())) {
        let _ = if old.file_type().is_ok_and(|t| t.is_dir()) { fs::remove_dir_all(old.path()) } else { fs::remove_file(old.path()) };
    }
}

/// The bytes of a piece, whole and right. One that is missing or broken is fetched.
fn read(folder: &Path, piece: &Piece, each: impl FnMut(u64)) -> Result<Vec<u8>, String> {
    let file = folder.join(piece.name);
    let right = || fs::read(&file).ok().filter(|bytes| bytes.len() as u64 == piece.size && agent_web::sha256(bytes) == piece.sha256);
    if let Some(bytes) = right() {
        return Ok(bytes);
    }
    let not = |why: String| format!("the face detector could not be fetched: {why}");
    fs::create_dir_all(folder).map_err(|why| not(format!("{}: {why}", folder.display())))?;
    let lock = folder.join(LOCK);
    let _alone = agent_base::sys::lock_file(&lock, true).ok_or_else(|| not(format!("{}: cannot be locked", lock.display())))?;
    if let Some(bytes) = right() {
        // Another one fetched it meanwhile.
        return Ok(bytes);
    }
    eprintln!("agent compare: fetching {} once, {} MB, to {}", piece.name, piece.size / 1_000_000, folder.display());
    let settings = agent_web::Settings::of(|name| std::env::var_os(name), folder);
    agent_web::save(&settings, &address(piece), &file, piece.size, piece.sha256, each).map_err(not)?;
    right().ok_or_else(|| not(format!("{} cannot be read", file.display())))
}

#[cfg(not(feature = "for-tests"))]
fn address(piece: &Piece) -> String {
    piece.address.into()
}

/// The tests have a publisher of their own: AGENT_TEST_MODELS is the address of a folder with both pieces.
#[cfg(feature = "for-tests")]
fn address(piece: &Piece) -> String {
    std::env::var("AGENT_TEST_MODELS").map_or_else(|_| piece.address.into(), |from| format!("{from}/{}", piece.name))
}
