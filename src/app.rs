//! What the window can ask for. Everything here works without a window.
use crate::backups::{Backup, Backups};
use crate::common::*;
use crate::game::{Game, STEAM_APP_ID};
use crate::game_log;
use crate::installer::{self, Installer, Part, State};
use crate::lang::{self, t};
use crate::mods::{Mod, ModFolder, ModZip, Requires, is_id, twice};
use crate::options::Options;
use crate::profiles::{ProfileList, Profiles};
use crate::releases::{Net, Release, Releases, Source, Store};
use crate::report::{GameRun, Report};
use crate::resets::{Reset, Resets};
use crate::updater;
use crate::uplink::{Done, Item, Reply, Request, Upload};
use crate::win;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Everything the window shows, read anew after every change.
#[derive(Default)]
pub struct Shown {
    pub launcher_update: String,
    /// This start follows an update. Reported once.
    pub updated: bool,
    pub game: Option<PathBuf>,
    pub game_build: String,
    pub running: bool,
    pub run: Option<GameRun>,
    pub run_hidden: bool,
    pub reset: Option<Reset>,
    pub ue4ss: Part,
    pub modkit: Part,
    pub modkit_update: String,
    pub mods: Vec<Mod>,
    pub subscribed: Vec<Mod>,
    /// The same mod from here and from the Workshop.
    pub twice: Vec<(Mod, Mod)>,
    pub profiles: Option<ProfileList>,
    pub profiles_problem: String,
    /// The version each mod can go back to.
    pub older: HashMap<String, String>,
    pub store: Store,
    pub options: Options,
    pub offline: String,
    pub backups: Vec<Backup>,
}

impl Shown {
    pub fn ready(&self) -> bool {
        self.game.is_some() && self.ue4ss.state == State::Ok && self.modkit.state == State::Ok
    }
}

/// Needed mods that were installed or turned on, and those that still wait for a permission.
#[derive(Default, Debug)]
pub struct Along {
    pub done: Vec<String>,
    pub ask: Vec<String>,
}

/// What a mod needs from "requires" that is not installed in a fitting version.
#[derive(Default, Debug, Clone)]
pub struct Needs {
    /// Mods from the list that come with it, and whether they replace an older version.
    pub install: Vec<(Release, bool)>,
    /// Nowhere to be found.
    pub missing: Requires,
    /// Installed, but off.
    pub off: Vec<String>,
}

/// Where a mod to install comes from.
#[derive(Clone, Debug)]
pub enum From {
    Store(String),
    Zip(PathBuf),
}

pub struct Core {
    pub env: Arc<Env>,
    pub releases: Arc<Releases>,
    pub backups: Backups,
    installer: Installer,
    resets: Resets,
    game: Mutex<Option<Game>>,
    updated: AtomicBool,
    pub args: Vec<String>,
}

fn not_offered() -> Error {
    Error::User(t("This mod is no longer available on GitHub."))
}

impl Core {
    pub fn new(env: Env, net: impl Net + 'static, game: Option<PathBuf>, sources: Option<PathBuf>, args: Vec<String>) -> Core {
        let env = Arc::new(env);
        let releases = Arc::new(Releases::new(&env, net, sources));
        let backups = Backups { env: env.clone() };
        let core = Core {
            installer: Installer { env: env.clone(), releases: releases.clone(), backups: backups.clone() },
            resets: Resets { env: env.clone(), backups: backups.clone() },
            updated: args.iter().any(|a| a == updater::DONE).into(),
            game: Mutex::default(),
            env,
            releases,
            backups,
            args,
        };
        let saved = read_text(&core.game_file()).ok().map(|x| PathBuf::from(x.trim())).filter(|p| Game::is_game(p));
        let path = game.or(saved).or_else(Game::find).filter(|p| Game::is_game(p));
        if let Some(p) = path {
            core.use_game(Game::new(full(&p)));
        }
        core
    }

    fn use_game(&self, g: Game) {
        self.env.game_is(&g);
        *self.game.lock().unwrap() = Some(g);
    }

    fn game_file(&self) -> PathBuf {
        self.env.data_dir.join("game-folder.txt")
    }
    /// The game whose report the player closed.
    fn hidden_file(&self) -> PathBuf {
        self.env.data_dir.join("hidden-report.txt")
    }

