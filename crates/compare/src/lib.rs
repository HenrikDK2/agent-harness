//! `agent compare`: our picture laid against the one it has to match, in sheets small enough to be looked at whole.
//!
//! A matcher says which point of ours is which of theirs; out of that the areas that are off are found, ranked and shown
//! large, whatever the thing is. The pictures are only asked whether they bear out what the points say, by where their
//! edges run, so any background and any light will do. It never says pass: the eye decides.

mod areas;
pub mod changes;
mod draw;
pub mod matcher;
pub mod pairs;
pub mod picture;
pub mod proof;
mod sheets;

use pairs::{Analysis, Place};
use picture::Picture;
use std::path::{Path, PathBuf};

pub const USAGE: &str = "agent compare THEIRS OURS                    where our picture is off from the one it has to match
agent compare THEIRS OURS [THEIRS OURS]...   the same for several views
agent compare THEIRS --variants OURS...      one sheet: theirs, then each of ours, large, nearest first
  PNG, JPEG or WebP, of any thing; ours in the shape (aspect ratio) of theirs. Open the sheet it names: each area that
  is off has its number there and in the text. Beside it lie N-points.png, N-beside.png and N-overlay.png of view N.";

/// One of ours with its theirs.
struct View {
    theirs: Picture,
    /// Ours as shown: a transparent background filled.
    ours: Picture,
    /// The file name of ours.
    name: String,
    analysis: Option<Analysis>,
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
    let pairs = matcher::pairs(&theirs, &ours, our_name)?;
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
    let analysis = pairs.map(|pairs| proof::checked(&pairs, &theirs, &ours));
    Ok(View { theirs, ours, name: file, analysis })
}

/// Where the sheets of these pictures go: one folder for each theirs and place of work, overwritten at each call.
fn folder(of: &[&[u8]]) -> Result<PathBuf, String> {
    let mut key = sha1_smol::Sha1::new();
    key.update(std::env::current_dir().unwrap_or_default().as_os_str().as_encoded_bytes());
    for bytes in of {
        key.update(&sha1_smol::Sha1::from(bytes).digest().bytes());
    }
    let key = &key.digest().to_string()[..12];
    let set = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    // In the caches, or in the temporary folder where those are shut.
    let caches = set("XDG_CACHE_HOME").or_else(|| set("HOME").map(|home| home.join(".cache")));
    for top in caches.map(|c| c.join("agent-harness/compare")).into_iter().chain([std::env::temp_dir().join("agent-compare")]) {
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
        let word = if new < old * 0.88 - 0.4 { "BETTER" } else if new > old * 1.12 + 0.4 { "WORSE" } else { "same" };
        Some(if only { word.to_string() } else { format!("view {} {word}", n + 1) })
    }).collect();
    (!told.is_empty()).then(|| format!("Since the last call: {}", told.join(", ")))
}

/// How far a variant's points are from theirs, in percent of the height: the mean over those that may be shown.
fn difference(analysis: &Analysis) -> Option<f32> {
    let off: Vec<f32> = analysis.points.iter().filter(|p| p.shown).map(|p| {
        let due = analysis.camera.map_or(p.theirs, |c| c.carry(p.theirs));
        (due[0] + p.off[0] - p.theirs[0]).hypot(due[1] + p.off[1] - p.theirs[1])
    }).collect();
    (off.len() >= 8).then(|| off.iter().sum::<f32>() / off.len() as f32 / analysis.h * 100.0)
}

