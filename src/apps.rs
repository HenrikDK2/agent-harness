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

/// The app that a caller belongs to: the topmost process above it that is still of the same control group (a desktop or
/// a service manager stands outside it) and is not a shell that leads a terminal (what runs in that shell is the app).
fn of(caller: i32) -> Option<i32> {
    let space = |pid: &str| fs::read_link(format!("/proc/{pid}/ns/pid")).ok();
    let told = || {
        if space(&caller.to_string())? != space("self")? {
            return None;
        }
        let own = group(caller)?;
        let (mut top, mut parent) = (caller, process(caller)?.parent);
        // Never as far up as the first process.
        while parent > 1 {
            let found = process(parent)?;
            if group(parent)? != own || (found.session == parent && found.terminal != 0) {
                break;
            }
            top = parent;
            parent = found.parent;
        }
        Some(top)
    };
    // Where that cannot be told for sure: the leader of its session.
    told().or_else(|| process(caller).map(|found| found.session).filter(|&leader| leader > 0))
}

#[derive(Default)]
pub struct Apps {
    held: Vec<(i32, u64, OwnedFd)>,
}

impl Apps {
    /// Holds the app of this caller, once.
    pub fn saw(&mut self, caller: i32) {
        let Some(app) = of(caller) else { return };
        let Some(found) = process(app) else { return };
        if self.held.iter().any(|(pid, start, _)| *pid == app && *start == found.start) {
            return;
        }
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, app, 0) };
        if fd >= 0 {
            self.held.push((app, found.start, unsafe { OwnedFd::from_raw_fd(fd as RawFd) }));
        }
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
        before > 0 && self.held.is_empty()
    }

    pub fn any(&self) -> bool {
        !self.held.is_empty()
    }
}
