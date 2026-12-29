//! The window. Pages are in pages.rs, dialogs in dialogs.rs. Work runs on other threads and comes back as a closure.
pub mod dialogs;
pub mod look;
mod pages;
mod uplink;
pub mod words;

use crate::app::{Along, Core, From, Shown, VERSION};
use crate::common::{Error, Res, has_ending, name_of as file_name};
use crate::lang::{t, tf};
use crate::mods::{Mod, usable_ids};
use crate::profiles::ProfileChange;
use crate::releases::{Release, Source};
use crate::settings::{Setting, Val};
use crate::win;
use dialogs::{Ask, Dialog};
use eframe::egui::{self, Align2, Context, CornerRadius, CursorIcon, Frame, Id, Key, Panel, Pos2, Rect, ResizeDirection, Sense, Stroke, StrokeKind, Ui, ViewportCommand, pos2, vec2};
use look::*;
use serde_json::{Map, Value};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use words::*;

pub const NAME: &str = "ModRack Launcher";
pub const LAUNCHER_PAGE: &str = "https://github.com/ModworksDCT/DCT-Launcher/releases";
const ADD_MODS: &str = "https://github.com/ModworksDCT/DCT-Mods/blob/main/CONTRIBUTING.md";
/// From this width of the page on, details have their own place at the right.
const WIDE: f32 = 880.0;

/// A message box, for the time before and after the window.
pub fn message(text: &str, bad: bool) {
    // Linux may have no program that shows a message box.
    #[cfg(not(windows))]
    eprintln!("{text}");
    let level = if bad { rfd::MessageLevel::Error } else { rfd::MessageLevel::Info };
    rfd::MessageDialog::new().set_title(NAME).set_level(level).set_description(text).show();
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Mods,
    Get,
    Saves,
    Uplink,
    Settings,
}
#[derive(Clone, Copy, PartialEq)]
enum Filter {
    All,
    On,
    Off,
    Own,
    Community,
    Workshop,
}
#[derive(Clone, Copy, PartialEq)]
enum Sort {
    Downloads,
    Newest,
    Name,
}

enum Pick {
    Zip,
    Folder,
    Upload,
    Preview,
}
type Then = Box<dyn FnOnce(&mut App) + Send>;

pub struct App {
    core: Arc<Core>,
    ctx: Context,
    tx: Sender<Then>,
    rx: Receiver<Then>,
    /// Only one piece of work changes files at a time.
    turn: Arc<Mutex<()>>,
    running: Arc<AtomicBool>,
    s: Option<Arc<Shown>>,
    tab: Tab,
    /// The chosen mod or backup.
    sel: String,
    filter: Filter,
    query: String,
    sort: Sort,
    expanded: bool,
    busy: bool,
    /// Pieces of work whose result is not here yet.
    pending: Cell<usize>,
    updating: bool,
    /// The step of the setup that runs, or -1.
    step: i32,
    /// Changes the player collected: which mods are wanted on or off, and all ids in the wanted order.
    queue_on: BTreeMap<String, bool>,
    queue_order: Option<Vec<String>>,
    /// The settings of a mod, or why they can't be shown.
    settings: Option<(String, Result<Vec<Setting>, String>)>,
    /// A number the player is still changing: mod, setting and value.
    draft: Option<(String, String, f64)>,
    uplink: uplink::Uplink,
    dialog: Option<Dialog>,
    toast: Option<(String, bool, Instant)>,
    pick: Option<Pick>,
    close_at: Option<Instant>,
    focused: bool,
}

impl App {
    pub fn new(ctx: &Context, core: Core) -> App {
        fonts(ctx);
        style(ctx);
        let (tx, rx) = channel();
        let core = Arc::new(core);
        let running = Arc::new(AtomicBool::new(false));
        // The game may be started or closed at any time.
        let (weak, seen, waker) = (Arc::downgrade(&core), running.clone(), ctx.clone());
        std::thread::spawn(move || {
            while let Some(core) = weak.upgrade() {
                let now = (core.env.is_game_running)();
                if seen.swap(now, Relaxed) != now {
                    waker.request_repaint();
                }
                drop(core);
                std::thread::sleep(Duration::from_secs(3));
            }
        });
        let mut app = App {
            core, ctx: ctx.clone(), tx, rx, turn: Arc::default(), running, s: None, tab: Tab::Mods, sel: String::new(), filter: Filter::All, query: String::new(),
            sort: Sort::Downloads, expanded: false, busy: false, pending: Cell::new(0), updating: false, step: -1, queue_on: BTreeMap::new(), queue_order: None, settings: None,
            draft: None, uplink: Default::default(), dialog: None, toast: None, pick: None, close_at: None, focused: true,
        };
        app.load(false);
        app
    }

    /// Nothing runs in the background.
    pub fn idle(&self) -> bool {
        self.s.is_some() && !self.busy && self.pending.get() == 0
    }

    // Work on other threads --------------------------------------------------------

