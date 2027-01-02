//! Shell commands: reading files by hand, and what no agent may run.

use super::project::{book, caches, checkout_of, child, parent};
use super::{is_space, is_word, join, real, WORDS};
use crate::json::Value;
use crate::room;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

// ---------------------------------------------------------------- reading files by hand

fn ends_word(rest: &str) -> bool {
    !rest.chars().next().is_some_and(is_word)
}

/// Where `word` stands with no letter before it.
fn starts<'a>(text: &'a str, word: &'a str) -> impl Iterator<Item = usize> + 'a {
    text.match_indices(word).map(|(at, _)| at).filter(|&at| ends_word_before(&text[..at]))
}

fn ends_word_before(before: &str) -> bool {
    !before.chars().next_back().is_some_and(is_word)
}

fn has_word(text: &str, word: &str) -> bool {
    starts(text, word).any(|at| ends_word(&text[at + word.len()..]))
}

fn python_reads(code: &str) -> bool {
    ["os.walk", "glob.glob", "inspect.getsource"].iter().any(|name| starts(code, name).next().is_some())
        || starts(code, "open").any(|at| code[at + 4..].trim_start_matches(is_space).starts_with('('))
}

/// The words of a command as `shlex.split` takes them. Nothing where a quote or a backslash is left open.
fn split(command: &str) -> Option<Vec<String>> {
    let blank = |c: char| matches!(c, ' ' | '\t' | '\r' | '\n');
    let mut words = Vec::new();
    let mut rest = command.chars();
    while let Some(first) = rest.by_ref().find(|&c| !blank(c)) {
        let mut word = String::new();
        let mut next = Some(first);
        while let Some(c) = next.filter(|&c| !blank(c)) {
            match c {
                '\'' => loop {
                    match rest.next()? {
                        '\'' => break,
                        c => word.push(c),
                    }
                },
                '"' => loop {
                    match rest.next()? {
                        '"' => break,
                        '\\' => {
                            let c = rest.next()?;
                            if c != '"' && c != '\\' {
                                word.push('\\');
                            }
                            word.push(c);
                        }
                        c => word.push(c),
                    }
                },
                '\\' => word.push(rest.next()?),
                c => word.push(c),
            }
            next = rest.next();
        }
        words.push(word);
    }
    Some(words)
}

/// The commands between `&&`, `||` and `;`.
fn segments(command: &str) -> Vec<&str> {
    let text = command.as_bytes();
    let mut found = Vec::new();
    let (mut from, mut at) = (0, 0);
    while at < text.len() {
        let size = match text[at..] {
            [b'&', b'&', ..] | [b'|', b'|', ..] => 2,
            [b';', ..] => 1,
            _ => 0,
        };
        if size == 0 {
            at += 1;
            continue;
        }
        let part = command[from..at].trim_end_matches(is_space);
        found.push(if from > 0 { part.trim_start_matches(is_space) } else { part });
        at += size;
        from = at;
    }
    let last = &command[from..];
    found.push(if from > 0 { last.trim_start_matches(is_space) } else { last });
    found
}

/// The command with `agent read` for each plain `cat FILE...`, which does the same: refusing it costs a call of the model.
pub(super) fn read_instead(command: &str) -> Option<String> {
    raw_reader(command)?;
    let plain = |word: &str| !word.starts_with('-') && word.chars().all(|c| c.is_ascii_alphanumeric() || "_./~+@-".contains(c));
    let mut new = command.to_string();
    for segment in segments(command).iter().rev() {
        let mut words = segment.split_whitespace();
        if words.next() == Some("cat") && !segment.contains('|') && words.clone().next().is_some() && words.all(plain) {
            let at = segment.as_ptr() as usize - command.as_ptr() as usize + segment.len() - segment.trim_start().len();
            new.replace_range(at..at + 3, "agent read");
        }
    }
    (raw_reader(&new).is_none() && new != command).then_some(new)
}

