//! One local page with every result: what was asked, before, after and the verdict.

use serde_json::Value;
use std::fs;

use super::repo::{os, short, Fields, Repo};
use super::Result;

const HEAD: &str = r#"<!doctype html><meta charset="utf-8"><meta http-equiv="refresh" content="60"><title>Results</title>
<style>body{font:16px system-ui;max-width:1400px;margin:2rem auto;padding:0 1rem;background:#16181b;color:#e8e6e1}h2{font-size:1.1rem}
section{border-top:1px solid #3a3d42;padding:1rem 0}figure{display:inline-block;width:32%;margin:0}img{width:100%}
b{color:#d9a441}.accepted{color:#6fbf73}small{color:#9a9a94}</style><h1>Results</h1>"#;

pub fn page(repo: &Repo, book: &Value) -> Result<()> {
    let mut tasks: Vec<&Value> = book.list("tasks").iter().collect();
    tasks.sort_by(|one, other| other.num("seen").total_cmp(&one.num("seen")));
    let mut parts = Vec::new();
    for task in tasks.into_iter().take(100).filter(|task| task.is("landed") || task.is("after")) {
        let pictures = |from: &str, key: &str| task.get(from).map_or_else(Vec::new, |from| from.strs(key));
        let groups = [("Wanted", task.strs("reference")), ("Before", pictures("before", "pictures")), ("After", pictures("after", "pictures"))];
        let views: String = groups
            .iter()
            .flat_map(|(label, group)| group.iter().map(move |picture| format!(r#"<figure><figcaption>{label}</figcaption><img loading="lazy" src="{}"></figure>"#, address(picture))))
            .collect();
        let why = match task.list("issues").last() {
            Some(last) => last.as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join("; "),
            None => task.str("message").to_string(),
        };
        let words = task.strs("words").first().map(|words| short(words, 200)).unwrap_or_default();
        parts.push(format!(
            "<section><h2>{}. {}</h2><p><b class={state}>{state}</b> {} <small>{}</small></p>{views}</section>",
            task.id(),
            escape(&words),
            escape(&why),
            task.strs("landed").join(" "),
            state = task.str("state"),
        ));
    }
    let summary = match book.str("summary") {
        "" => String::new(),
        said => format!("<section><h2>Latest summary</h2><p style=\"white-space:pre-wrap\">{}</p></section>\n", escape(said)),
    };
    let page = format!("{HEAD}{summary}{}", parts.join("\n"));
    fs::write(repo.home.join("results.html"), os(&page).as_encoded_bytes())?;
    Ok(())
}

/// `html.escape`
fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#x27;")
}

/// `Path.as_uri`
fn address(path: &str) -> String {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"_.-~/".contains(&b);
    let bytes = os(path);
    "file://".chars().map(String::from).chain(bytes.as_encoded_bytes().iter().map(|&b| if plain(b) { char::from(b).to_string() } else { format!("%{b:02X}") })).collect()
}
