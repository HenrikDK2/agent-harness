//! What a task's next worker runs on: each real failure is a step up, to effort high, then xhigh, then stronger models.
//! A judge's no that says the work came nearer is none, unless its worst fault came back. And when a task gets no further
//! try: at the judge's third no since something passed, or where workers gave up and nothing stronger is left.

use serde_json::{json, Value};
use std::fs;

use super::repo::{dearest, model, never, notes, Fields};
use super::workflows::kind;
use super::{usage, Caller};
use agent_base::models::{above, latest};
use agent_base::provider::Provider;

/// From this step on the model has to be a stronger one.
pub(crate) const STRONGER: usize = 3;
/// However the models are chosen, this many failures are the end.
const MOST: usize = 8;
/// After this many noes of the judge, nearer or not, with nothing passed since, a task gets no further try as it is.
const NOES: usize = 3;

/// The effort that is asked for at this step.
fn told(level: usize) -> &'static str {
    match level {
        0 => "",
        1 => "high",
        _ => "xhigh",
    }
}

/// 0: no level of effort.
fn rank(effort: &str) -> usize {
    match effort {
        "minimal" | "low" => 1,
        "medium" => 2,
        "high" => 3,
        "xhigh" => 4,
        "max" | "ultra" => 5,
        _ => 0,
    }
}

/// The judge's no, a worker that gave up, a repair that came back. Not what the user or the manager wished later, and not work sent back
/// for a conflict or main's check, and not a no to the proof alone.
fn real(each: &Value) -> bool {
    !each.str("failed").is_empty() && !each.is("sent_back") && !each.is("proof_only") && !["the user said", "the manager said"].iter().any(|by| each.str("failed").starts_with(by))
}

#[derive(Default)]
pub(crate) struct Step {
    /// 0: as the manager chooses. 1: high. 2: xhigh. From `STRONGER` on: a stronger model, at xhigh.
    pub level: usize,
    /// Real failures of this task.
    pub failed: usize,
    /// The model of the last one, "" when nobody knows.
    pub model: String,
    /// A stronger one was asked for, and the same failed again: there is none, so no more of it.
    pub end: bool,
    /// The last one came nearer to what is wanted, so it asks for nothing more.
    pub nearer: bool,
}

fn judged(each: &Value) -> bool {
    each.str("failed").starts_with("the judge said")
}

/// A part on main or the first passage of a stage is progress. Passing the same stage again earns no new tries.
pub(crate) fn progress(task: &Value) -> f64 {
    let stages = &crate::workflows::flow(task).stages;
    let mut furthest = 0;
    let mut since = 0.0;
    for each in task.list("tries") {
        let stage = each.str("ended").strip_prefix("All before ").map_or(0, |ended| {
            if ended == "its material and light is right: the form passed." {
                stages.iter().position(|(name, _)| name == "tool").map_or(1, |at| 2 * at + 1)
            } else {
                let name = ended.split_once(" is right.").map_or("", |(name, _)| name);
                stages.iter().position(|(known, _)| known == name).map_or(1, |at| 2 * at)
            }
        });
        let stage = each.get("passed_stage").and_then(Value::as_u64).map_or(stage, |stage| stage as usize);
        if stage > furthest || each.is("landed") {
            since = each.num("at");
        }
        furthest = furthest.max(stage);
    }
    since
}

pub(crate) fn refused_out(task: &Value, since: f64) -> bool {
    task.list("tries").iter().rev().filter(|each| judged(each) && each.num("at") > since).take(NOES).count() >= NOES
}

/// `climbed` holds what a tool task takes over from the tool made before it.
pub(crate) fn step(task: &Value) -> Step {
    step_since(task, 0.0)
}

pub(crate) fn step_since(task: &Value, since: f64) -> Step {
    let mut step = Step::default();
    let climbed = if since == 0.0 { task.list("climbed") } else { &[] };
    let (mut climbs, mut asked) = (0, false);
    for (at, each) in climbed.iter().chain(task.list("tries").iter().filter(|each| real(each) && (since == 0.0 || each.num("at") > since))).enumerate() {
        let model = each.str("model");
        step.failed += usize::from(at >= climbed.len());
        step.nearer = each.is("closer") && !each.is("again");
        if step.nearer {
            (step.end, asked) = (false, false);
            if !model.is_empty() {
                step.model = model.into();
            }
            continue;
        }
        climbs += 1;
        // Where the model is not known, stop at the fourth failure.
        let blind = model.is_empty() && climbs >= 4;
        // The judge's noes end it by their own count.
        step.end = !judged(each) && (climbs >= MOST || blind || asked && !model.is_empty() && model == step.model);
        // Unknown: what the manager was told.
        let effort = match each.str("effort") {
            "" => told(step.level),
            known => known,
        };
        step.level += 1;
        // It ran that high already, so the next step at once.
        while step.level < STRONGER && rank(effort) >= rank(told(step.level)) {
            step.level += 1;
        }
        if !model.is_empty() {
            step.model = model.into();
        }
        if above(&step.model, false).is_some() {
            step.level = step.level.min(STRONGER - 1); // The middle one is stronger already.
        }
        asked = step.level >= STRONGER;
    }
    // What failed on a model that is never used goes on with the strongest that is.
    if never(&step.model) {
        step.model = Provider::of_model(&step.model).map_or("", |app| app.sizes().2).into();
    }
    step
}