/// Why a command that reads or searches files by hand is refused, or nothing.
pub(super) fn raw_reader(command: &str) -> Option<String> {
    let known = WORDS.iter().any(|&word| word != "git" && word != "rm" && has_word(command, word));
    if !known || command.contains(['>', '<', '`', '\n']) || command.contains("$(") {
        return None;
    }
    let inline = ["python", "python3"].iter().any(|name| {
        starts(command, name).any(|at| {
            let rest = &command[at + name.len()..];
            ends_word(rest) && rest.match_indices("-c").any(|(at, _)| ends_word(&rest[at + 2..]))
        })
    });
    if inline && python_reads(command) {
        return Some("Use 'agent files/find/read' instead of Python file/source readers.".into());
    }
    for segment in segments(command) {
        if segment.is_empty() || segment.contains('|') {
            continue;
        }
        let Some(words) = split(segment) else { continue };
        let assigns = |word: &String| {
            let Some((key, _)) = word.split_once('=') else { return false };
            !word.starts_with('-') && key.starts_with(|c: char| c.is_alphabetic() || c == '_') && key.chars().all(|c| c.is_alphanumeric() || c == '_')
        };
        let at = words.iter().take_while(|word| assigns(word)).count();
        let Some(program) = words.get(at) else { continue };
        let program = program.rsplit('/').next().unwrap_or_default();
        let rest = &words[at + 1..];
        let flag = |letters: &[char]| rest.iter().any(|word| word.starts_with('-') && !word.starts_with("--") && word.contains(letters));
        match program {
            "git" => {
                let mut at = 0;
                while at < rest.len() {
                    if (rest[at] == "-C" || rest[at] == "-c") && at + 1 < rest.len() {
                        at += 2;
                    } else if rest[at].starts_with('-') {
                        at += 1;
                    } else {
                        break;
                    }
                }
                if rest.get(at).is_some_and(|word| word == "grep") {
                    return Some("Use 'agent find REGEX [PATH...]' instead of raw 'git grep'.".into());
                }
            }
            "grep" | "egrep" | "fgrep" | "rg" | "ag" | "ack" => return Some(format!("Use 'agent find REGEX [PATH...]' instead of raw '{program}'.")),
            "cat" | "head" | "tail" | "nl" | "bat" | "batcat" => {
                let follows = program == "tail" && (rest.iter().any(|word| word == "--follow") || flag(&['f', 'F']));
                if !follows {
                    return Some(format!("Use 'agent read FILE [START-END]' (or 'agent outline FILE') instead of raw '{program}'."));
                }
            }
            "python" | "python3" => {
                let code = rest.iter().position(|word| word == "-c").and_then(|at| rest.get(at + 1));
                if code.is_some_and(|code| python_reads(code)) {
                    return Some("Use 'agent files/find/read' instead of Python file/source readers.".into());
                }
            }
            "sed" | "gsed" => {
                let quiet = rest.iter().any(|word| word == "--quiet" || word == "--silent") || flag(&['n']);
                let writes = rest.iter().any(|word| word.starts_with("-i") || word.starts_with("--in-place"));
                if quiet && !writes {
                    return Some(format!("Use 'agent read FILE START-END' instead of raw '{program} -n'."));
                }
            }
            _ => {}
        }
    }
    None
}

// ---------------------------------------------------------------- commands that are never run

/// In a worker's copy: nothing of what the user wants only the feel of is matched or copied.
fn in_a_copy(command: &str, folder: &Path, copies: &Path) -> Option<Vec<u8>> {
    let top = folder.ancestors().find(|each| {
        let number = each.file_name().is_some_and(|name| name.as_bytes().iter().all(u8::is_ascii_digit));
        number && *each != copies && each.starts_with(copies)
    })?;
    let link = fs::read(join(top, ".git")).ok()?;
    if let Some(why) = shared_pile(command).or_else(|| lost_at_boot(command)) {
        return Some(why.as_bytes().to_vec());
    }
    let named = &link[memchr::memmem::find(&link, b"gitdir: ")? + 8..];
    let named = named[..memchr::memmem::find(named, b"gitdir: ").unwrap_or(named.len())].trim_ascii();
    let book = book(&join(&parent(&parent(&child(Path::new("."), named))), "agent/tasks.json"))?;
    let names: Vec<&[u8]> = match book.get("feel")? {
        Value::Obj(pairs) => pairs.iter().map(|(name, _)| name.as_slice()).collect(),
        Value::Arr(items) => items.iter().filter_map(Value::str).collect(),
        _ => return None,
    };
    if keeps(command) {
        return None;
    }
    let feel: Vec<&[u8]> = names.into_iter().filter(|name| name.is_empty() || memchr::memmem::find(command.as_bytes(), name).is_some()).collect();
    if feel.is_empty() {
        return None;
    }
    let feel = feel.join(b", ".as_slice());
    Some([b"The user wants only the feel of ".as_slice(), &feel, b": nobody matches, compares with or copies it. The words of your task say what it has to be like."].concat())
}

