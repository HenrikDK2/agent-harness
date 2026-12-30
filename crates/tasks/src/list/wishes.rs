//! What the user wants in the end, and how they want everything done.


const MOST_STANDING: usize = 1000;

use super::real::not_to_match;
use super::repo::{words_from, Fields, Repo};
use super::setup::init;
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

/// How the user wants everything done, whoever the manager is.
pub fn always(repo: &Repo, args: &Args) -> Result<()> {
    let words = standing(repo, args)?;
    let said = repo.change(|book| {
        let count = book.list_mut("always").len();
        if let Some(number) = args.drop {
            if number < 1 || number as usize > count {
                return stop("Which one? See the numbers: agent task always");
            }
            book.list_mut("always").remove(number as usize - 1);
        }
        not_to_match(book, &words)?;
        let kept = book.list_mut("always");
        if !words.is_empty() && !kept.iter().any(|each| each.as_str() == Some(&words)) {
            kept.push(words.as_str().into());
        }
        Ok(kept.iter().enumerate().map(|(at, each)| format!("{}. {}", at + 1, each.as_str().unwrap_or(""))).collect::<Vec<_>>().join("\n"))
    })?;
    repo.caller.say(if said.is_empty() { "Nothing yet." } else { &said });
    Ok(())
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
