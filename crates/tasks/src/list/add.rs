//! Adding and choosing: the user's words become tasks, and each task gets its kind, brief and order.

use serde_json::{json, Value};

use super::checks::keep_pictures;
use super::real::{given, not_to_match, wants_real, WANT_PHOTO};
use super::repo::{event, find, find_mut, first_in_line, new_task, now, repairing, research_first, short, waits_among, with_before, words_from, Fields, Repo};
use super::setup::{init, protect};
use super::outline::Outlines;
use super::workflows::{fault_brief, flow, good_lines, kind, kinds, lacking, menu, needs_good, path, thin, GOOD_EXAMPLE};
use super::{stop, Args, Caller, Result};
use super::steps::either;
use super::read::{finished, joined, tasks, same, holds};
use super::titles;

const MOST_BRIEF: usize = 5000;

pub fn add(repo: &Repo, args: &Args) -> Result<()> {
    let caller = repo.caller;
    let wishes = args.words.iter().map(|words| words_from(caller, words)).collect::<Result<Vec<_>>>()?;
    let proof = args.proof.as_deref().unwrap_or("");
    if wishes.len() > 1 && wishes.iter().any(|words| !words.contains(' ')) {
        return stop("Put quotes around each wish: agent task add \"FIRST WISH\" \"SECOND WISH\"");
    }
    if wishes.len() > 1 && (!proof.is_empty() || args.top || args.title.is_some()) {
        return stop("--proof, --top and --name belong to one wish. Add that one by itself.");
    }
    let work = args.kind.as_deref().unwrap_or("");
    known_kind(work, "Say what kind of work it is, with --as KIND:")?;
    let written = args.brief.as_deref().filter(|words| !words.is_empty());
    if wishes.len() > 1 && written.is_some() {
        return stop("Each task needs a brief of its own. Add them without --brief, and then: agent task brief ID");
    }
    let (detail, numbered) = match written {
        Some(words) => in_depth(repo, work, words, true)?,
        None => (String::new(), false),
    };
    if !repo.known.get() {
        init(repo, args)?;
    }
    protect(repo)?;
    if work == "refactor" {
        return crate::refactor::begin(repo, args);
    }
    short_brief(repo, &repo.read()?, work, &detail, "Nothing added.")?;
    staged_brief(repo, work, &detail, "Nothing added.")?;
    let mut inside = false;
    if !args.apart {
        let texts: Vec<&str> = wishes.iter().map(String::as_str).chain([detail.as_str()]).collect();
        inside = seen_again(repo, work, &texts, "Nothing added.")?;
    }
    let before = args.before.as_deref().filter(|key| !key.is_empty());
    let mut said = Vec::new();
    let typed = super::repo::typed(caller, 0.0);
    repo.change(|book| {
        not_to_match(book, &[detail.as_str(), proof].join(" "))?;
        for words in &wishes {
            for task in tasks(book) {
                let first = task.strs("words").first().copied().unwrap_or("");
                if !args.new && task.str("state") != "dropped" && same_wish(words, first) {
                    return stop(format!(
                        "Nothing added. This is the same as task {id} ({}): {}\nAnother one: add --new\nThe same, and still wrong or more to say: agent task tell {id} \"...\"",
                        task.str("state"),
                        short(first, 160),
                        id = task.text("id")
                    ));
                }
            }
        }
        let name = match &args.title {
            Some(name) => Some(named(book, name, None)?),
            None => None,
        };
        let parent = match before {
            Some(key) => Some(find(book, key)?.id()),
            None => None,
        };
        // Each such task measures everything again. Ten of them for one slow thing means ten times the same long run.
        if work == "speed" && !args.new {
            if let Some(open) = tasks(book).iter().find(|task| kind(task) == "speed" && matches!(task.str("state"), "open" | "running")) {
                return stop(format!(
                    "Nothing added. Task {id} already makes things faster: {}\nThe same long run would show this too? Then it is one more line in that list, not a task: agent task tell {id} \"...\"\nSomething else entirely, with a measurement of its own? The same with --new",
                    short(open.strs("words").first().copied().unwrap_or(""), 200),
                    id = open.text("id")
                ));
            }
        }
        let planning = repo.worker_slot().and_then(|slot| {
            tasks(book).iter().find(|each| each.str("state") == "running" && each["slot"].as_i64() == Some(slot) && kind(each) == "plan").map(|each| each.id())
        });
        let mut added: Vec<i64> = Vec::new();
        for words in &wishes {
            let mut task = new_task(book, words, proof, args.top, json!({"kind": work})).clone();
            let id = task.id();
            if let Some(typed) = &typed {
                let found = quoted_words(words, typed.iter().filter(|each| quotes(words, each)));
                task["user_words"] = json!({"0": found});
            }
            let mut reference = given(repo, book, &mut task, args, words)?.into_iter().map(Value::from).collect::<Vec<_>>();
            if reference.is_empty() {
                if let Some(parent) = parent {
                    let parent = find(book, parent)?;
                    reference = parent.list("reference").to_vec();
                    if parent.is("photos") {
                        task["photos"] = parent["photos"].clone();
                    }
                }
            }
            task["reference"] = reference.into();
            task["brief"] = detail.as_str().into();
            task["numbered_good"] = numbered.into();
            task["apart"] = args.apart.into();
            task["inside"] = inside.into();
            task["shows"] = crate::outline::shows(repo, &[words, &detail]).into();
            if crate::outline::refused(book, &task).is_some() {
                // The list is not saved, so the number in it was never given.
                let kind = &work;
                return stop(format!(
                    "Nothing added: it names a picture to be matched, and `{kind}` has no outline stage. The same `agent task add` with --as art (a screen: --as screen). Only a tool, motion or another thing? The same with --apart"
                ));
            }
            if let Some(name) = &name {
                task["name"] = name.as_str().into();
            }
            if let Some(plan) = planning {
                task["planned_by"] = plan.into();
            } else if args.top {
                // Only the user's own wish does not wait behind the begun ones.
                let theirs = typed.as_ref().is_none_or(|typed| typed.iter().any(|each| quotes(words, each)));
                task["top"] = theirs.into();
                if !theirs {
                    said.push("It waits behind begun work: --top is for a wish in the words that the user typed.".into());
                }
            }
            if let (true, Some(previous)) = (args.steps, added.last()) {
                task["behind"] = json!([previous]);
                task["uses"] = "the step before it".into();
            }
            added.push(id);
            ask_for_picture(book, &mut task, &mut said)?;
            *find_mut(book, id)? = task;
            if let Some(parent) = parent {
                find_mut(book, parent)?.list_mut("needs").push(id.into());
                let list = book.list_mut("tasks");
                if let Some(at) = list.iter().position(|task| task.id() == id) {
                    let task = list.remove(at);
                    let at = list.iter().position(|task| task.id() == parent).unwrap_or(list.len());
                    list.insert(at, task);
                }
            }
        }
        for &id in &added {
            let task = find(book, id)?;
            let waits = crate::outline::at(task).map(|_| crate::outline::waiting(book, task)).unwrap_or_default();
            if !waits.is_empty() {
                let waits: Vec<String> = waits.iter().map(i64::to_string).collect();
                said.push(format!(
                    "Task {id} waits for the outline of {}. Is it an outline of its own (another part of the same thing)? agent task as {work} {id} --from outline",
                    waits.join(", ")
                ));
                if waits.len() > 1 {
                    said.push(format!("Of one of them alone, as a detail of one part? agent task after {id} ID --needs \"its outline\""));
                }
            }
        }
        for line in said.drain(..) {
            caller.say(line);
        }
        let task = find(book, added.last().copied().unwrap_or_default())?.clone();
        Ok((added, task, parent.is_some()))
    })
    .map(|(added, task, part)| {
        caller.say(format!("Added task {}. Now run: agent task", joined(&added)));
        if thin(&task) {
            let path = if path(&kind(&task)).is_some() { " Path:" } else { "" };
            caller.say(format!("No start without a brief from a look at the project, lines Goal: Parts: Now: Good: Keep:{path} (a refusal says what each needs; call a guess a guess): agent task brief ID - <<'EOF'"));
        }
        if !part && !task.is("planned_by") && path(&kind(&task)).is_some() {
            caller.say(format!("Is it about the whole program, or several systems? Then a plan first looks at all of them, also those nobody named: agent task as plan {}", task.id()));
        }
        if !part && wishes.len() == 1 && flow(&task).look != "none" && flow(&task).result != "words" {
            caller.say(
                "Several results that have nothing to do with each other? Split it: agent task add \"PART\" \"PART\" --as KIND --before ID\nWhat one run finds, what is in the same files, or what needs the same build stays ONE task, with all of it as a list in the brief.",
            );
            if kind(&task) == "art" {
                caller.say("Form and look of one thing can be two tasks at once, each in its own file, joined by one small step; with a matched picture the look waits for the outline.");
            }
        }
    })
}

