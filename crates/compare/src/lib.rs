//! `agent compare`: our picture laid against the one it has to match.
//!
//! Points that both pictures show are found and only those shown that are sure; out of them comes how all of a thing is
//! off and which areas are off besides, whatever the thing is. It never says that they match: the eye decides.

mod answers;
mod areas;
pub mod changes;
mod detector;
mod draw;
pub mod field;
pub mod heads;
pub mod matcher;
mod mesh;
mod net;
pub mod pairs;
pub mod picture;
pub mod pixels;
mod sheets;
pub mod signs;
pub mod things;

use detector::Detector;
use matcher::{Found, Note};
use pairs::{Of, Thing};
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
  move across it is measured. It sees by itself whether there is a face, and measures the lines of that with a detector
  (Google's GLR and GNM, Apache License 2.0) that it fetches once, 87 MB from huggingface.co. A few seconds a view,
  never more than 30. No picture leaves this computer.";

/// After so long a view is told to stop, and so much later what it has not measured stays so.
const LIMIT: Duration = Duration::from_secs(23);
const GRACE: Duration = Duration::from_secs(2);
// The rest is for the sheet.
const _: () = assert!(LIMIT.as_secs() + GRACE.as_secs() <= 25);
/// So much of that a view waits for the face detector while that is fetched.
const PATIENCE: Duration = Duration::from_secs(8);

/// The tests give a loaded computer more time than that, or less to see what comes of it.
#[cfg(feature = "for-tests")]
fn limit() -> Duration {
    std::env::var("AGENT_TEST_COMPARE_SECONDS").ok().and_then(|said| said.parse().ok()).map_or(LIMIT, Duration::from_secs_f32)
}

#[cfg(not(feature = "for-tests"))]
fn limit() -> Duration {
    LIMIT
}

/// One of ours with its theirs.
struct View {
    theirs: Picture,
    /// Ours as shown: a transparent background filled.
    ours: Picture,
    /// The file name of ours.
    name: String,
    /// What it shows, once that was looked at.
    found: Found,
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
    Ok(View { theirs, ours, name: file, found: Found::default() })
}

fn caches() -> Option<PathBuf> {
    let set = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    set("XDG_CACHE_HOME").or_else(|| set("HOME").map(|home| home.join(".cache")))
}

/// Where all that is kept goes: in the caches, or in the temporary folder where those are shut.
fn homes() -> impl Iterator<Item = PathBuf> {
    caches().map(|c| c.join("agent-harness/compare")).into_iter().chain([std::env::temp_dir().join("agent-compare")])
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
fn since(folder: &Path, views: &[View]) -> Option<String> {
    let file = folder.join("last");
    let before = std::fs::read_to_string(&file).unwrap_or_default();
    // What was measured, and how far that is off: only the same parts can be told apart by it.
    let read = |text: &str| Some((text.split_once(':')?.0.to_string(), text.split_once(':')?.1.parse::<f32>().ok()?));
    let before: Vec<Option<(String, f32)>> = before.split_whitespace().map(read).collect();
    let now: Vec<String> = views.iter().map(|v| v.off().map_or("-".into(), |off| format!("{}:{off:.3}", v.parts()))).collect();
    let _ = std::fs::write(&file, now.join(" "));
    if before.len() != views.len() {
        return None;
    }
    let told: Vec<String> = before.into_iter().zip(&now).enumerate().filter_map(|(n, (old, new))| {
        let ((had, old), (has, new)) = (old?, read(new)?);
        let word = if had != has { return None } else if new < old * 0.88 - 0.1 { "BETTER" } else if new > old * 1.12 + 0.1 { "WORSE" } else { "same" };
        Some(if views.len() == 1 { word.to_string() } else { format!("view {} {word}", n + 1) })
    }).collect();
    (!told.is_empty()).then(|| format!("Since the last call: {}", told.join(", ")))
}

impl View {
    /// How far ours is from theirs, in percent of what was measured.
    fn off(&self) -> Option<f32> {
        let all: Vec<(f32, f32)> = self.found.things.iter().filter_map(|t| Some((t.off()?, t.points.len() as f32))).collect();
        let count: f32 = all.iter().map(|v| v.1).sum();
        (count > 0.0).then(|| all.iter().map(|v| v.0 * v.1).sum::<f32>() / count)
    }

    /// What of it was measured, in letters.
    fn parts(&self) -> String {
        self.found.things.iter().filter(|t| t.measured()).map(|t| match t.of { Of::All => 'a', Of::Face => 'f', Of::Rest => 'r' }).collect()
    }
}

/// What `work` makes, or `None` where that takes longer than `limit`. It is told to stop then, and may still say what it has.
fn within<T: Send + 'static>(limit: Duration, work: impl FnOnce(&AtomicBool) -> T + Send + 'static) -> (Option<T>, std::thread::JoinHandle<()>) {
    let stop = Arc::new(AtomicBool::new(false));
    let told = stop.clone();
    let (say, hear) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        let _ = say.send(work(&told));
    });
    let made = hear.recv_timeout(limit).or_else(|_| {
        stop.store(true, Ordering::Relaxed);
        hear.recv_timeout(GRACE)
    });
    (made.ok(), thread)
}

