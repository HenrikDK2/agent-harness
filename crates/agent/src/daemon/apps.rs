//! The agents' apps that have asked something: the daemon ends shortly after the last of them has ended. The kernel
//! tells of each end through a pidfd; nothing is looked at again. No app is known by its name.

use std::fs;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};

struct Process {
    parent: i32,
    session: i32,
    terminal: i32,
    start: u64,
}

fn process(pid: i32) -> Option<Process> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let fields: Vec<&str> = stat.rsplit_once(')')?.1.split_ascii_whitespace().collect();
    let number = |at: usize| fields.get(at)?.parse::<i64>().ok();
    Some(Process { parent: number(1)? as i32, session: number(3)? as i32, terminal: number(4)? as i32, start: number(19)? as u64 })
}

fn group(pid: i32) -> Option<String> {
    fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()
}

/// A process that was climbed through: its pid and start time, its control group and the app above it. A caller's
/// shell is new every time, but what stands above that shell is not.
struct Passed {
    pid: i32,
    start: u64,
    group: String,
    app: i32,
}

/// The most that are remembered: the oldest go first.
const PASSED: usize = 64;

/// The app that a caller belongs to: the topmost process above it that is still of the same control group (a desktop or
/// a service manager stands outside it) and is not a shell that leads a terminal (what runs in that shell is the app).
/// Nothing when the climb reaches one that was passed before: its app is held already. What is new is added to `passed`.
fn of(caller: i32, held: &[Passed], passed: &mut Vec<Passed>) -> Option<i32> {
    let space = |pid: &str| fs::read_link(format!("/proc/{pid}/ns/pid")).ok();
    let mut told = || {
        if space(&caller.to_string())? != space("self")? {
            return None;
        }
        let own = group(caller)?;
        let (mut top, mut parent) = (caller, process(caller)?.parent);
        let mut climbed = Vec::new();
        // Never as far up as the first process.
        while parent > 1 {
            let found = process(parent)?;
            if held.iter().any(|one| one.pid == parent && one.start == found.start && one.group == own) {
                return Some(None);
            }
            if group(parent)? != own || (found.session == parent && found.terminal != 0) {
                break;
            }
            climbed.push((parent, found.start));
            top = parent;
            parent = found.parent;
        }
        passed.extend(climbed.into_iter().map(|(pid, start)| Passed { pid, start, group: own.clone(), app: top }));
        Some(Some(top))
    };
    // Where that cannot be told for sure: the leader of its session.
    told().unwrap_or_else(|| process(caller).map(|found| found.session).filter(|&leader| leader > 0))
}

#[derive(Default)]
pub struct Apps {
    held: Vec<(i32, u64, OwnedFd)>,
    passed: Vec<Passed>,
}

impl Apps {
    /// Holds the app of this caller, once.
    pub fn saw(&mut self, caller: i32) {
        let mut passed = Vec::new();
        let Some(app) = of(caller, &self.passed, &mut passed) else { return };
        let Some(found) = process(app) else { return };
        if !self.held.iter().any(|(pid, start, _)| *pid == app && *start == found.start) {
            let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, app, 0) };
            if fd < 0 {
                return;
            }
            self.held.push((app, found.start, unsafe { OwnedFd::from_raw_fd(fd as RawFd) }));
        }
        self.passed.append(&mut passed);
        self.passed.drain(..self.passed.len().saturating_sub(PASSED));
    }

    pub fn waits(&self) -> impl Iterator<Item = RawFd> + '_ {
        self.held.iter().map(|(_, _, fd)| fd.as_raw_fd())
    }

    /// Lets go of those whose wait says that they ended. True when that was the last of them.
    pub fn ended(&mut self, waits: &[libc::pollfd]) -> bool {
        let before = self.held.len();
        let mut at = 0;
        self.held.retain(|_| {
            at += 1;
            waits[at - 1].revents == 0
        });
        self.passed.retain(|one| self.held.iter().any(|(app, _, _)| *app == one.app));
        before > 0 && self.held.is_empty()
    }

    pub fn any(&self) -> bool {
        !self.held.is_empty()
    }
}