fn known_kind(name: &str, say: &str) -> Result<()> {
    if kinds().iter().any(|(known, _)| known == name) {
        return Ok(());
    }
    stop(format!("{say}\n{}", menu()))
}

fn word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn in_depth(repo: &Repo, kind: &str, words: &str, new: bool) -> Result<(String, bool)> {
    let words = words_from(repo.caller, words)?;
    let length = words.chars().count();
    if length > MOST_BRIEF {
        return stop(format!("Nothing saved. This brief has {length} characters, and nobody follows more than {MOST_BRIEF}. Split the task, or say less."));
    }
    let root = repo.checkout().unwrap_or_else(|| repo.here.clone());
    let numbered = new && needs_good(kind) && !fault_brief(&words, kind);
    if numbered && good_lines(&words, kind).is_none() {
        return stop(GOOD_EXAMPLE);
    }
    let gaps = lacking(&words, kind, numbered, &|name| name.chars().count() > 1 && name.chars().any(word) && root.join(name).exists());
    if !gaps.is_empty() {
        return stop(format!(
            "Nothing saved. Missing, or too short to help anyone, each on a line that begins with its name:\n  {}\nSo simple that there is no more to say? Then it is `small`: agent task as small ID",
            gaps.join("\n  ")
        ));
    }
    Ok((words, numbered))
}

fn change_good(task: &mut Value, words: &str, numbered: bool) -> Result<()> {
    let kind = kind(task);
    let old = good_lines(task.str("brief"), &kind).unwrap_or_default();
    let new = numbered.then(|| good_lines(words, &kind)).flatten().unwrap_or_default();
    if old == new {
        return Ok(());
    }
    if matches!(task.str("state"), "judging" | "queued" | "building") {
        return stop("Change Good before hand-in. New words from the user? Pass them on with `tell` first.");
    }
    let no = task.num("good_no");
    if task.is("numbered_good") && needs_good(&kind) && !numbered {
        return stop(GOOD_EXAMPLE);
    }
    if new.len() > old.len() && no > 0.0 {
        if task.num("helped").max(task.num("another_method")) <= no.max(task.num("good_revised")) {
            return stop("After a no, Good gets no more lines, unless the user wishes more (`tell`, in their words) or the task begins another method.");
        }
        task["good_revised"] = now().into();
    }
    Ok(())
}