fn variants(files: &[&PathBuf], bytes: &[Vec<u8>], mut pictures: Vec<Picture>) -> Result<Vec<String>, String> {
    let theirs = pictures.remove(0);
    let made = together(pictures.into_iter().zip(&files[1..]).collect(), |(ours, file)| view(theirs.clone(), ours, files[0], file));
    let mut views = made.into_iter().collect::<Result<Vec<View>, String>>()?;
    // Ranked only where every one can be measured.
    let ranked = views.iter().all(|v| v.analysis.as_ref().and_then(difference).is_some());
    if ranked {
        views.sort_by(|a, b| a.analysis.as_ref().and_then(difference).partial_cmp(&b.analysis.as_ref().and_then(difference)).unwrap_or(std::cmp::Ordering::Equal));
    }
    let named: Vec<(Picture, String)> = views.into_iter().enumerate().map(|(n, v)| {
        let off = v.analysis.as_ref().and_then(difference).filter(|_| ranked).map_or(String::new(), |d| format!(": off {d:.1} %"));
        (v.ours, format!("{}. {}{off}", n + 1, v.name))
    }).collect();
    let folder = folder(&[&bytes[0], b"variants"])?;
    write(&folder, "variants.png", &sheets::variants(&theirs, &named))?;
    let how = if ranked { "nearest first by their points: a hint, your eye decides" } else { "in the order given, NOT ranked: not every one could be measured" };
    Ok(vec![format!("{}", folder.join("variants.png").display()), format!("theirs first, then ours {how}")])
}

