//! How long and how much: the program runs the command itself, on main's version and on the work, in turns, and says
//! what differs. Refactor and speed work both measure here.

use regex::Regex;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;

use super::copies::prepare;
use super::repo::{event, find, find_mut, first_in_line, git, names, now, short, Fields, Repo};
use super::{checks, stop, Args, Error, Result};

/// A tenth and 0.05 s are between two runs of the same thing.
const NOISE: (f64, f64) = (1.1, 0.05);
/// Where nobody could tell the difference.
const SEEN: f64 = 0.05;
/// Fewer runs than this say nothing of the slowest one in twenty.
const TAIL: usize = 20;

pub fn slower(now: f64, then: f64) -> bool {
    now > then * NOISE.0 + NOISE.1
}

struct Run {
    seconds: f64,
    /// (name, value, unit) of each line `measure: NAME NUMBER UNIT`.
    numbers: Vec<(String, f64, String)>,
}

fn printed(output: &str) -> Vec<(String, f64, String)> {
    let line = Regex::new(r"(?m)^[ \t]*measure:[ \t]*(.+?)[ \t]*[:=]?[ \t]+(\d+(?:\.\d+)?(?:[eE]-?\d+)?)[ \t]*([^\s\d]*)[ \t\r]*$").expect("a fixed pattern");
    line.captures_iter(output).filter_map(|found| Some((found[1].trim_end_matches([':', '=']).to_string(), found[2].parse().ok()?, found[3].to_string()))).collect()
}

/// Whether a run said numbers of its own.
pub fn said_numbers(output: &str) -> bool {
    !printed(output).is_empty()
}

/// One run. A failing exit code is a failure, never a number.
fn once(repo: &Repo, command: &str, cwd: &Path) -> Result<std::result::Result<Run, String>> {
    let logs = repo.home.join("logs");
    fs::create_dir_all(&logs)?;
    // Several measure at once.
    let key = format!("measure-{}", repo.caller.pid);
    let (code, output, seconds) = checks::run(repo.caller, command, cwd, repo.config().timeout_minutes as f64, &logs.join(&key), &key, None)?;
    let _ = fs::remove_file(logs.join(&key));
    if code != 0 {
        return Ok(Err(format!("exit {code}\n{}", short(&output, 600))));
    }
    Ok(Ok(Run { seconds, numbers: printed(&output) }))
}

/// The faster of two runs, so a first build does not count.
pub fn fastest(repo: &Repo, command: &str, cwd: &Path) -> Result<f64> {
    let mut best = f64::MAX;
    for _ in 0..2 {
        match once(repo, command, cwd)? {
            Ok(run) => best = best.min(run.seconds),
            Err(why) => return stop(format!("The speed command fails: {command}\n{why}")),
        }
    }
    Ok(best)
}

/// What `what` says of a clean copy at this commit. The copy stays, with its build cache, so the next time only builds
/// what changed.
pub fn at<T>(repo: &Repo, copy: &str, commit: &str, what: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
    let path = repo.slots.join(copy);
    let _held = repo.lock(copy, "", None)?;
    prepare(repo, &path, commit, false)?;
    what(&path)
}

/// The files of the work that only measure, which main may not have yet: tests and benchmarks, and what the command names.
fn measuring(repo: &Repo, command: &str, base: &str, tip: &str) -> Result<Vec<String>> {
    let changed = names(repo.caller, &["diff", "--name-only", "--diff-filter=AM", base, tip], &repo.home)?;
    Ok(changed.into_iter().filter(|name| agent_base::ui::test(name) || command.contains(name.as_str())).collect())
}

fn median(sorted: &[f64]) -> f64 {
    let half = sorted.len() / 2;
    if sorted.len() % 2 == 1 { sorted[half] } else { (sorted[half - 1] + sorted[half]) / 2.0 }
}

fn sorted(mut values: Vec<f64>) -> Vec<f64> {
    values.sort_by(f64::total_cmp);
    values
}

