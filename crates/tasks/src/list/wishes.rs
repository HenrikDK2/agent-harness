//! What the user wants in the end, and how they want everything done.


use regex::Regex;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::OnceLock;

const MOST_STANDING: usize = 1000;
/// Who a standing wish is for, as `--for` says it. Kept by the wish's words, beside the list, and only when it is not for
/// all work: so a list without marks, or one written before there were any, counts as for all.
const ALL: &str = "all-work";
const LOOKED: &str = "looked-at-work";
const MANAGER: &str = "manager-only";
/// Any other mark is the wish's topics, with commas between them.
const MARKS: [&str; 3] = [ALL, LOOKED, MANAGER];
/// Said where a wish is written, as the manager's screen has no room for it.
const WHOM: &str = "Not for all work? agent task always NUMBER --for looked-at-work (art, screens, tasks with a picture) or manager-only (only you; also a wish about one thing, which you pass on in the words of its tasks), or topics: --for vfx,smoke (only tasks with these words).";

use super::real::{matched, not_to_match};
use super::repo::{words_from, Fields, Repo};
use super::setup::init;
use super::workflows::flow;
use super::{stop, Args, Result};

/// What the user wants in the end. It is kept here, so that every new manager knows it.
pub fn goal(repo: &Repo, args: &Args) -> Result<()> {
    let words = standing(repo, args)?;
    let goal = repo.change(|book| {
        if !words.is_empty() || args.reached {
            book["goal"] = words.as_str().into();
        }
        Ok(if book.is("goal") { book.text("goal") } else { "none".into() })
    })?;
    repo.caller.say(format!("The goal: {goal}"));
    Ok(())
}

/// A wish that says so is for all work, whatever else it is about: a wish that someone misses costs more than one too many.
const GENERAL: &str = r"(?i)\b(never|stop|always|everything|everyone|everywhere|all times|(any|every|all)( [\w-]+){0,2} (systems?|tasks?|work)|all (new|future|existing)|tests?|testing|windows?|builds?|quality|speed|performance|codex|claude|gemini|antigravity|commit|push|branch|delet\w+)\b";
/// Words that say nothing about what a wish is about.
const PLAIN: &str = "\
 a able about above across actual add added after afterwards again against agent agents ahead all allow allowed almost alone along already also amazing an and another answer any anyone anything appear appearance applies apply appropriate approval approve approved are around as ask asked at away back bad base based be because become been before begin behind being below beside best better between beyond big both bring broken build built but by call can cannot capabilities capture case cause change changes cheap cheaper check checks child choose clean clear close code comes comparable compare comparison complete consider consistent contain copy correct correctness cost could coverage create created creating current cut data day days deep demand dependent design detail details dictate did different displaying do does doing don done down drop during each earlier early edit editor else emotional end engine enough entire entirely entry entries especially etc even every everyone exact example examples existing expect experience experienced fact fail failure far feature features feel feeling few final find fine finish finished first fix fixed focus focused folder folders follow following for forward found free from fucking full fully functional further future game games general genuinely get give given go goal goes going good got grasp great half happen hard harness has have having he help her here hers high him his hold hour hours how however idea identical identify if ignore important improve improved improvement improving in include includes including increase independent information instead into invent is isn it items its itself just keep keeping kept kind know known large last later latest layer least leave left legacy less let level like likely limit line list little live lived local long longer look looking looks lost lot low made main make makes making manager many mark match matched matching matter may me mean means measure measured measurement measurements meet mention method might mind mine miss missing model models more most move moved moving much multiple must my name near necessary need needed needs never new newest next no none nor not note nothing noticeable now number obsolete observations obvious of off old on once one ones only onto open optimization optimizations optimize optimized or order ordinary original other others otherwise our out outcome outcomes output outside over overall own page part parts pass passed path per perceptibility perform person phenomena pick picture pictures piece place plan play please point possible precision prefer preserve previews previous prior prioritize priority problem produce project proof proofs proper protect prove provide put quite rather reach reaches real realism realistic really reason reasons recent record records reduce ref reference references reintroduce reject rejected related remain remains remember remembering remove removed report require required research reset resources restore restoring result results retire retired return returns reusable reuse review rule run running safe same save saved say says scale screen second see seem seen seems sense separate seperate set several shall shared she shit short should show showing shown shows side sign signs similar similarly simple since single size small so some someone something sometimes soon source spawn special specific specifically spend stale stales standard start started starting stay stays step still stop stuff such sufficient suit support supporting supposed supersede supersedes sure system systems take taken tasks tell terms than thank that the their them then there therefore these they thing things think this those though through thus time times to today together told too took tool tools top total touch towards treat tried true truly try trying turn two type under understand unified unique unit unless until up upon us use used useful user using usual usually valid various verified verify very via view visible visual visuals wait want wanted wants was waste way ways we well went were what whatever when whenever where whereas whether which while who whole whom whose why wide will wish with within without withdrawn won work worker workers working works worth would wrong yes yet you your yours yourself colour colours color colors warm cold look nice pretty";

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|each: char| !each.is_alphanumeric()).filter(|each| !each.is_empty())
}

