//! The project's settings.

use regex::Regex;
use serde_json::{Map, Value};
use std::fs::{self};
use std::path::Path;
use crate::{stop, Result};
use super::*;

pub const CONFIG: &str = ".agent.toml";

/// `name = value` lines. Only known names with values of the right type.
pub fn parse_config(text: &str) -> Result<Map<String, Value>> {
    let mut found = Map::new();
    let defaults = Config::default();
    for (number, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (name, value) = line.split_once('=').unwrap_or((line, ""));
        let (name, value) = (name.trim(), value.trim());
        let value = match value {
            "true" => Some(Value::Bool(true)),
            "false" => Some(Value::Bool(false)),
            _ => literal(&mut value.chars().peekable(), true),
        };
        match value.filter(|value| defaults.takes(name, value)) {
            Some(value) => {
                if let Some(style) = value.as_str().filter(|_| name == "style") {
                    if let Err(why) = Regex::new(style) {
                        return stop(format!("{CONFIG} line {}: invalid style regex: {why}", number + 1));
                    }
                }
                found.insert(name.to_string(), value);
            }
            None => {
                let known = "check, quick, again, daily, style, workers, timeout_minutes, direct, seen, queue, cache_gb, main";
                return stop(format!("{CONFIG} line {} is wrong: {line}\nIt knows: {known}", number + 1));
            }
        }
    }
    Ok(found)
}

pub fn read_config(file: &Path) -> Result<Map<String, Value>> {
    if file.is_file() {
        parse_config(&decode(&fs::read(file)?))
    } else {
        Ok(Map::new())
    }
}

/// The settings, defaults filled in.
#[derive(Clone, Debug)]
pub struct Config {
    pub check: String,
    pub quick: String,
    pub again: String,
    pub daily: String,
    pub style: Option<Regex>,
    pub workers: i64,
    pub timeout_minutes: i64,
    pub direct: Vec<String>,
    pub seen: Vec<String>,
    pub queue: bool,
    pub cache_gb: i64,
    pub main: String,
}

impl Default for Config {
    fn default() -> Config {
        Config { check: String::new(), quick: String::new(), again: String::new(), daily: String::new(), style: None, workers: 4, timeout_minutes: 30, direct: Vec::new(), seen: Vec::new(), queue: false, cache_gb: -1, main: String::new() }
    }
}

impl Config {
    /// Whether the value is of the type this name has.
    fn takes(&self, name: &str, value: &Value) -> bool {
        match name {
            "check" | "quick" | "again" | "daily" | "style" | "main" => value.is_string(),
            "workers" | "timeout_minutes" | "cache_gb" => value.is_i64(),
            "direct" | "seen" => value.is_array(),
            "queue" => value.is_boolean(),
            _ => false,
        }
    }

    /// `{**config, **found}` with what `parse_config` found.
    pub fn with(self, found: &Map<String, Value>) -> Config {
        let words = |key: &str, old: Vec<String>| match found.get(key).and_then(Value::as_array) {
        Some(list) => list.iter().map(|each| each.as_str().map_or_else(|| each.to_string(), String::from)).collect(),
        None => old,
    };
    let string = |key: &str, old: String| found.get(key).and_then(Value::as_str).map_or(old, String::from);
    let number = |key: &str, old: i64| found.get(key).and_then(Value::as_i64).unwrap_or(old);
    Config {
        check: string("check", self.check),
        quick: string("quick", self.quick),
        again: string("again", self.again),
        daily: string("daily", self.daily),
        style: found.get("style").and_then(Value::as_str).map(|style| Regex::new(style).expect("a parsed style regex")).or(self.style),
        workers: number("workers", self.workers),
        timeout_minutes: number("timeout_minutes", self.timeout_minutes),
        direct: words("direct", self.direct),
        seen: words("seen", self.seen),
        queue: found.get("queue").and_then(Value::as_bool).unwrap_or(self.queue),
        cache_gb: number("cache_gb", self.cache_gb),
        main: string("main", self.main),
    }
    }
}