/// Lower is better. The noise is how far the old code is from itself: its first and second runs of each round, and the
/// middle half of all of them.
fn row(name: &str, unit: &str, old: &[f64], again: &[f64], new: &[f64]) -> Value {
    let all = sorted(old.iter().chain(again).copied().collect());
    let (before, after) = (median(&all), median(&sorted(new.to_vec())));
    let apart = (median(&sorted(old.to_vec())) - median(&sorted(again.to_vec()))).abs();
    let noise = apart.max(all[all.len() * 3 / 4] - all[all.len() / 4]);
    let matters = noise.max(before * SEEN);
    let verdict = if after < before - matters { "better" } else if after > before + matters { "worse" } else { "same" };
    json!({"name": name, "unit": unit, "before": before, "after": after, "noise": noise, "verdict": verdict})
}

fn figure(value: f64) -> String {
    let text = if value >= 100.0 { format!("{value:.0}") } else if value >= 1.0 { format!("{value:.2}") } else { format!("{value:.4}") };
    if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.').into() } else { text }
}

fn table(rows: &[Value], runs: usize) -> String {
    let mut lines = vec!["name | before | after | noise |".to_string()];
    lines.extend(rows.iter().map(|row| {
        let said = |key: &str| format!("{} {}", figure(row.num(key)), row.str("unit")).trim_end().to_string();
        format!("{} | {} | {} | ±{} | {}", row.str("name"), said("before"), said("after"), said("noise"), row.str("verdict"))
    }));
    if runs < TAIL {
        lines.push(format!("{runs} runs of the work: too few to tell a slow tail (p95, p99)."));
    }
    lines.join("\n")
}

fn load() -> String {
    let load = fs::read_to_string("/proc/loadavg").unwrap_or_default();
    load.split(' ').next().unwrap_or("?").into()
}

/// Old, new, old in each round, so that what else the computer does meets both alike. Nothing when the command prints
/// no numbers of its own. `Err`: what failed, for the worker.
fn compare(repo: &Repo, command: &str, base: &str, tip: &str) -> Result<std::result::Result<Option<Value>, String>> {
    let given = measuring(repo, command, base, tip)?;
    let started = load();
    at(repo, "measure-new", tip, |new| {
        // Not counted: it builds, and says how long one run takes.
        let warm = match once(repo, command, new)? {
            Ok(run) if run.numbers.is_empty() => return Ok(Ok(None)),
            Ok(run) => run,
            Err(why) => return Ok(Err(format!("The measuring run fails on your work: {why}"))),
        };
        at(repo, "base", base, |old| {
            if !given.is_empty() {
                let mut args = vec!["checkout", "-q", tip, "--"];
                args.extend(given.iter().map(String::as_str));
                git(repo.caller, &args, old)?;
            }
            let fails = |why: String| {
                let with = if given.is_empty() { "nothing".to_string() } else { given.join(", ") };
                format!(
                    "The measuring run fails on {}: {why}\nIt got these files of yours: {with}. Put the measuring code in files of its own under tests/ or benches/, or name them in the command.",
                    repo.main
                )
            };
            if let Err(why) = once(repo, command, old)? {
                return Ok(Err(fails(why)));
            }
            let rounds = if warm.seconds < 10.0 { 7 } else if warm.seconds < 60.0 { 5 } else { 3 };
            let mut sides: [Vec<Run>; 3] = Default::default();
            for _ in 0..rounds {
                for (side, folder) in [old, new, old].into_iter().enumerate() {
                    match once(repo, command, folder)? {
                        Ok(run) => sides[side].push(run),
                        Err(why) if side == 1 => return Ok(Err(format!("The measuring run fails on your work: {why}"))),
                        Err(why) => return Ok(Err(fails(why))),
                    }
                }
            }
            let mut rows = Vec::new();
            for (name, _, unit) in &warm.numbers {
                let values: Vec<Vec<f64>> = sides.iter().map(|side| side.iter().filter_map(|run| run.numbers.iter().find(|each| each.0 == *name).map(|each| each.1)).collect()).collect();
                if values.iter().any(|each| each.len() < rounds) {
                    return Ok(Err(format!("Not every run prints `measure: {name}`, on {} and on your work.", repo.main)));
                }
                rows.push(row(name, unit, &values[0], &values[2], &values[1]));
            }
            let cores = std::thread::available_parallelism().map_or(0, |found| found.get());
            let table = format!("{}\nLoad {started} to {} on {cores} cores. {} {} against work {}.", table(&rows, rounds), load(), repo.main, &base[..base.len().min(9)], &tip[..tip.len().min(9)]);
            Ok(Ok(Some(json!({"command": command, "base": base, "work": tip, "rows": rows, "runs": rounds, "given": given, "at": now(), "table": table}))))
        })
    })
}

