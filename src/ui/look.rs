//! Colors, fonts, icons and the small parts every page is made of.
use crate::lang;
use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{self, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame, Galley, Margin, Painter, Pos2, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, Vec2, Widget, WidgetInfo, pos2, vec2};
use std::path::Path;
use std::sync::Arc;

pub const BG: Color32 = Color32::from_rgb(0x23, 0x23, 0x25);
pub const BAR: Color32 = Color32::from_rgb(0x1c, 0x1c, 0x1e);
pub const RACK: Color32 = Color32::from_rgb(0x16, 0x16, 0x17);
pub const ROW: Color32 = Color32::from_rgb(0x2a, 0x2a, 0x2c);
pub const ROW_ON: Color32 = Color32::from_rgb(0x34, 0x34, 0x37);
pub const LINE: Color32 = Color32::from_rgb(0x3d, 0x3d, 0x40);
pub const INK: Color32 = Color32::from_rgb(0xf5, 0xf0, 0xe1);
pub const SOFT: Color32 = Color32::from_rgb(0xcf, 0xca, 0xbd);
pub const DIM: Color32 = Color32::from_rgb(0xa8, 0xa3, 0x97);
pub const LIME: Color32 = Color32::from_rgb(0xc5, 0xf0, 0x5a);
pub const AMBER: Color32 = Color32::from_rgb(0xff, 0xb5, 0x47);
pub const BLUE: Color32 = Color32::from_rgb(0x9f, 0xd8, 0xff);
pub const RED: Color32 = Color32::from_rgb(0xff, 0x8a, 0x8a);
pub const VIOLET: Color32 = Color32::from_rgb(0xb9, 0xa9, 0xff);
const DARK: Color32 = Color32::from_rgb(0x1a, 0x20, 0x08);

pub fn body(size: f32) -> FontId {
    FontId::proportional(size)
}
pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}
pub fn title(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("title".into()))
}

/// Sofia Sans from the exe, and Yu Gothic from Windows for Japanese. For anything else, and on Linux, eframe asks the system.
pub fn fonts(ctx: &egui::Context) {
    let mut f = FontDefinitions { font_data: Default::default(), families: Default::default() };
    let own: [(&str, &'static [u8]); 6] = [
        ("body", include_bytes!("../../assets/body.ttf")), ("body-ext", include_bytes!("../../assets/body-ext.ttf")),
        ("bold", include_bytes!("../../assets/bold.ttf")), ("bold-ext", include_bytes!("../../assets/bold-ext.ttf")),
        ("cond", include_bytes!("../../assets/cond.ttf")), ("cond-ext", include_bytes!("../../assets/cond-ext.ttf")),
    ];
    for (name, data) in own {
        f.font_data.insert(name.into(), Arc::new(FontData::from_static(data)));
    }
    let windows = std::env::var("SystemRoot").unwrap_or(r"C:\Windows".into());
    let mut system = |name: &str, file: &str| {
        let data = std::fs::read(Path::new(&windows).join("Fonts").join(file)).ok()?;
        f.font_data.insert(name.into(), Arc::new(FontData::from_owned(data)));
        Some(name.to_string())
    };
    let ja = lang::shown() == "ja";
    let (kana, kana_bold) = if ja { (system("ja", "YuGothM.ttc"), system("ja-bold", "YuGothB.ttc")) } else { (None, None) };
    let mono = system("mono", "consola.ttf");
    let set = |all: [&str; 2], more: &Option<String>| all.iter().map(|s| s.to_string()).chain(more.clone()).collect::<Vec<_>>();
    f.families.insert(FontFamily::Proportional, set(["body", "body-ext"], &kana));
    f.families.insert(FontFamily::Name("bold".into()), set(["bold", "bold-ext"], &kana_bold));
    f.families.insert(FontFamily::Name("title".into()), set(["cond", "cond-ext"], &kana_bold));
    f.families.insert(FontFamily::Monospace, mono.into_iter().chain(set(["body", "body-ext"], &kana)).collect());
    ctx.set_fonts(f);
}

pub fn style(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        s.interaction.selectable_labels = false;
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(12.0, 7.0);
        s.spacing.interact_size.y = 32.0;
        s.spacing.menu_margin = Margin::same(8);
        s.spacing.slider_width = 130.0;
        for (_, font) in s.text_styles.iter_mut() {
            font.size = 15.0;
        }
        let v = &mut s.visuals;
        v.override_text_color = None;
        v.panel_fill = BG;
        v.window_fill = ROW;
        v.window_stroke = Stroke::new(1.0, LINE);
        v.window_corner_radius = CornerRadius::same(12);
        v.menu_corner_radius = CornerRadius::same(10);
        v.extreme_bg_color = RACK;
        v.selection.bg_fill = Color32::from_rgb(0x4d, 0x62, 0x1c);
        v.selection.stroke = Stroke::new(1.0, INK);
        v.hyperlink_color = LIME;
        v.disabled_alpha = 0.45;
        let w = &mut v.widgets;
        for (state, fill, line, text) in [
            (&mut w.noninteractive, BG, LINE, INK), (&mut w.inactive, ROW_ON, LINE, INK), (&mut w.hovered, Color32::from_rgb(0x42, 0x42, 0x46), DIM, INK),
            (&mut w.active, Color32::from_rgb(0x4a, 0x4a, 0x4e), INK, INK), (&mut w.open, ROW_ON, DIM, INK),
        ] {
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.bg_stroke = Stroke::new(1.0, line);
            state.fg_stroke = Stroke::new(1.5, text);
            state.corner_radius = CornerRadius::same(7);
        }
    });
}