    /// Work that only reads, and may run next to anything else.
    fn look<T: Send + 'static>(&self, work: impl FnOnce(&Core) -> Res<T> + Send + 'static, done: impl FnOnce(&mut App, Res<T>) + Send + 'static) {
        let (core, tx, ctx) = (self.core.clone(), self.tx.clone(), self.ctx.clone());
        self.pending.set(self.pending.get() + 1);
        std::thread::spawn(move || {
            let result = catch_unwind(AssertUnwindSafe(|| work(&core))).unwrap_or_else(|e| {
                let text = e.downcast_ref::<String>().cloned().or(e.downcast_ref::<&str>().map(|s| s.to_string()));
                Err(Error::Other(text.unwrap_or_default()))
            });
            _ = tx.send(Box::new(move |app: &mut App| {
                app.pending.set(app.pending.get() - 1);
                done(app, result)
            }));
            ctx.request_repaint();
        });
    }

    fn job<T: Send + 'static>(&self, work: impl FnOnce(&Core) -> Res<T> + Send + 'static, done: impl FnOnce(&mut App, Res<T>) + Send + 'static) {
        let turn = self.turn.clone();
        self.look(move |core| {
            let _turn = turn.lock().unwrap_or_else(|e| e.into_inner());
            work(core)
        }, done);
    }

    fn load(&mut self, refresh: bool) {
        self.load_then(refresh, |_| {});
    }
    fn load_then(&mut self, refresh: bool, then: impl FnOnce(&mut App) + Send + 'static) {
        self.job(move |core| core.state(refresh), move |app, result| {
            match result {
                Ok(s) => {
                    if s.updated {
                        app.say(tf("ModRack Launcher was updated to {0}", &[&VERSION]));
                    }
                    app.s = Some(Arc::new(s));
                    app.tidy_queue();
                    app.load_settings();
                }
                Err(e) => {
                    app.s.get_or_insert_default();
                    app.say_bad(e.shown());
                }
            }
            then(app);
        });
    }

    /// Runs a change, shows the result and reads anew what is on disk.
    fn act<T: Send + 'static>(&mut self, work: impl FnOnce(&Core) -> Res<T> + Send + 'static, done: impl FnOnce(&mut App, T) -> String + Send + 'static) {
        self.act_then(work, done, |_| {});
    }
    fn act_then<T: Send + 'static>(
        &mut self, work: impl FnOnce(&Core) -> Res<T> + Send + 'static, done: impl FnOnce(&mut App, T) -> String + Send + 'static, then: impl FnOnce(&mut App) + Send + 'static,
    ) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.job(work, move |app, result| {
            app.step = -1;
            match result {
                Ok(x) => {
                    let text = done(app, x);
                    app.say(text);
                }
                Err(e) => app.say_bad(e.shown()),
            }
            app.load_then(false, |app| {
                app.busy = false;
                then(app);
            });
        });
    }
    /// Runs something that changes nothing the page shows. Only mistakes are reported.
    fn run(&mut self, work: impl FnOnce(&Core) -> Res<()> + Send + 'static) {
        self.job(work, |app, r| {
            if let Err(e) = r {
                app.say_bad(e.shown());
            }
        });
    }

    fn say(&mut self, text: impl Into<String>) {
        let text = text.into();
        if !text.is_empty() {
            self.toast = Some((text, false, Instant::now() + Duration::from_secs(5)));
        }
    }
    fn say_bad(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), true, Instant::now() + Duration::from_secs(12)));
    }

    // State ------------------------------------------------------------------------

    fn shown(&self) -> Arc<Shown> {
        self.s.clone().unwrap_or_default()
    }
    fn locked(&self) -> bool {
        self.busy || self.shown().running
    }
    fn named(&self, id: &str) -> String {
        let s = self.shown();
        s.mods.iter().find(|m| m.id == id).map(mod_name).or(s.store.mods.iter().find(|r| r.id == id).map(store_name)).unwrap_or_else(|| name_of(id, id))
    }
    fn names(&self, ids: &[String]) -> String {
        ids.iter().map(|id| self.named(id)).collect::<Vec<_>>().join(", ")
    }
    fn go(&mut self, tab: Tab) {
        (self.tab, self.sel, self.filter, self.query) = (tab, String::new(), Filter::All, String::new());
        self.settings = None;
    }
    fn select(&mut self, id: &str) {
        self.sel = if self.sel == id { String::new() } else { id.to_string() };
        self.load_settings();
    }

    fn load_settings(&mut self) {
        let s = self.shown();
        let Some(m) = s.mods.iter().find(|m| self.tab == Tab::Mods && m.id == self.sel && m.has_settings) else {
            self.settings = None;
            return;
        };
        let found = self.core.mods().and_then(|mods| mods.settings(&m.id, &crate::lang::for_mods()));
        self.settings = Some((m.id.clone(), found.map_err(|e| e.shown())));
    }
    fn save_settings(&mut self, id: &str, values: Vec<(String, Val)>) {
        let (id, name) = (id.to_string(), self.named(id));
        let values: Map<String, Value> = values.into_iter().map(|(k, v)| (k, v.json())).collect();
        self.job(move |core| core.mods()?.save_settings(&id, &values, "en"), move |app, r| {
            match r {
                Ok(()) => app.say(tf("Settings of {0} saved", &[&name])),
                Err(e) => app.say_bad(e.shown()),
            }
            app.load_settings();
        });
    }

    // The queue: changes wait until the player applies them ------------------------

    fn is_on(&self, m: &Mod) -> bool {
        self.queue_on.get(&m.id).copied().unwrap_or(m.on)
    }
    fn waits(&self, m: &Mod) -> bool {
        self.queue_on.contains_key(&m.id)
    }
    fn queue_count(&self) -> usize {
        self.queue_on.len() + self.queue_order.is_some() as usize
    }
    fn clear_queue(&mut self) {
        self.queue_on.clear();
        self.queue_order = None;
    }
    /// All mods in the order the player wants.
    fn in_order(&self) -> Vec<Mod> {
        let mut all = self.shown().mods.clone();
        if let Some(order) = &self.queue_order {
            all.sort_by_key(|m| order.iter().position(|id| *id == m.id).unwrap_or(usize::MAX));
        }
        all
    }
    /// After every load: what is done or gone is no longer waiting.
    fn tidy_queue(&mut self) {
        let s = self.shown();
        self.queue_on.retain(|id, want| s.mods.iter().any(|m| m.id == *id && m.on != *want && !m.blocked));
        let base = usable_ids(&s.mods);
        let still = |order: &Vec<String>| order.len() == base.len() && order.iter().all(|id| base.contains(id)) && *order != base;
        self.queue_order = self.queue_order.take().filter(still);
    }
    fn toggle(&mut self, m: &Mod) {
        if self.locked() || m.blocked {
            return;
        }
        let want = !self.is_on(m);
        if want && m.waits() {
            return self.allow_code(m);
        }
        if want == m.on {
            self.queue_on.remove(&m.id);
        } else {
            self.queue_on.insert(m.id.clone(), want);
        }
    }
    fn shift(&mut self, id: &str, by: isize) {
        let base = usable_ids(&self.shown().mods);
        let mut order = self.queue_order.clone().unwrap_or(base.clone());
        let Some(i) = order.iter().position(|x| x == id) else { return };
        let Some(j) = i.checked_add_signed(by).filter(|j| *j < order.len()) else { return };
        order.swap(i, j);
        self.queue_order = Some(order).filter(|o| *o != base);
    }
    fn apply_queue(&mut self, then: Option<Then>) {
        let s = self.shown();
        let off: Vec<_> = s.mods.iter().filter(|m| m.on && m.in_saves() && self.queue_on.get(&m.id) == Some(&false)).collect();
        // What comes next runs once the changes are on disk and the page shows them.
        let go = |app: &mut App| {
            let (on, order) = (app.queue_on.clone(), app.queue_order.clone());
            app.act_then(move |core| core.apply(&on, order.as_deref()), |app, saved| {
                app.clear_queue();
                if saved { t("Saves backed up. Changes applied") } else { t("Changes applied") }
            }, |app| {
                if let Some(then) = then.filter(|_| app.queue_count() == 0) {
                    then(app);
                }
            });
        };
        let (title, texts) = match off.as_slice() {
            [] => return go(self),
            [one] => (tf("Turn off {0}?", &[&mod_name(one)]), parts_warning(one)),
            many => {
                let names = many.iter().map(|m| mod_name(m)).collect::<Vec<_>>().join(", ");
                let mut texts = vec![tf("These mods go off: {0}.", &[&names])];
                texts.extend(saves_lose(many.iter().copied()));
                texts.push(t("When the game saves after that, the change is permanent. Switching back does not bring them back, only a backup does."));
                (tf("Turn off {0} mods?", &[&many.len()]), texts)
            }
        };
        self.ask(Ask::new(title, texts, t("Back up saves and apply"), t("Keep them on"), go));
    }
    /// Something else needs the mods as they are on disk: apply or drop the waiting changes first.
    fn settle(&mut self, next: impl FnOnce(&mut App) + Send + 'static) {
        let n = self.queue_count();
        if n == 0 {
            return next(self);
        }
        let what = if n == 1 { t("1 change") } else { tf("{0} changes", &[&n]) };
        let next = Arc::new(Mutex::new(Some(next)));
        let other = next.clone();
        let ask = Ask::new(t("Apply your changes first?"), vec![tf("{0} are waiting. They belong to the mods you use now.", &[&what])], t("Apply changes"), t("Discard them"), move |app| {
            app.apply_queue(Some(Box::new(move |app| {
                if let Some(next) = next.lock().unwrap().take() {
                    next(app);
                }
            })));
        });
        self.ask(ask.or(move |app| {
            app.clear_queue();
            if let Some(next) = other.lock().unwrap().take() {
                next(app);
            }
        }));
    }

    fn ask(&mut self, ask: Ask) {
        self.dialog = Some(Dialog::Ask(ask));
    }

    // Mods ---------------------------------------------------------------------------

    fn allow_code(&mut self, m: &Mod) {
        let (id, name) = (m.id.clone(), mod_name(m));
        let texts = vec![
            tf("{0} changes the game while it runs. No game file is modified, but a faulty mod could crash the game or damage a save.", &[&name]),
            t("What you build with it stays in your save, even after you remove the mod."),
        ];
        let (yes, no) = if m.partial { (t("Back up saves and allow"), t("Cancel")) } else { (t("Back up saves and turn on"), t("Keep it off")) };
        self.ask(Ask::new(t("Let this mod change game code?"), texts, yes, no, move |app| {
            app.queue_on.remove(&id);
            app.act(move |core| core.approve(&id), move |_, saved| if saved { tf("Saves backed up. {0} turned on", &[&name]) } else { tf("{0} turned on", &[&name]) });
        }));
    }

    fn install(&mut self, r: &Release) {
        let (from, name) = (From::Store(r.id.clone()), store_name(r));
        if !r.community || self.shown().mods.iter().any(|m| m.id == r.id) {
            return self.with_needs(from, r.id.clone(), name);
        }
        let id = r.id.clone();
        let texts = vec![
            tf("This is a community mod by {0}, not by MajinBarx. The project is on the launcher's list, but new versions are not reviewed one by one.", &[&r.author]),
            t("Mods can run their own code on your PC when the game starts. Only install mods from people you trust."),
        ];
        self.ask(Ask::new(tf("Install {0}?", &[&name]), texts, t("Install mod"), t("Cancel"), move |app| app.with_needs(from, id, name)));
    }

    /// Mods from "requires" come along: the player sees which, and can say no.
    fn with_needs(&mut self, from: From, id: String, name: String) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.say(tf("Looking at what {0} needs", &[&name]));
        let place = from.clone();
        self.job(move |core| core.needs(&place), move |app, r| {
            (app.busy, app.toast) = (false, None);
            match r {
                Err(e) => app.say_bad(e.shown()),
                Ok(n) if n.install.is_empty() && n.off.is_empty() && n.missing.is_empty() => app.install_now(from, id, name, vec![], vec![]),
                Ok(needs) => app.dialog = Some(Dialog::Needs { from, id, name, needs }),
            }
        });
    }

    fn install_now(&mut self, from: From, id: String, name: String, deps: Vec<String>, turn_on: Vec<String>) {
        let had = self.shown().mods.iter().any(|m| m.id == id);
        self.act(move |core| core.install(&from, &deps, &turn_on), move |_, (m, Along { done, ask })| {
            let first = if m.partial {
                tf("{0} updated. Its code patches are off until you allow them again.", &[&name])
            } else if !m.on {
                tf("{0} installed. Turn it on under My mods.", &[&name])
            } else if had {
                tf("{0} updated", &[&name])
            } else {
                tf("{0} installed and turned on", &[&name])
            };
            let with = if done.is_empty() { String::new() } else { tf("With it: {0}", &[&done.join(", ")]) };
            let again = if ask.is_empty() { String::new() } else { tf("Allow code patches again: {0}", &[&ask.join(", ")]) };
            join([first, with, again], ". ")
        });
    }

    fn install_missing(&mut self, all: Vec<Release>) {
        let (n, first) = (all.len(), all.first().map(store_name).unwrap_or_default());
        self.act(move |core| {
            for r in &all {
                let from = From::Store(r.id.clone());
                let needs = core.needs(&from)?;
                core.install(&from, &needs.install.iter().map(|x| x.0.id.clone()).collect::<Vec<_>>(), &needs.off)?;
            }
            Ok(())
        }, move |_, ()| if n == 1 { tf("{0} installed", &[&first]) } else { tf("{0} mods installed", &[&n]) });
    }

    fn updates(&self) -> Vec<Release> {
        let s = self.shown();
        s.mods.iter().filter_map(|m| update_of(&s, m)).cloned().collect()
    }
    fn update_all(&mut self, all: Vec<Release>) {
        if let [one] = all.as_slice() {
            return self.install(one);
        }
        let (n, s) = (all.len(), self.shown());
        self.act(move |core| {
            let (mut off, mut again) = (vec![], vec![]);
            for r in &all {
                let (m, _) = core.install(&From::Store(r.id.clone()), &[], &[])?;
                if !m.on && s.mods.iter().any(|x| x.id == r.id && x.on) {
                    off.push(mod_name(&m));
                }
                if m.partial {
                    again.push(mod_name(&m));
                }
            }
            Ok((off.join(", "), again.join(", ")))
        }, move |_, (off, again)| {
            let off = if off.is_empty() { off } else { tf("Turn on again: {0}", &[&off]) };
            let again = if again.is_empty() { again } else { tf("Allow code patches again: {0}", &[&again]) };
            join([tf("{0} mods updated", &[&n]), off, again], ". ")
        });
    }

    fn go_back(&mut self, m: &Mod, to: &str) {
        let (id, name) = (m.id.clone(), mod_name(m));
        let mut texts = vec![t("The older version comes back with the settings it had then. The current version is moved to the folder Removed mods.")];
        if m.has_parts {
            texts.push(t("If the older version does not have all new parts, they turn into normal parts in your saves. So your saves are backed up first."));
        }
        if m.has_buildables {
            texts.push(t("If the older version does not have all buildables, the missing ones disappear from your saves. So your saves are backed up first."));
        }
        if m.changes_code {
            texts.push(t("If the older version changes game code, you have to allow that again."));
        }
        if update_of(&self.shown(), m).is_none() {
            texts.push(t("The launcher will offer the newer version again as an update."));
        }
        self.ask(Ask::new(tf("Go back to {0} {1}?", &[&name, &to]), texts, t("Go back"), t("Cancel"), move |app| {
            app.act(move |core| core.go_back(&id), move |_, m| {
                if m.waits() { tf("{0} is back to version {1}. Allow its code patches again to use them.", &[&name, &m.version]) } else { tf("{0} is back to version {1}.", &[&name, &m.version]) }
            });
        }));
    }

    fn remove(&mut self, m: &Mod) {
        let (id, name) = (m.id.clone(), mod_name(m));
        let (texts, yes) = if m.in_saves() && m.on {
            let mut all = parts_warning(m);
            all.push(t("The mod is moved to the folder Removed mods, so you can bring it back."));
            (all, t("Back up saves and remove"))
        } else {
            (vec![t("The mod is moved to the folder Removed mods, so you can bring it back. What you built with it stays in your save.")], t("Remove mod"))
        };
        self.ask(Ask::new(tf("Remove {0}?", &[&name]), texts, yes, t("Keep it"), move |app| {
            app.queue_on.remove(&id);
            app.act(move |core| core.remove(&id), move |_, saved| if saved { tf("Saves backed up. {0} removed", &[&name]) } else { tf("{0} removed", &[&name]) });
        }));
    }

    fn zip(&mut self, file: PathBuf) {
        let place = file.clone();
        self.job(move |core| core.inspect(&place), move |app, r| {
            let z = match r {
                Ok(z) => z,
                Err(e) => return app.say_bad(e.shown()),
            };
            let runs = if z.changes_code && z.in_saves() && !z.replaces.is_empty() {
                t("It changes game code. These changes stay off until you allow them again.")
            } else if z.changes_code {
                t("It changes game code and starts turned off. You decide when to allow it.")
            } else if z.has_script {
                t("It runs its own code on your PC when the game starts.")
            } else if z.has_parts {
                t("It adds new hardware parts to the game.")
            } else if z.has_buildables {
                t("It adds new buildables to the game.")
            } else {
                t("It only changes game values.")
            };
            let by = if z.author.is_empty() { tf("Version {0}.", &[&z.version]) } else { tf("Version {0} by {1}.", &[&z.version, &z.author]) };
            let update = !z.replaces.is_empty();
            let instead = if update { tf("Replaces version {0}. Your settings stay.", &[&z.replaces]) } else { String::new() };
            let (title, yes) = if update { (tf("Update {0}?", &[&z.name]), t("Update mod")) } else { (tf("Install {0}?", &[&z.name]), t("Install mod")) };
            let texts = vec![join([by, instead], " "), runs, t("Only install mods from people you trust.")];
            let name = name_of(&z.id, &z.name);
            app.ask(Ask::new(title, texts, yes, t("Cancel"), move |app| app.with_needs(From::Zip(file), z.id, name)));
        });
    }

    /// The page has the button to subscribe.
    fn open_steam(&mut self, item: &str) {
        let page = format!("steam://url/CommunityFilePage/{item}");
        self.run(move |_| Ok(win::open(page)?));
    }
    fn open_page(&mut self, r: &Release) {
        let r = r.clone();
        self.run(move |_| {
            let own = Source::new(&r.repo, "").holds(&r.page, "releases/");
            Ok(win::open(if own { r.page } else { format!("https://github.com/{}/releases", r.repo) })?)
        });
    }
    fn open_web(&mut self, page: &'static str) {
        self.run(move |_| Ok(win::open(page)?));
    }

    // Game and launcher ----------------------------------------------------------------

    fn play(&mut self) {
        if self.locked() {
            return;
        }
        // Steam takes the upload for the running game.
        if !self.uplink.uploading.is_empty() {
            return self.say(t("Please wait until this is finished."));
        }
        self.settle(|app| {
            app.job(|core| core.play(), |app, r| match r {
                Err(e) => app.say_bad(e.shown()),
                Ok((saved, close, loads)) => {
                    let saved = if saved { t("Saves backed up for today.") } else { String::new() };
                    let closes = if close { t("The launcher closes now.") } else { String::new() };
                    let later = if loads { String::new() } else { t("Proton sets the game up at this first start. Mods load from the next start with Play on.") };
                    app.say(join([saved, t("Starting DataCenter Tycoon through Steam"), later, closes], " "));
                    app.close_at = close.then(|| Instant::now() + Duration::from_millis(2500));
                }
            });
        });
    }
    fn update_launcher(&mut self) {
        if self.busy || !self.uplink.uploading.is_empty() {
            return;
        }
        (self.busy, self.updating) = (true, true);
        // After a success the launcher closes, so everything stays locked until then.
        self.job(|core| core.update_launcher(), |app, r| match r {
            Ok(()) => app.close_at = Some(Instant::now()),
            Err(e) => {
                (app.busy, app.updating) = (false, false);
                app.say_bad(e.shown());
            }
        });
    }
    fn setup(&mut self) {
        if self.busy {
            return;
        }
        self.step = 0;
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        self.act(move |core| {
            core.setup(&|n| {
                _ = tx.send(Box::new(move |app| app.step = n));
                ctx.request_repaint();
            })
        }, |_, ()| t("Mod support is installed"));
    }
    fn reset_all(&mut self) {
        let s = self.shown();
        let mut texts = vec![t("This takes all mods, the DCT ModKit and UE4SS out of the game in one step, also those you installed without this launcher. After that, the game runs as it did before mods.")];
        texts.extend(saves_lose(s.mods.iter().filter(|m| m.on)));
        texts.push(t("Your saves are backed up and stay as they are. What you built with mods stays in them."));
        texts.push(t("Mods, settings and tools are kept in the folder Before reset. You can bring everything back with one click."));
        self.ask(Ask::new(t("Remove all mods and tools?"), texts, t("Remove everything"), t("Cancel"), |app| {
            app.clear_queue();
            app.act(|core| core.reset(), |_, _| t("All mods and tools are removed. The game is as it was before."));
        }));
    }
    fn undo_reset(&mut self) {
        let s = self.shown();
        let Some(r) = s.reset.clone() else { return };
        let mods = if r.mods == 1 { t("1 mod") } else { tf("{0} mods", &[&r.mods]) };
        let mut texts = vec![tf("Everything comes back as it was before the reset on {0}: {1}, their settings, the DCT ModKit and UE4SS.", &[&when(r.time), &mods])];
        if !s.mods.is_empty() || s.modkit.state == crate::installer::State::Ok {
            texts.push(t("What you installed since then is moved to the folder Before reset."));
        }
        self.ask(Ask::new(t("Bring back mods and tools?"), texts, t("Bring everything back"), t("Cancel"), move |app| {
            app.act(move |core| core.undo_reset(&r.id), |_, ()| t("Your mods and tools are back"));
        }));
    }
    fn remove_support(&mut self) {
        let s = self.shown();
        let on = s.mods.iter().filter(|m| m.on);
        let mut texts = vec![t("Mods stop working until you install it again. Your mods and their settings stay in the game folder, and your saves are not touched.")];
        texts.extend(saves_lose(on.clone()));
        if on.clone().any(|m| m.in_saves()) {
            texts.push(t("Back up your saves first under Saves."));
        }
        texts.push(t("UE4SS is only removed if this launcher installed it and no other mods use it."));
        self.ask(Ask::new(t("Remove mod support?"), texts, t("Remove mod support"), t("Keep it"), |app| {
            app.clear_queue();
            app.act(|core| core.remove_support(), |_, ue| if ue { t("DCT ModKit and UE4SS removed") } else { t("DCT ModKit removed. UE4SS stays.") });
        }));
    }
    fn copy_report(&mut self) {
        self.job(|core| core.report(), |app, r| match r {
            Ok(text) => {
                app.ctx.copy_text(text);
                app.say(t("Report copied. Paste it into your message to the mod's author."));
            }
            Err(e) => app.say_bad(e.shown()),
        });
    }
    fn set_language(&mut self, to: String) {
        self.job(move |core| core.save_language(&to), |app, r| {
            if let Err(e) = r {
                app.say_bad(e.shown());
            }
            fonts(&app.ctx);
            app.load(false);
        });
    }

    // Profiles --------------------------------------------------------------------------

    fn profile_done(&self, c: &ProfileChange) -> String {
        let first = if c.saved { tf("Profile {0} is active. Saves backed up.", &[&c.name]) } else { tf("Profile {0} is active.", &[&c.name]) };
        join([first, if c.ask.is_empty() { String::new() } else { tf("Allow code patches again: {0}", &[&self.names(&c.ask)]) }], " ")
    }
    fn use_profile(&mut self, id: &str) {
        if self.locked() || self.shown().profiles.as_ref().is_none_or(|p| p.active == id) {
            return;
        }
        let id = id.to_string();
        self.settle(move |app| {
            let s = app.shown();
            let Some(p) = s.profiles.as_ref().and_then(|l| l.all.iter().find(|p| p.id == id)) else { return };
            let go = move |app: &mut App| app.act(move |core| core.profiles()?.switch(&id), |app, c| app.profile_done(&c));
            if p.loses_parts.is_empty() {
                return go(app);
            }
            let lost: Vec<_> = s.mods.iter().filter(|m| p.loses_parts.contains(&m.id)).collect();
            let of = |has: fn(&Mod) -> bool| lost.iter().filter(|m| has(m)).map(|m| mod_name(m)).collect::<Vec<_>>().join(", ");
            let (parts, buildables) = (of(|m| m.has_parts), of(|m| m.has_buildables));
            let mut texts = vec![tf("These mods go off: {0}.", &[&app.names(&p.loses_parts)])];
            if !parts.is_empty() {
                texts.push(tf("Without {0}, a save loads their hardware parts as the normal parts they are based on.", &[&parts]));
            }
            if !buildables.is_empty() {
                texts.push(tf("Without {0}, a save loses their placed buildables, together with their cables.", &[&buildables]));
            }
            texts.push(t("When the game saves after that, the change is permanent. Switching back does not bring them back, only a backup does."));
            app.ask(Ask::new(tf("Switch to {0}?", &[&p.name]), texts, t("Back up saves and switch"), t("Stay here"), go));
        });
    }
    fn share_profile(&mut self) {
        let now = self.shown().profiles.as_ref().and_then(|l| l.all.iter().find(|p| p.id == l.active).cloned());
        let id = now.as_ref().map(|p| p.id.clone()).unwrap_or_default();
        self.job(move |core| core.profiles()?.code(&id), move |app, r| match r {
            Err(e) => app.say_bad(e.shown()),
            Ok(code) => {
                app.ctx.copy_text(code.clone());
                app.dialog = Some(Dialog::Share { title: now.map_or_else(|| t("Share your mods"), |p| tf("Share {0}", &[&p.name])), code });
            }
        });
    }
    fn new_profile(&mut self) {
        self.settle(|app| app.dialog = Some(Dialog::new_profile()));
    }
    fn add_code(&mut self) {
        self.settle(|app| app.dialog = Some(Dialog::Code { value: String::new(), error: String::new(), fresh: true }));
    }

    // The frame ---------------------------------------------------------------------------

    fn title_bar(&mut self, ui: &mut Ui) {
        let s = self.shown();
        Panel::top("title").exact_size(44.0).show_separator_line(false).frame(Frame::new().fill(BAR)).show(ui, |ui| {
            let bar = ui.max_rect();
            let drag = ui.interact(bar, Id::unique("drag"), Sense::click_and_drag());
            let max = ui.input(|i| i.viewport().maximized.unwrap_or(false));
            if drag.double_clicked() {
                ui.send_viewport_cmd(ViewportCommand::Maximized(!max));
            } else if drag.drag_started() {
                ui.send_viewport_cmd(ViewportCommand::StartDrag);
            }
            logo(ui.painter(), Rect::from_center_size(pos2(32.0, bar.center().y), vec2(22.0, 22.0)));
            let name = left(ui.painter(), pos2(64.0, bar.center().y), NAME, bold(16.0), INK, 300.0);
            let version = left(ui.painter(), pos2(72.0 + name, bar.center().y), VERSION, body(13.5), DIM, 100.0);
            let mut x = bar.right();
            for (i, name, cmd) in [
                (Icon::Close, t("Close"), ViewportCommand::Close), (Icon::Maximize, if max { t("Restore") } else { t("Maximize") }, ViewportCommand::Maximized(!max)),
                (Icon::Minimize, t("Minimize"), ViewportCommand::Minimized(true)),
            ] {
                x -= 46.0;
                let r = ui.interact(Rect::from_min_size(pos2(x, bar.top()), vec2(46.0, bar.height())), Id::unique(&name), Sense::click());
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
                if r.hovered() || r.has_focus() {
                    ui.painter().rect_filled(r.rect, 0.0, if i == Icon::Close { egui::Color32::from_rgb(0xb4, 0x35, 0x35) } else { ROW_ON });
                }
                icon(ui.painter(), i, r.rect.center(), 17.0, if r.hovered() { INK } else { SOFT });
                if r.clicked() {
                    ui.send_viewport_cmd(cmd);
                }
            }
            let build = if s.game_build.is_empty() { String::new() } else { tf("DataCenter Tycoon build {0}", &[&s.game_build]) };
            let kit = if s.modkit.version.is_empty() { String::new() } else { format!("DCT ModKit {}", s.modkit.version) };
            let info = one_line(ui.painter(), &join([build, kit], "   ·   "), body(13.5), DIM, x - 110.0 - name - version);
            ui.painter().galley(pos2(x - 16.0 - info.size().x, bar.center().y - info.size().y / 2.0), info, DIM);
        });
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        let s = self.shown();
        let wide = self.expanded;
        let item = |ui: &mut Ui, i: Icon, name: &str, active: bool, dot: bool| {
            let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::click());
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), active, name));
            if active || r.hovered() || r.has_focus() {
                ui.painter().rect(rect, 10.0, if active { egui::Color32::from_rgb(0x3a, 0x3a, 0x3d) } else { ROW }, Stroke::new(1.5, if r.has_focus() { INK } else { egui::Color32::TRANSPARENT }), StrokeKind::Inside);
            }
            let color = if active || r.hovered() { INK } else { SOFT };
            let at = pos2(rect.left() + 22.0, rect.center().y);
            icon(ui.painter(), i, at, 21.0, color);
            if dot {
                ui.painter().circle(at + vec2(9.0, -9.0), 4.5, AMBER, Stroke::new(2.0, BAR));
            }
            if wide {
                left(ui.painter(), at + vec2(22.0, 0.0), name, bold(15.0), color, rect.width() - 50.0);
                return r;
            }
            r.on_hover_text(name)
        };
        Panel::left("side").exact_size(if wide { 214.0 } else { 64.0 }).show_separator_line(false).resizable(false).frame(Frame::new().fill(BAR).inner_margin(egui::Margin::symmetric(10, 8))).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 5.0;
            for (tab, i, name) in [(Tab::Mods, Icon::Home, t("My mods")), (Tab::Get, Icon::Search, t("Get mods")), (Tab::Saves, Icon::Saves, t("Saves"))] {
                if item(ui, i, &name, self.tab == tab, false).clicked() {
                    self.go(tab);
                }
            }
            if crate::uplink::POSSIBLE && item(ui, Icon::Upload, "ModUplink", self.tab == Tab::Uplink, false).clicked() {
                self.open_uplink();
            }
            let line = |ui: &mut Ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), Sense::hover());
                ui.painter().hline(rect.shrink(6.0).x_range(), rect.center().y, Stroke::new(1.0, LINE));
            };
            line(ui);
            Panel::bottom("side-end").show_separator_line(false).frame(Frame::new()).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 5.0;
                line(ui);
                let ups = self.updates().len() + (!s.modkit_update.is_empty()) as usize + (!s.launcher_update.is_empty()) as usize;
                if item(ui, Icon::Update, &t("Look for updates"), false, ups > 0).clicked() && !self.busy {
                    self.go(Tab::Mods);
                    self.look_again();
                }
                if item(ui, Icon::Sliders, &t("Settings"), self.tab == Tab::Settings, false).clicked() {
                    self.go(Tab::Settings);
                }
                if item(ui, Icon::Open, &if wide { t("Smaller sidebar") } else { t("Wider sidebar") }, false, false).clicked() {
                    self.expanded = !wide;
                }
            });
            egui::ScrollArea::vertical().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
                for p in s.profiles.iter().flat_map(|l| &l.all) {
                    let active = s.profiles.as_ref().is_some_and(|l| l.active == p.id);
                    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::click());
                    let name = tf("Profile {0}", &[&p.name]);
                    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, !self.locked(), active, &name));
                    if r.hovered() {
                        ui.painter().rect_filled(rect, 10.0, ROW);
                    }
                    let square = Rect::from_center_size(pos2(rect.left() + 22.0, rect.center().y), vec2(34.0, 34.0));
                    badge(ui.painter(), square, &p.id, &p.name);
                    if active || r.has_focus() {
                        ui.painter().rect_stroke(square.expand(2.5), 9.0, Stroke::new(2.0, if r.has_focus() { INK } else { LIME }), StrokeKind::Middle);
                    }
                    if wide {
                        left(ui.painter(), pos2(rect.left() + 50.0, rect.center().y - 9.0), &p.name, bold(15.0), INK, rect.width() - 56.0);
                        left(ui.painter(), pos2(rect.left() + 50.0, rect.center().y + 9.0), &mods_on(p.on), body(13.0), DIM, rect.width() - 56.0);
                    }
                    let r = if wide { r } else { r.on_hover_text(format!("{}\n{}", p.name, mods_on(p.on))) };
                    if r.clicked() {
                        self.go(Tab::Mods);
                        self.use_profile(&p.id);
                    }
                }
                ui.add_enabled_ui(!self.locked() && s.profiles_problem.is_empty(), |ui| {
                    if item(ui, Icon::Plus, &t("New profile"), false, false).clicked() {
                        self.new_profile();
                    }
                    if item(ui, Icon::Code, &t("Add a code"), false, false).clicked() {
                        self.add_code();
                    }
                });
            });
        });
    }

    fn look_again(&mut self) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.load_then(true, |app| {
            app.busy = false;
            if app.shown().offline.is_empty() {
                app.say(t("Mod list is up to date"));
            }
        });
    }

    fn queue_bar(&mut self, ui: &mut Ui) {
        let n = self.queue_count();
        if n == 0 {
            return;
        }
        Panel::bottom("queue").show_separator_line(false).frame(Frame::new().fill(egui::Color32::from_rgb(0x3a, 0x33, 0x22)).inner_margin(egui::Margin::symmetric(24, 10))).show(ui, |ui| {
            ui.horizontal(|ui| {
                text(ui, if n == 1 { t("1 change waiting") } else { tf("{0} changes waiting", &[&n]) }, bold(16.0), AMBER);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add_enabled(!self.locked(), btn(Kind::Go, t("Apply changes"))).clicked() {
                        self.apply_queue(None);
                    }
                    if ui.add_enabled(!self.busy, btn(Kind::Outline, t("Discard"))).clicked() {
                        self.clear_queue();
                    }
                });
            });
        });
    }

    fn show_toast(&mut self, ui: &Ui) {
        let now = Instant::now();
        let Some((words, bad, until)) = self.toast.clone() else { return };
        if now >= until {
            self.toast = None;
            return;
        }
        ui.request_repaint_after(until - now);
        let lift = if self.queue_count() > 0 { -76.0 } else { -22.0 };
        let area = egui::Area::new(Id::unique("toast")).order(egui::Order::Tooltip).sense(Sense::click()).anchor(Align2::CENTER_BOTTOM, vec2(0.0, lift));
        let r = area.show(ui.ctx(), |ui| {
            let color = if bad { RED } else { LIME };
            Frame::new().fill(BG.lerp_to_gamma(color, 0.18)).stroke(Stroke::new(1.0, color)).corner_radius(10).inner_margin(egui::Margin::symmetric(18, 12)).show(ui, |ui| {
                ui.set_max_width(620.0);
                let r = text(ui, words, bold(15.0), INK);
                // Read out as soon as it appears.
                ui.ctx().accesskit_node_builder(r.id, |n| n.set_live(if bad { egui::accesskit::Live::Assertive } else { egui::accesskit::Live::Polite }));
            });
        });
        if r.response.clicked() {
            self.toast = None;
        }
    }

    /// The window has no frame of its own, so its edges are handled here.
    fn edges(&self, ui: &Ui) {
        let (rect, max, pointer, pressed) = ui.input(|i| (i.content_rect(), i.viewport().maximized.unwrap_or(false), i.pointer.latest_pos(), i.pointer.primary_pressed()));
        if max {
            return;
        }
        ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::unique("edge"))).rect_stroke(rect, CornerRadius::ZERO, Stroke::new(1.0, LINE), StrokeKind::Inside);
        let Some(p) = pointer else { return };
        if let Some((way, cursor)) = edge_at(rect, p) {
            ui.set_cursor_icon(cursor);
            if pressed {
                ui.send_viewport_cmd(ViewportCommand::BeginResize(way));
            }
        }
    }

    fn dropped(&mut self, ui: &Ui) {
        let ready = self.shown().ready() && !self.busy && self.dialog.is_none();
        let (over, mut files) = ui.input(|i| (!i.raw.hovered_files.is_empty(), i.raw.dropped_files.iter().map(|f| PathBuf::from(f.path())).collect::<Vec<_>>()));
        if over && ready {
            let rect = ui.content_rect();
            let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::unique("drop")));
            painter.rect_filled(rect, 0.0, egui::Color32::from_black_alpha(200));
            painter.rect_stroke(rect.shrink(24.0), 16.0, Stroke::new(3.0, LIME), StrokeKind::Middle);
            painter.text(rect.center(), Align2::CENTER_CENTER, t("Drop the mod ZIP to install it"), title(34.0), INK);
        }
        files.dedup(); // the same file can arrive twice in one frame
        match files.as_slice() {
            [] => {}
            _ if self.busy => self.say(t("Please wait until this is finished.")),
            _ if !ready => {}
            [one] if has_ending(&file_name(one), ".zip") => self.zip(one.clone()),
            [one] => self.say_bad(tf("{0} is not a ZIP file.", &[&file_name(one)])),
            _ => self.say_bad(t("Drop one mod ZIP at a time.")),
        }
    }

    fn pick_file(&mut self, frame: &eframe::Frame) {
        let Some(pick) = self.pick.take() else { return };
        let window = rfd::FileDialog::new().set_parent(frame);
        match pick {
            Pick::Zip => {
                let window = window.set_title(t("Choose a mod ZIP")).add_filter("Mod ZIP (*.zip)", &["zip"]);
                self.look(move |_| Ok(window.pick_file()), |app, r| {
                    if let Ok(Some(file)) = r {
                        app.zip(file);
                    }
                });
            }
            Pick::Folder => {
                let mut window = window.set_title(t("Choose the DataCenter Tycoon folder"));
                if let Some(now) = &self.shown().game {
                    window = window.set_directory(now);
                }
                self.look(move |_| Ok(window.pick_folder()), |app, r| {
                    if let Ok(Some(folder)) = r {
                        app.act(move |core| core.choose_folder(&folder), |_, ()| String::new());
                    }
                });
            }
            Pick::Upload => {
                let mut window = window.set_title(t("Choose the mod folder"));
                let packed = &self.core.env.packed_mods;
                if packed.is_dir() {
                    window = window.set_directory(packed);
                }
                self.look(move |_| Ok(window.pick_folder()), |app, r| {
                    if let Ok(Some(folder)) = r {
                        app.upload_folder(folder);
                    }
                });
            }
            Pick::Preview => {
                let window = window.set_title(t("Choose a preview picture")).add_filter("PNG, JPG", &["png", "jpg", "jpeg"]);
                self.look(move |_| Ok(window.pick_file()), |app, r| {
                    if let Ok(Some(file)) = r {
                        app.upload_preview(file);
                    }
                });
            }
        }
    }
}

