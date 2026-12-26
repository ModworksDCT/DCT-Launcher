//! Finds out from the UE4SS log how the last game went.
use crate::common::*;
use crate::game::Game;
use crate::installer;
use crate::mods::Mod;
use crate::win;
use chrono::{DateTime, Local, NaiveDateTime};
use regex::{NoExpand, Regex};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::SystemTime;

/// The errors of one mod. id and name are empty if they belong to the ModKit itself. Equal messages are listed once.
#[derive(Clone, Debug)]
pub struct ModErrors {
    pub id: String,
    pub name: String,
    pub messages: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct GameRun {
    /// The start time as it stands in the log. Tells one game from the next.
    pub id: String,
    /// The last message, so about when the game was closed.
    pub ended: NaiveDateTime,
    pub crashed: bool,
    pub errors: Vec<ModErrors>,
}

pub struct Report<'a> {
    pub env: &'a Env,
    pub game: &'a Game,
}

struct Parsed {
    start: String,
    started: String,
    /// Mod and text.
    errors: Vec<(String, String)>,
}

const MAX_MESSAGES: usize = 20;
const MAX_LINES: usize = 6;

type Seen = (PathBuf, SystemTime, u64, Option<Arc<Parsed>>);
/// The log can be long, and it is asked for often.
static LAST: Mutex<Option<Seen>> = Mutex::new(None);

impl Report<'_> {
    /// None if the game has not run with mods yet, or if mods were removed since then.
    pub fn last(&self, mods: &[Mod]) -> Res<Option<GameRun>> {
        let file = self.game.log();
        let Ok(meta) = file.metadata() else { return Ok(None) };
        let (time, size) = (meta.modified()?, meta.len());
        let mut seen = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if !seen.as_ref().is_some_and(|s| (&s.0, s.1, s.2) == (&file, time, size)) {
            *seen = Some((file.clone(), time, size, read(&read_lines(&file)?).map(Arc::new)));
        }
        let Some(log) = seen.as_ref().and_then(|s| s.3.clone()) else { return Ok(None) };
        drop(seen);

        let mut errors: Vec<ModErrors> = vec![];
        let mut keys: Vec<&String> = vec![];
        for (key, _) in &log.errors {
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
        for key in keys {
            let found = mods.iter().find(|m| m.id == *key).or(mods.iter().find(|m| m.folder == *key));
            if !key.is_empty() && found.is_none() {
                continue; // no longer installed
            }
            // Installed or updated after that game, so its old errors say nothing about it.
            if found.is_some_and(|m| self.game.mods().join(&m.folder).metadata().and_then(|x| x.created()).is_ok_and(|c| c > time)) {
                continue;
            }
            let mut texts: Vec<(String, usize)> = vec![];
            for text in log.errors.iter().filter(|e| e.0 == *key).map(|e| self.shorten(&e.1, key)) {
                match texts.iter_mut().find(|x| x.0 == text) {
                    Some(same) => same.1 += 1,
                    None => texts.push((text, 1)),
                }
            }
            let messages = texts.into_iter().take(MAX_MESSAGES).map(|(text, n)| if n == 1 { text } else { format!("{text} (x{n})") }).collect();
            let (id, name) = found.map(|m| (m.id.clone(), m.name.clone())).unwrap_or_default();
            errors.push(ModErrors { id, name, messages });
        }
        let ended = DateTime::<Local>::from(time).naive_local();
        Ok(Some(GameRun { id: log.start.clone(), ended, crashed: self.crashed(&log.started), errors }))
    }

    /// The mod is named next to it, and everyone knows the game folder.
    fn shorten(&self, text: &str, key: &str) -> String {
        let text = if key.is_empty() { text } else { text.strip_prefix(&format!("[{key}] ")).unwrap_or(text) };
        folder_regex(&self.game.root, r"[\\/]+").replace_all(text, "").into_owned()
    }

    /// Unreal writes a folder for every crash, next to the saves.
    fn crashed(&self, started: &str) -> bool {
        let Ok(start) = NaiveDateTime::parse_from_str(started, "%Y-%m-%d %H:%M:%S") else { return false };
        let all = self.env.saves_dir().parent().and_then(|p| dirs(&p.join("Crashes")).ok()).unwrap_or_default();
        all.iter().filter(|d| name_of(d).starts_with("UECC-")).any(|d| {
            let after = d.metadata().and_then(|m| m.created()).is_ok_and(|c| DateTime::<Local>::from(c).naive_local() >= start);
            // "Ensure" is a report about something odd. The game goes on after it.
            after && !read_text(&d.join("CrashContext.runtime-xml")).is_ok_and(|x| x.contains("<CrashType>Ensure</CrashType>"))
        })
    }

    /// A text for mod authors, so always in English. Folder names that could hold the player's name are left out.
    pub fn text(&self, launcher: &str, mods: &[Mod]) -> Res<String> {
        let run = self.last(mods)?;
        let or = |v: String| if v.is_empty() { "(unknown version)".to_string() } else { v };
        let (kit, ue) = (or(installer::modkit_state(self.game)?.version), or(installer::ue4ss_state(self.game)?.version));
        let mut b = format!("ModRack Launcher {launcher}, DCT ModKit {kit}, UE4SS {ue}, {}\n", win::system());
        b += &run.as_ref().map_or("The game has not run with mods yet.\n".into(), |r| {
            format!("Last game ended {}{}.\n", r.ended.format("%Y-%m-%d %H:%M"), if r.crashed { " with a crash" } else { "" })
        });
        b += "\nMods in load order:\n";
        for m in mods {
            b += &format!("- {} {}{}\n", m.id, m.version, if !m.on { " (off)" } else if m.partial { " (without its code patches)" } else { "" });
        }
        if mods.is_empty() {
            b += "- none\n";
        }
        b += "\nErrors in the last game:\n";
        let errors = run.map(|r| r.errors).unwrap_or_default();
        for e in &errors {
            for text in &e.messages {
                b += &format!("- {}: {}\n", if e.id.is_empty() { "DCT ModKit" } else { &e.id }, text.replace('\n', "\n  "));
            }
        }
        if errors.is_empty() {
            b += "- none\n";
        }
        Ok(self.clean(&b))
    }

    fn clean(&self, text: &str) -> String {
        static USERS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)[A-Z]:[\\/]+Users[\\/]+[^\\/\r\n]+").unwrap());
        let mut text = text.to_string();
        for (folder, name) in [(&self.game.root, "<game>"), (&self.env.documents_dir, "<documents>"), (&win::user_profile(), "<user>")] {
            text = folder_regex(folder, "").replace_all(&text, NoExpand(name)).into_owned();
        }
        USERS.replace_all(&text, NoExpand("<user>")).into_owned()
    }
}