/// All copies have one stash together: what one worker puts there, another one takes.
pub(super) fn shared_pile(command: &str) -> Option<&'static str> {
    let inner = crate::rules::commands(command, 0).map(|(all, _)| all).unwrap_or_default();
    let inner = inner.iter().map(|each| crate::rules::without_wrappers(crate::rules::bare(each)).iter().map(|word| word.1.clone().unwrap_or_else(|| word.0.clone())).collect::<Vec<String>>());
    begins(command).into_iter().map(|found| split(found).unwrap_or_default()).chain(inner).any(|words| {
        let mut rest = words.iter().skip(1).map(String::as_str);
        let mut verb = rest.next();
        while let Some(option) = verb.filter(|word| word.starts_with('-')) {
            if option == "-C" || option == "-c" {
                rest.next();
            }
            verb = rest.next();
        }
        words.first().is_some_and(|word| word == "git") && verb == Some("stash") && !matches!(rest.next(), Some("list" | "show"))
    })
    .then_some("All workers share one `git stash`, so another one would get your changes, or you theirs. Put them aside as a commit in your copy (git commit -am aside), or as a file: git diff > $TMPDIR/aside.patch")
}

/// What is written straight into /tmp is gone when the computer starts again.
fn lost_at_boot(command: &str) -> Option<&'static str> {
    let bytes = command.as_bytes();
    memchr::memmem::find_iter(bytes, b"/tmp/").any(|at| {
        // Not /var/tmp, and not where an app or the harness itself keeps something.
        let before = command.get(..at).unwrap_or_default();
        let own = before.ends_with(|c: char| is_word(c) || matches!(c, '/' | '.' | '}')) || command[at..].starts_with("/tmp/agent-");
        let before = before.trim_end_matches(['\'', '"']).trim_end_matches(is_space);
        let word = before.rsplit(|c| is_space(c) || matches!(c, ';' | '&' | '|')).next().unwrap_or_default();
        !own && (before.ends_with('>') || matches!(word, "tee" | "mkdir" | "-p" | "-o" | "--output" | "--out" | "touch" | "-a"))
    })
    .then_some("/tmp is emptied when the computer starts, and this would be lost. Write it to $TMPDIR instead, which is yours until your bundle is over.")
}

/// Whether the command only saves or moves files with git.
fn keeps(command: &str) -> bool {
    let mut rest = command.trim_start_matches(is_space);
    if let Some(after) = rest.strip_prefix("cd ") {
        let cut = after.find(is_space).unwrap_or(after.len());
        if let Some(after) = after[cut..].strip_prefix(" && ").filter(|_| cut > 0) {
            rest = after;
        }
    }
    let Some(rest) = rest.strip_prefix("git ") else { return false };
    ["add", "rm", "mv", "commit"].iter().any(|verb| rest.strip_prefix(verb).is_some_and(ends_word))
}

/// The folder that a command begins with going to.
fn goes_to(command: &str) -> Option<&str> {
    let rest = command.trim_start_matches(is_space).strip_prefix("cd")?;
    let target = rest.trim_start_matches(is_space);
    if target.len() == rest.len() {
        return None;
    }
    let cut = target.find(|c| is_space(c) || matches!(c, ';' | '&' | '|')).unwrap_or(target.len());
    (cut > 0).then(|| &target[..cut])
}

/// Whether a word is "-", letters, and among them one of these.
fn short_flag(word: &str, letters: &[char]) -> bool {
    word.strip_prefix('-').is_some_and(|rest| rest.chars().take_while(|&c| is_word(c)).any(|c| letters.contains(&c)))
}

/// Whether the command takes this name from `mktemp`.
fn made_here(command: &str, name: &str) -> bool {
    command.char_indices().any(|(at, _)| {
        let before = command[..at].chars().next_back().is_some_and(is_word);
        let after = command[at..].chars().next().is_some_and(is_word);
        before != after
            && command[at..].strip_prefix(name).and_then(|rest| rest.strip_prefix('=')).is_some_and(|rest| rest.strip_prefix('"').unwrap_or(rest).starts_with("$(mktemp"))
    })
}