// Text ---------------------------------------------------------------------------------

pub fn text(ui: &mut Ui, text: impl Into<String>, font: FontId, color: Color32) -> Response {
    ui.add(egui::Label::new(egui::RichText::new(text).font(font).color(color)).wrap())
}
pub fn p(ui: &mut Ui, s: impl Into<String>) -> Response {
    text(ui, s, body(15.0), SOFT)
}
pub fn small(ui: &mut Ui, s: impl Into<String>) -> Response {
    text(ui, s, body(13.5), DIM)
}
pub fn h2(ui: &mut Ui, s: impl Into<String>) -> Response {
    text(ui, s, title(26.0), INK)
}
pub fn h3(ui: &mut Ui, s: impl Into<String>) -> Response {
    text(ui, s, bold(16.0), INK)
}

/// One line, with "…" if it does not fit.
pub fn one_line(painter: &Painter, s: &str, font: FontId, color: Color32, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(s.replace('\n', " "), font, color);
    job.wrap = TextWrapping::truncate_at_width(width.max(10.0));
    painter.layout_job(job)
}

/// Paints one line at the left of the point, centered on its height. Returns its width.
pub fn left(painter: &Painter, at: Pos2, s: &str, font: FontId, color: Color32, width: f32) -> f32 {
    let g = one_line(painter, s, font, color, width);
    let size = g.size();
    painter.galley(at - vec2(0.0, size.y / 2.0), g, color);
    size.x
}

/// Lines of a release text: "- " starts a list item, anything else is a paragraph.
pub fn list(ui: &mut Ui, lines: &[String]) {
    for line in lines {
        match line.strip_prefix("- ") {
            Some(item) => bullet(ui, item),
            None => drop(p(ui, line)),
        }
    }
}
pub fn bullet(ui: &mut Ui, s: &str) {
    ui.horizontal_top(|ui| {
        ui.add_space(4.0);
        text(ui, "•", body(15.0), DIM);
        p(ui, s);
    });
}

/// What it is, and next to it the value.
pub fn fact(ui: &mut Ui, what: &str, value: &str) {
    ui.horizontal_top(|ui| {
        ui.allocate_ui(vec2(118.0, 0.0), |ui| {
            ui.set_width(118.0);
            small(ui, what);
        });
        text(ui, value, body(15.0), INK);
    });
}

// Icons --------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Home, Search, Saves, Plus, Update, Sliders, Open, More, Share, Play, Folder, Minimize, Maximize, Close, Code, Upload,
}