/// About what a brief needs for the user's words, what is special here, and how one sees that it is right.
const PLAIN_BRIEF: usize = 1200;
/// What every worker is told anyway, besides the project's rules.
const TOLD: [&str; 2] = ["Test only what you changed, quick builds; nothing that keeps others from building.", "A document asks for the Editor, a window or a live connection? Leave that out."];

/// The words of a sentence that carry it, without the plural.
fn carrying(sentence: &str) -> std::collections::HashSet<String> {
    let words = sentence.split(|c: char| !c.is_alphanumeric()).filter(|word| word.chars().count() >= 4);
    words.map(|word| word.to_lowercase().trim_end_matches('s').to_string()).collect()
}

fn sentences(text: &str) -> impl Iterator<Item = &str> {
    text.lines().flat_map(|line| line.split_inclusive(". ")).map(str::trim).filter(|each| !each.is_empty())
}

/// The sentences of a brief that only say again what a rule says: two of three of their words stand in one rule sentence.
fn said_already<'a>(brief: &'a str, rules: &str) -> Vec<&'a str> {
    let rules: Vec<_> = sentences(rules).map(carrying).collect();
    let repeats = |sentence: &str| {
        // The name of the brief's part is no word of the sentence.
        let said = sentence.split_once(": ").filter(|(name, _)| !name.contains(' ')).map_or(sentence, |(_, said)| said);
        let words = carrying(said);
        words.len() >= 4 && rules.iter().any(|rule| words.intersection(rule).count() * 3 >= words.len() * 2)
    };
    sentences(brief).filter(|each| repeats(each)).collect()
}

/// A brief that repeats what the worker is told anyway, or is long, is refused once.
fn short_brief(repo: &Repo, book: &Value, kind: &str, brief: &str, nothing: &str) -> Result<()> {
    if brief.is_empty() {
        return Ok(());
    }
    let root = repo.checkout().unwrap_or_else(|| repo.here.clone());
    let mut rules: Vec<String> = ["AGENTS.md", "CLAUDE.md", crate::repo::PAGE].iter().filter_map(|name| std::fs::read_to_string(root.join(name)).ok()).collect();
    rules.extend(book.strs("always").into_iter().map(String::from));
    rules.extend(crate::brief::TOLD_ALL.iter().chain(&TOLD).map(|text| text.to_string()));
    rules.extend(crate::workflows::always(kind).into_iter().map(String::from));
    let again = said_already(brief, &rules.join("\n"));
    let length = brief.chars().count();
    if again.is_empty() && length <= PLAIN_BRIEF || !crate::people::once(repo, &format!("short\n{brief}"))? {
        return Ok(());
    }
    if again.is_empty() {
        return stop(format!("{nothing} The brief has {length} characters, about {PLAIN_BRIEF} do: the user's words, what is special here, how one sees it is right. All needed? The same again."));
    }
    let shorter = again.iter().fold(brief.to_string(), |text, each| text.replacen(each, "", 1));
    let shorter: Vec<&str> = shorter.lines().map(str::trim_end).filter(|line| !line.is_empty()).collect();
    let shorter = shorter.join("\n");
    let named: Vec<String> = again.iter().take(3).map(|each| format!("  - {}", crate::repo::short(each, 90))).collect();
    let more = if again.len() > 3 { format!("\n  and {} more", again.len() - 3) } else { String::new() };
    let form = if shorter.chars().count() <= 900 { format!("\nWithout them:\n{shorter}") } else { String::new() };
    stop(format!("{nothing} The worker gets the rules anyway, so leave out:\n{}{more}{form}\nMeant as more than the rule? The same again.", named.join("\n")))
}

/// A brief that asks for what belongs to a later stage without naming it is refused once: the first worker would get it all.
fn staged_brief(repo: &Repo, kind: &str, brief: &str, nothing: &str) -> Result<()> {
    let Some(found) = crate::workflows::later_thing(brief, kind) else { return Ok(()) };
    if !crate::people::once(repo, &format!("stages {kind}\n{brief}"))? {
        return Ok(());
    }
    let stages: Vec<&str> = kinds().iter().find(|(name, _)| name == kind).map_or(Vec::new(), |(_, flow)| flow.stages.iter().map(|(name, _)| name.as_str()).collect());
    stop(format!(
        "{nothing} \"{found}\" is for a later stage: put such things on lines of their own that begin with the stage ({}), as `{}: ...`. All of it for now? The same again.",
        stages.join(", "),
        stages.last().unwrap_or(&"")
    ))
}

/// Its plan's worker may still set right a task it added: else the plan goes back to repair what one command repairs.
pub(crate) fn planned(repo: &Repo, book: &Value, task: &Value) -> bool {
    let slot = repo.worker_slot();
    task.str("state") == "open"
        && tasks(book).iter().any(|each| task.get("planned_by").is_some_and(|plan| plan.as_i64() == Some(each.id())) && each.str("state") == "running" && each["slot"].as_i64() == slot)
}

