//! `agent compare`: our picture laid against the one it has to match.
//!
//! Points that both pictures show are found and only those shown that are sure; out of them comes how all of a thing is
//! off and which areas are off besides, whatever the thing is. It never says that they match: the eye decides.

mod answers;
mod areas;
pub mod changes;
mod draw;
pub mod field;
pub mod matcher;
pub mod pairs;
pub mod picture;
pub mod pixels;
mod sheets;
pub mod signs;
pub mod things;

use pairs::Thing;
use picture::Picture;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

pub const USAGE: &str = "agent compare THEIRS OURS                    where our picture is off from the one it has to match
agent compare THEIRS OURS [THEIRS OURS]...   the same for several views
agent compare THEIRS --variants OURS...      one sheet: theirs, then each of ours, large, nearest first
  PNG, JPEG or WebP, of any thing; ours in the shape (aspect ratio) of theirs. Open the sheets it names: green is a
  point in theirs, red the same point in ours. A bare place is not sure, it is NOT the same. On a straight edge only the
  move across it is measured. A few seconds a view, never more than 30; it needs nothing else and no picture leaves
  this computer.";

/// After so long a view that is not measured stays so: with the sheet that makes 30 seconds at most.
const LIMIT: Duration = Duration::from_secs(25);

/// One of ours with its theirs.
struct View {
    theirs: Picture,
    /// Ours as shown: a transparent background filled.
    ours: Picture,
    /// The file name of ours.
    name: String,
    /// What it shows, once that was looked at.
    thing: Option<Thing>,
}

pub fn run(args: &[Vec<u8>]) -> i32 {
    let words: Vec<PathBuf> = args.iter().map(|a| PathBuf::from(<std::ffi::OsString as std::os::unix::ffi::OsStringExt>::from_vec(a.clone()))).collect();
    if words.iter().any(|w| w.as_os_str() == "-h" || w.as_os_str() == "--help") {
        println!("{USAGE}");
        return 0;
    }
    match compare(&words) {
        Ok(lines) => {
            println!("{}", lines.join("\n"));
            0
        }
        Err(why) => {
            eprintln!("agent compare: {why}");
            2
        }
    }
}

fn name(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

/// The threads' results, in order.
fn together<T: Send, R: Send>(items: Vec<T>, work: impl Fn(T) -> R + Sync) -> Vec<R> {
    let work = &work;
    std::thread::scope(|scope| {
        let threads: Vec<_> = items.into_iter().map(|item| scope.spawn(move || work(item))).collect();
        threads.into_iter().map(|t| t.join().unwrap_or_else(|why| std::panic::resume_unwind(why))).collect()
    })
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|why| format!("{}: {why}", path.display()))
}

fn decode(path: &Path, bytes: &[u8]) -> Result<Picture, String> {
    Picture::read(bytes).map_err(|why| format!("{}: {why}", path.display()))
}

/// Ours against theirs: the render that failed and the render that is none are told at once.
fn view(theirs: Picture, ours: Picture, their_name: &Path, our_name: &Path) -> Result<View, String> {
    let file = name(our_name);
    let (x, y) = (theirs.w as f32 * ours.h as f32, ours.w as f32 * theirs.h as f32);
    if (x - y).abs() > x.max(y) * 0.012 {
        return Err(format!("{} is {}x{} and {file} is {}x{}: another aspect ratio; render ours in the shape of theirs", name(their_name), theirs.w, theirs.h, ours.w, ours.h));
    }
    let clear = ours.alpha.clone();
    let ours = sheets::shown(&ours);
    let first = ours.rgb[0];
    if ours.rgb.iter().all(|p| (0..3).all(|c| p[c].abs_diff(first[c]) <= 2)) {
        return Err(format!("{file} is empty, one flat colour: the render failed"));
    }
    // A copy of theirs differs by no more than saving it again does.
    let long = theirs.w.max(theirs.h);
    let small = long.min(384);
    let (w, h) = ((theirs.w * small / long).max(16), (theirs.h * small / long).max(16));
    let (a, b) = (theirs.scaled(w, h), ours.scaled(w, h));
    let opaque = |i: usize| clear.as_ref().is_none_or(|alpha| {
        let at = |v: usize, from: usize, to: usize| v * to / from;
        let source = alpha.len() / ours.h;
        alpha[at(i / w, h, ours.h) * source + at(i % w, w, ours.w)] >= 128
    });
    let (mut off, mut count) = (0u64, 0u64);
    for i in (0..w * h).filter(|&i| opaque(i)) {
        off += (0..3).map(|c| a.rgb[i][c].abs_diff(b.rgb[i][c]) as u64).sum::<u64>();
        count += 3;
    }
    if count > 0 && off * 2 < count * 3 {
        return Err(format!("{file} is almost a copy of {}: that is not a render", name(their_name)));
    }
    Ok(View { theirs, ours, name: file, thing: None })
}