    fn game(&self) -> Res<Game> {
        self.game.lock().unwrap().clone().ok_or_else(|| Error::User(t("Choose your game folder first.")))
    }
    pub fn mods(&self) -> Res<ModFolder> {
        Ok(ModFolder { env: self.env.clone(), game: self.game()? })
    }
    pub fn my_items(&self) -> Res<Vec<Item>> {
        match (self.env.steam)(&self.game()?, &Request::Mine)? {
            Reply::Mine(items) => Ok(items),
            Reply::Done(_) => Err(Error::Other("wrong answer".into())),
        }
    }
    pub fn upload(&self, u: Upload) -> Res<Done> {
        let copy = self.env.data_dir.join("upload");
        let clear = || if copy.is_dir() { std::fs::remove_dir_all(&copy) } else { Ok(()) };
        clear()?;
        std::fs::create_dir_all(&copy)?;
        let reply = (self.env.steam)(&self.game()?, &Request::Upload(u, copy.clone()));
        _ = clear();
        match reply? {
            Reply::Done(done) => Ok(done),
            Reply::Mine(_) => Err(Error::Other("wrong answer".into())),
        }
    }
    pub fn profiles(&self) -> Res<Profiles> {
        Ok(Profiles { mods: self.mods()?, backups: self.backups.clone() })
    }

    pub fn choose_folder(&self, folder: &Path) -> Res<()> {
        if !Game::is_game(folder) {
            return user(t("DataCenter Tycoon is not in this folder. In Steam, right-click the game and choose Manage, then Browse local files."));
        }
        self.use_game(Game::new(folder));
        Ok(write_text(&self.game_file(), &folder.to_string_lossy())?)
    }

    // Showing ------------------------------------------------------------------------

    pub fn state(&self, refresh: bool) -> Res<Shown> {
        let mut s = Shown { backups: self.backups.list()?, options: Options::load(&self.env), ..Shown::default() };
        let Some(g) = self.game().ok().filter(|g| Game::is_game(&g.root)) else { return Ok(s) };
        let mut kit_latest = String::new();
        let mut load = || -> Res<()> {
            s.store = self.releases.mods(refresh)?;
            kit_latest = self.releases.modkit(refresh)?.map(|r| r.version).unwrap_or_default();
            Ok(())
        };
        match load() {
            Err(Error::User(text)) => s.offline = text,
            Err(e) => return Err(e),
            Ok(()) => {
                // Mods matter more than this hint, so it may fail.
                if updater::POSSIBLE && let Ok(Some(r)) = self.releases.launcher(refresh) && compare_versions(&r.version, VERSION).is_gt() {
                    s.launcher_update = r.version;
                }
                s.offline = self.releases.problem(); // Older lists are shown then.
            }
        }
        s.updated = self.updated.swap(false, Relaxed);
        s.modkit = installer::modkit_state(&g)?;
        s.ue4ss = installer::ue4ss_state(&g)?;
        if s.modkit.state == State::Ok && compare_versions(&kit_latest, &s.modkit.version).is_gt() {
            s.modkit_update = kit_latest;
        }
        let mods = self.mods()?;
        s.mods = mods.list()?;
        s.subscribed = mods.subscribed().unwrap_or_default(); // Only a hint, so it may fail.
        s.twice = twice(&s.mods, &s.subscribed);
        match self.profiles()?.list(&s.mods) {
            Ok(p) => s.profiles = p,
            Err(Error::User(text)) => s.profiles_problem = text, // The mods still work.
            Err(e) => return Err(e),
        }
        s.running = (self.env.is_game_running)();
        if !s.running {
            s.run = Report { env: &self.env, game: &g }.last(&s.mods)?;
        }
        let hidden = read_text(&self.hidden_file()).unwrap_or_default();
        s.run_hidden = s.run.as_ref().is_none_or(|r| r.id == hidden);
        s.reset = self.resets.list(&g)?.into_iter().next();
        s.older = mods.older(&s.mods)?.into_iter().map(|(id, (version, _))| (id, version)).collect();
        s.game_build = g.build();
        s.game = Some(g.root);
        Ok(s)
    }

