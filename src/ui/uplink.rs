//! The page ModUplink: the player's own Workshop mods, and the form for an upload.
use super::dialogs::Ask;
use super::look::*;
use super::{App, Pick, Tab};
use crate::common::name_of as file_name;
use crate::lang::{mark, t, tf};
use crate::uplink::{self, CATEGORIES, Folder, Item, Local, Upload, Visibility};
use eframe::egui::{self, Align, ColorImage, ComboBox, Layout, Margin, Rect, Spinner, TextureHandle, Ui, pos2, vec2};
use std::collections::HashMap;
use std::path::PathBuf;

const AGREEMENT: &str = "https://steamcommunity.com/sharedfiles/workshoplegalagreement";
const SEEN: [(Visibility, &str); 4] =
    [(Visibility::Private, mark("Only me")), (Visibility::Friends, mark("Friends")), (Visibility::Unlisted, mark("Unlisted")), (Visibility::Public, mark("Everyone"))];

fn seen_by(v: Visibility) -> String {
    SEEN.iter().find(|x| x.0 == v).map(|x| t(x.1)).unwrap_or_default()
}

#[derive(Default)]
pub(super) struct Uplink {
    /// None until Steam was asked.
    mine: Option<Result<Vec<Item>, String>>,
    asking: bool,
    pictures: HashMap<u64, TextureHandle>,
    form: Option<Form>,
    /// The packed mods on this PC, read when the form opens.
    locals: Vec<Local>,
    /// The title of the mod that goes up now.
    pub(super) uploading: String,
}

struct Form {
    /// The item to update, and its title.
    item: Option<(u64, String)>,
    folder: Option<Folder>,
    title: String,
    text: String,
    /// Categories, and tags that are none, which stay as they are.
    tags: Vec<String>,
    visibility: Visibility,
    preview: Option<PathBuf>,
    note: String,
}

impl Form {
    fn new() -> Form {
        Form { item: None, folder: None, title: String::new(), text: String::new(), tags: vec![], visibility: Visibility::Private, preview: None, note: String::new() }
    }
    /// What is on the Workshop now, so an update does not change it by accident.
    fn of(item: &Item) -> Form {
        Form { item: Some((item.id, item.title.clone())), title: item.title.clone(), text: item.text.clone(), tags: item.tags.clone(), visibility: item.visibility, ..Form::new() }
    }
}

impl App {
    pub(super) fn load_mine(&mut self) {
        if self.uplink.asking {
            return;
        }
        self.uplink.asking = true;
        self.look(|core| core.my_items(), |app, r| {
            app.uplink.asking = false;
            if let Ok(items) = &r {
                let wanted: Vec<_> = items.iter().filter(|x| !x.picture.is_empty() && !app.uplink.pictures.contains_key(&x.id)).map(|x| (x.id, x.picture.clone())).collect();
                if !wanted.is_empty() {
                    app.load_pictures(wanted);
                }
            }
            app.uplink.mine = Some(r.map_err(|e| e.shown()));
        });
    }
    fn load_pictures(&mut self, wanted: Vec<(u64, String)>) {
        self.look(move |core| {
            // A mod without a picture is still a mod.
            Ok(wanted.into_iter().filter_map(|(id, url)| {
                let small = image::load_from_memory(&core.releases.picture(&url).ok()?).ok()?.resize_to_fill(160, 90, image::imageops::FilterType::Triangle).to_rgba8();
                Some((id, ColorImage::from_rgba_unmultiplied([160, 90], &small)))
            }).collect::<Vec<_>>())
        }, |app, r| {
            for (id, picture) in r.unwrap_or_default() {
                app.uplink.pictures.insert(id, app.ctx.load_texture(format!("workshop-{id}"), picture, Default::default()));
            }
        });
    }

    fn open_form(&mut self, item: Option<&Item>) {
        self.uplink.locals = uplink::locals(&self.core.env.packed_mods);
        self.uplink.form = Some(item.map_or_else(Form::new, Form::of));
        if let Some(path) = item.and_then(|x| self.uplink.locals.iter().find(|m| m.item == x.id)).map(|m| m.path.clone()) {
            self.upload_folder(path);
        }
    }
    pub fn upload_folder(&mut self, path: PathBuf) {
        let folder = match uplink::read_folder(&path) {
            Ok(f) => f,
            Err(e) => return self.say_bad(e.shown()),
        };
        // A mod that is on the Workshop already is updated, not uploaded a second time.
        let known = self.uplink.mine.iter().flatten().flatten().find(|x| x.id == folder.item).map(Form::of);
        let Some(form) = &mut self.uplink.form else { return };
        match (&form.item, known) {
            (None, Some(known)) => *form = known,
            (None, None) => {
                (form.title, form.text, form.tags) = (folder.name.clone(), folder.text.clone(), folder.tags.clone());
            }
            _ => {}
        }
        form.preview = folder.preview.clone();
        form.folder = Some(folder);
    }
    pub(super) fn upload_preview(&mut self, file: PathBuf) {
        match uplink::check_preview(&file) {
            Err(e) => self.say_bad(e.shown()),
            Ok(()) => {
                if let Some(form) = &mut self.uplink.form {
                    form.preview = Some(file);
                }
            }
        }
    }