/// A word without what makes another form of it: particles, particle. shadows, shadow. atmospheric, atmosphere.
fn stem(word: &str) -> String {
    let mut word = word.to_lowercase();
    let cut = |word: &mut String, end: &str, rest: usize| {
        let fits = word.len() >= rest + end.len() && word.ends_with(end);
        if fits {
            word.truncate(word.len() - end.len());
        }
        fits
    };
    if cut(&mut word, "ies", 2) {
        word.push('y');
    } else if cut(&mut word, "ing", 3) {
        let mut last = word.chars().rev();
        let (one, two) = (last.next(), last.next());
        if one == two && !matches!(one, Some('l' | 's' | 'f')) {
            word.pop();
        }
    } else {
        cut(&mut word, "ic", 5);
        if !word.ends_with("ss") {
            cut(&mut word, "s", 3);
        }
    }
    cut(&mut word, "e", 3);
    word
}

/// The stems of a text, in order. A file name gives its parts, also those that only a capital sets apart.
fn stems(text: &str) -> Vec<String> {
    static HUMP: OnceLock<Regex> = OnceLock::new();
    let hump = HUMP.get_or_init(|| Regex::new(r"(\p{Ll})(\p{Lu})").expect("a fixed pattern"));
    words(&hump.replace_all(text, "$1 $2")).map(stem).collect()
}

/// All that says what a task is about: the user's words, the brief, its name and parts, what was last said against it,
/// and the same of the task that asked for it, as a tool for a thing seldom names the thing.
fn about(book: &Value, task: &Value) -> Vec<String> {
    let mut texts = Vec::new();
    let mut next = Some(task);
    // A tool for a tool for a task, and no further.
    for _ in 0..3 {
        let Some(task) = next else { break };
        texts.extend(task.strs("words"));
        texts.extend(task.strs("built_on"));
        texts.extend(["brief", "name", "sent_back"].map(|key| task.str(key)));
        texts.extend(task.list("issues").last().and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str));
        next = task.get("asked_by").and_then(Value::as_i64).and_then(|id| book.list("tasks").iter().find(|each| each.id() == id));
    }
    stems(&texts.join("\n"))
}

fn has(about: &[String], topic: &str) -> bool {
    let topic = stems(topic);
    !topic.is_empty() && about.windows(topic.len()).any(|each| each == topic)
}

/// `vfx,smoke` as it is kept, or nothing when a part of it is not a word or two of a project.
fn as_topics(mark: &str) -> Option<String> {
    let plain: HashSet<&str> = PLAIN.split_whitespace().collect();
    let topic = |each: &str| {
        let found: Vec<String> = words(each).map(str::to_lowercase).collect();
        let fits = |word: &String| word.len() > 1 && !plain.contains(word.as_str()) && word != "looked";
        ((1..=2).contains(&found.len()) && found.iter().all(fits)).then(|| found.join(" "))
    };
    mark.split(',').map(str::trim).filter(|each| !each.is_empty()).map(topic).collect::<Option<Vec<_>>>().filter(|found| !found.is_empty()).map(|found| found.join(","))
}