/// Whether this is the strongest model its maker has, so that only another way is left.
pub(crate) fn top(model: &str) -> bool {
    Provider::of_model(model).is_some_and(|app| model.contains(app.sizes().2))
}

/// Whether the next try needs a different model. Effort alone can wait for a new worker.
pub(crate) fn stronger_due(task: &Value, step: &Step) -> bool {
    !step.nearer && (above(&step.model, kind(task) == "small").is_some() || step.level >= STRONGER && !top(&step.model))
}

/// Failures that climb no step still run out of tries.
pub(crate) fn circles(task: &Value, since: f64) -> bool {
    let mut failed = task.list("tries").iter().rev().filter(|each| each.num("at") > since && each.is("failed"));
    failed.next().is_some_and(|each| !real(each)) && failed.filter(|each| !real(each)).nth(2).is_some()
}

/// The provider of the agent that runs this. Claude Code hands its own variables on to what it starts, so the others' go first.
pub(crate) fn mine(caller: &Caller) -> Provider {
    let own = [Provider::Codex, Provider::Google].into_iter().find(|app| !caller.var(app.session_var()).is_empty());
    own.or_else(|| Provider::of_model(caller.var("AGENT_MODEL"))).unwrap_or(Provider::Claude)
}

/// A job whose next try goes to a strongest model at once: a group, or one that failed a check so slow that each try counts.
pub(crate) fn big(book: &Value, task: &Value) -> bool {
    task.is("group")
        || kind(task) != "small"
            && book.list("events").iter().any(|each| each.str("kind") == "check" && each["task"] == task["id"] && each.is("code") && each.num("seconds") > super::checks::SLOW)
}

/// The line that names the model and effort of a task's next worker, where `line` says no "same model". `right` is the
/// provider that is next, "" for the caller's own. A task that has earned a strongest model is marked for the guard.
pub(crate) fn group_start(caller: &Caller, task: &mut Value, app: Provider, strongest: bool) -> String {
    task["dearest"] = true.into();
    let (middle, _, high) = app.sizes();
    let family = if strongest { high } else { middle };
    let whole = latest(&caller.home(), &usage::codex_home(caller), family, "")
        .filter(|model| !never(model));
    let effort = if strongest { "high" } else { "medium" };
    format!("\n       model {}, effort {effort} ({})", whole.as_deref().unwrap_or(family), app.name())
}

pub(crate) fn start_with(caller: &Caller, task: &mut Value, right: &str, titled: bool) -> String {
    let step = if task.is("finished") { Step::default() } else { step(task) };
    let earned = step.level >= STRONGER || step.level > 0 && dearest(&step.model);
    if earned || task.get("dearest").is_some() {
        task["dearest"] = earned.into();
    }
    let mine = mine(caller).name();
    let provider = match right {
        "" if usage::off(caller, mine) => usage::instead(caller, &[]).split(" or ").next().unwrap_or(mine).to_string(),
        "" => mine.to_string(),
        right => right.to_string(),
    };
    let app = Provider::named(&provider).unwrap_or(Provider::Claude);
    let (middle, small, strongest) = app.sizes();
    let (family, effort) = match step.level {
        0 if kind(task) == "small" => (small, "low"),
        0 => (middle, "medium"),
        level if level >= STRONGER && !step.nearer => (strongest, "xhigh"),
        _ => return String::new(),
    };
    if family.is_empty() {
        return String::new();
    }
    // Claude's own start tool takes the family's name, the others a model's whole one.
    let whole = (titled || app != Provider::Claude).then(|| latest(&caller.home(), &usage::codex_home(caller), family, "")).flatten();
    // Terra lies between the two, and only who knows the task can tell. What is new is never for it: that is Sol's.
    let between = match app {
        Provider::Codex if step.level == 0 => match &*kind(task) {
            "feature" => None,
            "small" => Some("harder"),
            _ => Some("easier"),
        },
        Provider::Claude | Provider::Codex | Provider::Google => None,
    };
    let step_up = |when| Some(format!(" ({when} than that: {}, medium)", latest(&caller.home(), &usage::codex_home(caller), app.above(app.sizes().1, true)?, "")?));
    let or = between.and_then(step_up);
    format!("\n       model {}, effort {effort}{}", whole.as_deref().unwrap_or(family), or.unwrap_or_default())
}

