//! A folder for the temporary files of each task, which goes with the task. A folder and no /tmp of the room's own: what a
//! command writes to /tmp by name is read by the app's file tools, which stand outside. And short, as a socket's path
//! holds about 100 bytes.

use crate::sys::uid;
use std::fs;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};

/// Where the scratch files of the work are. Not in /tmp, which many computers empty when they start: a worker goes on after
/// that, and needs what it had.
pub fn root() -> PathBuf {
    let lasting = PathBuf::from("/var/tmp");
    let passing = passing();
    // The sticky folder that all may write to, as /tmp is one. Else, as on a small machine, what there is.
    let open = fs::metadata(&lasting).is_ok_and(|about| about.is_dir() && about.mode() & 0o1002 == 0o1002);
    if passing == Path::new("/tmp") && open { lasting } else { passing }
}

/// Where sockets and other things are that end with what made them.
pub fn passing() -> PathBuf {
    // Only the build that the tests run has this.
    #[cfg(feature = "for-tests")]
    if let Some(test) = std::env::var_os("AGENT_TEST_TMP") {
        return test.into();
    }
    "/tmp".into()
}

/// The folder of all the task folders.
pub fn folder() -> PathBuf {
    root().join(format!("agent-tmp-{}", uid()))
}

/// What the names of a project's folders begin with. `slots` is where its copies are.
pub fn key(slots: &Path) -> String {
    let name = slots.file_name().unwrap_or_default().to_string_lossy();
    let end: String = name.chars().rev().take(8).collect();
    end.chars().rev().collect()
}

/// The folder of one copy, check or of all else of this project.
pub fn of(slots: &Path, name: &str) -> PathBuf {
    folder().join(format!("{}-{name}", key(slots)))
}

/// False where it cannot be had, or where another user holds the place in /tmp.
pub fn make(path: &Path) -> bool {
    let folder = folder();
    let mut mine = fs::DirBuilder::new();
    mine.mode(0o700);
    let _ = mine.create(&folder);
    let ours = fs::symlink_metadata(&folder).is_ok_and(|about| about.is_dir() && about.uid() == uid());
    ours && (mine.create(path).is_ok() || path.is_dir())
}