/// What the manager adds to the user's words, for the worker and the judge. The words themselves stay as they are.
pub fn deepen(repo: &Repo, args: &Args) -> Result<()> {
    let mut inside = false;
    let book = repo.read()?;
    let task = find(&book, &args.id)?;
    let new = (task.is("numbered_good") || !task.is("brief")) && !task.is("fault") && !task.is("finds") && !crate::faults::listed(task);
    let (words, numbered) = in_depth(repo, &kind(task), args.text(), new)?;
    if !finished(task) {
        short_brief(repo, &book, &kind(task), &words, "Nothing saved.")?;
    }
    if task.int("stage") == 0 && !finished(task) {
        staged_brief(repo, &kind(task), &words, "Nothing saved.")?;
    }
    if !task.is("apart") && !task.is("inside") && !finished(task) {
        let texts: Vec<&str> = task.strs("words").into_iter().chain([words.as_str()]).collect();
        inside = seen_again(repo, &kind(task), &texts, "Nothing saved.")?;
    }
    let _finish = if (task.is("numbered_good") || numbered) && task.is("slot") {
        Some(repo.lock(&format!("finish-{}", task.text("slot")), "The worker is handing in. Write the brief when that finishes.", None)?)
    } else {
        None
    };
    let (id, running) = repo.change(|book| {
        let task = find(book, &args.id)?;
        if repo.worker_slot().is_some() && !planned(repo, book, task) {
            return stop("Only the manager writes the brief.");
        }
        if finished(task) {
            return stop(format!("Task {} is {}.", task.text("id"), task.str("state")));
        }
        not_to_match(book, &words)?;
        let mut changed = find(book, &args.id)?.clone();
        if changed.is("enough_left") {
            return stop("This hand-in is already waiting to go online.");
        }
        if (changed.is("brief") || changed.is("tries")) && crate::start::locked(book, &changed)? {
            if changed.is("another_method") {
                return stop("Another method was tried already. Use one of the other ways shown by agent task.");
            }
            let method = words.lines().find_map(|line| line.trim_start().strip_prefix("Method:")).unwrap_or("").trim();
            let old = changed.str("brief");
            let before = old.lines().filter_map(|line| line.trim_start().strip_prefix("Method:"));
            if !method.chars().any(word) || same_wish(old, &words) || before.into_iter().any(|said| same_wish(said, method)) {
                return stop("Write a different brief with a Method: line that says what will be done differently.");
            }
            changed["another_method"] = now().into();
            if changed.str("state") == "asking" {
                changed["state"] = "open".into();
                changed["question"] = "".into();
                changed["only"] = "".into();
                changed["choose"] = false.into();
            }
        }
        if changed.is("numbered_good") || numbered {
            change_good(&mut changed, &words, numbered)?;
        }
        changed["brief"] = words.as_str().into();
        changed["numbered_good"] = numbered.into();
        if inside {
            changed["inside"] = true.into();
        }
        let said: Vec<&str> = changed.strs("words").into_iter().chain([words.as_str()]).collect();
        changed["shows"] = crate::outline::shows(repo, &said).into();
        if let Some(why) = crate::outline::refused(book, &changed) {
            return stop(format!("Nothing saved. {why}"));
        }
        let task = find_mut(book, &args.id)?;
        *task = changed;
        Ok((task.id(), task.str("state") == "running"))
    })?;
    let next = if running { ". Its worker is running: send them the same now." } else { ". Now run: agent task" };
    repo.caller.say(format!("Task {id} has it{next}"));
    Ok(())
}

/// Without a picture nobody can tell whether it is right. The wish is kept, and the user says what it should look like, once.
fn ask_for_picture(book: &Value, task: &mut Value, said: &mut Vec<String>) -> Result<()> {
    if task.is("reference") || task.is("asked_picture") {
        return Ok(());
    }
    if flow(task).needs != "picture" {
        ask_for_use(task, said);
        return Ok(());
    }
    let real = wants_real(book, task);
    task["state"] = "asking".into();
    task["asked_picture"] = true.into();
    task["only"] = "".into();
    let mut question = if real {
        format!("What should it look like? {WANT_PHOTO}")
    } else {
        "What should it look like? Is there a picture that the user wants matched? agent task as KIND ID --like PATH. None? Work it out from all that the user wrote and what stands beside it, and say it in detail.".to_string()
    };
    if !says_use(task) {
        question.push_str(" Who uses it, and for what? Their words do not say: show them ONE sketch or ask them.");
    }
    task["question"] = question.into();
    said.push(format!(
        "Task {id} has no picture to match, so it waits for you. Find one that fits: agent task as {} {id} {}",
        kind(task),
        if real { "--photo URL" } else { "--like PATH" },
        id = task.text("id")
    ));
    Ok(())
}

/// Whether the user's words already say who uses it, or for what.
fn says_use(task: &Value) -> bool {
    let said = regex::Regex::new(r"(?i)\b(?:users?|players?|visitors?|customers?|for (?:me|us|my|our|people|the team)|so (?:that )?(?:I|we|they|people|you) (?:can|see)|I (?:use|need|want to)|we (?:use|need|want to))\b").expect("a fixed pattern");
    task.strs("words").iter().any(|words| said.is_match(words))
}

/// A new screen with nothing to match is a matter of taste: before anyone builds it, one sketch or one question.
fn ask_for_use(task: &mut Value, said: &mut Vec<String>) {
    let new = kind(task) == "screen" && !task.is("tries") && task.strs("words").iter().any(|words| crate::people::seen_in(words));
    if !new || says_use(task) {
        return;
    }
    task["state"] = "asking".into();
    task["asked_picture"] = true.into();
    task["only"] = "".into();
    task["question"] = "Who uses it, and for what? Their words do not say. Show them ONE sketch or ask them that (--only wish), then pass on the answer.".into();
    said.push(format!("Task {} waits for you: who uses it, and for what? One sketch or one question to the user, then: agent task tell {0} \"ANSWER\"", task.id()));
}

/// A name as the lead gives it. No two open tasks have the same, or nobody could tell them apart.
pub(crate) fn named(book: &Value, name: &str, id: Option<i64>) -> Result<String> {
    let name = titles::plain(name);
    let length = name.chars().count();
    if length == 0 || length > titles::MOST_NAME {
        return stop(format!("Nothing saved. A name has 1 to {} characters, not {length}: say what it is about in 2 to 5 words.", titles::MOST_NAME));
    }
    let taken = tasks(book).iter().find(|task| !finished(task) && Some(task.id()) != id && task.str("name").to_lowercase() == name.to_lowercase());
    if let Some(other) = taken {
        return stop(format!("Nothing saved. Task {} is called \"{name}\" too: say in the name what differs.", other.id()));
    }
    Ok(name)
}

