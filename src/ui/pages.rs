use super::dialogs::{Ask, Dialog};
use super::look::*;
use super::words::*;
use super::{ADD_MODS, App, Filter, LAUNCHER_PAGE, Pick, Sort, Tab, WIDE, update_of};
use crate::app::{Shown, VERSION};
use crate::backups::{Backup, reason_text};
use crate::installer::State;
use crate::lang::{self, mark, t, tf};
use crate::mods::{Mod, is_id};
use crate::options::Options;
use crate::releases::{Coop, Release};
use crate::settings::{Kind as Type, Setting, Val};
use crate::win;
use eframe::egui::{self, Align, ComboBox, Frame, Id, Layout, Margin, Panel, Popup, Rect, ScrollArea, Ui, pos2, vec2};

const IN_GAME: &str = mark("Turn these mods on in the game: Add mods in a new game, or Change mods in the save list.");

/// Buttons at the right end of a slot, from right to left.
fn at_right<T>(ui: &mut Ui, rect: Rect, inside: impl FnOnce(&mut Ui) -> T) -> (T, f32) {
    let r = ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(12.0, 0.0))).layout(Layout::right_to_left(Align::Center)), |ui| {
        let x = inside(ui);
        (x, ui.min_rect().left())
    });
    r.inner
}

fn coop_box(ui: &mut Ui, c: Option<Coop>) {
    match c.map(coop) {
        Some((color, _, title, more)) => info(ui, color, &title, &more),
        None => drop(small(ui, t("The author has not said whether it works in co-op."))),
    }
}

fn fit_box(ui: &mut Ui, s: &Shown, fit: Option<(bool, String)>) {
    if let Some((ok, title)) = fit {
        let more = if ok { String::new() } else { tf("You play build {0}. It may still work, the author has not said.", &[&s.game_build]) };
        info(ui, if ok { LIME } else { AMBER }, &title, &more);
    }
}

/// Bars that compare a value before and with the mod.
fn bars(ui: &mut Ui, id: &str) {
    let Some(k) = known(id) else { return };
    let (what, a, before, b, after) = k.bar;
    small(ui, t(what));
    for (size, value, color) in [(a, before, DIM), (b, after, LIME)] {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), egui::Sense::hover());
        let room = rect.width() - 64.0;
        ui.painter().rect_filled(Rect::from_min_size(rect.min + vec2(0.0, 4.0), vec2(room * size, 8.0)), 4.0, color);
        left(ui.painter(), pos2(rect.left() + room * size + 10.0, rect.center().y), &t(value), bold(14.0), INK, 60.0);
    }
}

fn setting_row(ui: &mut Ui, title: &str, more: &str, controls: impl FnOnce(&mut Ui)) {
    let wide = ui.available_width() > 620.0;
    let words = |ui: &mut Ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        h3(ui, title);
        if !more.is_empty() {
            small(ui, more);
        }
    };
    if wide {
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(vec2(ui.available_width() - 330.0, 0.0), Layout::top_down(Align::Min), words);
            ui.with_layout(Layout::right_to_left(Align::Center), controls);
        });
    } else {
        ui.vertical(words);
        ui.horizontal_wrapped(controls);
    }
    ui.add_space(10.0);
}

