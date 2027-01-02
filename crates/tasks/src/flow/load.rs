//! Whether this computer has room for one more worker. Little memory left makes everything crawl, and so do more builds
//! and tests than there are processors.

use std::fs;

use crate::repo::unlimited;
use crate::Caller;

/// So many may always run.
const ALWAYS: usize = 3;
/// Percent of the last minute in which all programs stood still for memory. The computer lagged at 5, with 29 % free.
const STARVED: f64 = 3.0;
/// Percent of the last five minutes in which some program waited for a processor: somebody waits more often than not.
const BUSY: f64 = 50.0;

/// The average that the kernel gives in a line of /proc/pressure, such as `some` and `avg300`.
fn average(what: &str, line: &str, name: &str) -> f64 {
    let said = fs::read_to_string(format!("{}/{what}", folder())).unwrap_or_default();
    let found = said.lines().find_map(|each| each.strip_prefix(line)?.split(' ').find_map(|each| each.strip_prefix(name)?.strip_prefix('=')?.parse().ok()));
    found.unwrap_or(0.0)
}

/// The tests run on a computer that is busy with them, so they say themselves what counts.
#[cfg(feature = "for-tests")]
fn folder() -> String {
    std::env::var("AGENT_TEST_PRESSURE").unwrap_or_else(|_| "/nowhere".into())
}

#[cfg(not(feature = "for-tests"))]
fn folder() -> String {
    "/proc/pressure".into()
}

/// Why no new worker starts now. Those that run go on, and a machine without a limit is never too busy.
pub(super) fn too_much(caller: &Caller, running: usize) -> Option<&'static str> {
    if running < ALWAYS || unlimited(caller) {
        return None;
    }
    if average("memory", "full", "avg60") > STARVED {
        return Some("the computer's memory is full");
    }
    (average("cpu", "some", "avg300") > BUSY).then_some("programs wait for the computer's processors")
}