/// Whether the program measures this work before the judge sees it.
pub fn due(task: &Value) -> bool {
    crate::workflows::kind(task) == "speed" && task.is("proof")
}

/// The task that waits longest for its numbers.
pub fn next(repo: &Repo) -> Result<Option<Value>> {
    let book = repo.read()?;
    if book.is("paused") {
        return Ok(None);
    }
    let waiting = book.list("tasks").iter().filter(|task| task.str("state") == "queued" && task.is("measure_due"));
    Ok(waiting.min_by(|one, other| one.num("queued").total_cmp(&other.num("queued"))).cloned())
}

/// Started apart from all agents, so that none waits: the result goes to the judge, or back to a worker.
pub fn start(repo: &Repo) -> Result<()> {
    if next(repo)?.is_none() || !repo.is_free("measure") {
        return Ok(());
    }
    let logs = repo.home.join("logs");
    fs::create_dir_all(&logs)?;
    let folder = repo.checkout().unwrap_or_else(|| repo.here.clone());
    crate::builder::apart(repo, false, None, &["measure".into()], &folder, fs::File::create(logs.join("measure.log"))?)?;
    Ok(())
}

/// `measure`: all that waits for numbers, one after the other.
pub fn measure(repo: &Repo, _args: &Args) -> Result<()> {
    while next(repo)?.is_some() {
        let _held = repo.lock("measure", "", None)?;
        while let Some(task) = next(repo)? {
            one(repo, &task)?;
        }
    }
    Ok(())
}

fn one(repo: &Repo, task: &Value) -> Result<()> {
    let id = task.id();
    let command = task.str("proof");
    let branch = format!("agent-work/{id}");
    let tip = git(repo.caller, &["rev-parse", "--verify", &format!("refs/heads/{branch}")], &repo.home);
    let measured = tip.and_then(|tip| {
        let base = git(repo.caller, &["merge-base", &repo.main, &tip], &repo.home)?;
        compare(repo, command, &base, &tip)
    });
    // Whatever went wrong, it may not stay queued for ever.
    let measured = match measured {
        // Told to end: the next run measures it.
        Err(ended @ (Error::Stopped(_) | Error::Exit(_))) => return Err(ended),
        Err(Error::Stop(why)) => Err(why),
        Err(Error::Fault(why)) => Err(format!("The program could not measure it: {why}")),
        Err(Error::Later(later)) => Err(format!("The program could not measure it: {}", later.fault)),
        Ok(measured) => measured,
    };
    if let Ok(Some(measured)) = &measured {
        // Kept beyond the copies, one line each time, and cleaned up with the other logs.
        let file = repo.home.join("logs").join(format!("{id}-measure.log"));
        let mut lines = fs::read_to_string(&file).unwrap_or_default();
        lines.push_str(&format!("{measured}\n"));
        // The log is for looking back: without it the work goes on.
        let _ = fs::write(file, lines);
    }
    repo.change(|book| {
        let own = find(book, id)?;
        // Changed by the lead or the user meanwhile.
        if own.str("state") != "queued" || !own.is("measure_due") || own.str("finished") != task.str("finished") {
            return Ok(());
        }
        let own = find_mut(book, id)?;
        own["measure_due"] = false.into();
        match measured {
            Ok(measured) => {
                own["measure"] = measured.unwrap_or(Value::Null);
                own["state"] = "judging".into();
                event(book, "handed", json!({"task": id}));
            }
            Err(why) => {
                own["state"] = "open".into();
                own["finished"] = "".into();
                own["see"] = "".into();
                own["sent_back"] = why.into();
                if let Some(last) = own.list_mut("tries").last_mut() {
                    last["sent_back"] = true.into();
                }
                event(book, "sent back", json!({"task": id}));
                first_in_line(book, id);
            }
        }
        Ok(())
    })
}