/// One view after the other, and one comparison at a time on the whole computer, behind all other work. What was measured
/// before is not measured again. `keys`: the bytes of theirs and ours of each view.
fn measured(mut views: Vec<View>, keys: &[[&[u8]; 2]], mut began: Instant) -> Result<Vec<View>, String> {
    // It cannot fail for a higher number, and nothing hangs on it.
    unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 19) };
    let answers = answers::Answers::open(homes())?;
    let mut alone = None;
    let mut before: Option<std::thread::JoinHandle<()>> = None;
    let mut detector: Option<Detector> = None;
    for (view, key) in views.iter_mut().zip(keys) {
        let size = (view.theirs.w as f32, view.theirs.h as f32);
        let mut finder = |began: Instant| {
            detector.get_or_insert_with(|| Detector::begin(caches().map(|c| c.join("agent-harness/compare-models")))).ready(PATIENCE.saturating_sub(began.elapsed()))
        };
        // What was measured without the face detector counts as long as there still is none.
        let mut kept = |began: Instant| answers.of(key, true, size).or_else(|| {
            let found = answers.of(key, false, size)?;
            finder(began).err().map(|why| Found { note: Some(Note::Unknown(why)), ..found })
        });
        let mut known = kept(began);
        if known.is_none() && alone.is_none() {
            let (turn, waited) = answers.turn()?;
            alone = Some(turn);
            if waited {
                began = Instant::now();
                known = kept(began);
            }
        }
        if let Some(found) = known {
            view.found = found;
            continue;
        }
        if let Some(thread) = before.take() {
            let _ = thread.join();
            began = Instant::now();
        }
        let finder = finder(began);
        let (theirs, ours) = (view.theirs.clone(), view.ours.clone());
        let (found, thread) = within(limit().saturating_sub(began.elapsed()), move |stop| matcher::measure(&theirs, &ours, finder.as_deref().map_err(String::clone), stop));
        before = Some(thread);
        let (found, whole) = found.unwrap_or((None, false));
        match &found {
            Some(found) if whole => answers.keep(key, !matches!(found.note, Some(Note::Unknown(_))), found),
            _ => eprintln!("agent compare: {}{} was not measured within {:.0} seconds, the computer is too busy: call it again later", if found.is_some() { "all but the face of " } else { "" }, view.name, limit().as_secs_f32()),
        }
        view.found = found.unwrap_or_else(|| Found { things: vec![Thing { size: size.0.max(size.1), area: [0.0, 0.0, 1.0, size.1 / size.0], late: true, ..Thing::default() }], note: None });
    }
    Ok(views)
}

fn variants(files: &[&PathBuf], bytes: &[Vec<u8>], mut pictures: Vec<Picture>, began: Instant) -> Result<Vec<String>, String> {
    let theirs = pictures.remove(0);
    let made = together(pictures.into_iter().zip(&files[1..]).collect(), |(ours, file)| view(theirs.clone(), ours, files[0], file));
    let keys: Vec<[&[u8]; 2]> = bytes[1..].iter().map(|ours| [&bytes[0][..], ours]).collect();
    let mut views = measured(made.into_iter().collect::<Result<_, _>>()?, &keys, began)?;
    // Ranked only where the same was measured of every one.
    let ranked = views.iter().all(|v| v.off().is_some() && v.parts() == views[0].parts());
    let unknown = unknown(&views);
    if ranked {
        views.sort_by(|a, b| a.off().partial_cmp(&b.off()).unwrap_or(std::cmp::Ordering::Equal));
    }
    let named: Vec<(Picture, String)> = views.into_iter().enumerate().map(|(n, v)| {
        let off = v.off().filter(|_| ranked).map_or(String::new(), |d| format!(": off {d:.1} %"));
        (v.ours, format!("{}. {}{off}", n + 1, v.name))
    }).collect();
    let folder = folder(&[&bytes[0], b"variants"])?;
    write(&folder, "variants.png", &sheets::variants(&theirs, &named))?;
    let how = if ranked { "nearest first by their points: a hint, your eye decides" } else { "in the order given, NOT ranked: not the same could be measured of every one" };
    Ok([format!("{}", folder.join("variants.png").display()), format!("theirs first, then ours {how}")].into_iter().chain(unknown).collect())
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
        let file = format!("{}.png", n + 1);
        let of = if only { String::new() } else { format!("view {}, ", n + 1) };
        lines.push(format!("{of}{}", words_of(&view.found).join(". ")));
        files.push(file.clone());
        jobs.push((file, view));
    }
    together(jobs, |(file, view)| {
        let what: Vec<String> = view.found.things.iter().map(measure_words).chain(notes(&view.found)).chain(unknown(std::slice::from_ref(view))).collect();
        let mut words = vec![what.join(". ")];
        words.push(if view.off().is_some() {
            "Green = in theirs, red = the same point in ours; on a straight edge only across it. Bare = not sure, NOT \"the same\".".into()
        } else {
            "Left: theirs. Right: ours. This says nothing about whether they are the same.".into()
        });
        words.extend(view.found.things.iter().flat_map(off_words));
        write(&folder, &file, &sheets::view(&view.theirs, &view.ours, &view.found.things, &words))
    }).into_iter().collect::<Result<(), String>>()?;
    let of = if views.iter().any(|v| v.parts().contains('f')) { "thing's longer side, on a face of the head's height" } else { "thing's longer side" };
    let mut head = format!("{}/{}: look at each. In % of the {of}; bare places = not sure, not the same; nothing here says that they match", folder.display(), files.join(", "));
    if let Some(since) = since(&folder, &views) {
        head = format!("{head}. {since}");
    }
    lines.extend(unknown(&views));
    lines.insert(0, head);
    if lines.len() > LINES {
        let rest = lines.split_off(LINES - 1);
        lines.push(rest.join(" | "));
    }
    Ok(lines)
}