/// The topics that the program reads out of a wish: its own rare words that some tasks of the project have, but not most.
/// None for a wish that is for all work by its words, and in a project with too few tasks to say what is rare.
fn proposed(wish: &str, tasks: &[HashSet<String>]) -> Option<String> {
    static HINT: OnceLock<Regex> = OnceLock::new();
    if tasks.len() < 5 || HINT.get_or_init(|| Regex::new(GENERAL).expect("a fixed pattern")).is_match(wish) {
        return None;
    }
    let plain: HashSet<&str> = PLAIN.split_whitespace().collect();
    // (times in the wish, tasks with it, the word, its stem)
    let mut found: Vec<(usize, usize, String, String)> = Vec::new();
    for word in words(wish).map(str::to_lowercase) {
        if word.len() < 3 || !word.starts_with(char::is_alphabetic) || plain.contains(word.as_str()) {
            continue;
        }
        let stem = stem(&word);
        if let Some(known) = found.iter_mut().find(|each| each.3 == stem) {
            known.0 += 1;
            continue;
        }
        let with = tasks.iter().filter(|task| task.contains(&stem)).count();
        if with >= 2 && with * 4 < tasks.len() {
            found.push((1, with, word, stem));
        }
    }
    found.sort_by_key(|each| std::cmp::Reverse((each.0, each.1)));
    let topics: Vec<&str> = found.iter().take(5).map(|each| each.2.as_str()).collect();
    (!topics.is_empty()).then(|| topics.join(","))
}

fn all_about(book: &Value) -> Vec<HashSet<String>> {
    book.list("tasks").iter().map(|task| about(book, task).into_iter().collect()).collect()
}

/// Once, for the manager: the topics of the wishes that were there before there were topics, all in one command to take.
pub fn propose(book: &mut Value) -> Option<String> {
    if book.is("proposed") {
        return None;
    }
    let tasks = all_about(book);
    let marks = book.get("always_for");
    let found: Vec<String> = book
        .strs("always")
        .iter()
        .enumerate()
        .filter(|(_, wish)| marks.and_then(|marks| marks.get(**wish)).is_none())
        .filter_map(|(at, wish)| Some(format!("{}={}", at + 1, proposed(wish, &tasks)?)))
        .collect();
    // With enough tasks to say what is rare, this was the one time.
    if tasks.len() >= 5 {
        book["proposed"] = true.into();
    }
    if found.is_empty() {
        return None;
    }
    Some(format!("NEW: a wish can go only to the tasks about its topics. Proposed, the others stay for all. Fix what is wrong in it and run: agent task always --for \"{}\"", found.join("; ")))
}

/// How the user wants everything done, whoever the manager is.
pub fn always(repo: &Repo, args: &Args) -> Result<()> {
    let mut words = standing(repo, args)?;
    let mark = args.whom.as_deref();
    let wrong = || stop(format!("--for is {ALL}, {LOOKED}, {MANAGER} or topics: a word or two of the project each, as vfx,smoke."));
    // `19=aria; 22=vfx,smoke`: several at once, as the program proposes them.
    if let Some(many) = mark.filter(|mark| mark.contains('=')) {
        return several(repo, &words, many);
    }
    let mark = match mark {
        Some(mark) if !MARKS.contains(&mark) => match as_topics(mark) {
            Some(topics) => Some(topics),
            None => return wrong(),
        },
        mark => mark.map(String::from),
    };
    // A number is a wish that is there already, to give it its mark.
    let numbered = words.parse::<usize>().ok().filter(|_| mark.is_some());
    if let Some(mark) = mark.as_deref().filter(|_| words.is_empty()) {
        if MARKS.contains(&mark) || args.drop.is_some() {
            return stop("Which wish? Its words, or its number: agent task always NUMBER --for ...");
        }
        // Only read, so a worker may: what was not passed to it.
        let book = repo.read()?;
        let asked: Vec<&str> = mark.split(',').collect();
        let of = |wish: &&str| !MARKS.contains(&marked(&book, wish)) && asked.iter().any(|one| marked(&book, wish).split(',').any(|topic| has(&stems(topic), one)));
        let found: Vec<String> = book.strs("always").into_iter().filter(of).map(|wish| format!("  - {wish}")).collect();
        repo.caller.say(if found.is_empty() { "No wish for that.".into() } else { found.join("\n") });
        return Ok(());
    }
    let mut new = false;
    let mut taken = None;
    let said = repo.change(|book| {
        let count = book.list_mut("always").len();
        if let Some(number) = args.drop {
            if number < 1 || number as usize > count {
                return stop("Which one? See the numbers: agent task always");
            }
            let gone = book.list_mut("always").remove(number as usize - 1);
            if let Some(marks) = book.get_mut("always_for").and_then(Value::as_object_mut) {
                marks.remove(gone.as_str().unwrap_or(""));
            }
        }
        if let Some(number) = numbered {
            let found = book.list_mut("always").get(number.wrapping_sub(1)).and_then(|each| each.as_str().map(String::from));
            let Some(found) = found else { return stop("Which one? See the numbers: agent task always") };
            words = found;
        } else {
            not_to_match(book, &words)?;
        }
        let kept = book.list_mut("always");
        if !words.is_empty() && !kept.iter().any(|each| each.as_str() == Some(&words)) {
            kept.push(words.as_str().into());
            new = true;
        }
        if new && mark.is_none() {
            taken = proposed(&words, &all_about(book));
        }
        if let Some(mark) = mark.as_deref().or(taken.as_deref()) {
            set(book, &words, mark);
        }
        Ok(book.strs("always").iter().enumerate().map(|(at, each)| format!("{}. {}", at + 1, labelled(book, each))).collect::<Vec<_>>().join("\n"))
    })?;
    repo.caller.say(if said.is_empty() { "Nothing yet." } else { &said });
    if let Some(topics) = taken {
        let number = said.lines().count();
        repo.caller.say(format!("Only for tasks about: {}. Wrong? agent task always {number} --for OTHER,WORDS or {ALL}", topics.replace(',', ", ")));
    } else if new && mark.is_none() {
        repo.caller.say(WHOM);
    }
    Ok(())
}