fn compare(words: &[PathBuf]) -> Result<Vec<String>, String> {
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
        return variants(&files, &bytes, pictures);
    }
    let theirs: Vec<&[u8]> = bytes.iter().step_by(2).map(Vec::as_slice).collect();
    let mut pictures = pictures.into_iter();
    let mut given = Vec::new();
    for n in 0..files.len() / 2 {
        let (Some(a), Some(b)) = (pictures.next(), pictures.next()) else { break };
        given.push((a, b, files[2 * n], files[2 * n + 1]));
    }
    let views: Vec<View> = together(given, |(a, b, their_name, our_name)| view(a, b, their_name, our_name)).into_iter().collect::<Result<_, _>>()?;
    let folder = folder(&theirs)?;

    // The worst places over all views, numbered.
    let shown: Vec<sheets::Shown> = views.iter().enumerate().filter_map(|(n, v)| Some(sheets::Shown { number: n + 1, theirs: &v.theirs, ours: &v.ours, analysis: v.analysis.as_ref()? })).collect();
    let mut worst: Vec<(usize, &Place)> = shown.iter().enumerate().flat_map(|(s, v)| v.analysis.places.iter().map(move |p| (s, p))).collect();
    worst.sort_by(|a, b| b.1.weight.total_cmp(&a.1.weight));
    let all = worst.len();
    let camera_known = shown.iter().any(|v| v.analysis.camera.is_some());
    worst.truncate(sheets::PLACES - camera_known as usize);
    let listed: Vec<(usize, usize, &Place)> = worst.iter().enumerate().map(|(n, &(s, p))| (n + 1, s, p)).collect();

    let mut jobs: Vec<(String, Box<dyn FnOnce() -> Picture + Send + '_>)> = Vec::new();
    if !listed.is_empty() {
        let (shown, listed) = (&shown, &listed);
        jobs.push(("look.png".into(), Box::new(move || sheets::look(shown, listed))));
    }
    for (n, view) in views.iter().enumerate() {
        let number = n + 1;
        jobs.push((format!("{number}-beside.png"), Box::new(move || sheets::beside(&view.theirs, &view.ours))));
        jobs.push((format!("{number}-overlay.png"), Box::new(move || sheets::overlay(&view.theirs, &view.ours))));
        if let Some(s) = shown.iter().position(|v| v.number == number) {
            let on: Vec<(usize, &Place)> = listed.iter().filter(|l| l.1 == s).map(|l| (l.0, l.2)).collect();
            let shown = &shown[s];
            jobs.push((format!("{number}-points.png"), Box::new(move || sheets::points(shown, &on))));
        }
    }
    together(jobs, |(file, draw)| write(&folder, &file, &draw())).into_iter().collect::<Result<(), String>>()?;

    let scores: Vec<Option<f32>> = views.iter().map(|v| v.analysis.as_ref().map(Analysis::score)).collect();
    let only = views.len() == 1;
    let of = |n: usize| if only { String::new() } else { format!("view {} ", n + 1) };
    let known = || views.iter().enumerate().filter_map(|(n, v)| Some((n, v.analysis.as_ref()?)));
    let mut head = if shown.is_empty() {
        format!("NOT MEASURED: no matcher is built in yet. Compare by eye: {}/N-beside.png, N-overlay.png", folder.display())
    } else if listed.is_empty() {
        format!("nothing found where it could be measured; that is NOT a pass: {}/N-beside.png, N-overlay.png", folder.display())
    } else {
        format!("{}: ours is (moves in % of the height, sizes in % of the area)", folder.join("look.png").display())
    };
    if let Some(since) = since(&folder, &scores, only) {
        head = format!("{head}. {since}");
    }
    let mut lines = vec![head];
    let cameras: Vec<String> = known().filter_map(|(n, a)| Some(format!("{}{}", of(n), camera_words(a.camera.as_ref()?, a.h)))).collect();
    if !cameras.is_empty() {
        lines.push(format!("CAMERA FIRST: {}; the rest is what is left after that", cameras.join("; ")));
    }
    lines.extend(listed.iter().map(|&(number, s, place)| sheets::said(number, shown[s].number, views.len(), place)));
    let mut look = Vec::new();
    if all > listed.len() {
        look.push(format!("{} smaller areas are in N-points.png only", all - listed.len()));
    }
    let blind: Vec<String> = views.iter().enumerate().filter(|_| !shown.is_empty()).filter_map(|(n, v)| {
        let areas = v.analysis.as_ref().map_or(vec!["all"], Analysis::blind_areas);
        (!areas.is_empty()).then(|| format!("{}{}", of(n), areas.join(", ")))
    }).collect();
    if !blind.is_empty() {
        look.push(format!("not measured: {}", blind.join("; ")));
    }
    // What the matcher says and the pictures do not bear out: never as an area.
    let mut unsure: Vec<String> = known().filter_map(|(n, a)| a.unsure_camera.is_some().then(|| format!("{}the whole picture", of(n)))).collect();
    let mut places: Vec<(usize, &Place)> = known().flat_map(|(n, a)| a.unsure.iter().map(move |p| (n, p))).collect();
    places.sort_by(|a, b| b.1.weight.total_cmp(&a.1.weight));
    unsure.extend(places.iter().map(|(n, p)| format!("{}{}", of(*n), p.at)));
    if unsure.len() > 4 {
        let more = unsure.len() - 3;
        unsure.truncate(3);
        unsure.push(format!("{more} more"));
    }
    if !unsure.is_empty() {
        look.push(format!("unsure: {}", unsure.join("; ")));
    }
    if !look.is_empty() {
        lines.push(format!("look yourself: {}", look.join(". ")));
    }
    Ok(lines)
}

fn camera_words(camera: &pairs::Camera, tall: f32) -> String {
    let mut said = Vec::new();
    for (value, more, less) in [(camera.shift[0], "right", "left"), (camera.shift[1], "low", "high")] {
        let percent = value / tall * 100.0;
        if percent.abs() >= 0.6 {
            said.push(format!("sits {:.1} % {}", percent.abs(), if percent > 0.0 { more } else { less }));
        }
    }
    let size = (camera.size - 1.0) * 100.0;
    if size.abs() > 1.2 {
        said.push(format!("is {:.0} % too {}", size.abs(), if size > 0.0 { "large" } else { "small" }));
    }
    if camera.tilt.abs() > 0.8 {
        said.push(format!("is turned {:.1} degrees {}", camera.tilt.abs(), if camera.tilt > 0.0 { "clockwise" } else { "anticlockwise" }));
    }
    format!("ours {}", said.join(" and "))
}