/// What each task is about, for many at once. A thread at work on one is renamed.
pub fn name(repo: &Repo, args: &Args) -> Result<()> {
    if repo.worker_slot().is_some() {
        return stop("Only the manager names tasks.");
    }
    if args.words.len() % 2 != 0 {
        return stop("Each ID with its name: agent task name ID \"NAME\" ID \"NAME\"");
    }
    let jobs = repo.change(|book| {
        let mut ids = Vec::new();
        for pair in args.words.chunks(2) {
            let id = find(book, &pair[0])?.id();
            let name = named(book, &pair[1], Some(id))?;
            find_mut(book, &pair[0])?["name"] = name.into();
            ids.push(id);
        }
        Ok(titles::renamed(book, &ids))
    })?;
    if titles::listed(repo.caller) {
        jobs.into_iter().for_each(titles::apart);
    }
    repo.caller.say("Named. Now run: agent task");
    Ok(())
}

/// The manager decides how a task is worked on. Nothing starts without that.
pub fn choose(repo: &Repo, args: &Args) -> Result<()> {
    let caller = repo.caller;
    if repo.worker_slot().is_some() {
        return stop("Only the manager chooses. Use `stuck`, and say which kind it is.");
    }
    let Some(work) = args.kind.as_deref().filter(|kind| !kind.is_empty()) else {
        caller.say(format!("The kinds of work:\n{}", menu()));
        return Ok(());
    };
    known_kind(work, "There is no such kind. These are the kinds of work:")?;
    let stages: Vec<&str> = kinds().iter().find(|(name, _)| name == work).map_or(Vec::new(), |(_, flow)| flow.stages.iter().map(|(name, _)| name.as_str()).collect());
    let begin = args.begin.as_deref().filter(|stage| !stage.is_empty());
    if begin.is_some_and(|stage| !stages.contains(&stage)) {
        let all = stages.join(", ");
        return stop(format!("--from takes a stage of {work}: {}.", if all.is_empty() { "it has none" } else { &all }));
    }
    if work == "refactor" {
        return stop("A refactor is not one task: the program makes them. agent task add \"WHAT THE USER SAID\" --as refactor");
    }
    if args.ids.is_empty() {
        return stop("Which task? agent task as KIND ID...");
    }
    if args.title.is_some() && args.ids.len() > 1 {
        return stop("--name belongs to one task: agent task name ID \"NAME\" ID \"NAME\"");
    }
    let mut inside = false;
    if !args.apart {
        let book = repo.read()?;
        let mut texts: Vec<&str> = Vec::new();
        for key in &args.ids {
            let task = find(&book, key)?;
            if !task.is("inside") && kind(task) != work && matches!(task.str("state"), "open" | "asking" | "held") {
                texts.extend(task.strs("words"));
                texts.push(task.str("brief"));
            }
        }
        inside = seen_again(repo, work, &texts, "Nothing chosen.")?;
    }
    let mut said = Vec::new();
    repo.change(|book| {
        let chosen = args.ids.iter().map(|key| Ok(find(book, key)?.id())).collect::<Result<Vec<_>>>()?;
        if let Some(name) = &args.title {
            let name = named(book, name, chosen.first().copied())?;
            find_mut(book, &args.ids[0])?["name"] = name.into();
        }
        for id in chosen {
            let had = find(book, id)?.clone();
            let mut task = had.clone();
            if !matches!(task.str("state"), "open" | "asking" | "held") {
                return stop(format!("Task {id} is {}. Its kind can change only before someone works on it.", task.str("state")));
            }
            if crate::start::locked(book, &task)? {
                return stop(format!("Task {id} is locked. Choose a way shown by agent task."));
            }
            if task.get("kind").and_then(Value::as_str) != Some(work) {
                rekind(&mut task, work);
            }
            if inside {
                task["inside"] = true.into();
            }
            if let Some(stage) = begin {
                task["stage"] = stages.iter().position(|name| *name == stage).unwrap_or(0).into();
            }
            let mut reference = task.list("reference").to_vec();
            reference.extend(given(repo, book, &mut task, args, "")?.into_iter().map(Value::from));
            task["reference"] = reference.into();
            task["apart"] = args.apart.into();
            if let Some(why) = crate::outline::refused(book, &task) {
                return stop(format!("Nothing chosen. {why}"));
            }
            let Some(again) = crate::outline::chosen(book, &had, &mut task, begin.is_some()) else {
                let first = &flow(&task).outline;
                return stop(format!("Nothing chosen. No judge passed this outline yet, so nothing begins after it: agent task as {work} {id} --from {first}"));
            };
            if task.str("state") == "asking" && task.is("asked_picture") && (task.is("reference") || !matches!(work, "art" | "screen")) {
                task["state"] = "open".into();
                task["question"] = "".into();
                task["asked_picture"] = false.into();
            } else if task.str("state") == "open" {
                ask_for_picture(book, &mut task, &mut said)?;
            }
            *find_mut(book, id)? = task;
            if again {
                let outlines = Outlines::of(book);
                let held: Vec<String> = book.list("tasks").iter().filter(|other| outlines.waiting(other).contains(&id)).map(|other| other.text("id")).collect();
                said.push(match held.is_empty() {
                    true => format!("Task {id} opens the approved outline again. No other task waits for it now."),
                    false => format!("Task {id} opens the approved outline again: tasks {} wait until it is approved.", held.join(", ")),
                });
            }
        }
        Ok(())
    })?;
    for line in said {
        caller.say(line);
    }
    caller.say(format!("Task {}: {work}. Now run: agent task", args.ids.join(", ")));
    Ok(())
}