impl App {
    pub(super) fn page(&mut self, ui: &mut Ui) {
        let s = self.shown();
        let wide = ui.available_width() >= WIDE;
        let details: Option<Box<dyn FnOnce(&mut App, &mut Ui)>> = match self.tab {
            Tab::Mods => s.mods.iter().find(|m| m.id == self.sel).cloned().map(|m| Box::new(move |app: &mut App, ui: &mut Ui| app.mod_details(ui, &m)) as Box<_>),
            Tab::Get => s.store.mods.iter().chain(&s.store.workshop).find(|r| r.id == self.sel).cloned().map(|r| Box::new(move |app: &mut App, ui: &mut Ui| app.store_details(ui, &r)) as Box<_>),
            Tab::Saves => s.backups.iter().find(|b| b.id == self.sel).cloned().map(|b| Box::new(move |app: &mut App, ui: &mut Ui| app.backup_details(ui, &b)) as Box<_>),
            Tab::Uplink | Tab::Settings => None,
        };
        if wide && let Some(details) = details {
            Panel::right("details").exact_size(360.0).resizable(false).show_separator_line(false).frame(Frame::new().fill(ROW).inner_margin(Margin::ZERO)).show(ui, |ui| {
                ScrollArea::vertical().id_salt(("details", &self.sel)).auto_shrink([false, false]).show(ui, |ui| {
                    Frame::new().inner_margin(Margin::same(20)).show(ui, |ui| self.in_details(ui, true, details));
                });
            });
        }
        egui::CentralPanel::default().frame(Frame::new().fill(BG)).show(ui, |ui| {
            ScrollArea::vertical().id_salt(("page", self.tab as u8)).auto_shrink([false, false]).show(ui, |ui| {
                Frame::new().inner_margin(Margin { left: 26, right: 26, top: 22, bottom: 40 }).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 12.0;
                    match self.tab {
                        Tab::Mods => self.home(ui, wide),
                        Tab::Get => self.get_mods(ui, wide),
                        Tab::Saves => self.saves(ui, wide),
                        Tab::Uplink => self.uplink_page(ui),
                        Tab::Settings => self.settings_page(ui),
                    }
                });
            });
        });
    }

    fn in_details(&mut self, ui: &mut Ui, close: bool, details: impl FnOnce(&mut App, &mut Ui)) {
        ui.spacing_mut().item_spacing.y = 12.0;
        if close {
            let at = Rect::from_min_size(ui.max_rect().right_top() - vec2(30.0, 4.0), vec2(34.0, 34.0));
            details(self, ui);
            if ui.scope_builder(egui::UiBuilder::new().max_rect(at), |ui| icon_btn(ui, Icon::Close, &t("Close details"), vec2(34.0, 34.0), false)).inner.clicked() {
                self.select(&self.sel.clone());
            }
        } else {
            details(self, ui);
        }
    }
    /// With little room the details sit below their slot.
    fn below(&mut self, ui: &mut Ui, details: impl FnOnce(&mut App, &mut Ui)) {
        Frame::new().fill(ROW).corner_radius(6).inner_margin(Margin::same(18)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            self.in_details(ui, false, details);
        });
    }

    pub(super) fn head(&mut self, ui: &mut Ui, name: &str, more: &str, controls: impl FnOnce(&mut App, &mut Ui)) {
        text(ui, name, title(38.0), INK);
        p(ui, more);
        ui.horizontal_wrapped(|ui| controls(self, ui));
    }

    /// What the player has to know on every page.
    fn notes(&mut self, ui: &mut Ui) {
        let s = self.shown();
        if s.running {
            note(ui, AMBER, |ui| p(ui, t("Close the game to change mods or restore saves.")));
        }
        if !s.launcher_update.is_empty() {
            note(ui, LIME, |ui| {
                if self.updating {
                    p(ui, tf("Downloading ModRack Launcher {0}. The launcher closes and opens again by itself.", &[&s.launcher_update]));
                    return;
                }
                p(ui, tf("ModRack Launcher {0} is available. You have {1}.", &[&s.launcher_update, &VERSION]));
                ui.horizontal_wrapped(|ui| {
                    if ui.add_enabled(!self.busy, btn(Kind::Go, t("Update launcher"))).clicked() {
                        self.update_launcher();
                    }
                    if ui.add(btn(Kind::Link, t("What's new"))).clicked() {
                        self.open_web(LAUNCHER_PAGE);
                    }
                });
            });
        }
        if let Some(run) = s.run.as_ref().filter(|r| !s.run_hidden && (r.crashed || !r.errors.is_empty())) {
            note(ui, RED, |ui| {
                let what = match run.errors.as_slice() {
                    [] => String::new(),
                    [e] => tf("{0} reported {1} in the last game.", &[&error_name(e), &count_errors(e)]),
                    all => tf("Errors in the last game: {0}.", &[&all.iter().map(error_name).collect::<Vec<_>>().join(", ")]),
                };
                p(ui, join([if run.crashed { t("The game crashed last time.") } else { String::new() }, what], " "));
                ui.horizontal_wrapped(|ui| {
                    if ui.add(btn(Kind::Plain, t("Show details"))).clicked() {
                        self.dialog = Some(Dialog::Run);
                    }
                    if ui.add(btn(Kind::Link, t("Hide"))).clicked() {
                        let id = run.id.clone();
                        self.act(move |core| core.hide_report(&id), |_, ()| String::new());
                    }
                });
            });
        }
        for (m, w) in &s.twice {
            note(ui, AMBER, |ui| {
                text(ui, tf("{0} is installed twice", &[&mod_name(m)]), bold(15.0), AMBER);
                p(ui, t("You have it from the launcher and from the Steam Workshop. If both are on, they can get in each other's way. Keep only one."));
                ui.horizontal_wrapped(|ui| {
                    if ui.add_enabled(!self.locked(), btn(Kind::Plain, tf("Remove {0} from the launcher", &[&mod_name(m)]))).clicked() {
                        self.remove(m);
                    }
                    if ui.add(btn(Kind::Link, t("Unsubscribe in Steam")).label(tf("Open {0} in Steam", &[&w.name]))).clicked() {
                        self.open_steam(&w.folder);
                    }
                });
            });
        }
        if !s.modkit_update.is_empty() {
            note(ui, LIME, |ui| {
                p(ui, tf("DCT ModKit {0} is available.", &[&s.modkit_update]));
                if ui.add_enabled(!self.locked(), btn(Kind::Go, t("Update ModKit"))).clicked() {
                    self.setup();
                }
            });
        }
    }

    fn search(&mut self, ui: &mut Ui) {
        let width = (ui.available_width() - 4.0).clamp(120.0, 260.0);
        field(ui, &mut self.query, &t("Search mods"), &t("Search mods"), width - 20.0);
    }
    fn matches(&self, words: [&str; 4]) -> bool {
        words.join(" ").to_lowercase().contains(&self.query.trim().to_lowercase())
    }
    fn nothing_fits(&mut self, ui: &mut Ui) {
        rack(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(20.0);
                p(ui, t("No mod matches."));
                if ui.add(btn(Kind::Link, t("Show all"))).clicked() {
                    (self.query, self.filter) = (String::new(), Filter::All);
                }
                ui.add_space(20.0);
            });
        });
    }

    // My mods --------------------------------------------------------------------------

    fn home(&mut self, ui: &mut Ui, wide: bool) {
        let s = self.shown();
        let now = s.profiles.as_ref().and_then(|l| l.all.iter().find(|p| p.id == l.active).cloned());
        let (id, name) = now.map_or_else(|| ("1".to_string(), t("My mods")), |p| (p.id, p.name));
        let on = s.mods.iter().filter(|m| self.is_on(m)).count();

        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 96.0), egui::Sense::hover());
        badge(ui.painter(), Rect::from_min_size(rect.min, vec2(96.0, 96.0)), &id, &name);
        let ((), end) = at_right(ui, rect, |ui| {
            let play = if s.running { btn(Kind::Plain, t("Running")).label(t("The game is running")) } else { btn(Kind::Go, t("Play")).icon(Icon::Play) };
            if ui.add_enabled(!self.locked(), play.big()).on_hover_text(if s.running { t("Close the game to change mods") } else { t("Starts through Steam") }).clicked() {
                self.play();
            }
            let more = icon_btn(ui, Icon::More, &t("Manage profiles"), vec2(38.0, 44.0), false);
            Popup::menu(&more).show(|ui| {
                let free = !self.locked() && s.profiles_problem.is_empty();
                if ui.add_enabled(free, egui::Button::new(t("New profile"))).clicked() {
                    self.new_profile();
                }
                if ui.add_enabled(free, egui::Button::new(t("Add a code"))).clicked() {
                    self.add_code();
                }
                if s.profiles.is_some() && ui.button(t("Manage")).clicked() {
                    self.dialog = Some(Dialog::Manage);
                }
                if ui.button(t("Open folder")).clicked() {
                    self.run(|core| core.open_mods());
                }
            });
            if icon_btn(ui, Icon::Share, &t("Share code"), vec2(38.0, 44.0), false).clicked() {
                self.share_profile();
            }
        });
        let (x, room) = (rect.left() + 118.0, end - rect.left() - 136.0);
        let last = s.run.as_ref().map(|r| tf("Last game, {0}", &[&when(r.ended)])).unwrap_or_default();
        let big = one_line(ui.painter(), &name, title(44.0), INK, room);
        let r = ui.interact(Rect::from_min_size(pos2(x, rect.top() + 12.0), big.size()), Id::unique("profile-name"), egui::Sense::hover());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Heading, true, &name));
        ui.painter().galley(pos2(x, rect.top() + 8.0), big, INK);
        left(ui.painter(), pos2(x, rect.top() + 72.0), &join([mods_on(on), last], "   ·   "), body(16.0), SOFT, room);

        self.notes(ui);
        if !s.profiles_problem.is_empty() {
            note(ui, RED, |ui| {
                p(ui, &s.profiles_problem);
                if ui.add(btn(Kind::Plain, t("Open folder"))).clicked() {
                    self.run(|core| core.open_mods());
                }
            });
        }
        let ups = self.updates();
        if !ups.is_empty() {
            note(ui, LIME, |ui| {
                let names = ups.iter().map(|r| format!("{} {}", store_name(r), r.version)).collect::<Vec<_>>().join(", ");
                p(ui, format!("{} {names}", if ups.len() == 1 { t("1 update:") } else { tf("{0} updates:", &[&ups.len()]) }));
                if ui.add_enabled(!self.locked(), btn(Kind::Go, if ups.len() == 1 { t("Update") } else { t("Update all") })).clicked() {
                    self.update_all(ups);
                }
            });
        }
        if s.mods.is_empty() {
            rack(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(36.0);
                    h2(ui, t("You have no mods yet"));
                    p(ui, t("Choose one from the list, or drop a ZIP anywhere in this window."));
                    if ui.add(btn(Kind::Go, t("Get mods"))).clicked() {
                        self.go(Tab::Get);
                    }
                    if ui.add_enabled(!self.locked(), btn(Kind::Link, t("Add a ZIP"))).clicked() {
                        self.pick = Some(Pick::Zip);
                    }
                    ui.add_space(36.0);
                });
            });
            return self.subscribed(ui, &s);
        }
        ui.horizontal_wrapped(|ui| {
            for (f, label, n) in [(Filter::All, t("All"), s.mods.len()), (Filter::On, t("On"), on), (Filter::Off, t("Off"), s.mods.len() - on)] {
                if chip(ui, self.filter == f, &format!("{label} {n}")).clicked() {
                    self.filter = f;
                }
            }
            self.search(ui);
            if ui.add_enabled(!self.locked(), btn(Kind::Plain, t("Add a ZIP")).icon(Icon::Plus)).clicked() {
                self.pick = Some(Pick::Zip);
            }
        });
        let order = self.in_order();
        let fits = |m: &Mod| {
            let ok = match self.filter {
                Filter::On => self.is_on(m),
                Filter::Off => !self.is_on(m),
                _ => true,
            };
            ok && self.matches([&mod_name(m), &text_of(&m.id, &m.description), &m.author, &m.id])
        };
        let all: Vec<_> = order.iter().enumerate().filter(|(_, m)| fits(m)).map(|(i, m)| (i, m.clone())).collect();
        if all.is_empty() {
            self.nothing_fits(ui);
            return self.subscribed(ui, &s);
        }
        rack(ui, |ui| {
            for (i, m) in &all {
                self.mod_slot(ui, &s, *i, m);
                if !wide && self.sel == m.id {
                    self.below(ui, |app, ui| app.mod_details(ui, m));
                }
            }
        });
        small(ui, t("Mods load from slot 1 down. Changes wait until you apply them. To add a mod, drop its ZIP anywhere in this window."));
        self.subscribed(ui, &s);
    }

    /// Mods from the Steam Workshop. The game has its own switch for them in every save.
    fn subscribed(&mut self, ui: &mut Ui, s: &Shown) {
        let all: Vec<_> = s.subscribed.iter().filter(|m| self.matches([&m.name, &m.description, &m.author, &m.id])).collect();
        if all.is_empty() {
            return;
        }
        ui.add_space(12.0);
        h2(ui, tf("From the Steam Workshop: {0}", &[&all.len()]));
        small(ui, t(IN_GAME));
        rack(ui, |ui| {
            for m in all {
                let more = join([m.author.clone(), m.version.clone()], ", ");
                ui.push_id(&m.folder, |ui| {
                    let (r, rect) = slot(ui, false, &format!("{}, {more}", m.name));
                    let (open, end) = at_right(ui, rect, |ui| ui.add(btn(Kind::Plain, t("Open in Steam")).label(tf("Open {0} in Steam", &[&m.name]))).clicked());
                    if open || r.clicked() {
                        self.open_steam(&m.folder);
                    }
                    let (painter, x, y) = (ui.painter(), rect.left(), rect.center().y);
                    led(painter, pos2(x + 22.0, y), BLUE);
                    left(painter, pos2(x + 42.0, y - 10.0), &m.name, bold(16.5), INK, end - x - 50.0);
                    left(painter, pos2(x + 42.0, y + 11.0), &more, body(14.0), DIM, end - x - 50.0);
                });
            }
        });
    }

    fn mod_slot(&mut self, ui: &mut Ui, s: &Shown, i: usize, m: &Mod) {
        let (name, on, selected) = (mod_name(m), self.is_on(m), self.sel == m.id);
        let errors = s.run.as_ref().filter(|_| !s.run_hidden).and_then(|r| r.errors.iter().find(|e| e.id == m.id));
        let (up, store) = (update_of(s, m), s.store.mods.iter().find(|r| r.id == m.id));
        let mark = if self.waits(m) {
            Some((AMBER, if on { t("On after you apply") } else { t("Off after you apply") }))
        } else if !m.problem.is_empty() {
            Some((RED, t("Can't run")))
        } else if let Some(e) = errors {
            Some((RED, count_errors(e)))
        } else if m.partial {
            Some((AMBER, t("No code patches")))
        } else if store.is_some_and(|r| r.experimental) {
            Some((DIM, t("Experimental")))
        } else if m.has_buildables {
            Some((BLUE, t("Buildables")))
        } else if m.has_parts {
            Some((BLUE, t("New parts")))
        } else {
            None
        };
        let light = if !on { LINE } else if !m.problem.is_empty() || errors.is_some() { RED } else if m.partial { AMBER } else { LIME };
        let more = if m.problem.is_empty() { join([m.author.clone(), m.version.clone()], ", ") } else { m.problem.clone() };
        ui.push_id(&m.folder, |ui| {
            let (r, rect) = slot(ui, selected, &format!("{name}, {more}"));
            if r.clicked() {
                self.select(&m.id);
            }
            let ((), end) = at_right(ui, rect, |ui| {
                let menu = icon_btn(ui, Icon::More, &tf("More about {0}", &[&name]), vec2(30.0, 36.0), false);
                Popup::menu(&menu).show(|ui| self.mod_menu(ui, s, m));
                if !m.blocked && ui.add_enabled_ui(!self.locked(), |ui| toggle(ui, on, &tf("Use {0}", &[&name]))).inner.clicked() {
                    self.toggle(m);
                }
                if let Some(up) = up && ui.add_enabled_ui(!self.locked(), |ui| ui.add(btn(Kind::Go, t("Update")).label(tf("Update {0}", &[&name])))).inner.on_hover_text(tf("Version {0} is ready", &[&up.version])).clicked() {
                    self.install(&up.clone());
                }
            });
            let painter = ui.painter();
            let mut end = end - 10.0;
            if let Some((color, words)) = mark && rect.width() > 460.0 {
                end = tag(painter, pos2(end, rect.center().y), &words, color) - 10.0;
            }
            let (x, y) = (rect.left(), rect.center().y);
            left(painter, pos2(x + 16.0, y), &format!("{:02}", i + 1), title(18.0), DIM, 30.0);
            led(painter, pos2(x + 54.0, y), light);
            left(painter, pos2(x + 74.0, y - 10.0), &name, bold(16.5), if on { INK } else { SOFT }, end - x - 74.0);
            left(painter, pos2(x + 74.0, y + 11.0), &more, body(14.0), if m.problem.is_empty() { DIM } else { RED }, end - x - 74.0);
        });
    }

    fn mod_menu(&mut self, ui: &mut Ui, s: &Shown, m: &Mod) {
        let id = m.id.clone();
        if ui.button(t("Open folder")).clicked() {
            self.run(move |core| core.open_mod(&id));
        }
        if let Some(r) = s.store.mods.iter().find(|r| r.id == m.id) {
            if ui.button(t("View on GitHub")).clicked() {
                self.open_page(r);
            }
            if !r.news.is_empty() && ui.button(t("Changelog")).clicked() {
                self.dialog = Some(Dialog::News(Box::new(r.clone())));
            }
        }
        ui.add_enabled_ui(!self.locked(), |ui| {
            if let Some(to) = s.older.get(&m.id) && ui.button(tf("Go back to {0}", &[to])).clicked() {
                self.go_back(m, to);
            }
            if ui.button(egui::RichText::new(t("Remove")).color(RED)).clicked() {
                self.remove(m);
            }
        });
    }

    fn mod_details(&mut self, ui: &mut Ui, m: &Mod) {
        let s = self.shown();
        let (name, on, free) = (mod_name(m), self.is_on(m), !self.locked());
        let store = s.store.mods.iter().find(|r| r.id == m.id);
        let same = store.filter(|r| r.version == m.version);
        let up = update_of(&s, m).cloned();
        let profile = s.profiles.as_ref().and_then(|l| l.all.iter().find(|p| p.id == l.active));
        let state = match (on, profile) {
            (true, Some(p)) => tf("On in profile {0}", &[&p.name]),
            (true, None) => t("On"),
            (false, Some(p)) => tf("Off in profile {0}", &[&p.name]),
            (false, None) => t("Off"),
        };
        text(ui, join([state, if self.waits(m) { t("waits for Apply") } else { String::new() }], " · "), bold(14.0), if on { LIME } else { DIM });
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            h2(ui, &name);
            let by = if m.author.is_empty() { String::new() } else { tf("by {0}", &[&m.author]) };
            let version = if m.version.is_empty() { String::new() } else { tf("version {0}", &[&m.version]) };
            small(ui, join([by, version], ", "));
        });
        if !m.problem.is_empty() {
            info(ui, RED, &t("Can't run"), &m.problem);
        }
        let words = text_of(&m.id, &m.description);
        if !words.is_empty() {
            p(ui, words);
        }
        bars(ui, &m.id);
        if m.partial {
            note(ui, AMBER, |ui| {
                text(ui, t("Runs without code patches"), bold(15.0), AMBER);
                p(ui, t("This mod also wants to change game code, and you have not allowed that. The rest of it runs in the game anyway."));
                ui.add_enabled_ui(free, |ui| ui.horizontal_wrapped(|ui| {
                    if ui.add(btn(Kind::Go, t("Allow code patches"))).clicked() {
                        self.allow_code(m);
                    }
                    if ui.add(btn(Kind::Outline, t("Turn off completely"))).clicked() {
                        self.toggle(m);
                    }
                }));
            });
        }
        if let Some(e) = s.run.as_ref().filter(|_| !s.run_hidden).and_then(|r| r.errors.iter().find(|e| e.id == m.id)) {
            note(ui, RED, |ui| {
                text(ui, tf("{0} in the last game", &[&count_errors(e)]), bold(15.0), RED);
                p(ui, e.messages[0].lines().next().unwrap_or(""));
                if ui.add(btn(Kind::Plain, t("Show details"))).clicked() {
                    self.dialog = Some(Dialog::Run);
                }
            });
        }
        if m.in_saves() && on {
            let title = if m.has_buildables { t("Turning it off removes placed objects") } else { t("Turning it off changes your saves") };
            info(ui, VIOLET, &title, &t("The launcher backs up your saves before it turns this mod off."));
        }
        fit_box(ui, &s, same.and_then(|r| fit(&s, r)));
        coop_box(ui, m.coop.or(same.and_then(|r| r.coop)));
        if let Some(up) = &up {
            note(ui, LIME, |ui| {
                text(ui, tf("Version {0} is ready", &[&up.version]), bold(15.0), LIME);
                p(ui, if s.older.contains_key(&m.id) { tf("You can go back to {0} later.", &[&m.version]) } else { t("The old version is kept, so you can go back.") });
                if ui.add_enabled(free, btn(Kind::Go, tf("Update to {0}", &[&up.version]))).clicked() {
                    self.install(up);
                }
            });
            self.news(ui, m, up);
        }
        let order = self.in_order();
        let i = order.iter().position(|x| x.folder == m.folder).unwrap_or(0);
        let kit = if m.min_modkit.is_empty() { String::new() } else { format!("DCT ModKit {}", m.min_modkit) };
        let needs = join(std::iter::once(kit).chain(m.requires.iter().map(|(id, _)| self.named(id))), ", ");
        fact(ui, &t("Slot"), &tf("{0} of {1}", &[&(i + 1), &order.len()]));
        fact(ui, &t("Needs"), &if needs.is_empty() { t("Nothing else") } else { needs });
        fact(ui, &t("Values in co-op"), &if m.every_player { t("Every player") } else { t("Host only") });
        fact(ui, &t("Changes saves"), &if m.in_saves() { t("Yes") } else { t("No") });
        self.mod_settings(ui, &s, m);
        if order.len() > 1 && is_id(&m.id) {
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(free && i > 0, btn(Kind::Plain, t("Load earlier"))).clicked() {
                    self.shift(&m.id, -1);
                }
                if ui.add_enabled(free && i + 1 < order.len(), btn(Kind::Plain, t("Load later"))).clicked() {
                    self.shift(&m.id, 1);
                }
            });
        }
    }

    /// The changes of all versions between the installed one and the new one.
    fn news(&mut self, ui: &mut Ui, m: &Mod, up: &Release) {
        let news: Vec<_> = up.news.iter().filter(|n| newer(&n.version, &m.version) && !n.lines.is_empty()).collect();
        if news.is_empty() {
            small(ui, tf("The author has not written what changed in {0}.", &[&up.version]));
        }
        for n in news {
            h3(ui, tf("New in {0}", &[&n.version]));
            list(ui, &n.lines);
        }
    }

    fn mod_settings(&mut self, ui: &mut Ui, s: &Shown, m: &Mod) {
        let Some((_, found)) = self.settings.clone().filter(|(id, _)| *id == m.id) else { return };
        ui.separator();
        text(ui, t("Settings"), bold(18.0), INK);
        let all = match found {
            Ok(all) => all,
            Err(e) => return drop(text(ui, e, body(15.0), RED)),
        };
        for x in &all {
            ui.push_id(&x.key, |ui| ui.add_enabled_ui(!self.locked(), |ui| self.one_setting(ui, m, x)));
        }
        small(ui, if s.running { t("Close the game to change settings.") } else { t("Changes work the next time you start the game.") });
        if all.iter().any(|x| !x.not_allowed.is_empty() || x.current != x.default) && ui.add_enabled(!self.locked(), btn(Kind::Link, t("Use default values"))).clicked() {
            let (id, values) = (m.id.clone(), all.iter().map(|x| (x.key.clone(), x.default.clone())).collect());
            self.ask(Ask::new(tf("Use default values for {0}?", &[&mod_name(m)]), vec![t("Your own values for this mod are replaced.")], t("Use default values"), t("Cancel"), move |app| app.save_settings(&id, values)));
        }
    }

    fn one_setting(&mut self, ui: &mut Ui, m: &Mod, x: &Setting) {
        let mut new = None;
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            text(ui, &x.label, bold(15.0), INK);
            if !x.help.is_empty() {
                small(ui, &x.help);
            }
            if !x.not_allowed.is_empty() {
                text(ui, tf("It is set to {0} now, which this mod does not allow. Choose a new value, or use the default values.", &[&x.not_allowed]), body(14.0), RED);
            }
            match (&x.kind, &x.current) {
                (Type::Bool, Val::Bool(on)) => {
                    ui.horizontal(|ui| {
                        if toggle(ui, *on, &x.label).clicked() {
                            new = Some(Val::Bool(!on));
                        }
                        text(ui, if *on { t("On") } else { t("Off") }, body(15.0), SOFT);
                    });
                }
                (Type::Number, Val::Num(now)) => {
                    let mut n = self.draft.as_ref().filter(|d| d.0 == m.id && d.1 == x.key).map_or(*now, |d| d.2);
                    let unit = if x.unit.is_empty() { String::new() } else { format!(" {}", x.unit) };
                    let r = ui.add(egui::Slider::new(&mut n, x.min..=x.max).step_by(x.step.unwrap_or(0.0)).suffix(unit).clamping(egui::SliderClamping::Always)
                        .custom_formatter(|n, _| decimal((n * 1e10).round() / 1e10)).custom_parser(|s| s.trim().replace(',', ".").parse().ok()));
                    named(ui, &r, &x.label);
                    if r.changed() {
                        self.draft = Some((m.id.clone(), x.key.clone(), x.snap(n)));
                    }
                }
                _ => {
                    let label = x.options.iter().find(|o| o.0 == x.current).map_or("", |o| &o.1);
                    let r = ComboBox::from_id_salt("choice").selected_text(label).width(200.0).show_ui(ui, |ui| {
                        for (value, label) in &x.options {
                            if ui.selectable_label(*value == x.current, label).clicked() {
                                new = Some(value.clone());
                            }
                        }
                    });
                    named(ui, &r.response, &x.label);
                }
            }
        });
        if let Some(v) = new.filter(|v| !x.not_allowed.is_empty() || *v != x.current) {
            self.save_settings(&m.id, vec![(x.key.clone(), v)]);
        }
    }

    // Get mods -------------------------------------------------------------------------

    fn install_button(&mut self, ui: &mut Ui, r: &Release, long: bool) {
        let s = self.shown();
        if r.on_steam() {
            let have = s.subscribed.iter().any(|m| m.folder == r.id);
            if have {
                tag_ui(ui, &t("Subscribed"), LIME);
            }
            if (!have || long) && ui.add(btn(if long { Kind::Go } else { Kind::Plain }, t("Open in Steam")).label(tf("Open {0} in Steam", &[&r.title]))).clicked() {
                self.open_steam(&r.id);
            }
            return;
        }
        let have = s.mods.iter().find(|m| m.id == r.id);
        let up = have.is_some_and(|m| newer(&r.version, &m.version));
        if have.is_some() && !up {
            return tag_ui(ui, &t("Installed"), LIME);
        }
        let name = store_name(r);
        let words = if !up { t("Install") } else if long { tf("Update to {0}", &[&r.version]) } else { t("Update") };
        let label = if up { tf("Update {0}", &[&name]) } else { tf("Install {0}", &[&name]) };
        if ui.add_enabled(!self.locked(), btn(if up || long { Kind::Go } else { Kind::Plain }, words).label(label)).clicked() {
            self.install(r);
        }
    }

    fn get_mods(&mut self, ui: &mut Ui, wide: bool) {
        let s = self.shown();
        self.head(ui, &t("Get mods"), &t("From GitHub and the Steam Workshop. A download from GitHub is only installed if its checksum is right."), |app, ui| {
            if ui.add_enabled(!app.busy, btn(Kind::Plain, t("Look for new mods"))).clicked() {
                app.look_again();
            }
            if ui.add(btn(Kind::Link, t("Add your own mods"))).clicked() {
                app.open_web(ADD_MODS);
            }
        });
        self.notes(ui);
        if !s.offline.is_empty() {
            note(ui, AMBER, |ui| p(ui, &s.offline));
        }
        if !s.store.missing.is_empty() {
            note(ui, AMBER, |ui| p(ui, tf("Mods by {0} could not be loaded. Try again later.", &[&s.store.missing.join(", ")])));
        }
        let (github, steam) = (s.store.mods.len(), s.store.workshop.len());
        if github + steam == 0 {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            let community = s.store.mods.iter().filter(|r| r.community).count();
            if community + steam > 0 {
                for (f, label, n) in [(Filter::All, t("All"), github + steam), (Filter::Own, "MajinBarx".into(), github - community), (Filter::Community, t("Community"), community), (Filter::Workshop, "Workshop".into(), steam)].into_iter().filter(|x| x.2 > 0) {
                    if chip(ui, self.filter == f, &format!("{label} {n}")).clicked() {
                        self.filter = f;
                    }
                }
            }
            self.search(ui);
            const SORTS: [(Sort, &str); 3] = [(Sort::Downloads, mark("Most downloaded")), (Sort::Newest, mark("Newest")), (Sort::Name, mark("Name"))];
            let now = SORTS.iter().find(|x| x.0 == self.sort).map_or("", |x| x.1);
            let r = ComboBox::from_id_salt("sort").selected_text(t(now)).width(150.0).show_ui(ui, |ui| {
                for (sort, label) in SORTS {
                    ui.selectable_value(&mut self.sort, sort, t(label));
                }
            });
            named(ui, &r.response, &t("Sort by"));
        });
        let mut all: Vec<_> = s.store.mods.iter().chain(&s.store.workshop).filter(|r| match self.filter {
            Filter::Own => !r.community && !r.on_steam(),
            Filter::Workshop => r.on_steam(),
            Filter::Community => r.community,
            _ => true,
        } && self.matches([&store_name(r), &text_of(&r.id, &r.summary), &r.author, &r.id])).collect();
        all.sort_by_key(|r| store_name(r).to_lowercase());
        match self.sort {
            Sort::Downloads => all.sort_by_key(|r| std::cmp::Reverse(r.downloads)),
            Sort::Newest => all.sort_by_key(|r| std::cmp::Reverse(r.published)),
            Sort::Name => {}
        }
        if all.is_empty() {
            return self.nothing_fits(ui);
        }
        rack(ui, |ui| {
            for r in all {
                self.store_slot(ui, &s, r);
                if !wide && self.sel == r.id {
                    self.below(ui, |app, ui| app.store_details(ui, r));
                }
            }
        });
    }

    fn store_slot(&mut self, ui: &mut Ui, s: &Shown, r: &Release) {
        let name = store_name(r);
        let more = format!("{}. {}", join([r.author.clone(), r.version.clone()], ", "), text_of(&r.id, &r.summary));
        ui.push_id(&r.id, |ui| {
            let (click, rect) = slot(ui, self.sel == r.id, &format!("{name}, {more}"));
            if click.clicked() {
                self.select(&r.id);
            }
            let ((), end) = at_right(ui, rect, |ui| self.install_button(ui, r, false));
            let painter = ui.painter();
            let (x, y) = (rect.left(), rect.center().y);
            // The buttons are not equally wide, so everything else ends at the same place.
            let mut end = end.min(rect.right() - 124.0) - 12.0;
            if rect.width() > 560.0 {
                let count = one_line(painter, &if r.on_steam() { subscribers(r.downloads) } else { downloads(r.downloads) }, body(13.5), DIM, 130.0);
                painter.galley(pos2(end - count.size().x, y - count.size().y / 2.0), count, DIM);
                end -= 118.0;
            }
            let tags = [
                if r.experimental { Some((AMBER, t("Experimental"))) } else { fit(s, r).map(|(ok, words)| (if ok { LIME } else { AMBER }, words)) },
                r.coop.map(coop).map(|(color, words, ..)| (color, words)),
                r.on_steam().then(|| (BLUE, "Workshop".into())),
            ];
            if rect.width() > 700.0 {
                for (color, words) in tags.into_iter().flatten() {
                    end = tag(painter, pos2(end, y), &words, color) - 6.0;
                }
            }
            led(painter, pos2(x + 22.0, y), if r.on_steam() { BLUE } else if r.community { VIOLET } else { LIME });
            left(painter, pos2(x + 42.0, y - 10.0), &name, bold(16.5), INK, end - x - 50.0);
            left(painter, pos2(x + 42.0, y + 11.0), &more, body(14.0), DIM, end - x - 50.0);
        });
    }

    fn store_details(&mut self, ui: &mut Ui, r: &Release) {
        let s = self.shown();
        if r.on_steam() {
            text(ui, "Steam Workshop", bold(14.0), BLUE);
            h2(ui, &r.title);
            small(ui, [tf("by {0}", &[&r.author]), subscribers(r.downloads)].join(", "));
            ui.horizontal_wrapped(|ui| self.install_button(ui, r, true));
            p(ui, &r.summary);
            fact(ui, &t("Updated"), &released(r.published));
            return info(ui, BLUE, &t("Subscribe on the Steam page"), &format!("{} {}", t("Steam then installs the mod and keeps it up to date."), t(IN_GAME)));
        }
        text(ui, if r.community { t("Community mod") } else { t("By MajinBarx") }, bold(14.0), if r.community { VIOLET } else { LIME });
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            h2(ui, store_name(r));
            small(ui, [tf("by {0}", &[&r.author]), tf("version {0}", &[&r.version]), downloads(r.downloads)].join(", "));
        });
        ui.horizontal_wrapped(|ui| {
            self.install_button(ui, r, true);
            if ui.add(btn(Kind::Link, t("View on GitHub"))).clicked() {
                self.open_page(r);
            }
        });
        p(ui, text_of(&r.id, &r.summary));
        bars(ui, &r.id);
        if r.experimental {
            info(ui, AMBER, &t("Experimental"), &t("Experimental: it may not work in every situation yet."));
        }
        match fit(&s, r) {
            None if !s.game_build.is_empty() => drop(small(ui, t("The author has not said which game build it was tested with."))),
            fit => fit_box(ui, &s, fit),
        }
        coop_box(ui, r.coop);
        if r.community {
            info(ui, VIOLET, &t("Community mod"), &t("Community mod: it can run its own code on your PC when the game starts. Only install mods from people you trust."));
        }
        if let Some(m) = s.mods.iter().find(|m| m.id == r.id && newer(&r.version, &m.version)) {
            self.news(ui, m, r);
        }
        if !r.news.is_empty() {
            text(ui, t("Versions"), bold(18.0), INK);
            for n in r.news.iter().take(3) {
                fact(ui, &n.version, &released(n.published));
            }
            if ui.add(btn(Kind::Link, t("Show changelog"))).clicked() {
                self.dialog = Some(Dialog::News(Box::new(r.clone())));
            }
        }
    }

    // Saves ----------------------------------------------------------------------------

    fn saves(&mut self, ui: &mut Ui, wide: bool) {
        let s = self.shown();
        self.head(ui, &t("Saves"), &t("Each backup is a copy of all your saves. The launcher also makes one before any change that could cost you hardware parts or buildables."), |app, ui| {
            if ui.add_enabled(!app.busy, btn(Kind::Go, t("Back up now"))).clicked() {
                app.act(|core| core.backup(), |_, ()| t("Saves backed up"));
            }
            if ui.add(btn(Kind::Outline, t("Open folder")).icon(Icon::Folder)).clicked() {
                app.run(|core| core.open_folder(&core.env.backups_dir()));
            }
        });
        self.notes(ui);
        if s.backups.is_empty() {
            return rack(ui, |ui| {
                ui.add_space(20.0);
                ui.vertical_centered(|ui| p(ui, t("There are no backups yet.")));
                ui.add_space(20.0);
            });
        }
        let mut today = String::new();
        for b in &s.backups {
            let day = day(b.time);
            if day != today {
                ui.add_space(4.0);
                h3(ui, &day);
                today = day;
            }
            let name = backup_name(b);
            let count = format!("{}, {}", saves_count(b.files), mb(b.bytes));
            ui.push_id(&b.id, |ui| {
                let (r, rect) = slot(ui, self.sel == b.id, &format!("{name}, {}, {count}", when(b.time)));
                if r.clicked() {
                    self.select(&b.id);
                }
                let y = rect.center().y;
                let g = one_line(ui.painter(), &count, body(14.0), DIM, 160.0);
                let end = rect.right() - 16.0 - g.size().x;
                ui.painter().galley(pos2(end, y - g.size().y / 2.0), g, DIM);
                icon(ui.painter(), Icon::Saves, pos2(rect.left() + 28.0, y), 22.0, BLUE);
                left(ui.painter(), pos2(rect.left() + 54.0, y - 10.0), &name, bold(16.0), INK, end - rect.left() - 70.0);
                left(ui.painter(), pos2(rect.left() + 54.0, y + 11.0), &clock(b.time), body(14.0), DIM, 100.0);
            });
            if !wide && self.sel == b.id {
                self.below(ui, |app, ui| app.backup_details(ui, b));
            }
        }
    }

    fn backup_details(&mut self, ui: &mut Ui, b: &Backup) {
        text(ui, t("Backup"), bold(14.0), BLUE);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            h2(ui, backup_name(b));
            small(ui, when(b.time));
        });
        h3(ui, t("Saves in it"));
        for (name, bytes) in &b.saves {
            ui.horizontal_wrapped(|ui| {
                text(ui, name, body(15.0), INK);
                small(ui, mb(*bytes));
            });
        }
        if b.files > b.saves.len() {
            small(ui, tf("And {0} more.", &[&(b.files - b.saves.len())]));
        }
        let texts = vec![
            tf("Your saves go back to {0}. Progress made after that is replaced.", &[&when(b.time)]),
            t("Your current saves are backed up first, so you can undo this. Saves that are not in the backup stay."),
        ];
        note(ui, VIOLET, |ui| p(ui, texts.join(" ")));
        if ui.add_enabled(!self.locked(), btn(Kind::Go, t("Restore these saves"))).clicked() {
            let id = b.id.clone();
            self.ask(Ask::new(t("Restore this backup?"), texts, t("Restore saves"), t("Cancel"), move |app| {
                app.act(move |core| core.backups.restore(&id), |_, ()| t("Saves restored"));
            }));
        }
    }

    // Settings --------------------------------------------------------------------------

    fn languages(&mut self, ui: &mut Ui) {
        let windows = win::language();
        let all = lang::all();
        let own = all.iter().find(|l| l.0 == windows).map_or("English", |l| &l.1);
        let like = (lang::LIKE_WINDOWS, if cfg!(windows) { tf("Like Windows ({0})", &[&own]) } else { tf("Like the system ({0})", &[&own]) });
        let now = lang::chosen();
        // The languages are named in their own language, so everyone finds theirs.
        let choices: Vec<_> = std::iter::once(like).chain(all.iter().cloned()).collect();
        let shown = choices.iter().find(|c| c.0 == now).map_or("", |c| &c.1);
        let r = ui.add_enabled_ui(!self.busy, |ui| ComboBox::from_id_salt("language").selected_text(shown).width(210.0).show_ui(ui, |ui| {
            for (code, name) in &choices {
                if ui.selectable_label(*code == now, name).clicked() {
                    self.set_language(code.to_string());
                }
            }
        })).inner;
        named(ui, &r.response, &t("Language"));
    }

    fn option(&mut self, ui: &mut Ui, title: String, more: String, on: bool, set: impl FnOnce(&mut Options)) {
        setting_row(ui, &title, &more, |ui| {
            if toggle(ui, on, &title).clicked() {
                let mut options = self.shown().options;
                set(&mut options);
                self.job(move |core| options.save(&core.env), |app, r| {
                    if let Err(e) = r {
                        app.say_bad(e.shown());
                    }
                    app.load(false);
                });
            }
        });
    }

    fn settings_page(&mut self, ui: &mut Ui) {
        let s = self.shown();
        let free = !self.locked();
        text(ui, t("Settings"), title(38.0), INK);
        self.notes(ui);
        panel(ui, |ui| {
            text(ui, t("Launcher"), title(24.0), INK);
            setting_row(ui, &t("Language"), &t("Mods use it too for descriptions and settings, if they have texts in this language."), |ui| self.languages(ui));
            let o = s.options;
            self.option(ui, t("Back up saves every day you play"), t("When you press Play and there is no backup from today yet. On top of the backups before risky changes."), o.daily_backup, |x| x.daily_backup = !o.daily_backup);
            self.option(ui, t("Close the launcher when the game starts"), t("Start it again to change mods."), o.close_on_play, |x| x.close_on_play = !o.close_on_play);
            setting_row(ui, super::NAME, &tf("You have version {0}.", &[&VERSION]), |ui| {
                if ui.add_enabled(!self.busy, btn(Kind::Outline, t("Check for updates"))).clicked() {
                    self.act(|core| core.check_launcher(), |_, v| if v.is_empty() { t("You have the newest version.") } else { tf("ModRack Launcher {0} is available.", &[&v]) });
                }
                if ui.add(btn(Kind::Link, t("What's new"))).clicked() {
                    self.open_web(LAUNCHER_PAGE);
                }
            });
        });
        panel(ui, |ui| {
            text(ui, t("Thank you, Uta!"), title(24.0), LIME);
            setting_row(ui, "uta1508", &t("The look of this window is inspired by Uta's design. Uta also translated the launcher into Japanese."), |ui| {
                if ui.add(btn(Kind::Outline, t("Uta on GitHub"))).clicked() {
                    self.open_web("https://github.com/uta1508");
                }
            });
        });
        panel(ui, |ui| {
            text(ui, t("Game"), title(24.0), INK);
            let folder = s.game.as_ref().map(|g| g.display().to_string()).unwrap_or_default();
            setting_row(ui, &t("Game folder"), &folder, |ui| {
                if ui.add_enabled(free, btn(Kind::Outline, t("Choose another folder"))).clicked() {
                    self.pick = Some(Pick::Folder);
                }
            });
            let ue = join(["UE4SS".to_string(), s.ue4ss.version.clone()], " ");
            setting_row(ui, &t("Mod support"), &tf("{0} and DCT ModKit {1} are installed. Repair puts their files back if mods stopped working.", &[&ue, &s.modkit.version]), |ui| {
                if ui.add_enabled(free, btn(Kind::Outline, t("Repair"))).clicked() {
                    self.setup();
                }
            });
            setting_row(ui, &t("Log"), &t("What the DCT ModKit and your mods write while the game runs."), |ui| {
                if ui.add(btn(Kind::Outline, t("Watch the log"))).clicked() {
                    self.dialog = Some(Dialog::log());
                }
            });
            setting_row(ui, &t("Problem report"), &t("Your mod list, versions and the errors of the last game, to send to a mod's author. Your user name is left out."), |ui| {
                if ui.add(btn(Kind::Outline, t("Copy report"))).clicked() {
                    self.copy_report();
                }
            });
            setting_row(ui, &t("Backups and removed mods"), &self.core.env.documents_dir.display().to_string(), |ui| {
                if ui.add(btn(Kind::Outline, t("Open folder"))).clicked() {
                    self.run(|core| core.open_folder(&core.env.documents_dir));
                }
            });
        });
        panel(ui, |ui| {
            text(ui, t("Start over"), title(24.0), INK);
            setting_row(ui, &t("Remove mod support"), &t("Takes the DCT ModKit out of the game, and UE4SS if no other mods use it. Your mods stay in the game folder."), |ui| {
                if ui.add_enabled(free, btn(Kind::Danger, t("Remove")).label(t("Remove mod support"))).clicked() {
                    self.remove_support();
                }
            });
            setting_row(ui, &t("Remove everything"), &t("Takes all mods, the DCT ModKit and UE4SS out of the game in one step. The game is then as it was before mods. You can bring everything back."), |ui| {
                if ui.add_enabled(free, btn(Kind::Danger, t("Remove everything"))).clicked() {
                    self.reset_all();
                }
                if s.reset.is_some() && ui.add_enabled(free, btn(Kind::Link, t("Undo last reset"))).clicked() {
                    self.undo_reset();
                }
            });
        });
    }

    // First start -------------------------------------------------------------------------

    pub(super) fn first_start(&mut self, ui: &mut Ui) {
        let s = self.shown();
        let working = self.busy && self.step >= 0;
        egui::CentralPanel::default().frame(Frame::new().fill(BG)).show(ui, |ui| ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let width = (ui.available_width() - 56.0).min(760.0);
            let room = Rect::from_min_size(pos2(ui.max_rect().center().x - width / 2.0, ui.max_rect().top() + 44.0), vec2(width, 0.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(room), |ui| {
                ui.spacing_mut().item_spacing.y = 14.0;
                let (rect, _) = ui.allocate_exact_size(vec2(64.0, 64.0), egui::Sense::hover());
                logo(ui.painter(), rect);
                text(ui, if s.game.is_some() { t("Get your game ready for mods") } else { t("Where is your game?") }, title(42.0), INK);
                p(ui, if s.game.is_some() { t("The launcher installs two free tools next to DataCenter Tycoon. Your game files and saves stay as they are.") }
                    else { t("The launcher could not find DataCenter Tycoon in your Steam libraries. Choose its folder to continue.") });
                if let Some(g) = &s.game {
                    h3(ui, t("Game folder"));
                    small(ui, g.display().to_string());
                }
                if s.game.is_some() {
                    const STEPS: [(&str, &str); 4] = [
                        (mark("Save backup"), mark("A copy of your saves, just in case")), ("UE4SS", mark("Loads mods into the game")),
                        ("DCT ModKit", mark("Makes mods work with DataCenter Tycoon")), (mark("Final check"), mark("Makes sure everything is in place")),
                    ];
                    rack(ui, |ui| {
                        for (i, (name, hint)) in STEPS.iter().enumerate() {
                            let (light, state) = match self.step.cmp(&(i as i32)) {
                                _ if s.ue4ss.state == State::Ok && s.modkit.state == State::Ok && !working => (LIME, t("Done")),
                                std::cmp::Ordering::Greater => (LIME, t("Done")),
                                std::cmp::Ordering::Equal => (AMBER, t("Working…")),
                                std::cmp::Ordering::Less => (LINE, t("Waiting")),
                            };
                            let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), egui::Sense::hover());
                            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{}: {state}", t(name))));
                            let (painter, x, y) = (ui.painter(), rect.left(), rect.center().y);
                            painter.rect_filled(rect, 5.0, ROW);
                            left(painter, pos2(x + 16.0, y), &format!("{:02}", i + 1), title(18.0), DIM, 30.0);
                            led(painter, pos2(x + 54.0, y), light);
                            let end = tag(painter, pos2(rect.right() - 14.0, y), &state, if light == LINE { DIM } else { light });
                            left(painter, pos2(x + 74.0, y - 10.0), &t(name), bold(16.5), INK, end - x - 80.0);
                            left(painter, pos2(x + 74.0, y + 11.0), &t(hint), body(14.0), DIM, end - x - 80.0);
                        }
                    });
                }
                ui.horizontal_wrapped(|ui| {
                    if working {
                        ui.add(egui::Spinner::new().size(22.0).color(AMBER));
                        text(ui, t("Installing. Keep the game closed."), bold(16.0), INK);
                        return;
                    }
                    if s.game.is_some() {
                        if ui.add_enabled(!self.busy, btn(Kind::Go, t("Install mod support")).big()).clicked() {
                            self.setup();
                        }
                        if ui.add_enabled(!self.busy, btn(Kind::Outline, t("Choose another folder"))).clicked() {
                            self.pick = Some(Pick::Folder);
                        }
                    } else if ui.add_enabled(!self.busy, btn(Kind::Go, t("Choose game folder")).big()).clicked() {
                        self.pick = Some(Pick::Folder);
                    }
                });
                if let Some(r) = s.reset.as_ref().filter(|_| !working) {
                    note(ui, VIOLET, |ui| {
                        p(ui, tf("All mods and tools were removed on {0}.", &[&when(r.time)]));
                        if ui.add_enabled(!self.locked(), btn(Kind::Plain, t("Bring everything back"))).clicked() {
                            self.undo_reset();
                        }
                    });
                }
                h3(ui, t("Language"));
                self.languages(ui);
            });
        }));
    }
}

fn backup_name(b: &Backup) -> String {
    if b.reason.is_empty() { t("Backup") } else { reason_text(&b.reason) }
}
