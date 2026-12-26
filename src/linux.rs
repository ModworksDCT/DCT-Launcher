//! What win.rs asks Windows, answered by Linux. The game itself runs in Proton, see proton.rs.
use crate::common::eq_ci;
use std::env::{var, var_os};
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime};

/// Something to wait for or to hold. It is given back when it goes.
pub enum Handle {
    /// Holds the lock of the only launcher. Without a file if none could be made: then a second launcher may start.
    Lock(#[allow(dead_code)] Option<fs::File>),
    Process(u32),
    /// A file that appears once the event is set. The one who waits for it cleans up.
    Event { file: PathBuf, own: bool },
}

impl Handle {
    /// Waits until a process has ended or an event is set.
    pub fn wait(&self, ms: u32) -> bool {
        let end = Instant::now() + Duration::from_millis(ms.into());
        loop {
            let done = match self {
                Handle::Lock(_) => true,
                Handle::Process(id) => !runs(*id),
                Handle::Event { file, .. } => file.exists(),
            };
            if done || Instant::now() >= end {
                return done;
            }
            sleep(Duration::from_millis(20));
        }
    }
    pub fn set(&self) {
        if let Handle::Event { file, .. } = self {
            _ = fs::write(file, "");
        }
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        if let Handle::Event { file, own: true } = self {
            _ = fs::remove_file(file);
        }
    }
}

// Programs -----------------------------------------------------------------------------

/// A program that has ended but was not collected yet ("Z") counts as gone.
fn runs(id: u32) -> bool {
    let stat = fs::read_to_string(format!("/proc/{id}/stat")).unwrap_or_default();
    stat.rsplit_once(')').is_some_and(|(_, rest)| !rest.trim_start().starts_with(['Z', 'X']))
}

fn arguments(id: u32) -> Vec<String> {
    let all = fs::read(format!("/proc/{id}/cmdline")).unwrap_or_default();
    all.split(|b| *b == 0).filter(|a| !a.is_empty()).map(|a| String::from_utf8_lossy(a).into_owned()).collect()
}

fn is_file_name(path: &str, exe: &str) -> bool {
    path.rsplit(['/', '\\']).next().is_some_and(|n| n.eq_ignore_ascii_case(exe))
}

/// Windows programs show up under the path they were started with, also behind Steam's and Proton's helpers.
/// Linux cuts the short name after 15 letters.
pub fn process_ids(exe: &str) -> impl Iterator<Item = u32> {
    let short = exe.get(..15).unwrap_or(exe).to_string();
    let exe = exe.to_string();
    let all = fs::read_dir("/proc").into_iter().flatten().flatten().filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok());
    all.filter(move |id| {
        *id != std::process::id() && runs(*id)
            && (fs::read_to_string(format!("/proc/{id}/comm")).is_ok_and(|n| eq_ci(n.trim_end(), &short)) || arguments(*id).iter().any(|a| is_file_name(a, &exe)))
    })
}

/// A variable a running program was started with.
pub fn variable_of(id: u32, name: &str) -> Option<PathBuf> {
    let all = fs::read(format!("/proc/{id}/environ")).ok()?;
    all.split(|b| *b == 0).find_map(|v| v.strip_prefix(name.as_bytes())?.strip_prefix(b"=")).map(|v| OsStr::from_bytes(v).into())
}

/// Where the .exe of a program lies in Linux. Wine names it like Windows does, such as Z:\home\me\a.exe.
pub fn process_path(id: u32) -> Option<PathBuf> {
    let shown = arguments(id).into_iter().find(|a| a.to_ascii_lowercase().ends_with(".exe"))?;
    let path = shown.replace('\\', "/");
    let path = match path.split_once(":/") {
        Some((drive, rest)) if drive.len() == 1 => {
            let drive = drive.to_ascii_lowercase();
            let place = variable_of(id, "WINEPREFIX").and_then(|p| p.join("dosdevices").join(format!("{drive}:")).canonicalize().ok());
            place.or((drive == "z").then(|| "/".into()))?.join(rest)
        }
        _ => fs::read_link(format!("/proc/{id}/cwd")).unwrap_or_default().join(path),
    };
    Some(path.canonicalize().unwrap_or(path))
}

/// To wait for the end of a program. None if it is gone already.
pub fn process(id: u32) -> Option<Handle> {
    runs(id).then_some(Handle::Process(id))
}

/// For files that only matter while the player is logged in.
fn runtime_dir() -> PathBuf {
    let dir = folder_in("XDG_RUNTIME_DIR").filter(|d| d.is_dir()).unwrap_or_else(|| local_app_data().join(crate::common::Env::NAME));
    _ = fs::create_dir_all(&dir);
    dir
}

/// None if another launcher holds it already.
pub fn only_one(name: &str) -> Option<Handle> {
    let file = fs::OpenOptions::new().create(true).truncate(false).write(true).open(runtime_dir().join(format!("{name}.lock"))).ok();
    match file.as_ref().map(fs::File::try_lock) {
        Some(Err(fs::TryLockError::WouldBlock)) => None,
        _ => Some(Handle::Lock(file)),
    }
}

pub fn new_event(name: &str) -> Option<Handle> {
    let file = runtime_dir().join(name);
    _ = fs::remove_file(&file);
    Some(Handle::Event { file, own: true })
}

pub fn open_event(name: &str) -> Option<Handle> {
    Some(Handle::Event { file: runtime_dir().join(name), own: false })
}

/// Downloads can't be started before this.
pub fn make_runnable(file: &Path) -> io::Result<()> {
    fs::set_permissions(file, fs::Permissions::from_mode(0o755))
}