/// A task goes on as this kind, from its first stage.
pub(crate) fn rekind(task: &mut Value, work: &str) {
    task["anew"] = false.into();
    task["kind"] = work.into();
    task["stage"] = 0.into();
    task["passed"] = false.into();
    task["formed"] = false.into();
    task["carried"] = json!([]);
}

/// Words that name something people see are refused once for a kind that nobody would look at first. Whether the
/// same was said a second time, so on purpose.
fn seen_again(repo: &Repo, work: &str, texts: &[&str], nothing: &str) -> Result<bool> {
    match crate::people::ask(repo, work, texts)? {
        // Slow or broken is asked only as a task is filed: the program files some itself, and a brief may tell of slowness.
        crate::people::Words::Refused(how) if how != crate::people::ASK_SLOW || nothing == "Nothing added." => stop(format!("{nothing} {how}")),
        said => Ok(said == crate::people::Words::Again),
    }
}

/// The same words, apart from little ones. A single other word can be another wish: level 2, level 3.
pub fn same_wish(one: &str, other: &str) -> bool {
    let words = |text: &str| {
        text.to_lowercase()
            .split(|c| !word(c))
            .filter(|each| !matches!(*each, "" | "the" | "a" | "an" | "please" | "still" | "is" | "are"))
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    words(one) == words(other)
}

/// How words begin that are the manager's own.
pub(crate) const MANAGER: &str = "The manager, not the user";

/// How many words in a row make a quote.
const QUOTE: usize = 5;

/// Whether these words hold what the user typed: a run of it, or all of it where it is short. One or two words have to
/// stand in front, as a "yes" can be anybody's.
fn quotes(words: &str, typed: &str) -> bool {
    let parts = |text: &str| text.to_lowercase().split(|c| !word(c)).filter(|each| !each.is_empty()).map(str::to_string).collect::<Vec<_>>();
    let (said, typed) = (parts(words), parts(typed));
    match typed.len() {
        0 => false,
        1 | 2 => said.starts_with(&typed),
        long => {
            let size = long.min(QUOTE);
            let runs: std::collections::HashSet<&[String]> = typed.windows(size).collect();
            said.windows(size).any(|run| runs.contains(run))
        }
    }
}

/// Keep only runs from the task that also occur in what was typed.
fn quoted_words<'a>(words: &str, typed: impl Iterator<Item = &'a String>) -> Vec<String> {
    static WORDS: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r#"[^\s'"‘’“”`]+"#).expect("a fixed pattern"));
    let parts: Vec<_> = WORDS.find_iter(words).collect();
    let mut found = Vec::new();
    for typed in typed {
        let mut covered = 0;
        for (at, first) in parts.iter().enumerate() {
            if let Some(last) = parts[at..].iter().take_while(|last| typed.contains(&words[first.start()..last.end()])).last().filter(|last| last.end() > covered) {
                covered = last.end();
                found.push(words[first.start()..covered].to_string());
            }
        }
    }
    found
}

/// Whether the user said this, and not the manager alone: it quotes what they typed since the work began and they last
/// spoke. An answer to a question for them may be in other words, but they have to have typed something. Where nobody can
/// know, it is theirs.
fn from_user(caller: &Caller, task: &Value, words: &str) -> (bool, Option<Vec<String>>) {
    let asked = task.str("state") == "asking";
    if asked && !task.is("only") || words.trim_start_matches(|c| !word(c)).to_lowercase().starts_with("the manager, not the user") {
        return (false, None); // What the manager decided is no permission from the user.
    }
    let since = task.num("helped").max(task.list("tries").first().map_or(0.0, |first| first.num("at")));
    let typed = super::repo::typed(caller, since).map(|typed| typed.into_iter().filter(|each| asked || quotes(words, each)).collect::<Vec<_>>());
    (typed.as_ref().is_none_or(|found| !found.is_empty()), typed)
}

