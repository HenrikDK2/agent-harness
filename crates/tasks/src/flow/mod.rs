//! `agent task`: bundles of wishes that one worker each takes, in a copy of its own, until they are on main.
//!
//!   book     the bundles in the list
//!   bundle   which bundle a wish goes to
//!   ladder   which provider, model and effort comes next
//!   lead     adding, looking and deciding
//!   worker   taking a bundle and handing it in
//!   review   the one look at a whole bundle
//!   builder  the one process that builds, tests, checks and lands for all
//!   check    the project's check, compared with main
//!   known    what main fails with already
//!   together one check for all that waits for one
//!   land     bringing finished work to main
//!   open     what the user asked to see on their screen
//!   again    who an agent is, after its conversation was shortened

mod again;
mod book;
mod builder;
mod bundle;
mod check;
mod known;
mod ladder;
mod land;
mod lead;
mod open;
mod review;
mod rooms;
mod together;
mod worker;

use crate::repo::{words_from, Repo};
use crate::{stop, Caller, Result};
pub use again::{again, begin};

pub const USAGE: &str = r#"agent task                            what to do now
agent task quick "WHAT"               a small change that you make yourself: gives you a copy of the code, no review
agent task add "SIZE ABOUT: WISH"... [--after ID]   bigger work, in the user's words. SIZE: small (minutes), medium (up to an hour), large. ABOUT: one or two words, as in "small doors: The handles are too dark". The program bundles by that: what is small and about the same together, a large one alone. --after: starts when that bundle is done. Only if the user wants it otherwise: --to ID | --new "NAME"
agent task start ID                   a worker takes a bundle and gets a copy of the code
agent task done ID N "WHAT CHANGED" [--rest "STEP"...] [--live FILE...]   item N is finished. After the last one: check, hand in. --rest: a first part of it works, and each of these steps follows in a bundle of its own. --live: files edited in the main checkout
agent task build "COMMAND" [--alone] [--again]   the one builder runs this build or test, with the changes of all who ask, on your copy as it is now. --alone: without the changes of others, for a picture or to measure. Others still run beside it. --again: although nothing changed
agent task stuck ID "WHY" [--order N N...]   a worker gives up. What is finished is checked and goes to main, and each open item becomes a bundle of its own. --order: these rest on each other, in this order. Is there only one item? A stronger worker goes on
agent task ask ID "QUESTION"          only the user can decide this. The work is kept
agent task review ID                  what a reviewer looks at
agent task pass ID                    all of it works: it goes to main
agent task fail ID N "WHY" [N "WHY"...]   these items are broken or missing. All others go to main
agent task tell ID "WORDS"            the user's answer or correction
agent task gone ID                    its worker or reviewer has ended without a word, or by its limit: the next one goes on, at the same step, where usage is left
agent task land ID                    put it on main now: after the user's own edits were in the way
agent task drop ID [N] "USER'S WORDS" the user no longer wants it
agent task pause "USER'S WORDS" [--finish]   stop all work, or with --finish only start nothing new
agent task resume [--only ID...]      go on. --only: these bundles and new wishes, and the others stay paused
agent task open "USER'S WORDS" -- COMMAND...   open for the user what they asked to see, on their screen. Only the lead
agent task art                        how to make something to be looked at: outline first
agent task show [ID]                  all bundles, or everything about one
agent task init [--shared] [--main BRANCH]   set up this repository. --shared: all agents here have the same ID
Use - as the words to read them from standard input."#;

/// What was given to one command.
#[derive(Default)]
pub(crate) struct Words {
    given: Vec<String>,
    options: Vec<(&'static str, String)>,
}

impl Words {
    fn at(&self, place: usize) -> &str {
        self.given.get(place).map_or("", String::as_str)
    }
    fn has(&self, option: &str) -> bool {
        self.options.iter().any(|(name, _)| *name == option)
    }
    fn option(&self, option: &str) -> Option<&str> {
        self.options.iter().rev().find(|(name, _)| *name == option).map(|(_, value)| value.as_str())
    }
    fn all(&self, option: &str) -> Vec<String> {
        self.options.iter().filter(|(name, _)| *name == option).map(|(_, value)| value.clone()).collect()
    }
    /// The bundle that a command is about.
    fn id(&self) -> Result<i64> {
        let word = self.at(0);
        word.trim_start_matches('#').parse().or_else(|_| stop(format!("'{word}' is no number of a bundle. See: agent task show")))
    }
}

/// An option ends in `!` when it takes no value and in `+` when it takes several.
struct Command {
    name: &'static str,
    action: fn(&Repo, &Words) -> Result<()>,
    /// The fewest and the most words.
    takes: (usize, usize),
    options: &'static [&'static str],
}