/// Finds a folder no matter which slashes are used.
fn folder_regex(folder: &Path, more: &str) -> Regex {
    let parts: Vec<_> = folder.to_string_lossy().split(['\\', '/']).filter(|p| !p.is_empty()).map(regex::escape).collect();
    // In Linux a path starts with a slash, and the game sees it on the drive Z:.
    let start = if cfg!(windows) { "" } else { r"(?:\bZ:)?[\\/]+" };
    Regex::new(&format!("(?i){start}{}{more}", parts.join(r"[\\/]+"))).unwrap()
}

fn read(lines: &[String]) -> Option<Parsed> {
    static TIME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\[(\d{4}-\d\d-\d\d \d\d:\d\d:\d\d)\S*\]").unwrap());
    static START: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^DCT ModKit \S+ starting").unwrap());
    // The places where the ModKit names a mod in its errors.
    static OWNER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:code patches of )?\[([^\]]+)\]|^(?:mod|mod folder|duplicate mod id) '([^']+)'").unwrap());
    let mut run: Option<Parsed> = None;
    let mut first = "";
    let mut open: Option<(String, String, usize)> = None; // mod, text and its lines
    let finish = |open: &mut Option<(String, String, usize)>, run: &mut Option<Parsed>| {
        if let (Some((id, text, _)), Some(run)) = (open.take(), run) {
            run.errors.push((id, text));
        }
    };
    for line in lines {
        let Some(time) = TIME.captures(line) else {
            // Lines without a time continue the message above.
            if let Some((_, text, n)) = &mut open
                && !line.trim().is_empty()
            {
                *n += 1;
                if *n <= MAX_LINES {
                    *text += &format!("\n{}", line.trim_end());
                }
            }
            continue;
        };
        finish(&mut open, &mut run);
        if first.is_empty() {
            first = time.get(1).unwrap().as_str();
        }
        let Some((_, message)) = line.split_once("[DCTModKit] ") else { continue };
        let message = message.trim();
        // The ModKit was loaded again, so everything before is out of date.
        if START.is_match(message) {
            run = Some(Parsed { start: time[0].to_string(), started: first.to_string(), errors: vec![] });
        } else if let Some(text) = message.strip_prefix("ERROR: ") {
            let owner = OWNER.captures(text).and_then(|m| m.get(1).or(m.get(2))).map_or("", |m| m.as_str());
            open = Some((owner.to_string(), text.to_string(), 1));
        }
    }
    finish(&mut open, &mut run);
    run
}