/// The most lines the command says.
const LINES: usize = 8;

/// That it was not looked for a face, and why.
fn unknown(views: &[View]) -> Option<String> {
    views.iter().find_map(|v| if let Some(Note::Unknown(why)) = &v.found.note { Some(format!("WHETHER THERE IS A FACE WAS NOT LOOKED AT, a face in it is NOT measured: {why}")) } else { None })
}

/// All that is said of a view: what was measured and what was not, and how that is off.
fn words_of(found: &Found) -> Vec<String> {
    found.things.iter().flat_map(|thing| [vec![measure_words(thing)], off_words(thing)].concat()).chain(notes(found)).collect()
}

fn notes(found: &Found) -> Option<String> {
    match found.note {
        Some(Note::TheirsOnly) => Some("Theirs shows a face and ours none in that place: THE FACE IS NOT MEASURED".into()),
        Some(Note::Small) => Some("There is a face, but under 230 pixels high it is too small for the face detector: it was measured like any thing".into()),
        _ => found.things.iter().all(|t| t.of == Of::Face).then(|| "Outside the face nothing was looked at".into()),
    }
}

/// How much of it was measured.
fn measure_words(thing: &Thing) -> String {
    let names = |bits: u8| heads::AREAS.iter().enumerate().filter(|(n, _)| bits >> n & 1 == 1).map(|(n, area)| if thing.partly >> n & 1 == 1 { format!("{} (only in part)", area.0) } else { area.0.to_string() }).collect::<Vec<_>>().join(", ");
    let of = match thing.of { Of::All => "", Of::Face => "the face ", Of::Rest => "hair, clothes and outline " };
    if !thing.measured() {
        return format!("{of}NOT MEASURED, {}", if thing.late { "the time ran out" } else { "too little is sure" });
    }
    if thing.of == Of::Face {
        let not = names(thing.shown & !thing.borne);
        return format!("the face measured along these lines only: {}{}", names(thing.borne), if not.is_empty() { String::new() } else { format!("; NOT measured: {not}") });
    }
    let [sure, edge] = thing.sure.map(|share| share * 100.0);
    format!("{of}measured at {sure:.0} % of the places on it and at {edge:.0} % more only across an edge; the other {:.0} % are NOT measured", 100.0 - sure.round() - edge.round())
}

/// How ours is off, the largest first.
fn off_words(thing: &Thing) -> Vec<String> {
    const MOST: usize = 7;
    if !thing.measured() {
        return Vec::new();
    }
    let mut said = Vec::new();
    if let Some(whole) = &thing.whole {
        said.push(format!("OURS IS, all of {}, {} (its shape, or the camera)", match thing.of { Of::All => "it", Of::Face => "the face", Of::Rest => "that" }, whole.words(thing.size, 0.0)));
    }
    let places: Vec<String> = thing.places.iter().take(MOST).map(|p| format!("{} {}", p.at, p.what)).collect();
    let more = thing.places.len().saturating_sub(MOST);
    if places.is_empty() {
        said.push(if said.is_empty() { "Where it is measured, nothing is off by more than 0.6 %, which says nothing about the rest".to_string() } else { "Besides that nothing is off by more than 0.6 % where it is measured".to_string() });
    } else {
        let more = if more > 0 { format!("; {more} smaller") } else { String::new() };
        said.push(format!("{}: {}{more}", if said.is_empty() { "OURS IS" } else { "BESIDES THAT" }, places.join("; ")));
    }
    said
}