const MANY: usize = usize::MAX;
const COMMANDS: &[Command] = &[
    Command { name: "quick", action: lead::quick, takes: (1, 1), options: &[] },
    Command { name: "add", action: lead::add, takes: (1, MANY), options: &["--to", "--new", "--after"] },
    Command { name: "start", action: worker::start, takes: (1, 1), options: &[] },
    Command { name: "done", action: worker::done, takes: (1, 3), options: &["--live+", "--rest+"] },
    Command { name: "build", action: builder::build, takes: (1, MANY), options: &["--alone!", "--again!"] },
    Command { name: "stuck", action: worker::stuck, takes: (2, 2), options: &["--order+"] },
    Command { name: "ask", action: worker::ask, takes: (2, 2), options: &[] },
    Command { name: "review", action: review::review, takes: (1, 1), options: &[] },
    Command { name: "pass", action: review::pass, takes: (1, 1), options: &[] },
    Command { name: "fail", action: review::fail, takes: (3, MANY), options: &[] },
    Command { name: "tell", action: lead::tell, takes: (2, 2), options: &[] },
    Command { name: "gone", action: worker::gone, takes: (1, 1), options: &[] },
    Command { name: "land", action: review::land, takes: (1, 1), options: &[] },
    Command { name: "drop", action: lead::drop, takes: (2, 3), options: &[] },
    Command { name: "pause", action: lead::pause, takes: (1, 1), options: &["--finish!"] },
    Command { name: "resume", action: lead::resume, takes: (0, 0), options: &["--only+"] },
    Command { name: "open", action: open::open, takes: (2, MANY), options: &[] },
    Command { name: "art", action: worker::art, takes: (0, 0), options: &[] },
    Command { name: "show", action: lead::show, takes: (0, 1), options: &[] },
    Command { name: "init", action: lead::init, takes: (0, 0), options: &["--shared!", "--main"] },
    // The builder's own parts.
    Command { name: "__builder", action: builder::run, takes: (0, 0), options: &["--takes-over!"] },
    Command { name: "__job", action: builder::one_job, takes: (1, 1), options: &[] },
    Command { name: "__round", action: builder::round, takes: (1, MANY), options: &[] },
    Command { name: "__one", action: builder::one, takes: (2, MANY), options: &[] },
];

fn wrong<T>(name: &str, why: String) -> Result<T> {
    let start = format!("agent task {name} ");
    let lines: Vec<&str> = USAGE.lines().filter(|line| line.starts_with(&start)).collect();
    stop(format!("{why}\n{}", if lines.is_empty() { USAGE.into() } else { lines.join("\n") }))
}

fn parse(caller: &Caller, command: &'static Command, words: &[String]) -> Result<Words> {
    let mut found = Words::default();
    let is_option = |word: &String| word.starts_with("--") && word.len() > 2 && !word.contains(char::is_whitespace);
    let mut at = 0;
    let mut only_words = false;
    while let Some(word) = words.get(at) {
        at += 1;
        if only_words || !is_option(word) {
            if word == "--" && !only_words {
                only_words = true;
            } else {
                found.given.push(if only_words { word.clone() } else { words_from(caller, word)? });
            }
            continue;
        }
        let (flag, value) = word.split_once('=').map_or((word.as_str(), None), |(flag, value)| (flag, Some(value.to_string())));
        let Some(option) = command.options.iter().find(|option| option.trim_end_matches(['!', '+']) == flag) else {
            return wrong(command.name, format!("There is no {flag} here."));
        };
        let name = option.trim_end_matches(['!', '+']);
        if option.ends_with('!') {
            found.options.push((name, String::new()));
            continue;
        }
        let mut values: Vec<String> = value.into_iter().collect();
        while (values.is_empty() || option.ends_with('+')) && words.get(at).is_some_and(|next| !is_option(next)) {
            values.push(words_from(caller, &words[at])?);
            at += 1;
        }
        if values.is_empty() {
            return wrong(command.name, format!("{name} needs a word after it."));
        }
        found.options.extend(values.into_iter().map(|value| (name, value)));
    }
    let count = found.given.len();
    if count < command.takes.0 || found.given.iter().any(|word| word.trim().is_empty()) {
        return wrong(command.name, "Some words are missing.".into());
    }
    if count > command.takes.1 {
        return wrong(command.name, "Too many words: put each text in one pair of quotes.".into());
    }
    Ok(found)
}

/// `agent task WORDS`, for this caller.
pub(crate) fn run(caller: &Caller, words: &[String]) -> Result<()> {
    if matches!(words.first().map(String::as_str), Some("-h" | "--help" | "help")) {
        caller.say(USAGE);
        return Ok(());
    }
    let command = match words.first() {
        None => None,
        Some(name) => match COMMANDS.iter().find(|command| command.name == name) {
            Some(command) => Some(command),
            None => return wrong("", format!("There is no `agent task {name}`.")),
        },
    };
    builder::cover(caller);
    let given = command.map_or(Ok(Words::default()), |command| parse(caller, command, words.get(1..).unwrap_or_default()))?;
    let repo = Repo::open(caller)?;
    if command.is_none_or(|command| command.name != "init") {
        if !repo.known.get() {
            return stop("This project does not use `agent task`. Just do the work here. Only if the user wants many agents on it at once: agent task init");
        }
        if !repo.home.is_dir() {
            std::fs::create_dir_all(&repo.home)?;
        }
        crate::setup::protect(&repo)?;
        book::begin(&repo)?;
        builder::wake(&repo)?;
    }
    match command {
        Some(command) => (command.action)(&repo, &given),
        None => lead::screen(&repo),
    }
}