/// Where all that is kept goes: in the caches, or in the temporary folder where those are shut.
fn homes() -> impl Iterator<Item = PathBuf> {
    let set = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let caches = set("XDG_CACHE_HOME").or_else(|| set("HOME").map(|home| home.join(".cache")));
    caches.map(|c| c.join("agent-harness/compare")).into_iter().chain([std::env::temp_dir().join("agent-compare")])
}

/// Where the sheets of these pictures go: one folder for each theirs and place of work, overwritten at each call.
fn folder(of: &[&[u8]]) -> Result<PathBuf, String> {
    let mut key = sha1_smol::Sha1::new();
    key.update(std::env::current_dir().unwrap_or_default().as_os_str().as_encoded_bytes());
    for bytes in of {
        key.update(&sha1_smol::Sha1::from(bytes).digest().bytes());
    }
    let key = &key.digest().to_string()[..12];
    for top in homes() {
        let folder = top.join(key);
        if std::fs::create_dir_all(&folder).is_ok() {
            // The sheets of the last call: fewer this time must not leave some of them.
            for old in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
                if old.path().extension().is_some_and(|e| e == "png") {
                    let _ = std::fs::remove_file(old.path());
                }
            }
            return Ok(folder);
        }
    }
    Err("no folder to write the sheets in".into())
}

fn write(folder: &Path, file: &str, sheet: &Picture) -> Result<(), String> {
    sheet.write(&folder.join(file)).map_err(|why| format!("{}: {why}", folder.join(file).display()))
}

/// How each view stood against the last call of these pictures. Then this call is kept.
fn since(folder: &Path, scores: &[Option<f32>], only: bool) -> Option<String> {
    let file = folder.join("last");
    let before = std::fs::read_to_string(&file).unwrap_or_default();
    let before: Vec<Option<f32>> = before.split_whitespace().map(|v| v.parse().ok()).collect();
    let now: Vec<String> = scores.iter().map(|s| s.map_or("-".into(), |s| format!("{s:.3}"))).collect();
    let _ = std::fs::write(&file, now.join(" "));
    if before.len() != scores.len() {
        return None;
    }
    let told: Vec<String> = before.iter().zip(scores).enumerate().filter_map(|(n, (old, new))| {
        let (old, new) = ((*old)?, (*new)?);
        let word = if new < old * 0.88 - 0.1 { "BETTER" } else if new > old * 1.12 + 0.1 { "WORSE" } else { "same" };
        Some(if only { word.to_string() } else { format!("view {} {word}", n + 1) })
    }).collect();
    (!told.is_empty()).then(|| format!("Since the last call: {}", told.join(", ")))
}

impl View {
    /// How far ours is from theirs, in percent of what was measured.
    fn off(&self) -> Option<f32> {
        self.thing.as_ref().and_then(Thing::off)
    }
}

/// What `work` makes, or `None` where that takes longer than `limit`. It is told to stop then, and does so soon.
fn within<T: Send + 'static>(limit: Duration, work: impl FnOnce(&AtomicBool) -> Option<T> + Send + 'static) -> (Option<T>, std::thread::JoinHandle<()>) {
    let stop = Arc::new(AtomicBool::new(false));
    let told = stop.clone();
    let (say, hear) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        let _ = say.send(work(&told));
    });
    let made = hear.recv_timeout(limit).ok().flatten();
    stop.store(true, Ordering::Relaxed);
    (made, thread)
}