fn set(book: &mut Value, wish: &str, mark: &str) {
    if !book["always_for"].is_object() {
        book["always_for"] = json!({});
    }
    if let Some(marks) = book["always_for"].as_object_mut() {
        match mark {
            ALL => marks.remove(wish),
            _ => marks.insert(wish.into(), mark.into()),
        };
    }
}

/// All or none of them, so that a typo leaves nothing half done.
fn several(repo: &Repo, words: &str, many: &str) -> Result<()> {
    if repo.worker_slot().is_some() || !words.is_empty() {
        return stop(if words.is_empty() { "Only the manager writes down what the user wants." } else { "With `=` in --for, name no wish before it." });
    }
    let said = repo.change(|book| {
        let wishes: Vec<String> = book.strs("always").into_iter().map(String::from).collect();
        for one in many.split(';').map(str::trim).filter(|one| !one.is_empty()) {
            let (number, mark) = one.split_once('=').unwrap_or((one, ""));
            let Some(wish) = number.trim().parse::<usize>().ok().and_then(|number| wishes.get(number.wrapping_sub(1))) else {
                return stop(format!("Which wish is `{one}`? NUMBER=TOPIC,TOPIC with `;` between them. See the numbers: agent task always"));
            };
            let mark = mark.trim();
            let Some(mark) = MARKS.contains(&mark).then(|| mark.into()).or_else(|| as_topics(mark)) else {
                return stop(format!("`{one}`: after = comes {ALL}, {LOOKED}, {MANAGER} or topics, a word or two of the project each."));
            };
            set(book, wish, &mark);
        }
        book["proposed"] = true.into();
        Ok(book.strs("always").iter().enumerate().map(|(at, each)| format!("{}. {}", at + 1, labelled(book, each))).collect::<Vec<_>>().join("\n"))
    })?;
    repo.caller.say(said);
    Ok(())
}

fn marked<'a>(book: &'a Value, wish: &str) -> &'a str {
    book.get("always_for").and_then(|marks| marks.get(wish)).and_then(Value::as_str).unwrap_or(ALL)
}

/// A wish as the manager reads it: with its mark, when it is not for all work.
pub fn labelled(book: &Value, wish: &str) -> String {
    match marked(book, wish) {
        LOOKED => format!("{wish}  [{LOOKED}]"),
        MANAGER => format!("{wish}  [{MANAGER}]"),
        ALL => wish.to_string(),
        topics => format!("{wish}  [{}]", topics.replace(',', ", ")),
    }
}

/// Whether someone judges it by looking: its kind is made in stages for the eye, or it has a picture to look like.
fn looked_at(task: &Value) -> bool {
    !flow(task).stages.is_empty() || !matched(task).is_empty()
}