    fn upload(&mut self) {
        let Some((form, folder)) = self.uplink.form.as_ref().and_then(|f| Some((f, f.folder.as_ref()?))) else { return };
        let u = Upload {
            folder: folder.path.clone(), item: form.item.as_ref().map(|x| x.0), title: form.title.trim().into(), text: form.text.clone(), tags: form.tags.clone(),
            visibility: form.visibility, preview: form.preview.clone(), note: form.note.clone(),
        };
        if let Err(e) = uplink::check(&u) {
            return self.say_bad(e.shown());
        }
        let (name, folder) = (u.title.clone(), u.folder.clone());
        self.uplink.uploading = name.clone();
        self.look(move |core| core.upload(u), move |app, r| {
            app.uplink.uploading.clear();
            match r {
                Ok(done) => {
                    app.uplink.form = None;
                    if done.saved {
                        app.say(tf("{0} is on the Workshop", &[&name]));
                    } else {
                        app.say_bad(tf("{0} is on the Workshop, but mod.json could not be changed. Add this line to it: \"workshop_id\": \"{1}\"", &[&name, &done.id]));
                    }
                    if !done.agreed {
                        let texts = vec![t("Steam only shows your mods to others after you accept the Workshop agreement. You do that once, on a page of Steam.")];
                        app.ask(Ask::new(t("Accept the Workshop agreement"), texts, t("Open the agreement"), t("Later"), |app| app.open_web(AGREEMENT)));
                    }
                }
                Err(e) => {
                    app.say_bad(e.shown());
                    // The item may exist now. Then the next try has to update it.
                    if let Some(form) = &mut app.uplink.form && form.item.is_none() && let Ok(f) = uplink::read_folder(&folder) && f.item != 0 {
                        form.item = Some((f.item, name));
                    }
                }
            }
            app.load_mine();
        });
    }

    pub(super) fn uplink_page(&mut self, ui: &mut Ui) {
        self.head(ui, "ModUplink", &t("Upload your own mods to the Steam Workshop, and keep them up to date."), |app, ui| {
            if app.uplink.form.is_none() {
                if ui.add_enabled(matches!(app.uplink.mine, Some(Ok(_))) && app.uplink.uploading.is_empty(), btn(Kind::Go, t("Upload a mod")).icon(Icon::Upload)).clicked() {
                    app.open_form(None);
                }
                if ui.add_enabled(!app.uplink.asking && app.uplink.uploading.is_empty(), btn(Kind::Plain, t("Load again"))).clicked() {
                    app.load_mine();
                }
            }
        });
        if !self.uplink.uploading.is_empty() {
            note(ui, LIME, |ui| {
                ui.horizontal(|ui| {
                    ui.add(Spinner::new().size(20.0).color(LIME));
                    p(ui, tf("{0} is being uploaded. Until that is done, Steam shows the game as running. Keep the launcher open.", &[&self.uplink.uploading]));
                });
            });
        }
        match self.uplink.form.take() {
            Some(form) => self.upload_form(ui, form),
            None => self.my_items(ui),
        }
    }

    fn my_items(&mut self, ui: &mut Ui) {
        let items = match &self.uplink.mine {
            Some(Ok(items)) => items.clone(),
            Some(Err(e)) => return note(ui, AMBER, |ui| drop(p(ui, e))),
            None => {
                ui.horizontal(|ui| {
                    ui.add(Spinner::new().size(20.0).color(LIME));
                    p(ui, t("Asking Steam for your mods"));
                });
                return;
            }
        };
        if items.is_empty() {
            return drop(p(ui, t("You have no mods on the Workshop yet.")));
        }
        rack(ui, |ui| {
            for x in &items {
                ui.push_id(x.id, |ui| self.item_slot(ui, x));
            }
        });
    }