/// Every icon is drawn with a few lines on a grid of 24 by 24.
pub fn icon(painter: &Painter, i: Icon, center: Pos2, size: f32, color: Color32) {
    let k = size / 24.0;
    let at = |x: f32, y: f32| center + vec2(x - 12.0, y - 12.0) * k;
    let pen = Stroke::new((1.8 * k).max(1.2), color);
    let line = |points: &[(f32, f32)]| _ = painter.line(points.iter().map(|(x, y)| at(*x, *y)).collect(), pen);
    let round = |x: f32, y: f32, r: f32| _ = painter.circle_stroke(at(x, y), r * k, pen);
    let dot = |x: f32, y: f32, r: f32| _ = painter.circle_filled(at(x, y), r * k, color);
    let arc = |x: f32, y: f32, rx: f32, ry: f32, from: f32, to: f32| {
        let points = (0..=16).map(|n| (from + (to - from) * n as f32 / 16.0).to_radians()).map(|a| at(x + rx * a.cos(), y + ry * a.sin())).collect();
        painter.line(points, pen);
    };
    match i {
        Icon::Home => {
            line(&[(3.5, 11.5), (12.0, 4.0), (20.5, 11.5)]);
            line(&[(6.0, 10.0), (6.0, 20.0), (18.0, 20.0), (18.0, 10.0)]);
            line(&[(10.0, 20.0), (10.0, 14.5), (14.0, 14.5), (14.0, 20.0)]);
        }
        Icon::Search => {
            round(10.5, 10.5, 6.5);
            line(&[(15.5, 15.5), (20.5, 20.5)]);
        }
        Icon::Saves => {
            arc(12.0, 6.0, 8.0, 3.0, 0.0, 360.0);
            line(&[(4.0, 6.0), (4.0, 18.0)]);
            line(&[(20.0, 6.0), (20.0, 18.0)]);
            arc(12.0, 12.0, 8.0, 3.0, 0.0, 180.0);
            arc(12.0, 18.0, 8.0, 3.0, 0.0, 180.0);
        }
        Icon::Plus => {
            line(&[(12.0, 5.0), (12.0, 19.0)]);
            line(&[(5.0, 12.0), (19.0, 12.0)]);
        }
        Icon::Update => {
            line(&[(12.0, 4.0), (12.0, 14.5)]);
            line(&[(7.5, 10.5), (12.0, 15.0), (16.5, 10.5)]);
            line(&[(4.5, 16.0), (4.5, 20.0), (19.5, 20.0), (19.5, 16.0)]);
        }
        Icon::Upload => {
            line(&[(12.0, 15.0), (12.0, 4.5)]);
            line(&[(7.5, 8.5), (12.0, 4.0), (16.5, 8.5)]);
            line(&[(4.5, 16.0), (4.5, 20.0), (19.5, 20.0), (19.5, 16.0)]);
        }
        Icon::Sliders => {
            for (y, x) in [(5.0, 15.5), (12.0, 8.5), (19.0, 14.5)] {
                line(&[(3.5, y), (x - 2.5, y)]);
                line(&[(x + 2.5, y), (20.5, y)]);
                round(x, y, 2.2);
            }
        }
        Icon::Open => {
            painter.rect_stroke(Rect::from_two_pos(at(3.5, 5.0), at(20.5, 19.0)), 2.0, pen, StrokeKind::Middle);
            line(&[(9.0, 5.0), (9.0, 19.0)]);
        }
        Icon::More => [5.5, 12.0, 18.5].iter().for_each(|y| dot(12.0, *y, 1.7)),
        Icon::Share => {
            line(&[(8.0, 10.8), (16.0, 6.8)]);
            line(&[(8.0, 13.2), (16.0, 17.2)]);
            round(5.7, 12.0, 2.6);
            round(18.3, 5.7, 2.6);
            round(18.3, 18.3, 2.6);
        }
        Icon::Play => _ = painter.add(egui::Shape::convex_polygon(vec![at(7.0, 4.5), at(20.0, 12.0), at(7.0, 19.5)], color, Stroke::NONE)),
        Icon::Folder => line(&[(3.5, 19.0), (3.5, 5.5), (9.5, 5.5), (11.5, 8.0), (20.5, 8.0), (20.5, 19.0), (3.5, 19.0)]),
        Icon::Minimize => line(&[(6.0, 12.0), (18.0, 12.0)]),
        Icon::Maximize => line(&[(6.5, 6.5), (17.5, 6.5), (17.5, 17.5), (6.5, 17.5), (6.5, 6.5)]),
        Icon::Close => {
            line(&[(6.0, 6.0), (18.0, 18.0)]);
            line(&[(18.0, 6.0), (6.0, 18.0)]);
        }
        Icon::Code => {
            line(&[(8.0, 6.0), (3.0, 12.0), (8.0, 18.0)]);
            line(&[(16.0, 6.0), (21.0, 12.0), (16.0, 18.0)]);
        }
    }
}

