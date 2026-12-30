//! The text an agent wrote beside its commands, counted from the file its own app writes. Nobody reads that text.
//! Only what was written since the task began is read, and nothing is guessed: an app without such a file is left out.

use std::fs::File;
use std::io;
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::sync::LazyLock;

use memchr::memmem;
use regex::Regex;
use serde_json::Value;

use super::repo::{days, Fields};

const BLOCK: u64 = 256 * 1024;
static STAMP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d+)-(\d+)-(\d+)T(\d+):(\d+):(\d+(?:\.\d+)?)(?:Z|([+-])(\d\d):?(\d\d))?$").expect("written here"));

/// The seconds of `2026-01-31T12:34:56.789Z`, or with `+01:00` in place of `Z`.
fn seconds(said: &str) -> Option<f64> {
    let found = STAMP.captures(said)?;
    let part = |at: usize| found.get(at).and_then(|part| part.as_str().parse::<i64>().ok()).unwrap_or(0);
    let offset = (part(8) * 3600 + part(9) * 60) * if found.get(7).is_some_and(|sign| sign.as_str() == "-") { -1 } else { 1 };
    let whole = days(part(1), part(2), part(3)) * 86400 + part(4) * 3600 + part(5) * 60 - offset;
    Some(whole as f64 + found[6].parse::<f64>().ok()?)
}

pub(crate) fn entry(line: &[u8]) -> Option<(f64, Value)> {
    let entry: Value = serde_json::from_slice(line).ok()?;
    Some((seconds(entry.get("timestamp")?.as_str()?)?, entry))
}

/// The end of a session file, back to a line older than this time. Read from the end, so an old session costs
/// no more than a new one.
pub(crate) fn written_since(file: &Path, since: f64) -> io::Result<Vec<u8>> {
    let notes = File::open(file)?;
    let mut start = notes.metadata()?.len();
    let mut data = Vec::new();
    while start > 0 {
        // Each time as much again as is there, so a long session is not copied block by block.
        let step = BLOCK.max(data.len() as u64).min(start);
        start -= step;
        let mut piece = vec![0; step as usize];
        notes.read_exact_at(&mut piece, start)?;
        piece.append(&mut data);
        data = piece;
        // The first line of this piece may be cut, so the second one tells.
        let mut first = data.splitn(3, |&c| c == b'\n').skip(1);
        if let (Some(line), Some(_)) = (first.next(), first.next()) {
            if entry(line).is_some_and(|(at, _)| at < since) {
                break;
            }
        }
    }
    Ok(data)
}

/// Tokens of text beside the commands, counted as four characters to a token.
pub fn spent(file: &Path, since: f64) -> io::Result<usize> {
    let data = written_since(file, since)?;
    // `Working.` is what a worker may say, so it is no talk.
    let talk = |each: &&Value| each.str("text").trim().trim_end_matches('.') != "Working";
    let length = |parts: &[Value], only_text: bool| parts.iter().filter(|each| !only_text || each.str("type") == "text").filter(talk).map(|each| each.str("text").chars().count()).sum::<usize>();
    let mut text = 0;
    // What an agent said has its app's word for it, so nothing else (most of a session) is read as JSON.
    let own = memmem::Finder::new("\"assistant\"");
    for (_, entry) in data.split(|&c| c == b'\n').filter(|line| own.find(line).is_some()).filter_map(entry).filter(|(at, _)| *at >= since) {
        let (message, payload) = (&entry["message"], &entry["payload"]);
        if entry.str("type") == "assistant" && message.is_object() {
            text += length(message.list("content"), true); // Claude
        } else if payload.str("type") == "message" && payload.str("role") == "assistant" {
            text += length(payload.list("content"), false); // Codex
        }
    }
    Ok(text / 4)
}
