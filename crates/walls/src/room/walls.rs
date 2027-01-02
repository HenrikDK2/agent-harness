//! Making the room: whether it can be had here, what is shut, what is hidden.

use crate::sys;
use std::collections::HashSet;
use std::ffi::{CString, OsString};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use super::mounts::{attach, bind, hold, landlock, mount, overlay, own_user, pin, sure, tree};
use super::places::{checkout_of, own_caches, real, set, setting, slots, text};
use super::pointers::pointers;
use super::settings::switches;

/// The file that says where main is. A packed one is written out, as only a file of its own can be shut.
fn main_ref(gitdir: &Path, checkout: Option<&Path>) -> Result<PathBuf, String> {
    let packed_refs = text(gitdir.join("packed-refs"));
    let packed = |full: &str| packed_refs.lines().filter(|line| !line.starts_with(['#', '^'])).filter_map(|line| line.split_once(' ')).find(|(_, name)| *name == full).map(|(sum, _)| sum);
    let head = text(gitdir.join("HEAD"));
    let head = head.trim().strip_prefix("ref: refs/heads/").unwrap_or(head.trim()).to_string();
    let mut names = setting(checkout, "main");
    names.extend([text(gitdir.join("agent/main")).trim().to_string(), "main".into(), "master".into(), head]);
    for name in names.iter().filter(|name| !name.is_empty()) {
        let file = gitdir.join("refs/heads").join(name);
        let sum = packed(&format!("refs/heads/{name}"));
        if file.is_file() {
            return Ok(file);
        }
        if let Some(sum) = sum {
            let _ = fs::create_dir_all(file.parent().unwrap_or(gitdir));
            fs::write(&file, format!("{sum}\n")).map_err(|why| format!("{}: {why}", file.display()))?;
            return Ok(file);
        }
    }
    Err("the branch that work goes to is not found".into())
}

/// `packed-refs` is read-only in the room, and git must write it to drop a ref that is in it. So the stash, which the
/// commands of a room do pop, is first given a file of its own, under git's own lock.
fn unpack_stash(gitdir: &Path) {
    let file = gitdir.join("packed-refs");
    if !text(&file).contains(" refs/stash\n") {
        return;
    }
    let lock = gitdir.join("packed-refs.lock");
    let Ok(mut new) = OpenOptions::new().write(true).create_new(true).open(&lock) else { return };
    let said = text(&file);
    let mut rest = String::new();
    let mut taken = None;
    for line in said.split_inclusive('\n') {
        match line.trim_end().split_once(' ') {
            Some((sum, "refs/stash")) => taken = Some(sum.to_string()),
            _ => rest.push_str(line),
        }
    }
    let own = gitdir.join("refs/stash");
    let done = taken.is_some_and(|sum| own.is_file() || fs::write(&own, format!("{sum}\n")).is_ok());
    if !done || new.write_all(rest.as_bytes()).is_err() || fs::rename(&lock, &file).is_err() {
        let _ = fs::remove_file(&lock);
    }
}

/// Where it is kept whether the room can be made here: for this boot, and apart for each sandbox that this may run in.
/// All in one folder, which a room cannot write: a note there for another sandbox, or for one that gets its number
/// later, would take the walls away from whoever runs in it. The guard also notes here where a session began.
fn walls_notes(folder: &Path) -> PathBuf {
    folder.join(NOTES)
}

/// The name of that folder. A mount of this name also says that a room made it (`who::walled`).
pub const NOTES: &str = "agent-harness-walls";