    pub fn log(&self, only_mods: bool) -> Res<Vec<String>> {
        game_log::log_lines(&self.game()?, only_mods)
    }
    pub fn report(&self) -> Res<String> {
        Report { env: &self.env, game: &self.game()? }.text(VERSION, &self.mods()?.list()?)
    }
    pub fn hide_report(&self, run: &str) -> Res<()> {
        Ok(write_text(&self.hidden_file(), run)?)
    }

    // Launcher and game ----------------------------------------------------------------

    /// The version of a newer launcher, or "".
    pub fn check_launcher(&self) -> Res<String> {
        let newest = self.releases.launcher(true)?;
        if self.releases.failed(&Source::launcher()) {
            return user(self.releases.problem());
        }
        Ok(newest.map(|r| r.version).filter(|v| compare_versions(v, VERSION).is_gt()).unwrap_or_default())
    }

    /// After a success the launcher has to close.
    pub fn update_launcher(&self) -> Res<()> {
        let Some(latest) = self.releases.launcher(false)? else {
            return user(t("The new version is no longer available on GitHub."));
        };
        updater::start(&self.releases.download(&latest)?, &self.args)
    }

    /// Proton has to let UE4SS load. False if that is not possible yet, because the game never ran.
    #[cfg(not(windows))]
    fn let_mods_load(&self) -> Res<bool> {
        let g = self.game()?;
        Ok((self.env.is_game_running)() || installer::ue4ss_state(&g)?.state != State::Ok || crate::proton::set_loader(&g, true)?)
    }
    #[cfg(windows)]
    fn let_mods_load(&self) -> Res<bool> {
        Ok(true)
    }

    /// After UE4SS is gone, Proton does not need the setting any more. It does no harm, so this may fail.
    fn forget_loader(&self) {
        #[cfg(not(windows))]
        if let Ok(g) = self.game() && !g.win64().join("dwmapi.dll").exists() {
            _ = crate::proton::set_loader(&g, false);
        }
    }

    /// Returns whether saves were backed up, whether the launcher closes now, and whether mods will load.
    pub fn play(&self) -> Res<(bool, bool, bool)> {
        let options = Options::load(&self.env);
        // The game may be running already, then its saves are in use.
        let saved = options.daily_backup && !(self.env.is_game_running)() && self.backups.daily()?.is_some();
        let loads = self.let_mods_load()?;
        win::open(format!("steam://rungameid/{STEAM_APP_ID}"))?;
        Ok((saved, options.close_on_play, loads))
    }

    pub fn setup(&self, step: &dyn Fn(i32)) -> Res<()> {
        self.installer.install(&self.game()?, step)?;
        // For players who start the game in Steam. "Play" tries it again and says what is wrong.
        _ = self.let_mods_load();
        Ok(())
    }
    pub fn remove_support(&self) -> Res<bool> {
        let gone = self.installer.remove(&self.game()?)?;
        self.forget_loader();
        Ok(gone)
    }
    pub fn reset(&self) -> Res<bool> {
        let saved = self.resets.create(&self.game()?)?;
        self.forget_loader();
        Ok(saved)
    }
    pub fn undo_reset(&self, id: &str) -> Res<()> {
        self.resets.restore(&self.game()?, id)?;
        _ = self.let_mods_load();
        Ok(())
    }

    // Mods -------------------------------------------------------------------------------

    /// Applies the collected changes. True if saves were backed up first, because they lose parts or buildables.
    pub fn apply(&self, on: &BTreeMap<String, bool>, order: Option<&[String]>) -> Res<bool> {
        self.env.require_game_closed()?;
        let mods = self.mods()?;
        let off: Vec<_> = mods.goes_off_from_saves(on)?.into_iter().map(|m| m.id).collect();
        let saved = !off.is_empty() && self.backups.create(&format!("Before turning off {}", off.join(", ")))?.is_some();
        mods.apply(on, order)?;
        Ok(saved)
    }

    pub fn approve(&self, id: &str) -> Res<bool> {
        self.env.require_game_closed()?;
        let saved = self.backups.create(&format!("Before allowing {id}"))?.is_some();
        self.mods()?.approve(id)?;
        self.mods()?.set_on(id, true)?;
        Ok(saved)
    }