/// A mod drops between two rack rails: an M. The same drawing as in assets/icon.png, on a grid of 256.
pub fn logo(painter: &Painter, rect: Rect) {
    let at = |(x, y): (f32, f32)| rect.min + vec2(x, y) * (rect.width() / 256.0);
    let fill = |points: &[(f32, f32)], color| _ = painter.add(egui::Shape::Path(egui::epaint::PathShape::convex_polygon(points.iter().map(|p| at(*p)).collect(), color, Stroke::NONE)));
    let rail = [(24.0, 32.0), (43.52, 32.0), (78.0, 91.72), (78.0, 224.0), (24.0, 224.0)];
    fill(&rail, INK);
    fill(&rail.map(|(x, y)| (256.0 - x, y)), INK);
    fill(&[(62.0, 32.0), (194.0, 32.0), (128.0, 146.32)], LIME);
}

/// A colored square with the first letter of a profile. The color comes from its id, so it stays after a rename.
pub fn badge(painter: &Painter, rect: Rect, id: &str, name: &str) {
    const COLORS: [(u8, u8, u8); 6] = [(0x5d, 0x7a, 0x1f), (0x35, 0x6a, 0x8c), (0x8c, 0x5a, 0x1c), (0x68, 0x55, 0xa8), (0x9a, 0x47, 0x47), (0x2f, 0x7d, 0x68)];
    let (r, g, b) = COLORS[id.bytes().fold(5usize, |n, c| n * 10 + c as usize) % COLORS.len()];
    painter.rect_filled(rect, rect.width() * 0.22, Color32::from_rgb(r, g, b));
    let letter = name.chars().next().unwrap_or('?').to_uppercase().to_string();
    painter.text(rect.center(), Align2::CENTER_CENTER, letter, title(rect.width() * 0.62), Color32::WHITE);
}

// Parts --------------------------------------------------------------------------------

