//! A proven part lands at once, and the same task goes on with what is left. Landing and going on are for any kind;
//! when something is left that is worth it, each kind says for itself.

use serde_json::{json, Value};

use super::repo::{short, Fields};

/// What a line of the worker's words says behind `Left:`, `Tried:` or `Wish:`, with the lines under it.
fn said(message: &str, name: &str) -> String {
    let heads = ["Left:", "Tried:", "Wish:"];
    let mut lines = message.lines().skip_while(|line| !line.trim_start().starts_with(name));
    let Some(first) = lines.next() else { return String::new() };
    let mut found = vec![first.trim_start()[name.len()..].trim()];
    found.extend(lines.map(str::trim).take_while(|line| !line.is_empty() && !heads.iter().any(|head| line.starts_with(head))));
    found.retain(|line| !line.is_empty());
    found.join("; ")
}

fn nothing(left: &str) -> bool {
    let left = left.to_lowercase();
    left.is_empty() || left.starts_with("nothing") || left.starts_with("none")
}

/// How much the best number got better, as a part of what it was. Not measured is nothing gained.
fn gain(task: &Value) -> f64 {
    let rows = task["measure"]["rows"].as_array().map(Vec::as_slice).unwrap_or_default();
    let better = rows.iter().filter(|row| row.str("verdict") == "better" && row.num("before") > 0.0);
    better.map(|row| (row.num("before") - row.num("after")) / row.num("before")).fold(0.0, f64::max)
}

/// What speed work lacks in its words, when the program measures it.
pub fn lacking(task: &Value, message: &str) -> Option<String> {
    let measured = super::measure::due(task) && task.is("measures");
    (measured && (said(message, "Left:").is_empty() || said(message, "Wish:").is_empty())).then(|| {
        "End your words with `Left: ENTRY, COST; ...` (each still worth 5 % of the whole, largest first) or `Left: nothing`, with `Tried: ...`, and with `Wish: reached`, `Wish: not reached: NOW, WISHED` or `Wish: none`.".to_string()
    })
}

/// A yes to speed work: notes this part, and says what is left for the same task. `more`: what the judge saw missing.
pub fn judged(task: &mut Value, more: &str) {
    if crate::workflows::kind(task) != "speed" {
        return;
    }
    let message = task.str("message").to_string();
    let mut left = said(&message, "Left:");
    if nothing(&left) {
        left.clear();
    }
    if !more.is_empty() {
        left = if left.is_empty() { more.into() } else { format!("{more}; {left}") };
    }
    let gained = gain(task);
    // Two parts in a row that nobody could notice: what is left is not worth it.
    let small = gained < 0.05 && task.list("gains").last().is_some_and(|last| last.as_f64().unwrap_or(0.0) < 0.05);
    // Noted only once it is on main: a part that could not land is judged again.
    task["part"] = json!([gained, said(&message, "Tried:")]);
    let wish = said(&message, "Wish:");
    task["unreached"] = if wish.to_lowercase().starts_with("not reached") { wish.as_str() } else { "" }.into();
    task["rest"] = if small { String::new() } else { left }.into();
}

/// The same task again, with what a judge passed behind it.
pub fn go_on(task: &mut Value, ended: String) {
    if let Some(last) = task.list_mut("tries").last_mut() {
        last["ended"] = ended.into();
    }
    task["state"] = "open".into();
    for key in ["see", "finished", "sent_back"] {
        task[key] = "".into();
    }
    task["issues"] = json!([]);
    task["still"] = json!([]);
}

/// After a part is on main: the same task goes on, if something is left. Its proof is of the next part.
pub fn landed(task: &mut Value) -> bool {
    if !task.is("rest") && !task.is("split") {
        return false;
    }
    // Some faults of a list passed: what was said of the others stays.
    let (keep, question) = (task["keep"].take(), task["trade"].take());
    let fixed = crate::faults::numbers(task.list("split"));
    go_on(task, "A part landed. Now what is left.".into());
    // What landed is proven, so the judge's noes before it no longer count towards stopping the task.
    if let Some(last) = task.list_mut("tries").last_mut() {
        last["landed"] = true.into();
    }
    if !fixed.is_empty() {
        task.list_mut("fixed").extend(fixed);
        task["split"] = Value::Null;
        task["faults"] = Value::Null;
    }
    if keep.as_array().is_some_and(|keep| !keep.is_empty()) {
        task["issues"] = json!([keep]);
    }
    if let Some(question) = question.as_str() {
        ask(task, question);
    }
    let (gained, tried) = (task["part"][0].clone(), task["part"][1].clone());
    if !gained.is_null() {
        task.list_mut("gains").push(gained);
    }
    if tried.as_str().is_some_and(|tried| !tried.is_empty()) {
        task.list_mut("tried").push(tried);
    }
    task["passed"] = false.into();
    task["proven"] = false.into();
    task["before"] = Value::Null;
    task["measure"] = Value::Null;
    true
}

/// One question for the user, instead of another try.
pub fn ask(task: &mut Value, question: &str) {
    if let Some(last) = task.list_mut("tries").last_mut() {
        last["ended"] = "Waits for the user's choice.".into();
    }
    task["state"] = "asking".into();
    task["only"] = "wish".into();
    task["put"] = 0.into();
    task["question"] = question.into();
}

/// For the next worker's start: short, however many parts came before.
pub fn start(task: &Value) -> Vec<String> {
    if task.is("fixed") {
        let fixed: Vec<String> = task.list("fixed").iter().map(Value::to_string).collect();
        let mut lines = vec![format!("Faults {} of this task are on main. Left is only what the judge listed below; commit each under its number.", fixed.join(", "))];
        if task.is("stayed") {
            let each = |at: usize| task["stayed"][at].as_array().into_iter().flatten().map(|each| each.as_str().map_or_else(|| each.to_string(), String::from)).collect::<Vec<_>>();
            lines.push(format!("What was made for faults {} so far: git cherry-pick {}", each(0).join(", "), each(1).join(" ")));
        }
        return lines;
    }
    if !task.is("gains") {
        return Vec::new();
    }
    let gains: Vec<String> = task.list("gains").iter().map(|each| format!("{:.0} %", each.as_f64().unwrap_or(0.0) * 100.0)).collect();
    let mut lines = vec![format!("Parts of this task are on main (gained {}). Go on with what is left, the largest entry first:", gains.join(", "))];
    lines.push(format!("  {}", short(task.str("rest"), 500)));
    let tried: Vec<&str> = task.strs("tried");
    if !tried.is_empty() {
        lines.push(format!("Tried already, not again: {}", short(&tried.join("; "), 400)));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lines_of_the_words() {
        let words = "Cut the load.\nLeft: parse, 2 s\n  draw, 1 s\nTried: a cache\n\nWish: not reached: 3 s, 1 s";
        assert_eq!(said(words, "Left:"), "parse, 2 s; draw, 1 s");
        assert_eq!(said(words, "Tried:"), "a cache");
        assert_eq!(said(words, "Wish:"), "not reached: 3 s, 1 s");
        assert!(nothing("Nothing worth it") && !nothing("parse, 2 s"));
    }

    #[test]
    fn two_small_parts_end_it() {
        let mut task = json!({"kind": "speed", "message": "x\nLeft: parse, 2 s"});
        judged(&mut task, "");
        judged(&mut task, ""); // Judged again, as it could not land.
        assert!(landed(&mut task));
        judged(&mut task, "");
        assert!(!landed(&mut task));
    }
}