/// The wishes that the worker and the judge of this task get, both the same.
pub fn for_task<'a>(book: &'a Value, task: &Value) -> Vec<&'a str> {
    let looked = looked_at(task);
    // Only a wish with topics needs the task's words taken apart.
    let mut known = None;
    let gets = |wish: &&str| match marked(book, wish) {
        ALL => true,
        LOOKED => looked,
        MANAGER => false,
        topics => {
            let about = known.get_or_insert_with(|| about(book, task));
            topics.split(',').any(|topic| has(about, topic))
        }
    };
    book.strs("always").into_iter().filter(gets).collect()
}

/// One line on the wishes whose topics none of these tasks has, so that nobody is cut off from them.
pub fn elsewhere(book: &Value, tasks: &[Value]) -> Option<String> {
    let gets: Vec<Vec<&str>> = tasks.iter().map(|task| for_task(book, task)).collect();
    let left: Vec<&str> = book.strs("always").into_iter().filter(|wish| !MARKS.contains(&marked(book, wish)) && !gets.iter().any(|one| one.contains(wish))).collect();
    let mut topics: Vec<&str> = Vec::new();
    for wish in &left {
        if let Some(new) = marked(book, wish).split(',').find(|topic| !topics.contains(topic)) {
            topics.push(new);
        }
    }
    let many = if left.len() == 1 { "wish" } else { "wishes" };
    (!left.is_empty()).then(|| format!("{} more {many}, not for this: {}. Yours after all? agent task always --for TOPIC", left.len(), topics.join(", ")))
}

/// The same wishes for the judge: each task's, said once. Those that not every listed task gets name their tasks.
pub fn for_judge(book: &Value, tasks: &[Value]) -> Option<String> {
    let mut whose: Vec<(Vec<String>, Vec<&str>)> = Vec::new();
    let gets: Vec<(Vec<&str>, String)> = tasks.iter().map(|task| (for_task(book, task), task.id().to_string())).collect();
    for wish in book.strs("always") {
        let ids: Vec<String> = gets.iter().filter(|(wishes, _)| wishes.contains(&wish)).map(|(_, id)| id.clone()).collect();
        if ids.is_empty() {
            continue;
        }
        match whose.iter_mut().find(|(known, _)| *known == ids) {
            Some((_, wishes)) => wishes.push(wish),
            None => whose.push((ids, vec![wish])),
        }
    }
    whose.sort_by_key(|(ids, _)| std::cmp::Reverse(ids.len()));
    let mut lines = vec![format!("The user always wants this. Work that goes against it is a no{}:", unsorted(book))];
    for (ids, wishes) in &whose {
        if ids.len() < tasks.len() {
            let why = if wishes.iter().all(|wish| marked(book, wish) == LOOKED) { ", as that is looked at" } else { "" };
            lines.push(format!("Only for task {}{why}:", ids.join(", ")));
        }
        lines.extend(wishes.iter().map(|each| format!("  - {each}")));
    }
    if whose.is_empty() {
        lines.clear();
    }
    lines.extend(elsewhere(book, tasks));
    (!lines.is_empty()).then(|| lines.join("\n") + "\n")
}

/// Until the manager marks who a wish is for, a list may hold wishes that are not for those who do or judge the work.
pub fn unsorted(book: &Value) -> &'static str {
    let sorted = book.get("always_for").and_then(Value::as_object).is_some_and(|marks| marks.is_empty() || marks.values().any(|mark| MARKS.contains(&mark.as_str().unwrap_or(""))));
    if sorted { "" } else { ". What is only about managers, models or reports is not for you" }
}

fn standing(repo: &Repo, args: &Args) -> Result<String> {
    let Some(words) = args.words.first() else { return Ok(String::new()) };
    if repo.worker_slot().is_some() {
        return stop("Only the manager writes down what the user wants.");
    }
    let words = words_from(repo.caller, words)?;
    if words.chars().count() > MOST_STANDING {
        return stop(format!("Every manager reads this each time, so at most {MOST_STANDING} characters. Details belong in tasks."));
    }
    if !repo.known.get() {
        init(repo, &Args::default())?;
    }
    Ok(words)
}
