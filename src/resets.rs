//! Takes all mods, the ModKit and UE4SS out of the game, whoever installed them. They are copied to the folder
//! "Before reset" first, so everything can be brought back as it was. Original game files and saves are not touched.
use crate::backups::Backups;
use crate::common::*;
use crate::game::Game;
use crate::installer::{self, State};
use crate::lang::{t, tf};
use chrono::NaiveDateTime;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Mods and tools that were taken out of the game in one step.
#[derive(Clone, Debug)]
pub struct Reset {
    pub id: String,
    pub time: NaiveDateTime,
    pub mods: usize,
}

#[derive(Clone)]
pub struct Resets {
    pub env: Arc<Env>,
    pub backups: Backups,
}

impl Resets {
    /// Everything that does not belong to the game, with its name in the copy.
    fn items(&self, g: &Game) -> [(&'static str, PathBuf); 4] {
        [
            ("DCTMods", g.mods()),
            ("ue4ss", g.ue4ss()),
            ("dwmapi.dll", g.win64().join("dwmapi.dll")),
            ("ue4ss-files.txt", installer::manifest_of(&self.env)),
        ]
    }

    /// Newest first. Only those of this copy of the game.
    pub fn list(&self, g: &Game) -> Res<Vec<Reset>> {
        let mut list = vec![];
        for dir in dirs(&self.env.resets_dir())? {
            let id = name_of(&dir);
            // A name with a space is finished, see restore.
            let Some(time) = stamp_time(&id).filter(|_| !id.contains(' ')) else { continue };
            let Ok(root) = read_text(&dir.join("game.txt")) else { continue };
            if !eq_ci(root.trim(), &full(&g.root).to_string_lossy()) {
                continue;
            }
            let mods = dirs(&dir.join("DCTMods"))?.iter().filter(|d| !name_of(d).starts_with(['_', '.']) && d.join("mod.json").is_file()).count();
            list.push(Reset { id, time, mods });
        }
        list.sort_by(|a, b| b.id.cmp(&a.id));
        Ok(list)
    }

    /// Returns true if saves were backed up too.
    pub fn create(&self, g: &Game) -> Res<bool> {
        self.env.require_modkit_free(g)?;
        if installer::ue4ss_state(g)?.state == State::Other {
            return user(t("Another mod tool that this launcher does not know is in the game folder. Remove it by hand first. Nothing was changed."));
        }
        if !self.items(g).iter().any(|(_, p)| p.exists()) {
            return user(t("There are no mods or tools to remove."));
        }
        let saved = self.backups.create("Before resetting the game")?.is_some();
        self.take_out(g, "")?;
        Ok(saved)
    }

    fn take_out(&self, g: &Game, ending: &str) -> Res<()> {
        let items: Vec<_> = self.items(g).into_iter().filter(|(_, p)| p.exists()).collect();
        let dir = self.env.resets_dir();
        fs::create_dir_all(&dir)?;
        let done = unique_dir(&dir, &(stamp() + ending));
        // "_" marks an unfinished copy; it only gets its real name once complete.
        let copy = unique_dir(&dir, &format!("_{}", name_of(&done)));
        let mut aside: Vec<(&Path, PathBuf)> = vec![];
        let result = (|| -> Res<()> {
            fs::create_dir_all(&copy)?;
            for (name, path) in &items {
                copy_all(path, &copy.join(name))?;
            }
            write_text(&copy.join("game.txt"), &full(&g.root).to_string_lossy())?;
            // Renaming fails at once if a program uses a file, so it is all or nothing.
            for (name, path) in &items {
                let to = unique_dir(path.parent().unwrap(), &format!("_removed-{name}"));
                move_to(path, &to)?;
                aside.push((path, to));
            }
            Ok(move_to(&copy, &done)?)
        })();
        if result.is_err() {
            for (from, to) in &aside {
                move_to(to, from)?;
            }
            if copy.exists() {
                _ = remove(&copy);
            }
            return result;
        }
        for (_, to) in &aside {
            if remove(to).is_err() {
                return user(if cfg!(windows) {
                    tf("Mods and tools are out of the game, but Windows kept some files. Delete this folder by hand: {0}", &[&to.display()])
                } else {
                    tf("Mods and tools are out of the game, but some files could not be deleted. Delete this folder by hand: {0}", &[&to.display()])
                });
            }
        }
        Ok(())
    }

    /// Brings everything back as it was. Mods and tools that were installed in the meantime are kept in the same folder.
    pub fn restore(&self, g: &Game, id: &str) -> Res<()> {
        self.env.require_modkit_free(g)?;
        if !self.list(g)?.iter().any(|r| r.id == id) {
            return user(t("This copy no longer exists."));
        }
        let place = self.env.resets_dir().join(id);
        let mut ready: Vec<(PathBuf, PathBuf)> = vec![];
        let result = (|| -> Res<()> {
            for (name, path) in self.items(g).into_iter().filter(|(name, _)| place.join(name).exists()) {
                let tmp = unique_dir(path.parent().unwrap(), &format!("_back-{name}"));
                ready.push((tmp.clone(), path));
                copy_all(&place.join(name), &tmp)?;
            }
            if self.items(g).iter().any(|(_, p)| p.exists()) {
                self.take_out(g, " replaced")?;
            }
            for (from, to) in &ready {
                move_to(from, to)?;
            }
            Ok(())
        })();
        for (from, _) in ready.iter().filter(|(from, _)| from.exists()) {
            _ = remove(from);
        }
        result?;
        Ok(move_to(&place, &unique_dir(&self.env.resets_dir(), &format!("{id} restored")))?)
    }
}

fn copy_all(from: &Path, to: &Path) -> Res<()> {
    if from.is_file() {
        return Ok(fs::copy(from, to).map(drop)?);
    }
    copy_dir(from, to)?;
    for f in files(from)? {
        if to.join(relative(&f, from)).metadata()?.len() != f.metadata()?.len() {
            return user(tf("{0} could not be copied. Nothing was changed.", &[&name_of(&f)]));
        }
    }
    Ok(())
}

fn remove(path: &Path) -> io::Result<()> {
    let all = if path.is_dir() { files(path)? } else { vec![path.to_path_buf()] };
    for f in all {
        let mut p = f.metadata()?.permissions();
        // Linux deletes such files anyway.
        if cfg!(windows) && p.readonly() {
            #[allow(clippy::permissions_set_readonly_false)] // On Windows this only clears the read-only mark.
            p.set_readonly(false);
            fs::set_permissions(&f, p)?;
        }
    }
    if path.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) }
}