fn focus_ring(ui: &Ui, r: &Response, rect: Rect, corner: f32) {
    if r.has_focus() {
        ui.painter().rect_stroke(rect.expand(2.0), corner + 2.0, Stroke::new(2.0, INK), StrokeKind::Middle);
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    /// The one thing to do here.
    Go,
    Plain,
    Outline,
    Danger,
    Link,
}

pub struct Btn {
    text: String,
    label: Option<String>,
    kind: Kind,
    icon: Option<Icon>,
    big: bool,
}

pub fn btn(kind: Kind, text: impl Into<String>) -> Btn {
    Btn { text: text.into(), label: None, kind, icon: None, big: false }
}

impl Btn {
    pub fn icon(self, icon: Icon) -> Btn {
        Btn { icon: Some(icon), ..self }
    }
    pub fn big(self) -> Btn {
        Btn { big: true, ..self }
    }
    /// What a screen reader says if the text alone is not clear.
    pub fn label(self, label: impl Into<String>) -> Btn {
        Btn { label: Some(label.into()), ..self }
    }
}

impl Widget for Btn {
    fn ui(self, ui: &mut Ui) -> Response {
        let (pad, font) = if self.big { (vec2(26.0, 12.0), bold(19.0)) } else if self.kind == Kind::Link { (vec2(2.0, 6.0), body(15.0)) } else { (vec2(14.0, 7.0), bold(15.0)) };
        let mark = if self.icon.is_some() { font.size + 8.0 } else { 0.0 };
        let galley = ui.painter().layout(self.text.clone(), font.clone(), Color32::PLACEHOLDER, (ui.available_width() - 2.0 * pad.x - mark).max(60.0));
        let (rect, r) = ui.allocate_exact_size(galley.size() + 2.0 * pad + vec2(mark, 0.0), Sense::click());
        let label = self.label.as_ref().unwrap_or(&self.text);
        r.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), label));
        let hot = r.hovered() || r.is_pointer_button_down_on();
        let (fill, line, ink) = match self.kind {
            Kind::Go => (if hot { Color32::from_rgb(0xd8, 0xff, 0x73) } else { LIME }, Color32::TRANSPARENT, DARK),
            Kind::Plain => (if hot { Color32::from_rgb(0x4a, 0x4a, 0x4e) } else { Color32::from_rgb(0x3c, 0x3c, 0x40) }, Color32::TRANSPARENT, INK),
            Kind::Outline => (if hot { ROW_ON } else { Color32::TRANSPARENT }, Color32::from_rgb(0x5a, 0x5a, 0x5e), INK),
            Kind::Danger => (if hot { Color32::from_rgb(0x4a, 0x2b, 0x2d) } else { Color32::TRANSPARENT }, Color32::from_rgb(0x7a, 0x45, 0x47), RED),
            Kind::Link => (Color32::TRANSPARENT, Color32::TRANSPARENT, if hot { INK } else { LIME }),
        };
        let corner = if self.big { 10.0 } else { 7.0 };
        let painter = ui.painter();
        painter.rect(rect, corner, fill, Stroke::new(1.0, line), StrokeKind::Inside);
        if let Some(i) = self.icon {
            icon(painter, i, pos2(rect.left() + pad.x + font.size / 2.0, rect.center().y), font.size + 2.0, ink);
        }
        let at = rect.min + pad + vec2(mark, 0.0);
        if self.kind == Kind::Link {
            painter.hline(at.x..=at.x + galley.size().x, at.y + galley.size().y - 1.0, Stroke::new(1.0, ink.gamma_multiply(0.6)));
        }
        painter.galley(at, galley, ink);
        focus_ring(ui, &r, rect, corner);
        r
    }
}

/// A square button with an icon. Its name is shown as a tooltip.
pub fn icon_btn(ui: &mut Ui, i: Icon, name: &str, size: Vec2, active: bool) -> Response {
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::Button, ui.is_enabled(), active, name));
    if r.hovered() || active {
        ui.painter().rect_filled(rect, 9.0, if active { Color32::from_rgb(0x3a, 0x3a, 0x3d) } else { ROW });
    }
    icon(ui.painter(), i, rect.center(), 20.0, if active || r.hovered() { INK } else { SOFT });
    focus_ring(ui, &r, rect, 9.0);
    r.on_hover_text(name)
}

pub fn toggle(ui: &mut Ui, on: bool, name: &str) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(44.0, 24.0), Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::Switch, ui.is_enabled(), on, name));
    let how = ui.ctx().animate_bool_responsive(r.id, on);
    let painter = ui.painter();
    painter.rect(rect, 12.0, if on { LIME } else { RACK }, Stroke::new(1.5, if on { LIME } else { DIM }), StrokeKind::Inside);
    painter.circle_filled(pos2(egui::lerp(rect.left() + 12.0..=rect.right() - 12.0, how), rect.center().y), 7.5, if on { DARK } else { DIM });
    focus_ring(ui, &r, rect, 12.0);
    r
}

pub fn chip(ui: &mut Ui, on: bool, s: &str) -> Response {
    let galley = ui.painter().layout_no_wrap(s.to_string(), bold(14.0), if on { DARK } else { SOFT });
    let (rect, r) = ui.allocate_exact_size(galley.size() + vec2(24.0, 13.0), Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::Button, ui.is_enabled(), on, s));
    let fill = if on { LIME } else if r.hovered() { ROW_ON } else { Color32::TRANSPARENT };
    ui.painter().rect(rect, rect.height() / 2.0, fill, Stroke::new(1.0, if on { LIME } else { LINE }), StrokeKind::Inside);
    ui.painter().galley(rect.min + vec2(12.0, 6.5), galley, INK);
    focus_ring(ui, &r, rect, rect.height() / 2.0);
    r
}