/// The newer version of an installed mod, if there is one.
fn update_of<'a>(s: &'a Shown, m: &Mod) -> Option<&'a Release> {
    s.store.mods.iter().find(|r| r.id == m.id).filter(|r| newer(&r.version, &m.version))
}

fn edge_at(rect: Rect, p: Pos2) -> Option<(ResizeDirection, CursorIcon)> {
    let near = |a: f32, b: f32| (a - b).abs() < 5.0;
    let (n, s, w, e) = (near(p.y, rect.top()), near(p.y, rect.bottom()), near(p.x, rect.left()), near(p.x, rect.right()));
    Some(match (n, s, w, e) {
        (true, _, true, _) => (ResizeDirection::NorthWest, CursorIcon::ResizeNorthWest),
        (true, _, _, true) => (ResizeDirection::NorthEast, CursorIcon::ResizeNorthEast),
        (_, true, true, _) => (ResizeDirection::SouthWest, CursorIcon::ResizeSouthWest),
        (_, true, _, true) => (ResizeDirection::SouthEast, CursorIcon::ResizeSouthEast),
        (true, ..) => (ResizeDirection::North, CursorIcon::ResizeNorth),
        (_, true, ..) => (ResizeDirection::South, CursorIcon::ResizeSouth),
        (_, _, true, _) => (ResizeDirection::West, CursorIcon::ResizeWest),
        (.., true) => (ResizeDirection::East, CursorIcon::ResizeEast),
        _ => return None,
    })
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        while let Ok(done) = self.rx.try_recv() {
            done(self);
        }
        if (self.busy || !self.uplink.uploading.is_empty()) && self.close_at.is_none() && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.say(t("Please wait until this is finished."));
        }
        if let Some(at) = self.close_at {
            match at.checked_duration_since(Instant::now()) {
                Some(left) => ctx.request_repaint_after(left),
                None => ctx.send_viewport_cmd(ViewportCommand::Close),
            }
        }
        // The game or an editor may change things while the launcher is open.
        let focused = ctx.input(|i| i.focused);
        let back = focused && !self.focused;
        self.focused = focused;
        let other = self.s.as_ref().is_some_and(|s| s.game.is_some() && s.running != self.running.load(Relaxed));
        if self.idle() && (back || other) {
            self.load(false);
        }
        // A number is saved once the player lets go of it.
        if self.draft.is_some() && !ctx.input(|i| i.pointer.any_down()) && !ctx.egui_wants_keyboard_input()
            && let Some((id, key, n)) = self.draft.take()
        {
            self.save_settings(&id, vec![(key, Val::Num(n))]);
        }
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        ui.painter().rect_filled(ui.max_rect(), 0.0, BG);
        self.title_bar(ui);
        let s = self.shown();
        if self.s.is_none() {
            ui.centered_and_justified(|ui| ui.add(egui::Spinner::new().size(36.0).color(LIME)));
        } else if s.ready() && !(self.busy && self.step >= 0) {
            self.sidebar(ui);
            self.queue_bar(ui);
            self.page(ui);
        } else {
            self.first_start(ui);
        }
        self.show_dialog(ui);
        self.dropped(ui);
        self.show_toast(ui);
        self.edges(ui);
        self.pick_file(frame);
        if ui.input(|i| i.key_pressed(Key::F5)) {
            self.look_again();
        }
    }

    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        BG.to_normalized_gamma_f32()
    }
}
