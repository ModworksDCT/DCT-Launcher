use crate::common::*;
use crate::lang::{t, tf};
use chrono::{Local, NaiveDateTime};
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::SystemTime;

#[derive(Clone, Debug)]
pub struct Backup {
    pub id: String,
    pub time: NaiveDateTime,
    pub reason: String,
    pub files: usize,
    pub bytes: u64,
    /// The saves in it: path inside SaveGames and size. At most 50.
    pub saves: Vec<(String, u64)>,
}

#[derive(Clone)]
pub struct Backups {
    pub env: Arc<Env>,
}

fn is_save(p: &Path) -> bool {
    has_ending(&name_of(p), ".sav")
}

impl Backups {
    /// Copies all saves. Returns None if there are no saves yet.
    pub fn create(&self, reason: &str) -> Res<Option<Backup>> {
        let (saves, dir) = (&self.env.saves_dir(), self.env.backups_dir());
        if !entries(saves)?.iter().any(|p| p.is_file() && is_save(p)) {
            return Ok(None);
        }
        fs::create_dir_all(&dir)?;
        let done = unique_dir(&dir, &stamp());
        // "_" marks an unfinished copy; it only gets its real name once complete.
        let tmp = unique_dir(&dir, &format!("_{}", name_of(&done)));
        let copied = copy_dir(saves, &tmp.join("SaveGames")).and_then(|_| fs::write(tmp.join("reason.txt"), reason)).and_then(|_| move_to(&tmp, &done));
        if let Err(e) = copied {
            _ = fs::remove_dir_all(&tmp);
            return Err(e.into());
        }
        Ok(read(&done))
    }

    /// The backup of the day: only if there is none from today yet. None if nothing was copied.
    pub fn daily(&self) -> Res<Option<Backup>> {
        let today = Local::now().date_naive();
        if self.list()?.iter().any(|b| b.time.date() == today) { Ok(None) } else { self.create("Daily backup") }
    }

    pub fn list(&self) -> Res<Vec<Backup>> {
        let mut all: Vec<_> = dirs(&self.env.backups_dir())?.iter().filter_map(|d| read(d)).collect();
        all.sort_by(|a, b| (b.time, &b.id).cmp(&(a.time, &a.id)));
        Ok(all)
    }

    /// Copies a backup over the current saves, after backing those up. Saves with other names stay.
    pub fn restore(&self, id: &str) -> Res<()> {
        self.env.require_game_closed()?;
        if !self.list()?.iter().any(|b| b.id == id) {
            return user(t("This backup no longer exists."));
        }
        let saves = self.env.saves_dir();
        if saves.as_os_str().is_empty() {
            return user(t("Choose your game folder first."));
        }
        self.create("Before restoring a backup")?;
        let source = self.env.backups_dir().join(id).join("SaveGames");
        for f in files(&source)?.iter().filter(|f| is_save(f)) {
            let target = saves.join(relative(f, &source));
            fs::create_dir_all(target.parent().unwrap())?;
            let tmp = with_ending(&target, ".tmp");
            fs::copy(f, &tmp)?;
            // Steam Cloud compares times, so the restored save must count as new.
            fs::OpenOptions::new().write(true).open(&tmp)?.set_modified(SystemTime::now())?;
            fs::rename(&tmp, &target)?;
        }
        Ok(())
    }
}

fn read(dir: &Path) -> Option<Backup> {
    let id = name_of(dir);
    let time = stamp_time(&id)?;
    let folder = dir.join("SaveGames");
    if !folder.is_dir() {
        return None;
    }
    let saves: Vec<_> = files(&folder).ok()?.into_iter().filter(|f| is_save(f))
        .map(|f| (relative(&f, &folder).display().to_string(), f.metadata().map_or(0, |m| m.len()))).collect();
    let reason = read_text(&dir.join("reason.txt")).unwrap_or_default().trim().to_string();
    Some(Backup { id, time, reason, files: saves.len(), bytes: saves.iter().map(|s| s.1).sum(), saves: saves.into_iter().take(50).collect() })
}

/// Reasons are stored in English and translated when they are shown.
pub fn reason_text(reason: &str) -> String {
    let named: [(&str, fn(&str) -> String); 5] = [
        ("Before allowing ", |x| tf("Before allowing {0}", &[&x])),
        ("Before turning off ", |x| tf("Before turning off {0}", &[&x])),
        ("Before going back to an older version of ", |x| tf("Before going back to an older version of {0}", &[&x])),
        ("Before switching to the profile ", |x| tf("Before switching to the profile {0}", &[&x])),
        ("Before removing ", |x| tf("Before removing {0}", &[&x])),
    ];
    named.iter().find_map(|(start, text)| reason.strip_prefix(start).map(text)).unwrap_or_else(|| t(reason))
}