/// A short remark in a colored frame, painted left of the point. Returns its left edge.
pub fn tag(painter: &Painter, right: Pos2, s: &str, color: Color32) -> f32 {
    let galley = painter.layout_no_wrap(s.to_string(), bold(12.5), color);
    let size = galley.size() + vec2(16.0, 7.0);
    let rect = Rect::from_min_size(right - vec2(size.x, size.y / 2.0), size);
    painter.rect_filled(rect, size.y / 2.0, color.gamma_multiply(0.16));
    painter.galley(rect.min + vec2(8.0, 3.5), galley, color);
    rect.left()
}
pub fn tag_ui(ui: &mut Ui, s: &str, color: Color32) {
    let size = ui.painter().layout_no_wrap(s.to_string(), bold(12.5), color).size() + vec2(16.0, 7.0);
    let (rect, r) = ui.allocate_exact_size(size, Sense::hover());
    r.widget_info(|| WidgetInfo::labeled(Role::Label, true, s));
    tag(ui.painter(), rect.right_center(), s, color);
}

pub fn led(painter: &Painter, at: Pos2, color: Color32) {
    if color != LINE {
        painter.circle_filled(at, 8.0, color.gamma_multiply(0.18));
    }
    painter.circle_filled(at, 4.0, color);
}

/// A colored box with a remark.
pub fn note<T>(ui: &mut Ui, color: Color32, inside: impl FnOnce(&mut Ui) -> T) -> T {
    let fill = BG.lerp_to_gamma(color, 0.13);
    Frame::new().fill(fill).stroke(Stroke::new(1.0, BG.lerp_to_gamma(color, 0.35))).corner_radius(9).inner_margin(Margin::symmetric(14, 11)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        inside(ui)
    }).inner
}
/// The usual box: a title in its color, and a text.
pub fn info(ui: &mut Ui, color: Color32, title: &str, more: &str) {
    note(ui, color, |ui| {
        text(ui, title, bold(15.0), color);
        if !more.is_empty() {
            p(ui, more);
        }
    });
}

pub fn panel<T>(ui: &mut Ui, inside: impl FnOnce(&mut Ui) -> T) -> T {
    Frame::new().fill(ROW).corner_radius(12).inner_margin(Margin::same(18)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        inside(ui)
    }).inner
}

pub fn field(ui: &mut Ui, value: &mut String, name: &str, hint: &str, width: f32) -> Response {
    let r = ui.add(egui::TextEdit::singleline(value).hint_text(egui::RichText::new(hint).color(DIM)).desired_width(width).margin(Margin::symmetric(10, 7)).text_color(INK).background_color(RACK));
    named(ui, &r, name);
    r
}
/// Gives an input field its name for screen readers.
pub fn named(ui: &Ui, r: &Response, name: &str) {
    ui.ctx().accesskit_node_builder(r.id, |n| n.set_label(name));
}

/// One slot of the rack. Returns the click on it, and the space at its right for buttons.
pub fn slot(ui: &mut Ui, selected: bool, name: &str) -> (Response, Rect) {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::Button, true, selected, name));
    let fill = if selected { ROW_ON } else if r.hovered() { Color32::from_rgb(0x30, 0x30, 0x33) } else { ROW };
    ui.painter().rect_filled(rect, 5.0, fill);
    if selected {
        ui.painter().rect_filled(Rect::from_min_size(rect.min, vec2(3.0, rect.height())), 2.0, LIME);
    }
    focus_ring(ui, &r, rect.shrink(2.0), 3.0);
    (r, rect)
}

/// The dark frame with its two rails.
pub fn rack(ui: &mut Ui, inside: impl FnOnce(&mut Ui)) {
    let r = Frame::new().fill(RACK).stroke(Stroke::new(1.0, LINE)).corner_radius(10).inner_margin(Margin::symmetric(24, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 4.0;
        inside(ui);
    }).response.rect;
    let mut y = r.top() + 20.0;
    while y < r.bottom() - 10.0 {
        for x in [r.left() + 12.0, r.right() - 12.0] {
            ui.painter().rect_filled(Rect::from_center_size(pos2(x, y), vec2(5.0, 7.0)), 1.5, LINE);
        }
        y += 20.0;
    }
}