pub fn tell(repo: &Repo, args: &Args) -> Result<()> {
    let caller = repo.caller;
    if repo.worker_slot().is_some() {
        return stop(format!("Only the manager passes on the user's words. You can use: agent task ask {} \"...\"", args.id));
    }
    let words = words_from(caller, args.text())?;
    let (theirs, typed) = from_user(caller, find(&repo.read()?, &args.id)?, &words);
    let (id, was, looked) = repo.change(|book| {
        let mut task = find(book, &args.id)?.clone();
        let (id, was) = (task.id(), task.str("state").to_string());
        if was == "asking" && task.is("about") {
            return stop(format!("What did the user decide?\n{}", either(&task)));
        }
        if task.is("enough_left") {
            if !theirs || args.enough {
                return stop(format!("Task {id} is already waiting to go online."));
            }
            crate::parts::clear_enough(&mut task);
        }
        let said = match (was == "asking", theirs) {
            (true, _) => format!("Asked: {}\nThe {}: {words}", task.text("question"), if theirs { "user answered" } else { "manager decided" }),
            (false, true) => words.clone(),
            (false, false) => format!("{MANAGER}: {}", words.trim_start_matches(MANAGER).trim_start_matches([':', ',', ' '])),
        };
        let at = task.list("words").len();
        if theirs {
            if let Some(typed) = &typed {
                task["user_words"][at.to_string()] = json!(quoted_words(&words, typed.iter()));
            }
        }
        task.list_mut("words").push(said.into());
        // What the user sends with a complaint mostly shows what is wrong, so it is not what this has to look like.
        let label = format!("{id}-sent{}", task.list("words").len());
        let kept = keep_pictures(repo, &words, &caller.folder, &label, &|_| true)?;
        task.list_mut("sent_pictures").extend(kept.iter().cloned().map(Value::from));
        if let Some(group) = task["grouped"].as_i64().filter(|_| !args.enough) {
            let update = format!("Task {id}: {}", task.strs("words").last().copied().unwrap_or(""));
            let running = crate::group::member_update(book, group, &update, &kept)?;
            *find_mut(book, id)? = task;
            return Ok((if running { group } else { id }, if running { "running" } else { "grouped" }.into(), false));
        }
        let choose = task["choose"].take() == true;
        if args.enough {
            if matches!(was.as_str(), "accepted" | "dropped") {
                return stop(format!("`--enough` puts online what is there, and task {id} is {was}. Say it without the flag."));
            }
            // An answer to the slowdown question can still ask a worker to repair breakage first.
            let slowdown_answer = was == "asking" && choose && theirs;
            if task.is("enough_stopped") || !slowdown_answer && crate::start::locked(book, &task)? {
                crate::parts::take_enough(repo, book, &mut task)?;
                *find_mut(book, id)? = task;
                crate::group::remove(book, id)?;
                return Ok((id, "handed".into(), false));
            }
            let wish = crate::parts::unreached(&task);
            if wish.is_none() && kind(&task) != "speed" {
                return stop(format!("`--enough` is for speed work, or a hand-in that said `Wish: not reached: NOW, WISHED`. Task {id} is neither. Say it without the flag."));
            }
            task["unreached"] = wish.unwrap_or_default().into();
            task["rest"] = "".into();
        } else if choose {
            if let Some(last) = task.list_mut("tries").last_mut() {
                last["anew"] = true.into();
            }
        }
        task["enough"] = args.enough.into();
        // Handed in already: it goes its way, and the new target counts.
        let handed = args.enough && matches!(was.as_str(), "judging" | "queued" | "building");
        // The last hand-in is on main, and nobody works on more.
        let nothing_left = args.enough && was != "running" && task.list("tries").last().is_some_and(|last| last.is("landed"));
        if handed || nothing_left {
            if nothing_left {
                for (key, value) in [("state", json!("accepted")), ("told", json!(false)), ("question", json!("")), ("only", json!(""))] {
                    task[key] = value;
                }
                super::repo::closed(&mut task);
            }
            *find_mut(book, id)? = task;
            if nothing_left {
                crate::group::remove(book, id)?;
            }
            return Ok((id, if handed { "handed".into() } else { "ended".into() }, false));
        }
        if matches!(was.as_str(), "accepted" | "judging") {
            if let Some(last) = task.list_mut("tries").last_mut() {
                last["failed"] = format!("the {} said: {words}", if theirs { "user" } else { "manager" }).into();
            }
            event(book, if theirs { "user rejected" } else { "manager rejected" }, json!({"task": id}));
        }
        // What the judge found stays found, whoever speaks: the next look is for that, and for what the user said since.
        // Only the user's words begin the count of noes anew, else it could go on for ever.
        if theirs {
            task["helped"] = now().into();
            task["fresh"] = task.is("issues").into();
        }
        if theirs || was == "accepted" {
            let stage = crate::outline::sent_back(book, &task);
            if stage != task.int("stage") as usize {
                task["named"] = "".into(); // Said to the worker of the stage it was at.
            }
            task["stage"] = stage.into();
        }
        task["passed"] = false.into();
        task["see"] = "".into();
        if was != "running" {
            let done = if matches!(was.as_str(), "asking" | "held" | "open") { task.get("finished").cloned().unwrap_or(json!("")) } else { json!("") };
            task["state"] = "open".into();
            task["slot"] = Value::Null;
            task["told"] = false.into();
            task["question"] = "".into();
            task["finished"] = done;
            task["sent"] = 0.into();
            // The manager alone puts nothing new before what was begun.
            task["first"] = if theirs || task.is("tries") { now() } else { 0.0 }.into();
        }
        let looked = flow(&task).look != "none";
        *find_mut(book, id)? = task;
        if args.enough {
            crate::group::remove(book, id)?;
        }
        if was != "running" {
            first_in_line(book, id);
        }
        for other in book.list_mut("tasks") {
            // Its question was about this repair.
            if other.str("state") == "asking" && other.get("about").is_some_and(|about| same(about, id)) {
                let mut needs: Vec<Value> = other.list("needs").iter().filter(|need| !same(need, id)).cloned().collect();
                needs.push(id.into());
                other["state"] = "open".into();
                other["question"] = "".into();
                other["about"] = Value::Null;
                other["needs"] = needs.into();
            }
        }
        Ok((id, was, looked))
    })?;
    let away = find(&repo.read()?, id).ok().filter(|task| crate::wrap::away::is_away(task)).map(crate::wrap::away::place);
    let away = away.map(|place| format!(". Its worker is on another machine and does not see this by itself: say the same words in {place}."));
    let next = if was == "handed" {
        ". It is handed in already and goes its way: the target as reached counts now."
    } else if was == "ended" {
        ". All of it is online, so it is done. Tell the user plainly that the wish was not reached."
    } else if let Some(away) = &away {
        away.as_str()
    } else if was == "running" {
        ". Its worker is running: send them the same words now, and that all earlier ones still count."
    } else if was == "grouped" {
        ". Its group has the update. Now run: agent task"
    } else {
        " and is first in line. Now run: agent task"
    };
    caller.say(format!("Task {id} has it{next}"));
    if !theirs && was != "asking" {
        caller.say("It counts as yours, not the user's: the judge's issues and the count of noes stay. Theirs? Then quote what they typed.");
    }
    if words.chars().count() < 300 && !matches!(was.as_str(), "asking" | "running") && looked {
        caller.say(format!("Would a worker know from this line what to do? If not, look into it and write the brief anew: agent task brief {id} - <<'EOF'"));
    }
    Ok(())
}