/// Where this process keeps that.
pub fn walls_file() -> PathBuf {
    let space = fs::metadata("/proc/self/ns/user").map(|found| found.ino()).unwrap_or_default();
    walls_notes(&set("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|folder| folder.is_dir()).unwrap_or_else(own_caches)).join(space.to_string())
}

/// Whether this computer can make the room at all. Some clouds allow no namespaces, and there commands run without it:
/// never stop all agents.
pub fn walls() -> bool {
    let can = can_now();
    if can {
        remember();
    }
    can
}

/// A note of the harness that is kept for good.
fn kept(name: &str) -> PathBuf {
    PathBuf::from(set("HOME").unwrap_or_else(|| "/".into())).join(".local/state/agent-harness").join(name)
}

/// Unlike the note above: this computer made the room once.
fn worked_file() -> PathBuf {
    kept("walls-worked")
}

fn remember() {
    let file = worked_file();
    if !file.exists() {
        let _ = fs::create_dir_all(file.parent().unwrap_or(Path::new("/")));
        let _ = fs::write(&file, "");
    }
}

/// Whether there is a screen here that a command without walls could reach: one this process is told of, or one that
/// runs, as a command without walls is told of none.
fn screen() -> bool {
    let runtime = set("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(|| format!("/run/user/{}", sys::uid()).into());
    let has = |folder: &Path, begins: &str| fs::read_dir(folder).into_iter().flatten().flatten().any(|each| each.file_name().as_bytes().starts_with(begins.as_bytes()));
    set("DISPLAY").is_some() || set("WAYLAND_DISPLAY").is_some() || has(&runtime, "wayland-") || has(Path::new("/tmp/.X11-unix"), "X")
}

pub const UNWALLED: &str = "This computer cannot wall agents off, so their commands can reach your screen and the main copy of your projects.";

/// Missing walls are worth a warning where they worked before, or where there is a screen to protect. A cloud's container
/// that never had them has neither, and nobody can repair it there. A virtual screen of a machine that is thrown away is
/// none of the user's: cloud-setup.sh notes such a machine as `throwaway`. That note silences this warning and lifts the
/// caps on workers (agent-tasks, `unlimited`), and the guard asks nobody there about each command (`asks_user`). It
/// switches no walls off, and what the guard or the user's own rules refuse or ask about stays so.
pub fn walls_missed() -> bool {
    !walls() && (worked_file().exists() || !throwaway() && screen())
}

pub fn throwaway() -> bool {
    kept("throwaway").exists()
}

fn can_now() -> bool {
    let note = walls_file();
    let folder = note.parent().map(Path::to_path_buf).unwrap_or_default();
    let boot = text("/proc/sys/kernel/random/boot_id").trim().to_string();
    let known = text(&note);
    let mut known = known.split_whitespace();
    if known.next() == Some(&boot) {
        return known.next() == Some("yes");
    }
    // Tried in a process of its own, as there is no way back out.
    let child = unsafe { libc::fork() };
    if child == 0 {
        let can = own_user(libc::CLONE_NEWNS).and_then(|()| mount(None, Path::new("/"), libc::MS_REC | libc::MS_PRIVATE, None)).and_then(|()| own_user(0));
        unsafe { libc::_exit((can.is_err() || landlock() < 6) as i32) };
    }
    let mut status = 1;
    sys::again(|| unsafe { libc::waitpid(child, &mut status, 0) as isize }).ok();
    let can = child > 0 && status == 0;
    let _ = fs::create_dir_all(&folder);
    let _ = fs::write(note, format!("{boot} {}\n", if can { "yes" } else { "no" }));
    can
}

/// What the app's shell says about the screen, read before it is taken out of the environment.
pub(super) struct Screen {
    wayland: Option<OsString>,
    bus: String,
}

/// The user's settings and state (`~/.config`, `~/.local/state`, and where XDG names others) as the room of a helper, a
/// started thread, a proof or a check has them: as they are, and what it writes there stays in `upper` and goes with it.
/// `~/.local/share` stays open, as kept evidence and installed tools are there: a known limit. So is a folder that is a
/// link, that holds one of `needed`, or on which no overlay can be mounted: no command is refused for this.
fn own_settings(upper: &Path, needed: &[PathBuf]) {
    let home = PathBuf::from(set("HOME").unwrap_or_else(|| "/".into()));
    let [config, state] = [".config", ".local/state"].map(|name| home.join(name));
    let named = |name| set(name).map(PathBuf::from).filter(|folder| folder.is_absolute());
    let configs: Vec<PathBuf> = [Some(config), named("XDG_CONFIG_HOME")].into_iter().flatten().collect();
    // The harness's own are written outside while the room lives: they stay the real ones, and are shut after this.
    let own: Vec<PathBuf> = configs.iter().map(|folder| folder.join("agent-harness")).chain([state.join("agent-harness")]).collect();
    let needed: Vec<PathBuf> = needed.iter().map(|path| real(path)).collect();
    let mut folders: Vec<PathBuf> = configs.into_iter().chain([Some(state), named("XDG_STATE_HOME")].into_iter().flatten()).collect();
    folders.sort();
    let mut done: Vec<PathBuf> = Vec::new();
    for (number, folder) in folders.iter().enumerate() {
        let Ok(about) = fs::symlink_metadata(folder) else { continue };
        let whole = real(folder);
        if !about.is_dir() || done.iter().any(|each| whole.starts_with(each)) || needed.iter().any(|path| path.starts_with(&whole)) {
            continue;
        }
        let [up, work] = ["up", "work"].map(|name| upper.join(format!("{name}{number}")));
        // The top of the overlay has the rights of `up`.
        if fs::create_dir_all(&up).and_then(|()| fs::create_dir_all(&work)).and_then(|()| fs::set_permissions(&up, about.permissions())).is_err() {
            continue;
        }
        // Taken before the overlay is over them.
        let live: Vec<_> = own.iter().filter(|path| path.is_dir() && real(path).starts_with(&whole)).filter_map(|path| Some((path, tree(path, libc::AT_RECURSIVE).ok()?))).collect();
        if overlay(folder, &up, &work).is_ok() {
            for (path, tree) in &live {
                let _ = attach(tree, path);
            }
            done.push(whole);
        }
    }
}

/// Says so where a command that ran in such a room changed the settings and names them: it meant to. Not what a program
/// writes there by itself.
pub(super) fn tell_lost(upper: &Path, command: &[u8]) {
    let changed = || fs::read_dir(upper).into_iter().flatten().flatten().any(|each| each.file_name().as_bytes().starts_with(b"up") && fs::read_dir(each.path()).is_ok_and(|mut inside| inside.next().is_some()));
    // A whole name: `vite.config.js` is not `.config`.
    let part = |c: Option<&u8>| c.is_some_and(|c| c.is_ascii_alphanumeric() || b"_-".contains(c));
    let named = |name: &[u8]| memchr::memmem::find_iter(command, name).any(|at| !part(command[..at].last()) && !part(command.get(at + name.len())) && command.get(at + name.len()) != Some(&b'.'));
    let variables = ["XDG_CONFIG_HOME", "XDG_STATE_HOME"];
    let names = [".config", ".local/state"].iter().chain(&variables).any(|name| named(name.as_bytes())) || variables.iter().filter_map(|name| set(name)).any(|folder| named(folder.as_bytes()));
    if names && changed() {
        eprintln!("Your change to the user's settings is gone with this command: only the lead or the user's own chat may change them. Needed for good? Say so to the lead.");
    }
}

/// Removes what a room wrote to the settings. Overlay leaves a folder that not even its owner can list. No link is followed.
pub(super) fn remove_own(path: &Path) {
    let Ok(about) = fs::symlink_metadata(path) else { return };
    if !about.is_dir() {
        let _ = fs::remove_file(path);
        return;
    }
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
    fs::read_dir(path).into_iter().flatten().flatten().for_each(|each| remove_own(&each.path()));
    let _ = fs::remove_dir(path);
}

/// The first half of the room: mounts of its own, in which main is read-only and the screen is not there.
/// All or nothing: it fails when any part cannot be had.
pub(super) fn cover(gitdir: &Path, agent: &str, screen: &Screen, own: Option<&Path>) -> Result<(), String> {
    let checkout = checkout_of(gitdir);
    let file = main_ref(gitdir, checkout)?;
    let caches = own_caches();
    fs::create_dir_all(gitdir.join("hooks")).map_err(|why| format!("hooks: {why}"))?;
    let here = std::env::current_dir().map_err(|why| format!("the folder: {why}"))?;
    let runtime = set("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(|| format!("/run/user/{}", sys::uid()).into());
    // In the caches also where there are none yet: what is left of this room is known by this mount.
    let notes: Vec<PathBuf> = [&runtime, &caches].into_iter().filter(|&folder| folder.is_dir() || *folder == caches).map(|folder| walls_notes(folder)).collect();
    for folder in &notes {
        let _ = fs::create_dir_all(folder);
    }
    unpack_stash(gitdir);
    let user = switches(gitdir);
    let git = pointers(gitdir, &slots(gitdir, &caches), agent, &here)?;
    own_user(libc::CLONE_NEWNS)?;
    mount(None, Path::new("/"), libc::MS_REC | libc::MS_PRIVATE, None)?;
    // Before all other mounts, which it would hide.
    if let Some(upper) = own {
        let needed = [Some(gitdir.to_path_buf()), checkout.map(Path::to_path_buf), Some(slots(gitdir, &caches))];
        own_settings(upper, &needed.into_iter().flatten().collect::<Vec<_>>());
    }
    match checkout {
        Some(top) => {
            bind(top, true)?;
            for name in [".git".to_string()].into_iter().chain(setting(checkout, "direct")) {
                let path = top.join(name);
                if path.exists() {
                    bind(&path, false)?;
                }
            }
        }
        None => bind(gitdir, false)?,
    }
    // The folders down to main's file, or one could move a folder away and put another in its place.
    let above: Vec<&Path> = file.ancestors().skip(1).take_while(|folder| folder.as_os_str().len() > gitdir.as_os_str().len()).collect();
    for folder in above.iter().rev() {
        bind(folder, false)?;
    }
    // Also shut: what the one outside runs (this program), and the notes that say walls can be made.
    let mut shut = vec![file.clone(), gitdir.join("HEAD"), gitdir.join("hooks"), gitdir.join("agent"), gitdir.join("config")];
    shut.extend(notes);
    // Without it the project's walls are gone, so also a `direct` that opens the whole checkout leaves it shut.
    shut.extend(checkout.map(|top| top.join(".agent.toml")));
    // What else decides about main: the index that the user commits from, and what would make git read another commit for
    // one of main's.
    let _ = OpenOptions::new().append(true).create(true).open(gitdir.join("packed-refs"));
    let _ = fs::create_dir_all(gitdir.join("refs/replace"));
    shut.extend(["index", "packed-refs", "refs/replace"].map(|name| gitdir.join(name)));
    // Main's reflog says what main was, and `main@{1}` is read from it: written, it would name a commit of the room's.
    // HEAD is shut, so where it names main nothing is committed there, and its log tells of main too.
    if let Ok(name) = file.strip_prefix(gitdir) {
        let head = text(gitdir.join("HEAD")).trim().strip_prefix("ref: ").is_some_and(|to| Path::new(to) == name);
        for log in [Some(gitdir.join("logs").join(name)), head.then(|| gitdir.join("logs/HEAD"))].into_iter().flatten() {
            let _ = fs::create_dir_all(log.parent().unwrap_or(gitdir));
            let _ = OpenOptions::new().append(true).create(true).open(&log);
            shut.push(log);
        }
    }
    shut.extend(std::env::current_exe().ok());
    shut.extend(user);
    shut.extend(git.shut);
    // With the folders on the way, or one could be moved away and another put in its place, as with the cache, in which a
    // note could then say that there are no walls.
    hold(&shut)?;
    for folder in git.open.iter().filter(|folder| folder.is_dir()) {
        bind(folder, false)?;
    }
    for (top, file) in git.held.iter().filter(|(_, file)| file.exists()) {
        // Or one could move a folder away and put another in its place.
        let above: Vec<&Path> = file.ancestors().skip(1).take_while(|folder| folder.as_os_str().len() > top.as_os_str().len()).collect();
        above.iter().rev().try_for_each(|folder| pin(folder))?;
        bind(file, true)?;
    }
    hide_screen(&runtime, screen)?;
    // Or it still stands in the folder under the mount, which can be written.
    std::env::set_current_dir(here).map_err(|why| format!("the folder: {why}"))
}

/// The screen, the buses and whatever else runs a program outside for whoever connects. Not Docker and Podman, which
/// projects need: a known limit.
fn hide_screen(runtime: &Path, screen: &Screen) -> Result<(), String> {
    let mut sockets: HashSet<PathBuf> = screen.wayland.iter().map(|name| runtime.join(name)).collect();
    sockets.extend(screen.bus.split("unix:path=").skip(1).map(|each| PathBuf::from(each.split([',', ';']).next().unwrap_or_default())));
    let mut folders = vec![PathBuf::from("/tmp/.X11-unix"), format!("/tmp/tmux-{}", sys::uid()).into()];
    for runtime in [runtime.to_path_buf(), format!("/run/user/{}", sys::uid()).into()] {
        for entry in fs::read_dir(&runtime).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let named = |start: &str| name.as_bytes().starts_with(start.as_bytes());
            if named("wayland-") || name == "bus" || named("sway-ipc") || named("niri") || named("nvim") {
                sockets.insert(entry.path());
            }
        }
        folders.extend(["systemd", "at-spi", "hypr", "emacs"].map(|name| runtime.join(name)));
    }
    for path in sockets {
        if fs::metadata(&path).is_ok_and(|found| found.file_type().is_socket()) {
            // It may have gone meanwhile.
            let _ = mount(Some(Path::new("/dev/null")), &path, libc::MS_BIND, None);
        }
    }
    let tmpfs = CString::new("tmpfs").unwrap_or_default();
    folders.sort();
    folders.dedup();
    for folder in folders.iter().filter(|folder| folder.is_dir()) {
        mount(Some(Path::new("none")), folder, libc::MS_RDONLY, Some(&tmpfs))?;
    }
    Ok(())
}

/// The second half: below the namespace that mounted, so nothing can be taken off again. Sockets without a file, which
/// the X server has too, are cut off by Landlock: the room cannot reach those made outside it.
pub(super) fn seal() -> Result<(), String> {
    own_user(0)?;
    sure(unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) } as _, "no_new_privs")?;
    if landlock() < 6 {
        return Err("the kernel is too old: Landlock of Linux 6.12 or newer is needed".into());
    }
    let rules: [u64; 3] = [0, 0, 1];
    let set = sure(unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, rules.as_ptr(), std::mem::size_of_val(&rules), 0) }, "Landlock")?;
    sure(unsafe { libc::syscall(libc::SYS_landlock_restrict_self, set, 0) }, "Landlock").map(drop)
}

/// Where the room can be made, nothing runs outside it.
pub(super) fn or_refuse(done: Result<(), String>) {
    if let Err(why) = done {
        eprintln!("Not run: this project's commands run only in a closed room, and it cannot be made here ({why}). Tell the user.");
        unsafe { libc::_exit(126) };
    }
}

/// Also without walls, no window opens by itself.
pub(super) fn no_screen() -> Screen {
    let screen = Screen { wayland: set("WAYLAND_DISPLAY"), bus: std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap_or_default() };
    for name in ["DISPLAY", "WAYLAND_DISPLAY", "AGENT_ROOM"] {
        std::env::remove_var(name);
    }
    screen
}
