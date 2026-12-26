//! Replaces the launcher with a newer one. The new exe does the swap after the old one has closed.
//! The old file stays until a complete copy is ready.
use crate::common::{Res, delete, name_of, sha256, user, with_ending};
use crate::lang::t;
use crate::releases::{EXE_NAME, OLD_EXE_NAME};
use crate::win;
use std::env::current_exe;
use std::fs;
use std::io;
use std::path::Path;
use std::process::{Child, Command};
use std::thread::sleep;
use std::time::Duration;

const INSTALL: &str = "--install-update";
pub const DONE: &str = "--updated";

/// Developer builds stay as they are.
pub const POSSIBLE: bool = !cfg!(debug_assertions);

fn event_name(pid: u32) -> String {
    format!("DCT-Launcher-update-{pid}")
}

/// Starts the new exe and returns once it runs and waits for this one to close.
pub fn start(new_exe: &Path, args: &[String]) -> Res<()> {
    if !POSSIBLE {
        return user(t("This build can't update itself."));
    }
    let exe = current_exe()?;
    let probe = with_ending(&exe, ".new");
    if fs::write(&probe, "").and_then(|_| fs::remove_file(&probe)).is_err() {
        return user(t("The launcher can't change files in its own folder. Move it to another folder, or download the new version by hand."));
    }
    win::make_runnable(new_exe)?;
    let pid = std::process::id();
    let ready = win::new_event(&event_name(pid));
    let rest: Vec<_> = args.iter().filter(|a| *a != DONE).cloned().collect();
    let all = [vec![INSTALL.into(), exe.display().to_string(), pid.to_string()], rest].concat();
    if let (Some(ready), Ok(mut p)) = (ready, run(new_exe, &all)) {
        for _ in 0..300 {
            if ready.wait(100) {
                return Ok(());
            }
            if p.try_wait()?.is_some() {
                break;
            }
        }
        _ = p.kill();
    }
    user(t("The new version could not be started, maybe because of an antivirus tool. You still have your current version."))
}

fn run(exe: &Path, args: &[String]) -> io::Result<Child> {
    Command::new(exe).args(args).current_dir(exe.parent().unwrap_or(Path::new("."))).spawn()
}

/// Runs in the new exe. Returns false if this is a normal start.
pub fn handle(args: &[String]) -> bool {
    let [first, target, pid, rest @ ..] = args else { return false };
    if first != INSTALL {
        return false;
    }
    let target = Path::new(target);
    let (true, Ok(pid)) = (target.is_file(), pid.parse()) else { return true };
    let old = win::process(pid);
    if let Some(e) = win::open_event(&event_name(pid)) {
        e.set();
    }
    // Up to 0.10 the file was DCT-Launcher.exe. The new version gets the new name, and the old file goes.
    let renamed = name_of(target).eq_ignore_ascii_case(OLD_EXE_NAME);
    let dest = if renamed { target.with_file_name(EXE_NAME) } else { target.to_path_buf() };
    let closed = old.as_ref().is_none_or(|p| p.wait(30000));
    let done = if closed { current_exe().and_then(|me| replace(&me, &dest)).map_err(|e| e.to_string()) } else { Err(t("The old version did not close.")) };
    match &done {
        Err(e) => crate::ui::message(&format!("{}\n\n{e}", t("The launcher could not be updated. You still have your current version.")), true),
        Ok(()) if renamed => _ = fs::remove_file(target),
        Ok(()) => {}
    }
    if closed {
        _ = if done.is_ok() { run(&dest, &[rest, &[DONE.to_string()]].concat()) } else { run(target, rest) };
    }
    true
}

fn replace(source: &Path, target: &Path) -> io::Result<()> {
    let copy = with_ending(target, ".new");
    let done = (|| {
        fs::copy(source, &copy)?;
        if sha256(&copy)? != sha256(source)? {
            return Err(io::Error::other(t("The copy is damaged.")));
        }
        // An antivirus tool may hold the old file for a moment.
        for _ in 0..20 {
            if fs::rename(&copy, target).is_ok() {
                return Ok(());
            }
            sleep(Duration::from_millis(500));
        }
        fs::rename(&copy, target)
    })();
    if done.is_err() {
        _ = delete(&copy);
    }
    done
}
