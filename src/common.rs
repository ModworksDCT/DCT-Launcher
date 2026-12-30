use crate::game::Game;
use crate::lang::{t, tf};
use crate::uplink::{self, Reply, Request};
use crate::win;
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub enum Error {
    /// The message is written for the player and shown as is.
    User(String),
    Io(io::Error),
    Other(String),
}
pub type Res<T> = Result<T, Error>;

pub fn user<T>(text: impl Into<String>) -> Res<T> {
    Err(Error::User(text.into()))
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Io(e)
    }
}

impl Error {
    pub fn shown(&self) -> String {
        match self {
            Error::User(text) => text.clone(),
            Error::Io(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                t("Windows did not allow a change in this folder. Close programs that use it, or check its permissions.")
            }
            Error::Io(e) => tf("A file could not be read or changed: {0}", &[e]),
            Error::Other(e) => tf("Something unexpected went wrong: {0}", &[e]),
        }
    }
}

type Check = Box<dyn Fn() -> bool + Send + Sync>;
type Count = Box<dyn Fn(&Path) -> usize + Send + Sync>;
type Steam = Box<dyn Fn(&Game, &Request) -> Res<Reply> + Send + Sync>;

/// All folders the launcher uses. Tests point them at a temporary folder.
pub struct Env {
    /// Settings and cache.
    pub data_dir: PathBuf,
    /// Backups and removed mods.
    pub documents_dir: PathBuf,
    pub saves_dir: PathBuf,
    pub is_game_running: Check,
    /// How many dctmk_mcp.exe run from inside a folder. An AI assistant starts it from the ModKit folder (ModKit 0.6.0),
    /// and while it runs, Windows does not let anyone move or delete that folder.
    pub mcp_running_in: Count,
    /// Where the game and its editor keep packed mods.
    pub packed_mods: PathBuf,
    /// Asks Steam about the Workshop. Tests answer themselves.
    pub steam: Steam,
}

impl Env {
    pub const NAME: &str = "ModRack Launcher";
    const OLD_NAME: &str = "DCT Launcher";

    pub fn new(data_dir: PathBuf, documents_dir: PathBuf, saves_dir: PathBuf) -> Env {
        Env {
            data_dir,
            documents_dir,
            saves_dir,
            is_game_running: Box::new(|| win::process_ids("AITycoon-Win64-Shipping.exe").next().is_some()),
            mcp_running_in: Box::new(|folder| {
                let root = folder_prefix(folder);
                win::process_ids("dctmk_mcp.exe").filter_map(win::process_path).filter(|p| starts_with_ci(p, &root)).count()
            }),
            packed_mods: win::local_app_data().join("AITycoon").join("Saved").join("Mods"),
            steam: Box::new(uplink::ask),
        }
    }

    pub fn default_folders() -> Env {
        let local = win::local_app_data();
        Env::new(Env::renamed(&local), Env::renamed(&win::documents()), local.join("AITycoon").join("Saved").join("SaveGames"))
    }

    /// The folder "ModRack Launcher" in parent. Up to 0.10 it was called "DCT Launcher": that folder is renamed once.
    /// If that fails (a file is open), the old folder is used, so nothing gets lost.
    pub fn renamed(parent: &Path) -> PathBuf {
        let (now, old) = (parent.join(Env::NAME), parent.join(Env::OLD_NAME));
        if now.is_dir() || !old.is_dir() || fs::rename(&old, &now).is_ok() { now } else { old }
    }

    pub fn backups_dir(&self) -> PathBuf {
        self.documents_dir.join("Backups")
    }
    pub fn removed_dir(&self) -> PathBuf {
        self.documents_dir.join("Removed mods")
    }
    pub fn resets_dir(&self) -> PathBuf {
        self.documents_dir.join("Before reset")
    }

    pub fn require_game_closed(&self) -> Res<()> {
        if (self.is_game_running)() { user(t("Close DataCenter Tycoon first. Nothing was changed.")) } else { Ok(()) }
    }

    /// Before the ModKit folder is replaced, moved or deleted. Otherwise Windows stops halfway with "access denied".
    pub fn require_modkit_free(&self, g: &Game) -> Res<()> {
        self.require_game_closed()?;
        if (self.mcp_running_in)(&g.win64()) > 0 {
            return user(t(
                "An AI assistant is using the DCT ModKit, so its folder can't be changed. Close the assistant or turn off its dctmk server, then try again. Nothing was changed.",
            ));
        }
        Ok(())
    }
}

// Text -----------------------------------------------------------------------------

/// Reads a text file. Bytes that are no valid text never stop it.
pub fn read_text(path: &Path) -> io::Result<String> {
    let b = fs::read(path)?;
    let wide = |of: fn([u8; 2]) -> u16| String::from_utf16_lossy(&b[2..].chunks_exact(2).map(|c| of([c[0], c[1]])).collect::<Vec<_>>());
    Ok(match b.as_slice() {
        [0xff, 0xfe, ..] => wide(u16::from_le_bytes),
        [0xfe, 0xff, ..] => wide(u16::from_be_bytes),
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        all => String::from_utf8_lossy(all).into_owned(),
    })
}

/// Lines with any kind of line end.
pub fn lines(text: &str) -> Vec<String> {
    text.replace("\r\n", "\n").replace('\r', "\n").lines().map(str::to_string).collect()
}

pub fn read_lines(path: &Path) -> io::Result<Vec<String>> {
    Ok(lines(&read_text(path)?))
}

