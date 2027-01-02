//! The words of a command line, as the guard reads them to know a build, a test or the check.

use super::places::real;
use std::path::Path;


/// The commands that a check is made of, each as words. What the shell does by itself is never seen as a process.
pub fn parts(command: &str) -> Vec<Vec<String>> {
    let mut found = Vec::new();
    for part in command.replace("&&", "\n").replace("||", "\n").split([';', '|', '\n', '(', ')']) {
        let Some(mut words) = shell_words(part) else { continue };
        let assigns = |word: &String| word.split_once('=').is_some_and(|(name, _)| !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_'));
        let skip = words.iter().take_while(|word| assigns(word)).count();
        words.drain(..skip);
        if words.first().is_some_and(|word| !["cd", "export", "set", "true", "false", ":", "test", "[", "echo"].contains(&word.as_str())) {
            found.push(words);
        }
    }
    found
}

/// Words as a shell reads quotes and backslashes, or nothing where a quote is left open.
fn shell_words(line: &str) -> Option<Vec<String>> {
    let mut found = Vec::new();
    let mut word: Option<String> = None;
    let mut letters = line.chars();
    while let Some(c) = letters.next() {
        match c {
            ' ' | '\t' | '\r' | '\n' => found.extend(word.take()),
            '\'' => loop {
                match letters.next()? {
                    '\'' => break,
                    c => word.get_or_insert_default().push(c),
                }
            },
            '"' => {
                word.get_or_insert_default();
                loop {
                    match letters.next()? {
                        '"' => break,
                        '\\' => {
                            let next = letters.next()?;
                            if !['"', '\\'].contains(&next) {
                                word.get_or_insert_default().push('\\');
                            }
                            word.get_or_insert_default().push(next);
                        }
                        c => word.get_or_insert_default().push(c),
                    }
                }
            }
            '\\' => word.get_or_insert_default().push(letters.next()?),
            c => word.get_or_insert_default().push(c),
        }
    }
    found.extend(word);
    Some(found)
}

/// A command without the interpreters in front of it, and each file of the project named from its top.
pub fn plain(words: &[String], at: &Path, tops: &[&Path]) -> Vec<String> {
    let base = |word: &str| word.rsplit('/').next().unwrap_or_default().to_string();
    let interpreter = |word: &str| {
        let name = base(word);
        ["sh", "bash", "dash", "zsh", "fish", "node", "ruby", "perl", "env", "nice", "time", "timeout", "stdbuf", "setsid", "nohup"].contains(&name.as_str())
            || name.strip_prefix("python").is_some_and(|rest| rest.chars().all(|c| c.is_ascii_digit() || c == '.'))
    };
    let option = |word: &str| {
        let number = word.strip_suffix(['s', 'm', 'h', 'd']).unwrap_or(word);
        let assigns = word.split_once('=').is_some_and(|(name, _)| !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_'));
        word.starts_with('-') || assigns || !number.is_empty() && number.bytes().all(|c| c.is_ascii_digit())
    };
    let mut first = 0;
    while first + 1 < words.len() && interpreter(&words[first]) {
        first += 1;
        while first + 1 < words.len() && option(&words[first]) {
            first += 1;
        }
    }
    let name = |(number, word): (usize, &String)| {
        let path = real(&at.join(word));
        let inside = tops.iter().find_map(|top| path.strip_prefix(top).ok().filter(|rest| !rest.as_os_str().is_empty() && path.is_file()));
        match inside {
            Some(rest) => rest.to_string_lossy().into_owned(),
            None if number > 0 => word.clone(),
            None => base(word),
        }
    };
    words.iter().skip(first).enumerate().map(name).collect()
}

/// A string at the top of a TOML file, in any of its four forms.
pub fn toml_string(said: &str, key: &str) -> Option<String> {
    let mut rest = said;
    while !rest.is_empty() {
        let line = rest.split('\n').next().unwrap_or_default();
        if line.trim_start().starts_with('[') {
            break;
        }
        let value = line.split_once('=').filter(|(name, _)| name.trim().trim_matches(['"', '\'']) == key);
        let Some((name, _)) = value else {
            // Over a string of many lines, so that nothing in it is taken for a key.
            let open = line.split_once('=').map(|(_, value)| value.trim_start()).and_then(|value| ["\"\"\"", "'''"].into_iter().find(|mark| value.starts_with(mark)));
            let skip = open.and_then(|mark| {
                let from = rest.find(mark)? + 3;
                Some(from + rest[from..].find(mark)? + 3)
            });
            rest = &rest[skip.unwrap_or_else(|| (line.len() + 1).min(rest.len()))..];
            continue;
        };
        let value = rest[name.len() + 1..].trim_start_matches([' ', '\t']);
        let (mark, escapes) = [("\"\"\"", true), ("'''", false), ("\"", true), ("'", false)].into_iter().find(|(mark, _)| value.starts_with(mark))?;
        let mut body = &value[mark.len()..];
        if mark.len() == 3 {
            body = body.strip_prefix('\n').unwrap_or(body);
        }
        let mut out = String::new();
        let mut letters = body.char_indices();
        while let Some((at, c)) = letters.next() {
            if body[at..].starts_with(mark) {
                return Some(out);
            }
            if c != '\\' || !escapes {
                out.push(c);
                continue;
            }
            match letters.next()?.1 {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                // At the end of a line: the break and what is blank after it go.
                '\n' => {
                    while letters.clone().next().is_some_and(|(_, c)| c.is_whitespace()) {
                        letters.next();
                    }
                }
                c => out.push(c),
            }
        }
        return None;
    }
    None
}