/// What the list says of a task that waits, with the manager's reason where one was given.
pub(crate) fn waiting_for(outlines: &Outlines, task: &Value) -> Result<String> {
    let (book, waits) = (outlines.book, waits_among(outlines, task)?);
    if waits.is_empty() {
        return Ok(String::new());
    }
    let behind = waits.iter().any(|&id| holds(task, "behind", id));
    let mut why = if behind && task.is("uses") { task.str("uses") } else { "" };
    if why.is_empty() && research_first(book, task)?.is_some_and(|id| waits.contains(&id)) {
        why = "the research on how this project is built";
    }
    let mut why = if why.is_empty() { String::new() } else { format!(" (it needs: {})", short(why, 200)) };
    if why.is_empty() {
        why = crate::real::lift(outlines, task, &waits)?.map_or(why, |lift| format!(" ({lift})"));
    }
    // The research that added it is named once, as research.
    let research = research_first(book, task)?;
    let plan = task.get("planned_by").and_then(Value::as_i64).filter(|plan| waits.contains(plan) && Some(*plan) != research);
    let plan = plan.map_or(String::new(), |plan| format!(" (plan {plan} added it and is not accepted yet)"));
    Ok(format!(" after {}{plan}{why}", joined(&waits)))
}

/// Is this a wait for a free builder, GPU or quiet time? 30 begun tasks once stood behind one for that, and 2 of 10 places worked.
fn only_the_machine(why: &str) -> bool {
    static MACHINE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r"(?ix)\b(?:builder|gpu|cpu|processor|computer)\b(?:\ and\ (?:gpu|builder|timing))?\ (?:slots?|time|window|after|once|free|clear)\b
            |\b(?:needs?|requires?|uses?|shares?|keeps?|holds?|waits?\ for|for)\ (?:the\ |a\ )?(?:same\ |free\ |reserved\ )?(?:builder|gpu|cpu|processor|computer)\b(?:\ and\ (?:the\ )?(?:gpu|builder|timing))?\s*(?:[.,;]|$)
            |\b(?:build|builder|gpu|timing|measurement|shared|reserved)(?:\ and\ \w+)?\ (?:slots?|window|reservation|lease)\b
            |\bshared\ builder\b|\bcompeting\ builds?\b|\bseriali[sz]e\w*\ the\ (?:gpu|builds?)\b",
        )
        .expect("a fixed pattern")
    });
    MACHINE.is_match(why)
}

/// Which is offered first. Each worker has its own copy, so a task waits only with a reason. Unlike parts, dropping one leaves the other.
pub fn after(repo: &Repo, args: &Args) -> Result<()> {
    let why = args.needs.as_deref().map(str::trim);
    if why == Some("") {
        return stop("Refused: each worker has its own copy, and the builder joins them. Give what it uses of the other, or the user's words.");
    }
    if why.is_some_and(only_the_machine) {
        return stop(
            "Refused: the program shares the computer itself (builds and measurements take turns, landing first), so no task waits for the builder, the GPU or a quiet time. Does it use what the other one makes? Then name that, without the computer.",
        );
    }
    let (id, others, waits, running, had, holds) = repo.change(|book| {
        let id = find(book, &args.id)?.id();
        if repo.worker_slot().is_some() && !planned(repo, book, find(book, id)?) {
            return stop("Only the manager orders the tasks.");
        }
        let others = args.after.iter().map(|each| Ok(find(book, each)?.id())).collect::<Result<Vec<_>>>()?;
        if with_before(book, others.clone())?.contains(&id) {
            return stop(format!("Then task {id} would wait for itself."));
        }
        // A repair is offered first in any order, so only a wait holds it back.
        let holds = why.is_some() || repairing(book, find(book, id)?) && !others.is_empty();
        // `behind` blocks, as it did in lists from before there was a reason. `order` does not.
        let task = find_mut(book, id)?;
        // The manager's order is all the order it has: `proves` adds none of its own.
        if repo.worker_slot().is_none() {
            task["ordered"] = true.into();
        }
        if let Some(fields) = task.as_object_mut() {
            for key in ["behind", "order", "uses"] {
                fields.shift_remove(key);
            }
        }
        if holds {
            task["behind"] = json!(others);
        } else if !others.is_empty() {
            task["order"] = json!(others);
        }
        if let Some(why) = why {
            task["uses"] = why.into();
        }
        let task = find(book, id)?;
        Ok((id, others, waiting_for(&Outlines::of(book), task)?, task.str("state") == "running", task.is("tries"), holds))
    })?;
    let mut said = format!("Task {id} {}", if waits.is_empty() { "waits for no other task.".into() } else { format!("starts{waits}.") });
    if !others.is_empty() && !holds && had {
        said = format!("Task {id} had a worker, so it keeps its place. To hold it back: --needs \"WHAT\"");
    } else if !others.is_empty() && !holds {
        said = format!(
            "Task {id} is offered after {}, and beside them as soon as a place is free: each worker has its own copy. Does it use something of theirs? Then it waits only with --needs \"WHAT\"",
            joined(&others)
        );
        if !waits.is_empty() {
            said += &format!("\nIt still starts{waits}.");
        }
    }
    if running && !others.is_empty() {
        said += " It is running now, so this counts only if it is given back.";
    }
    repo.caller.say(said);
    Ok(())
}