pub fn join_lines(lines: &[String]) -> String {
    lines.join("\r\n") + "\r\n"
}

/// Replaces a text file in one step, so a crash never leaves half a file.
pub fn write_text(path: &Path, text: &str) -> io::Result<()> {
    fs::create_dir_all(path.parent().unwrap_or(Path::new("")))?;
    let tmp = with_ending(path, ".tmp");
    fs::write(&tmp, text)?;
    fs::rename(&tmp, path)
}

pub fn eq_ci(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

pub fn short(s: &str, max: usize) -> String {
    if s.chars().count() <= max { s.to_string() } else { s.chars().take(max - 1).collect::<String>().trim_end().to_string() + "…" }
}

pub fn compare_versions(a: &str, b: &str) -> Ordering {
    let parts = |v: &str| v.trim_start_matches('v').split(['.', '-', '+']).map(|p| p.trim().parse::<i32>().unwrap_or(0)).collect::<Vec<_>>();
    let (mut x, mut y) = (parts(a), parts(b));
    let n = x.len().max(y.len());
    x.resize(n, 0);
    y.resize(n, 0);
    x.cmp(&y)
}

// Files and folders ------------------------------------------------------------------

pub fn stamp() -> String {
    chrono::Local::now().format("%Y%m%d-%H%M%S").to_string()
}

/// The time at the start of a folder name like 20261225-134501-2.
pub fn stamp_time(name: &str) -> Option<chrono::NaiveDateTime> {
    chrono::NaiveDateTime::parse_from_str(name.get(..15)?, "%Y%m%d-%H%M%S").ok()
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sha256(file: &Path) -> io::Result<String> {
    let mut f = fs::File::open(file)?;
    let mut h = Sha256::new();
    let mut buf = vec![0; 81920];
    loop {
        match f.read(&mut buf)? {
            0 => return Ok(hex(&h.finalize())),
            n => h.update(&buf[..n]),
        }
    }
}

pub fn name_of(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

pub fn with_ending(path: &Path, ending: &str) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(ending);
    p.into()
}

pub fn full(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or(path.to_path_buf())
}

fn folder_prefix(folder: &Path) -> String {
    full(folder).to_string_lossy().trim_end_matches('\\').to_string() + "\\"
}

fn starts_with_ci(path: &Path, prefix: &str) -> bool {
    path.to_string_lossy().to_lowercase().starts_with(&prefix.to_lowercase())
}

/// True if the path lies inside the folder, also with ".." or other upper and lower case.
pub fn is_inside(path: &Path, folder: &Path) -> bool {
    starts_with_ci(&full(path), &folder_prefix(folder))
}

pub fn has_ending(name: &str, ending: &str) -> bool {
    name.to_lowercase().ends_with(ending)
}

/// The folders in dir, sorted by name. None if dir does not exist.
pub fn dirs(dir: &Path) -> io::Result<Vec<PathBuf>> {
    entries(dir).map(|all| all.into_iter().filter(|p| p.is_dir()).collect())
}

pub fn entries(dir: &Path) -> io::Result<Vec<PathBuf>> {
    if !dir.is_dir() {
        return Ok(vec![]);
    }
    let mut all = fs::read_dir(dir)?.map(|e| e.map(|e| e.path())).collect::<io::Result<Vec<_>>>()?;
    all.sort_by_key(|p| p.to_string_lossy().to_lowercase());
    Ok(all)
}

/// Everything below dir: folders before what is in them.
pub fn walk(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut all = vec![];
    for p in entries(dir)? {
        let inner = if p.is_dir() { walk(&p)? } else { vec![] };
        all.push(p);
        all.extend(inner);
    }
    Ok(all)
}

pub fn files(dir: &Path) -> io::Result<Vec<PathBuf>> {
    Ok(walk(dir)?.into_iter().filter(|p| p.is_file()).collect())
}

pub fn relative<'a>(path: &'a Path, root: &Path) -> &'a Path {
    path.strip_prefix(root).unwrap_or(path)
}

pub fn copy_dir(src: &Path, dst: &Path) -> io::Result<()> {
    fs::create_dir_all(dst)?;
    for p in walk(src)? {
        let to = dst.join(relative(&p, src));
        if p.is_dir() { fs::create_dir_all(to)? } else { fs::copy(&p, to).map(drop)? }
    }
    Ok(())
}

pub fn unique_dir(parent: &Path, name: &str) -> PathBuf {
    let first = parent.join(name);
    if !first.exists() {
        return first;
    }
    (2..).map(|i| parent.join(format!("{name}-{i}"))).find(|p| !p.exists()).unwrap()
}

/// Renames a file or folder. Never onto something that exists: Windows may replace an empty folder otherwise.
pub fn move_to(from: &Path, to: &Path) -> io::Result<()> {
    if to.exists() {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, to.display().to_string()));
    }
    fs::rename(from, to)
}

/// Puts new_dir in place of target. If that fails, the old folder is put back.
pub fn swap_dir(new_dir: &Path, target: &Path) -> io::Result<()> {
    let old = unique_dir(target.parent().unwrap(), &format!("_old-{}", name_of(target)));
    let had = target.is_dir();
    if had {
        move_to(target, &old)?;
    }
    if let Err(e) = move_to(new_dir, target) {
        if had {
            move_to(&old, target)?;
        }
        return Err(e);
    }
    if had { fs::remove_dir_all(old) } else { Ok(()) }
}

/// Deletes a file that may be missing.
pub fn delete(file: &Path) -> io::Result<()> {
    match fs::remove_file(file) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}
