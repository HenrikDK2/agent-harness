//! The watch of one room for the whole check.

use crate::waste;
use std::collections::HashSet;
use std::fs::{self};
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use super::places::{text, words_of};
use super::processes::{all_below, kill_below, signal};
use super::words::{parts, plain, toml_string};

/// Looked at first after this long, then once a second: nothing for shorter commands.
const FIRST_LOOK: Duration = Duration::from_millis(200);

pub(super) const LOOK: Duration = Duration::from_secs(1);

/// What one look at a room's processes knows.
pub struct Watched {
    /// The process that made the room.
    pub pid: i32,
    /// Whose processes are the worker's. Where the room serves `agent task` itself, that one is not below it.
    pub(super) top: i32,
    pub(super) slots: PathBuf,
    pub(super) checkout: PathBuf,
    pub(super) gitdir: PathBuf,
    /// Whether a subagent made the room: then the checkout counts like a copy.
    pub(super) agent: bool,
    pub(super) seen: HashSet<(usize, usize)>,
    /// When to look next.
    pub at: Instant,
}

impl Watched {
    pub fn new(pid: i32, gitdir: &Path, slots: PathBuf) -> Watched {
        let checkout = gitdir.parent().unwrap_or(gitdir).to_path_buf();
        let agent = words_of(format!("/proc/{pid}/cmdline")).get(4).is_some_and(|agent| !agent.is_empty());
        Watched { pid, top: pid, slots, checkout, gitdir: gitdir.to_path_buf(), agent, seen: HashSet::new(), at: Instant::now() + FIRST_LOOK }
    }

    /// The project's whole check or daily command, when a process of the room in a worker's copy runs it: the builder
    /// runs it once for all that waits. In the same pass, what costs too much, there or in a subagent's checkout.
    pub(super) fn whole_check(&mut self) -> Option<String> {
        let settings = text(self.checkout.join(".agent.toml"));
        let mut wasted = None;
        for pid in all_below(self.top) {
            let Ok(at) = fs::read_link(format!("/proc/{pid}/cwd")) else { continue };
            let number = at.strip_prefix(&self.slots).ok().and_then(|rest| rest.components().next()).map(|first| first.as_os_str().to_string_lossy().into_owned());
            let number = number.filter(|number| !number.is_empty() && number.bytes().all(|c| c.is_ascii_digit()));
            let copy = number.is_some();
            let top = match number {
                Some(number) => self.slots.join(number),
                None if self.agent && at.starts_with(&self.checkout) => self.checkout.clone(),
                None => continue,
            };
            let words: Vec<String> = words_of(format!("/proc/{pid}/cmdline")).iter().map(|word| String::from_utf8_lossy(word).into_owned()).collect();
            if words.is_empty() {
                continue;
            }
            let ran = plain(&words, &at, &[&top, &self.checkout]);
            if wasted.is_none() {
                wasted = waste::sentence(&ran, &at, &top, &self.gitdir, true);
            }
            if !copy {
                continue;
            }
            for (which, name) in ["check", "daily"].into_iter().enumerate() {
                let said = toml_string(&settings, name).unwrap_or_default();
                let (whole, files) = said.split_once("{files}").map_or((said.as_str(), false), |(whole, _)| (whole, true));
                let wanted = parts(whole);
                for (index, part) in wanted.iter().enumerate() {
                    let part = plain(part, &top, &[&top]);
                    if ran == part || (files || name == "daily") && ran.starts_with(&part) {
                        self.seen.insert((which, index));
                    }
                }
                if !wanted.is_empty() && (0..wanted.len()).all(|index| self.seen.contains(&(which, index))) {
                    return Some(format!(
                        "`{}` is the whole check. The builder runs it once for all work that waits, so never run it yourself. Try only what you changed: one test, one crate, one page. \
                         You want its list of what is slow or wrong? The last ones are in .git/agent/logs/check-*.log of the main checkout. Your task is the check itself? Then make it your proof: agent task proof ID \"COMMAND\"",
                        whole.trim()
                    ));
                }
            }
        }
        wasted
    }

    /// The daemon's look. What it finds, the room is told why and then ended: killed from here, so that a command that
    /// stops the room's own process holds nothing up.
    pub fn look(&mut self, mut to: &UnixStream) -> bool {
        self.at = Instant::now() + LOOK;
        let Some(why) = self.whole_check() else { return false };
        let _ = to.write_all(why.as_bytes());
        kill_below(self.pid);
        signal(self.pid, libc::SIGCONT);
        true
    }
}