/// One view after the other, and one comparison at a time on the whole computer, behind all other work. What was measured
/// before is not measured again. `keys`: the bytes of theirs and ours of each view.
fn measured(mut views: Vec<View>, keys: &[[&[u8]; 2]], mut began: Instant) -> Result<Vec<View>, String> {
    // It cannot fail for a higher number, and nothing hangs on it.
    unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 19) };
    let answers = answers::Answers::open(homes())?;
    let mut alone = None;
    let mut before: Option<std::thread::JoinHandle<()>> = None;
    for (view, key) in views.iter_mut().zip(keys) {
        let size = (view.theirs.w as f32, view.theirs.h as f32);
        view.thing = answers.of(key, size);
        if view.thing.is_none() && alone.is_none() {
            let (turn, waited) = answers.turn()?;
            alone = Some(turn);
            if waited {
                began = Instant::now();
                view.thing = answers.of(key, size);
            }
        }
        if view.thing.is_some() {
            continue;
        }
        if let Some(thread) = before.take() {
            let _ = thread.join();
            began = Instant::now();
        }
        let (theirs, ours) = (view.theirs.clone(), view.ours.clone());
        let (thing, thread) = within(LIMIT.saturating_sub(began.elapsed()), move |stop| matcher::measure(&theirs, &ours, stop));
        before = Some(thread);
        if let Some(thing) = &thing {
            answers.keep(key, thing);
        } else {
            eprintln!("agent compare: {} was not measured within {} seconds, the computer is too busy: call it again later", view.name, LIMIT.as_secs());
        }
        view.thing = Some(thing.unwrap_or_else(|| Thing::new(size.0.max(size.1), [0.0, 0.0, 1.0, size.1 / size.0], 0.0, Vec::new(), size)));
    }
    Ok(views)
}

fn variants(files: &[&PathBuf], bytes: &[Vec<u8>], mut pictures: Vec<Picture>, began: Instant) -> Result<Vec<String>, String> {
    let theirs = pictures.remove(0);
    let made = together(pictures.into_iter().zip(&files[1..]).collect(), |(ours, file)| view(theirs.clone(), ours, files[0], file));
    let keys: Vec<[&[u8]; 2]> = bytes[1..].iter().map(|ours| [&bytes[0][..], ours]).collect();
    let mut views = measured(made.into_iter().collect::<Result<_, _>>()?, &keys, began)?;
    // Ranked only where every one can be measured.
    let ranked = views.iter().all(|v| v.off().is_some());
    if ranked {
        views.sort_by(|a, b| a.off().partial_cmp(&b.off()).unwrap_or(std::cmp::Ordering::Equal));
    }
    let named: Vec<(Picture, String)> = views.into_iter().enumerate().map(|(n, v)| {
        let off = v.off().filter(|_| ranked).map_or(String::new(), |d| format!(": off {d:.1} %"));
        (v.ours, format!("{}. {}{off}", n + 1, v.name))
    }).collect();
    let folder = folder(&[&bytes[0], b"variants"])?;
    write(&folder, "variants.png", &sheets::variants(&theirs, &named))?;
    let how = if ranked { "nearest first by their points: a hint, your eye decides" } else { "in the order given, NOT ranked: not every one could be measured" };
    Ok(vec![format!("{}", folder.join("variants.png").display()), format!("theirs first, then ours {how}")])
}