    /// Saves lose the new parts and buildables of a mod that is off or gone, so they are copied first.
    fn backup_for_parts(&self, reason: &str, id: &str) -> Res<bool> {
        self.env.require_game_closed()?;
        Ok(self.mods()?.get(id)?.in_saves() && self.backups.create(&format!("{reason}{id}"))?.is_some())
    }
    pub fn go_back(&self, id: &str) -> Res<Mod> {
        self.backup_for_parts("Before going back to an older version of ", id)?;
        self.mods()?.go_back(id)
    }
    pub fn remove(&self, id: &str) -> Res<bool> {
        let saved = self.backup_for_parts("Before removing ", id)?;
        self.mods()?.remove(id)?;
        Ok(saved)
    }

    fn file_of(&self, from: &From) -> Res<(PathBuf, Option<String>)> {
        match from {
            From::Zip(file) => Ok((file.clone(), None)),
            From::Store(id) => {
                let r = self.releases.mods(false)?.mods.into_iter().find(|r| r.id == *id).ok_or_else(not_offered)?;
                Ok((self.releases.download(&r)?, Some(r.id)))
            }
        }
    }

    pub fn inspect(&self, file: &Path) -> Res<ModZip> {
        self.mods()?.inspect(file)
    }

    /// Looks into the needed mods too.
    pub fn needs(&self, from: &From) -> Res<Needs> {
        let mods = self.mods()?;
        let store = self.releases.mods(false)?.mods;
        let installed = mods.list()?;
        let info = mods.inspect(&self.file_of(from)?.0)?;
        let mut needs = Needs::default();
        let mut seen = HashSet::from([info.id.to_lowercase()]);
        let mut todo = VecDeque::from([info.requires]);
        while let Some(next) = todo.pop_front().filter(|_| seen.len() < 50) {
            for (id, min) in next {
                if !seen.insert(id.to_lowercase()) {
                    continue;
                }
                let fits = |v: &str| min.is_empty() || compare_versions(v, &min).is_ge();
                let have = installed.iter().find(|m| eq_ci(&m.id, &id));
                if let Some(m) = have.filter(|m| fits(&m.version)) {
                    if !m.on {
                        needs.off.push(m.id.clone());
                    }
                    continue;
                }
                match store.iter().find(|r| eq_ci(&r.id, &id)).filter(|r| fits(&r.version)) {
                    None => needs.missing.push((id, min)),
                    Some(r) => {
                        todo.push_back(mods.inspect(&self.releases.download(r)?)?.requires);
                        needs.install.push((r.clone(), have.is_some()));
                    }
                }
            }
        }
        Ok(needs)
    }

    /// Installs a mod with the needed ones the player agreed to. Those from the list, and installed ones that are off.
    pub fn install(&self, from: &From, deps: &[String], turn_on: &[String]) -> Res<(Mod, Along)> {
        let (file, expected) = self.file_of(from)?;
        self.env.require_game_closed()?;
        let mods = self.mods()?;
        let mut along = Along::default();
        // The deepest needs come last in the list, and are installed first.
        for id in deps.iter().rev().filter(|id| is_id(id)) {
            let (file, expected) = self.file_of(&From::Store(id.clone()))?;
            let m = mods.install(&file, expected.as_deref())?;
            if !m.on && m.changes_code {
                along.ask.push(m.name.clone());
            }
            along.done.push(m.name);
        }
        for id in turn_on {
            let Some(m) = mods.list()?.into_iter().find(|m| m.id == *id && !m.on && !m.blocked) else { continue };
            if m.waits() {
                along.ask.push(m.name);
                continue;
            }
            mods.set_on(id, true)?;
            along.done.push(m.name);
        }
        Ok((mods.install(&file, expected.as_deref())?, along))
    }

    pub fn backup(&self) -> Res<()> {
        if self.backups.create("Made by you")?.is_none() { user(t("There are no saves to back up yet.")) } else { Ok(()) }
    }

    pub fn save_language(&self, to: &str) -> Res<()> {
        lang::save(&self.env, to)
    }

    /// Opens a folder, and makes it first if it is missing.
    pub fn open_folder(&self, dir: &Path) -> Res<()> {
        std::fs::create_dir_all(dir)?;
        Ok(win::open(dir)?)
    }
    pub fn open_mods(&self) -> Res<()> {
        self.open_folder(&self.game()?.mods())
    }
    pub fn open_mod(&self, id: &str) -> Res<()> {
        let mods = self.mods()?;
        Ok(win::open(mods.dir_of(&mods.get(id)?))?)
    }
}