/// Each `git` or `rm` that a command begins a part with, up to the end of that part. A part begins the command, follows
/// `;`, `&`, `|`, `(` or a line end, or follows `then`, `do` or `else`; names set for it may stand in front.
/// Written out, as a pattern takes longer to build than the whole guard takes.
fn begins(command: &str) -> Vec<&str> {
    let spaces = |at: usize| command.len() - at - command[at..].trim_start_matches(is_space).len();
    // The part that begins after `at`: where it starts and ends.
    let part = |mut at: usize| {
        at += spaces(at);
        loop {
            let rest = &command[at..];
            let name = rest.find(|c| !is_word(c)).unwrap_or(rest.len());
            if !rest.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') || !rest[name..].starts_with('=') {
                break;
            }
            let value = rest.find(is_space)?;
            at += value + spaces(at + value);
        }
        let rest = &command[at..];
        let word = ["git", "rm"].into_iter().find(|word| rest.strip_prefix(word).is_some_and(|after| after.starts_with(is_space)))?;
        let after = at + word.len() + command[at + word.len()..].chars().next()?.len_utf8();
        let end = command[after..].find([';', '&', '|', '\n', ')']).map_or(command.len(), |end| after + end);
        Some((at, end))
    };
    let mut found = Vec::new();
    let mut from = 0;
    for (at, c) in command.char_indices() {
        if at < from {
            continue;
        }
        let mut next = if at == 0 { part(0) } else { None };
        if next.is_none() && matches!(c, ';' | '&' | '|' | '\n' | '(') {
            next = part(at + 1);
        }
        if next.is_none() && ends_word_before(&command[..at]) {
            let keyword = ["then", "do", "else"].into_iter().find(|word| command[at..].strip_prefix(word).is_some_and(|after| after.starts_with(is_space)));
            next = keyword.and_then(|word| part(at + word.len()));
        }
        if let Some((start, end)) = next {
            found.push(&command[start..end]);
            from = end;
        }
    }
    found
}

/// Why this command is refused, or nothing.
pub(super) fn refuse_command(command: &str, folder: &Path) -> Option<Vec<u8>> {
    let copies = real(&caches().join("agent-harness"));
    let into = goes_to(command).map(|to| child(folder, to.trim_matches(['\'', '"']).as_bytes()));
    if let Some(why) = in_a_copy(command, &real(into.as_deref().unwrap_or(folder)), &copies) {
        return Some(why);
    }
    for found in begins(command) {
        let Some(mut words) = split(found) else { continue };
        if words.first().is_some_and(|word| word == "rm") {
            let wide: Vec<&str> = words[1..].iter().map(String::as_str).filter(|word| !word.starts_with('-') && (word.contains(['*', '?']) || word.starts_with('$'))).collect();
            let own = wide.iter().all(|word| {
                let name = word.trim_matches(['$', '{', '}']).split('/').next().unwrap_or_default().trim_matches('}');
                made_here(command, name)
            });
            if !wide.is_empty() && !own && words.iter().any(|word| short_flag(word, &['r', 'R']) || word.starts_with("--recursive")) {
                return Some(format!("Never `rm -r` on a wildcard or a variable ({}): one wrong value deletes everything. Look at what is there, then name each folder.", wide.join(" ")).into_bytes());
            }
            continue;
        }
        let mut at = folder.to_path_buf();
        while words.len() > 1 && words[1].starts_with('-') {
            if words[1] == "-C" && words.len() > 2 {
                at = child(folder, words[2].as_bytes());
            }
            let end = if words[1] == "-C" || words[1] == "-c" { 3 } else { 2 };
            words.drain(1..end.min(words.len()));
        }
        let verb = words.get(1).map_or("", String::as_str);
        let rest = &words[words.len().min(2)..];
        let any = |test: &dyn Fn(&str) -> bool| rest.iter().any(|word| test(word));
        let forced = |word: &str| short_flag(word, &['f']) || word.starts_with("--force");
        if verb == "push" && any(&|word| forced(word) || word.starts_with('+')) {
            return Some(b"Never a forced push: it deletes what others pushed. Bring in what is there and push normally.".to_vec());
        }
        if verb == "stash" && real(&at).starts_with(&copies) {
            if let Some(why) = shared_pile(found) {
                return Some(why.as_bytes().to_vec());
            }
        }
        if checkout_of(&real(&at), &copies).is_none() {
            continue;
        }
        let has = |name: &str| any(&|word| word == name);
        // The files are read-only in the room, but what is stashed is not.
        if verb == "stash" && rest.first().is_some_and(|word| word == "drop" || word == "clear") {
            return Some(format!("`git stash {}` here throws away saved work of the user and of others. Leave it, and work in your own copy: agent task", rest[0]).into_bytes());
        }
        let wipes = match verb {
            "stash" => rest.first().is_none_or(|word| word != "list" && word != "show"),
            "reset" => has("--hard"),
            "clean" => any(&forced),
            "checkout" => has(".") || has("-f") || has("--force"),
            "restore" => has(".") && !has("--staged"),
            _ => false,
        };
        // Elsewhere the files cannot be written at all.
        if wipes && !room::walls() {
            return Some(format!("`git {verb}` here takes away unsaved work of the user and of others. Name the one file that is yours, or work in your own copy: agent task").into_bytes());
        }
    }
    None
}
