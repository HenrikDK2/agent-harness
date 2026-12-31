//! The result of a research task: a few lines for the user, the details for the next worker, the finds that can become
//! tasks, and what the judge corrected in it.

use regex::Regex;
use serde_json::Value;

use super::repo::{short, Fields};
use super::workflows::kinds;
use super::{stop, Result};

/// What the user is told: so many lines, and no more letters than these.
const LINES: usize = 5;
const MOST: usize = 500;

/// The lines for the user, when the line `Details:` stands after them.
pub fn first_part(message: &str) -> Option<&str> {
    let details = Regex::new(r"(?mi)^\W*Details\W*:").expect("a fixed pattern").find(message)?;
    Some(message[..details.start()].trim()).filter(|first| !first.is_empty())
}

/// Why these words are not yet an answer that the user can be given.
pub fn lacking(message: &str) -> Option<String> {
    let wanted = format!("at most {LINES} plain lines for the user, without code names (about looks: a picture too), then a line `Details:` and the rest. The same again is taken as it is");
    let Some(first) = first_part(message) else { return Some(format!("Not handed in: an answer begins with {wanted}.")) };
    let lines = first.lines().filter(|line| !line.trim().is_empty() && !line.trim_start().starts_with("![")).count();
    let letters = first.chars().count();
    (lines > LINES || letters > MOST).then(|| format!("Not handed in: the part for the user has {lines} lines and {letters} letters. Give {wanted}."))
}

/// The lines `Next: KIND: what`, as kind and words.
pub fn finds(message: &str) -> Vec<(String, String)> {
    let next = Regex::new(r"(?m)^[\s>*-]*Next\**\s*:\**\s*([a-z]+)\s*:\s*(.+)$").expect("a fixed pattern");
    let found = next.captures_iter(&message.replace(MARK, "")).map(|found| (found[1].to_string(), found[2].trim().to_string())).collect::<Vec<_>>();
    found.into_iter().filter(|(kind, _)| kinds().iter().any(|(known, _)| known == kind)).collect()
}

const MARK: &str = " [judge]";

/// Puts what the judge corrected into the kept answer, marked as the judge's.
pub fn correct(task: &mut Value, fixes: &[String]) -> Result<()> {
    for fix in fixes {
        let said: Vec<&str> = fix.splitn(3, " | ").map(str::trim).collect();
        let [wrong, right, source] = said[..] else {
            return stop("A correction is three things: --fix \"WRONG | RIGHT | SOURCE\", the wrong words copied from the answer.");
        };
        if wrong.is_empty() || right.is_empty() || source.is_empty() || !task.str("message").contains(wrong) {
            return stop(format!("Not in the answer as you wrote it: {}\nCopy the wrong words exactly. Something is missing? Take the words beside it, and give them with what was missing.", short(wrong, 120)));
        }
        for field in ["message", "finished", "said"] {
            if task.str(field).contains(wrong) {
                task[field] = task.str(field).replace(wrong, &format!("{right}{MARK}")).into();
            }
        }
        task.list_mut("corrected").push(serde_json::json!([wrong, right, source]));
    }
    Ok(())
}

/// What the lead's screen shows of one answer. `head` names the task and its wish.
pub fn shown(task: &Value, head: String) -> String {
    let message = task.str("message");
    let mut lines = vec![head];
    let first = first_part(message).map_or_else(|| short(message, 400), |first| short(first, MOST + 100));
    lines.extend(first.lines().filter(|line| !line.trim().is_empty()).map(|line| format!("        {line}")));
    for fix in task.list("corrected") {
        lines.push(format!("        The judge corrected: {} -> {}", short(fix[0].as_str().unwrap_or(""), 60), short(fix[1].as_str().unwrap_or(""), 60)));
    }
    let finds = finds(message);
    for (at, (kind, what)) in finds.iter().take(LINES).enumerate() {
        lines.push(format!("        {}. agent task add \"{}\" --as {kind}", at + 1, short(&what.replace('"', "'"), 60)));
    }
    if finds.len() > LINES {
        lines.push(format!("        and {} more", finds.len() - LINES));
    }
    lines.push(format!("        The rest: agent task show {}", task.text("id")));
    lines.join("\n")
}

/// The numbers after `told ID --add`, or all of them.
pub fn chosen(said: &str, finds: usize) -> Result<Vec<usize>> {
    if said.trim() == "all" {
        return Ok((0..finds).collect());
    }
    let numbers = said.split([',', ' ']).filter(|each| !each.is_empty()).map(|each| each.parse::<usize>().ok().filter(|number| (1..=finds).contains(number)));
    let Some(numbers) = numbers.map(|number| number.map(|number| number - 1)).collect::<Option<Vec<_>>>().filter(|numbers| !numbers.is_empty()) else {
        return stop(format!("--add takes all, or numbers from 1 to {finds}, as 1,3."));
    };
    Ok(numbers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_part_is_short_and_finds_are_lines() {
        let answer = "Take b.\nIt is safer.\nDetails:\nbecause\n- Next: fix: repair the date, seen when it is right [judge]\nNext: nonsense: x";
        assert_eq!(first_part(answer), Some("Take b.\nIt is safer."));
        assert_eq!(lacking(answer), None);
        assert!(lacking("Take b.").is_some());
        assert!(lacking("1\n2\n3\n4\n5\n6\nDetails:\nx").is_some());
        assert_eq!(finds(answer), vec![("fix".to_string(), "repair the date, seen when it is right".to_string())]);
    }
}