fn compare(words: &[PathBuf]) -> Result<Vec<String>, String> {
    let began = Instant::now();
    let many = words.get(1).is_some_and(|w| w.as_os_str() == "--variants");
    let files: Vec<&PathBuf> = words.iter().enumerate().filter(|&(n, _)| !(many && n == 1)).map(|(_, w)| w).collect();
    if let Some(option) = files.iter().find(|f| f.as_os_str().as_encoded_bytes().starts_with(b"--")) {
        return Err(format!("unknown option: {} (agent compare --help)", option.display()));
    }
    if files.len() < 2 || (!many && files.len() % 2 != 0) {
        return Err("give pairs: agent compare THEIRS OURS [THEIRS OURS]...".into());
    }
    let bytes: Vec<Vec<u8>> = together(files.clone(), |file| read(file)).into_iter().collect::<Result<_, _>>()?;
    let full: Vec<PathBuf> = files.iter().map(|f| f.canonicalize().unwrap_or_else(|_| f.to_path_buf())).collect();
    for i in 0..files.len() {
        for j in i + 1..files.len() {
            // Twice the same path, or the same picture under two names.
            if full[i] == full[j] || bytes[i] == bytes[j] {
                return Err(format!("{} and {} are the same file", files[i].display(), files[j].display()));
            }
        }
    }
    let pictures: Vec<Picture> = together((0..files.len()).collect(), |i: usize| decode(files[i], &bytes[i])).into_iter().collect::<Result<_, _>>()?;
    if many {
        return variants(&files, &bytes, pictures, began);
    }
    let theirs: Vec<&[u8]> = bytes.iter().step_by(2).map(Vec::as_slice).collect();
    let mut pictures = pictures.into_iter();
    let mut given = Vec::new();
    for n in 0..files.len() / 2 {
        let (Some(a), Some(b)) = (pictures.next(), pictures.next()) else { break };
        given.push((a, b, files[2 * n], files[2 * n + 1]));
    }
    let views = together(given, |(a, b, their_name, our_name)| view(a, b, their_name, our_name)).into_iter().collect::<Result<Vec<View>, String>>()?;
    let keys: Vec<[&[u8]; 2]> = bytes.chunks_exact(2).map(|pair| [&pair[0][..], &pair[1][..]]).collect();
    let views = measured(views, &keys, began)?;
    let folder = folder(&theirs)?;
    let only = views.len() == 1;
    let mut files = Vec::new();
    let mut lines = Vec::new();
    let mut jobs = Vec::new();
    for (n, view) in views.iter().enumerate() {
        let Some(thing) = &view.thing else { continue };
        let file = format!("{}.png", n + 1);
        let of = if only { String::new() } else { format!("view {}, ", n + 1) };
        lines.push(format!("{of}{}", [vec![measure_words(thing)], off_words(thing)].concat().join(". ")));
        files.push(file.clone());
        jobs.push((file, view, thing));
    }
    together(jobs, |(file, view, thing)| {
        let mut words = vec![measure_words(thing)];
        if thing.measured {
            words.push("Green = where it is in theirs, red = the same point in ours; on a straight edge only across it. Bare places = not sure, not \"the same\".".into());
        } else {
            words.push("Left: theirs. Right: ours. This says nothing about whether they are the same.".into());
        }
        words.extend(off_words(thing));
        write(&folder, &file, &sheets::thing(&view.theirs, &view.ours, thing, &words))
    }).into_iter().collect::<Result<(), String>>()?;
    let mut head = format!("{}/{}: look at each. In % of the thing's longer side; bare places = not sure, not the same; nothing here says that they match", folder.display(), files.join(", "));
    if let Some(since) = since(&folder, &views.iter().map(View::off).collect::<Vec<_>>(), only) {
        head = format!("{head}. {since}");
    }
    lines.insert(0, head);
    if lines.len() > LINES {
        let rest = lines.split_off(LINES - 1);
        lines.push(rest.join(" | "));
    }
    Ok(lines)
}

/// The most lines the command says.
const LINES: usize = 8;

/// How much of it was measured.
fn measure_words(thing: &Thing) -> String {
    let covered = thing.covered * 100.0;
    if thing.measured { format!("measured, {covered:.0} % of it covered") } else { format!("NOT MEASURED, too little is sure ({covered:.0} % of it covered)") }
}

/// How ours is off, the largest first.
fn off_words(thing: &Thing) -> Vec<String> {
    const MOST: usize = 7;
    if !thing.measured {
        return Vec::new();
    }
    let mut said = Vec::new();
    if let Some(whole) = &thing.whole {
        said.push(format!("OURS IS, all of it, {} (its shape, or the camera)", whole.words(thing.size, 0.0)));
    }
    let places: Vec<String> = thing.places.iter().take(MOST).map(|p| format!("{} {}", p.at, p.what)).collect();
    let more = thing.places.len().saturating_sub(MOST);
    if places.is_empty() {
        said.push(if said.is_empty() { "Where it is measured, nothing is off by more than 0.6 %".to_string() } else { "Besides that nothing is off by more than 0.6 % where it is measured".to_string() });
    } else {
        let more = if more > 0 { format!("; {more} smaller") } else { String::new() };
        said.push(format!("{}: {}{more}", if said.is_empty() { "OURS IS" } else { "BESIDES THAT" }, places.join("; ")));
    }
    said
}