    fn item_slot(&mut self, ui: &mut Ui, x: &Item) {
        let more = join_tags(x);
        let (click, rect) = slot(ui, false, &format!("{}, {more}", x.title));
        let r = ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(12.0, 0.0))).layout(Layout::right_to_left(Align::Center)), |ui| {
            let update = ui.add_enabled(self.uplink.uploading.is_empty(), btn(Kind::Plain, t("Update")).label(tf("Update {0}", &[&x.title]))).clicked();
            if ui.add(btn(Kind::Link, t("Open in Steam")).label(tf("Open {0} in Steam", &[&x.title]))).clicked() {
                self.open_steam(&x.id.to_string());
            }
            (update, ui.min_rect().left())
        });
        let (update, mut end) = r.inner;
        if update || (click.clicked() && self.uplink.uploading.is_empty()) {
            self.open_form(Some(x));
        }
        let painter = ui.painter();
        let (at, y) = (rect.left() + 10.0, rect.center().y);
        let picture = Rect::from_min_size(pos2(at, y - 22.5), vec2(80.0, 45.0));
        painter.rect_filled(picture, 4.0, RACK);
        if let Some(p) = self.uplink.pictures.get(&x.id) {
            egui::Image::new(p).corner_radius(4).paint_at(ui, picture);
        }
        let painter = ui.painter();
        if rect.width() > 560.0 {
            end = tag(painter, pos2(end - 12.0, y), &seen_by(x.visibility), if x.visibility == Visibility::Public { LIME } else { AMBER });
        }
        left(painter, pos2(at + 92.0, y - 10.0), &x.title, bold(16.5), INK, end - at - 104.0);
        left(painter, pos2(at + 92.0, y + 11.0), &more, body(14.0), DIM, end - at - 104.0);
    }

    fn upload_form(&mut self, ui: &mut Ui, mut form: Form) {
        let free = self.uplink.uploading.is_empty();
        let (mut go, mut cancel, mut chosen) = (false, false, None);
        ui.add_enabled_ui(free, |ui| panel(ui, |ui| {
            h2(ui, form.item.as_ref().map_or_else(|| t("Upload a new mod"), |x| tf("Update {0}", &[&x.1])));
            ui.horizontal_wrapped(|ui| {
                if !self.uplink.locals.is_empty() {
                    let now = form.folder.as_ref().map(|f| &f.path);
                    let name = now.map_or_else(|| t("Choose a mod"), |p| self.uplink.locals.iter().find(|m| m.path == *p).map_or_else(|| file_name(p), |m| m.name.clone()));
                    let r = ComboBox::from_id_salt("mod").selected_text(name).width(260.0).height(400.0).show_ui(ui, |ui| {
                        for m in &self.uplink.locals {
                            if ui.selectable_label(now == Some(&m.path), &m.name).clicked() {
                                chosen = Some(m.path.clone());
                            }
                        }
                    });
                    named(ui, &r.response, &t("Choose a mod"));
                }
                if ui.add(btn(Kind::Plain, t("Choose the mod folder")).icon(Icon::Folder)).clicked() {
                    self.pick = Some(Pick::Upload);
                }
                match &form.folder {
                    Some(f) => small(ui, format!("{}\n{}", f.path.display(), tf("{0} files, {1} MB", &[&f.files, &format!("{:.1}", f.bytes as f64 / 1048576.0)]))),
                    None => small(ui, t("The folder with mod.json, as the game's editor packed it.")),
                }
            });
            h3(ui, t("Title"));
            field(ui, &mut form.title, &t("Title"), "", f32::INFINITY);
            h3(ui, t("Description"));
            long_field(ui, &mut form.text, &t("Description"), 8);
            ui.horizontal_wrapped(|ui| {
                h3(ui, t("Categories"));
                for c in CATEGORIES {
                    let on = form.tags.iter().any(|x| x == c);
                    if chip(ui, on, c).clicked() {
                        if on { form.tags.retain(|x| x != c) } else { form.tags.push(c.into()) }
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                h3(ui, t("Who can see it"));
                let r = ComboBox::from_id_salt("seen").selected_text(seen_by(form.visibility)).show_ui(ui, |ui| {
                    for (v, name) in SEEN {
                        ui.selectable_value(&mut form.visibility, v, t(name));
                    }
                });
                named(ui, &r.response, &t("Who can see it"));
            });
            ui.horizontal_wrapped(|ui| {
                if ui.add(btn(Kind::Plain, t("Choose a preview picture"))).clicked() {
                    self.pick = Some(Pick::Preview);
                }
                small(ui, form.preview.as_ref().map_or_else(|| t("PNG or JPG, smaller than 1 MB. Without one, the picture on the Workshop stays."), |p| p.display().to_string()));
            });
            h3(ui, t("What is new"));
            long_field(ui, &mut form.note, &t("What is new"), 3);
            ui.horizontal(|ui| {
                go = ui.add_enabled(form.folder.is_some() && !form.title.trim().is_empty(), btn(Kind::Go, t("Upload to Steam"))).clicked();
                cancel = ui.add(btn(Kind::Outline, t("Cancel"))).clicked();
            });
        }));
        if !cancel {
            self.uplink.form = Some(form);
        }
        if let Some(path) = chosen {
            // Another mod is another upload. Nothing of the one before may stay.
            self.uplink.form = Some(Form::new());
            self.upload_folder(path);
        }
        if go {
            self.upload();
        }
    }

    pub(super) fn open_uplink(&mut self) {
        self.go(Tab::Uplink);
        if self.uplink.mine.is_none() {
            self.load_mine();
        }
    }
}

fn join_tags(x: &Item) -> String {
    if x.tags.is_empty() { x.id.to_string() } else { format!("{}, {}", x.tags.join(", "), x.id) }
}

fn long_field(ui: &mut Ui, value: &mut String, name: &str, rows: usize) {
    let r = ui.add(egui::TextEdit::multiline(value).desired_rows(rows).desired_width(f32::INFINITY).margin(Margin::symmetric(10, 7)).text_color(INK).background_color(RACK));
    named(ui, &r, name);
}