/// Opens a folder, a web page or a steam:// address with the program the desktop uses for it.
pub fn open(target: impl AsRef<OsStr>) -> io::Result<()> {
    let target = target.as_ref();
    let done = start("xdg-open", &[target]);
    if done.is_ok() || !target.as_bytes().starts_with(b"steam:") {
        return done;
    }
    // Not every desktop knows steam:// addresses.
    start("steam", &[target]).or_else(|_| start("flatpak", &["run".as_ref(), "com.valvesoftware.Steam".as_ref(), target])).or(done)
}

/// A program that fails does so at once. One that still runs after a moment is fine, and is collected when it ends.
fn start(program: &str, args: &[&OsStr]) -> io::Result<()> {
    let mut p = Command::new(program).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    let end = Instant::now() + Duration::from_secs(2);
    while Instant::now() < end {
        match p.try_wait()? {
            Some(code) if code.success() => return Ok(()),
            Some(code) => return Err(io::Error::other(format!("{program}: {code}"))),
            None => sleep(Duration::from_millis(20)),
        }
    }
    std::thread::spawn(move || p.wait());
    Ok(())
}

/// Linux does not let a program bring another one's window to the front, so the player is told.
pub fn show_window(_: &str) {
    crate::ui::message(&crate::lang::t("The launcher is already open."), false);
}

// Folders and settings of the desktop ----------------------------------------------------

/// The standard for these variables says that only full paths count.
fn folder_in(name: &str) -> Option<PathBuf> {
    var_os(name).map(PathBuf::from).filter(|p| p.is_absolute())
}
pub fn user_profile() -> PathBuf {
    folder_in("HOME").unwrap_or_else(std::env::temp_dir)
}
pub fn local_app_data() -> PathBuf {
    folder_in("XDG_DATA_HOME").unwrap_or_else(|| user_profile().join(".local/share"))
}
pub fn documents() -> PathBuf {
    let config = folder_in("XDG_CONFIG_HOME").unwrap_or_else(|| user_profile().join(".config"));
    let text = fs::read_to_string(config.join("user-dirs.dirs")).unwrap_or_default();
    documents_in(&text, &user_profile()).unwrap_or_else(|| user_profile().join("Documents"))
}
/// The folder can have a name in the player's language: XDG_DOCUMENTS_DIR="$HOME/Dokumente"
pub fn documents_in(user_dirs: &str, home: &Path) -> Option<PathBuf> {
    let value = user_dirs.lines().find_map(|l| l.trim().strip_prefix("XDG_DOCUMENTS_DIR="))?.trim().trim_matches('"');
    let path = value.strip_prefix("$HOME").map_or_else(|| PathBuf::from(value), |rest| home.join(rest.trim_start_matches('/')));
    path.is_absolute().then_some(path)
}

/// Where Steam can be: its own package, older ones, Flatpak and Snap.
pub fn steam_folders() -> Vec<PathBuf> {
    let home = user_profile();
    let mut all: Vec<PathBuf> = vec![];
    for dir in [local_app_data().join("Steam")].into_iter().chain(
        [".steam/steam", ".steam/root", ".local/share/Steam", ".steam/debian-installation", ".var/app/com.valvesoftware.Steam/.local/share/Steam",
            "snap/steam/common/.local/share/Steam"].map(|d| home.join(d)))
    {
        // Several of these are links to the same folder.
        if let Ok(dir) = dir.canonicalize() && !all.contains(&dir) {
            all.push(dir);
        }
    }
    all
}

/// ureq reads https_proxy and the like by itself.
pub fn proxy() -> Option<String> {
    None
}

/// For reports, such as "Linux 6.8.0 (Ubuntu 24.04 LTS)".
pub fn system() -> String {
    let kernel = fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    let about = fs::read_to_string("/etc/os-release").unwrap_or_default();
    let name = about.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=")).unwrap_or("unknown").trim_matches('"');
    format!("Linux {} ({name})", kernel.trim())
}

/// The language of the desktop, such as "de".
pub fn language() -> String {
    let set = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|n| var(n).ok().filter(|v| !v.is_empty())).unwrap_or_default();
    let code = set.split(['_', '.', '@', '-']).next().unwrap_or("").to_lowercase();
    if matches!(code.as_str(), "" | "c" | "posix") { "en".into() } else { code }
}

/// How a language writes decimals and thousands.
pub fn separators(locale: &str) -> (String, String) {
    if locale == "de" { (",".into(), ".".into()) } else { (".".into(), ",".into()) }
}

/// Understands what words.rs uses of the pictures of Windows: d, M, MMMM, yyyy and 'text'.
pub fn date(locale: &str, picture: &str, d: chrono::NaiveDate) -> String {
    use chrono::Datelike;
    const EN: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    const DE: [&str; 12] = ["Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"];
    let mut out = String::new();
    let mut rest = picture;
    while let Some(c) = rest.chars().next() {
        if c == '\'' {
            let (text, more) = rest[1..].split_once('\'').unwrap_or((&rest[1..], ""));
            out += text;
            rest = more;
            continue;
        }
        let n = rest.chars().take_while(|x| *x == c).count();
        match (c, n) {
            ('d', _) => out += &d.day().to_string(),
            ('M', 4) => out += if locale == "de" { DE } else { EN }[d.month0() as usize],
            ('M', _) => out += &d.month().to_string(),
            ('y', _) => out += &d.year().to_string(),
            _ => out.extend(std::iter::repeat_n(c, n)),
        }
        rest = &rest[n * c.len_utf8()..];
    }
    out
}

/// Linux gives every new folder its own creation time, and nobody can change it.
pub fn set_created(_: &Path, _: SystemTime) -> io::Result<()> {
    Ok(())
}
