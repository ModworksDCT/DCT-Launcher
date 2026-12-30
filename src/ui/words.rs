//! Names, numbers and dates as the player reads them.
use crate::app::Shown;
use crate::common::compare_versions;
use crate::lang::{self, mark, t, tf};
use crate::mods::Mod;
use crate::releases::{Coop, Release};
use crate::report::ModErrors;
use crate::ui::look::*;
use crate::win;
use chrono::{DateTime, Local, NaiveDateTime, Utc};
use eframe::egui::Color32;

/// Before/after bars and wording for known mods. Other mods show their own description.
pub struct Known {
    id: &'static str,
    name: &'static str,
    text: &'static str,
    /// What is compared, then size and text of the value before and with the mod.
    pub bar: (&'static str, f32, &'static str, f32, &'static str),
}
const KNOWN: [Known; 6] = [
    Known { id: "LongerCables", name: "Longer Cables", text: mark("Cables reach 50 m instead of 20 m."), bar: (mark("Maximum cable length"), 0.4, "20 m", 1.0, "50 m") },
    Known { id: "FewerRepairs", name: "Fewer Repairs", text: mark("Equipment breaks down half as often."), bar: (mark("Breakdown frequency"), 1.0, mark("100%"), 0.5, mark("50%")) },
    Known { id: "QuickHands", name: "Quick Hands", text: mark("Repairing, selling and harness work take half the time."), bar: (mark("Hold time"), 1.0, mark("100%"), 0.5, mark("50%")) },
    Known { id: "LongReach", name: "Long Reach", text: mark("Interact with equipment from further away."), bar: (mark("Reach"), 0.57, "4 m", 1.0, "7 m") },
    Known { id: "BetterBots", name: "Better Bots", text: mark("Bots carry twice as much and fly 50% faster."), bar: (mark("Items per bot"), 0.5, "2", 1.0, "4") },
    Known { id: "SameKindStacking", name: "Same-Kind Stacking", text: mark("Stack a power strip on a power strip."), bar: (mark("Same kind per stack"), 0.33, "1", 1.0, "3") },
];
pub fn known(id: &str) -> Option<&'static Known> {
    KNOWN.iter().find(|k| k.id == id)
}

/// Anything with an id and a name.
pub fn name_of(id: &str, name: &str) -> String {
    known(id).map_or(name, |k| k.name).to_string()
}
pub fn mod_name(m: &Mod) -> String {
    name_of(&m.id, &m.name)
}
pub fn store_name(r: &Release) -> String {
    name_of(&r.id, &r.title)
}
pub fn text_of(id: &str, own: &str) -> String {
    known(id).map_or_else(|| own.to_string(), |k| t(k.text))
}
pub fn error_name(e: &ModErrors) -> String {
    if e.id.is_empty() { "DCT ModKit".into() } else { name_of(&e.id, &e.name) }
}
pub fn count_errors(e: &ModErrors) -> String {
    if e.messages.len() == 1 { t("1 error") } else { tf("{0} errors", &[&e.messages.len()]) }
}
pub fn mods_on(n: usize) -> String {
    match n {
        0 => t("No mods on"),
        1 => t("1 mod on"),
        n => tf("{0} mods on", &[&n]),
    }
}
pub fn join(parts: impl IntoIterator<Item = String>, by: &str) -> String {
    parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(by)
}

// Numbers and dates -----------------------------------------------------------------------

fn locale() -> &'static str {
    if lang::shown() == "en" { "en-GB" } else { lang::shown() }
}
pub fn decimal(n: f64) -> String {
    n.to_string().replace('.', &win::separators(locale()).0)
}
fn number(n: i64) -> String {
    let digits = n.to_string();
    let by = win::separators(locale()).1;
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out += &by;
        }
        out.push(c);
    }
    out
}
pub fn downloads(n: i64) -> String {
    if n == 1 { t("1 download") } else { tf("{0} downloads", &[&number(n)]) }
}
pub fn subscribers(n: i64) -> String {
    if n == 1 { t("1 subscriber") } else { tf("{0} subscribers", &[&number(n)]) }
}
pub fn mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1048576.0).replace('.', &win::separators(locale()).0)
}
pub fn saves_count(n: usize) -> String {
    if n == 1 { t("1 save") } else { tf("{0} saves", &[&n]) }
}
fn date(d: chrono::NaiveDate) -> String {
    let picture = match lang::shown() {
        "de" => "d. MMMM yyyy",
        "ja" => "yyyy'年'M'月'd'日'",
        _ => "d MMMM yyyy",
    };
    win::date(locale(), picture, d)
}
pub fn released(d: Option<DateTime<Utc>>) -> String {
    d.map(|d| date(d.with_timezone(&Local).date_naive())).unwrap_or_default()
}
pub fn clock(d: NaiveDateTime) -> String {
    d.format("%H:%M").to_string()
}
pub fn when(d: NaiveDateTime) -> String {
    format!("{}, {}", date(d.date()), clock(d))
}
pub fn day(d: NaiveDateTime) -> String {
    match (Local::now().date_naive() - d.date()).num_days() {
        0 => t("Today"),
        1 => t("Yesterday"),
        _ => date(d.date()),
    }
}

// What the lists say about a mod ------------------------------------------------------------

/// Is the release made for the game build the player has? None if nobody knows.
pub fn fit(s: &Shown, r: &Release) -> Option<(bool, String)> {
    let last = r.builds.last().filter(|_| !s.game_build.is_empty())?;
    Some(if r.builds.contains(&s.game_build) { (true, t("Works with this build")) } else { (false, tf("Made for build {0}", &[last])) })
}
/// Color, short text for the list, full text and advice.
pub fn coop(c: Coop) -> (Color32, String, String, String) {
    match c {
        Coop::Working => (LIME, t("Co-op works"), t("Works in co-op"), String::new()),
        Coop::Testing => (AMBER, t("Co-op in testing"), t("Co-op is still being tested"), t("It may cause problems when you play with others.")),
        Coop::NotSupported => (RED, t("No co-op"), t("Doesn't support co-op"), t("Only use it when you play alone.")),
    }
}
pub fn parts_warning(m: &Mod) -> Vec<String> {
    let name = mod_name(m);
    let mut all = vec![];
    if m.has_parts {
        all.push(tf("{0} adds its own hardware parts. Without the mod, a save loads them as the normal parts they are based on.", &[&name]));
    }
    if m.has_buildables {
        all.push(tf("{0} adds its own buildables. Without the mod, a save loses the placed ones, together with their cables.", &[&name]));
    }
    all.push(t("When the game saves after that, the change is permanent. Turning the mod on again does not bring them back, only a backup does."));
    all
}
/// For several mods: what saves lose when the game saves without them.
pub fn saves_lose<'a>(mods: impl Iterator<Item = &'a Mod> + Clone) -> Vec<String> {
    let mut all = vec![];
    if mods.clone().any(|m| m.has_parts) {
        all.push(t("New hardware parts from your mods become normal parts in your saves as soon as the game saves without them."));
    }
    if mods.clone().any(|m| m.has_buildables) {
        all.push(t("Buildables from your mods disappear from your saves, with their cables, as soon as the game saves without them."));
    }
    all
}
pub fn newer(a: &str, b: &str) -> bool {
    compare_versions(a, b).is_gt()
}