/// What the manager is to start, where a failure asks for more than their choice. `right`: as for `start_with`. Is that
/// another provider than the one that failed, the next worker is as strong as one there would be.
pub(crate) fn line(caller: &Caller, task: &Value, right: &str) -> Option<String> {
    let step = step(task);
    if step.level == 0 {
        return None;
    }
    let why = match step.failed {
        0 => "had a tool made that fell short".to_string(),
        1 => "failed 1 time".to_string(),
        times => format!("failed {times} times"),
    };
    let known = !step.model.is_empty();
    let failed_on = usage::provider(&step.model);
    let moves = Provider::named(right).filter(|app| !failed_on.is_empty() && app.name() != failed_on);
    // From there on `start_with` names the model.
    if let Some(app) = moves.filter(|_| step.nearer || step.level < STRONGER) {
        let (family, effort) = match above(&step.model, kind(task) == "small") {
            _ if dearest(&step.model) => (app.sizes().2, told(step.level)),
            Some(_) if !step.nearer => (app.sizes().0, "medium"),
            _ => (app.sizes().0, told(step.level)),
        };
        let whole = latest(&caller.home(), &usage::codex_home(caller), family, "");
        let nearer = if step.nearer { ", but came nearer" } else { "" };
        return Some(format!("Task {} {why} on {}{nearer}: {right} is next, so start a NEW worker there, model {}, effort {effort}.", task.text("id"), step.model, whole.as_deref().unwrap_or(family)));
    }
    let gone = known && usage::off(caller, usage::provider(&step.model));
    let same = if gone { format!("a model of the same size on {}", usage::instead(caller, &[])) } else { "same model".into() };
    let what = if step.nearer {
        let on = if known && !gone { format!(" ({})", step.model) } else { String::new() };
        let or = if step.level > 1 { " or its highest" } else { "" };
        format!("came nearer, the judge says, so no step up: {same}{on}, effort {}{or}", told(step.level))
    } else if step.level < STRONGER {
        let on = if known { format!(" on {}", step.model) } else { String::new() };
        if let Some(next) = above(&step.model, kind(task) == "small").filter(|_| !gone) {
            let whole = latest(&caller.home(), &usage::codex_home(caller), next, "");
            return Some(format!("Task {} {why}{on}: start a NEW worker, model {}, effort medium.", task.text("id"), whole.as_deref().unwrap_or(next)));
        }
        format!("{why}{on}: start a NEW worker, {same}, effort {}{}", told(step.level), if step.level > 1 { " or its highest" } else { "" })
    } else if top(&step.model) && !gone {
        format!("{why}, and none is stronger than {}: start a NEW worker, effort xhigh or its highest, that goes another way, or split the task", step.model)
    } else {
        let than = if known { step.model.as_str() } else { "the one before" };
        format!("{why}: start a NEW worker on a stronger model than {than}, effort xhigh or its highest")
    };
    Some(format!("Task {} {what}.", task.text("id")))
}

/// The tries that the next tool for a task starts above: those of the last one, and the one that seemed to do.
pub(crate) fn taken_over(before: &Value) -> Vec<Value> {
    let mut over: Vec<Value> = before.list("climbed").to_vec();
    let tries = before.list("tries");
    let seemed = tries.last().filter(|each| !real(each));
    over.extend(tries.iter().filter(|each| real(each)).chain(seemed).map(|each| json!({"model": each.str("model"), "effort": each.str("effort")})));
    over
}

/// The model and effort this agent runs on, "" where nobody can know.
pub(crate) fn ran_on(caller: &Caller) -> (String, String) {
    // Google's app names no model in its file: its hook is told it.
    let google = !caller.var(Provider::Google.session_var()).is_empty();
    let Some(file) = notes(caller).into_iter().next().filter(|_| !google) else {
        // Antigravity hands its hook one word for both, NAME-LEVEL, and the guard passes it on.
        let named = caller.var("AGENT_MODEL");
        return match named.rsplit_once('-') {
            Some((name, level)) if rank(level) > 0 => (name.into(), level.into()),
            _ => (named.into(), String::new()),
        };
    };
    let codex = caller.var(Provider::Codex.session_var());
    let effort = if !codex.is_empty() && file.file_name().is_some_and(|name| name.to_string_lossy().contains(codex)) {
        turn_effort(&fs::read(&file).unwrap_or_default())
    } else {
        Provider::Claude.effort_var().map_or("", |name| caller.var(name)).into()
    };
    (model(caller), effort)
}

/// Whether `ran_on` can only be about this agent: the file of a whole session may stand beside those of its subagents.
pub(crate) fn certain(caller: &Caller) -> bool {
    notes(caller).len() < 2
}

/// Codex writes the effort of every turn into the session's file.
fn turn_effort(said: &[u8]) -> String {
    let Some(at) = memchr::memmem::rfind(said, br#""type":"turn_context""#) else { return String::new() };
    let line = &said[at..];
    let line = &line[..memchr::memchr(b'\n', line).unwrap_or(line.len())];
    let mark = br#""effort":""#;
    let Some(found) = memchr::memmem::find(line, mark) else { return String::new() };
    let rest = &line[found + mark.len()..];
    String::from_utf8_lossy(&rest[..memchr::memchr(b'"', rest).unwrap_or(0)]).into_owned()
}
