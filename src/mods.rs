use crate::common::*;
use crate::game::Game;
use crate::installer;
use crate::json;
use crate::lang::{self, t, tf};
use crate::releases::Coop;
use crate::settings::{self, Setting};
use regex::Regex;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::SystemTime;

/// Mods it needs, with their minimum version ("" for any), in the order of the file.
pub type Requires = Vec<(String, String)>;

#[derive(Clone, Debug, Default)]
pub struct Mod {
    pub id: String,
    pub folder: String,
    pub name: String,
    pub description: String,
    pub version: String,
    pub author: String,
    pub on: bool,
    pub changes_code: bool,
    pub approved: bool,
    pub has_script: bool,
    pub problem: String,
    pub blocked: bool,
    pub has_settings: bool,
    /// On, but its code patches stay off until the player allows them. The ModKit loads the rest of the mod anyway.
    pub partial: bool,
    /// Adds hardware parts (ModKit 0.3.0). Without the mod, a save turns them into the part they are based on.
    pub has_parts: bool,
    pub only_patches: bool,
    /// Adds buildables (ModKit 0.6.0). Without the mod, a save loses the placed ones and their cables.
    pub has_buildables: bool,
    pub requires: Requires,
    pub min_modkit: String,
    /// True if its tweaks work for every player in co-op, otherwise only for the host (the ModKit's default).
    pub every_player: bool,
    /// What the author says about co-op, from "coop" in its mod.json.
    pub coop: Option<Coop>,
}

impl Mod {
    /// Saves keep what the mod adds only while it is on. Turning it off needs a warning and a backup.
    pub fn in_saves(&self) -> bool {
        self.has_parts || self.has_buildables
    }
    /// Its code patches need the permission of the player.
    pub fn waits(&self) -> bool {
        self.changes_code && !self.approved
    }
}

/// What a ZIP would install. Shown before anything is copied.
#[derive(Clone, Debug, Default)]
pub struct ModZip {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub changes_code: bool,
    pub has_script: bool,
    pub replaces: String,
    pub has_parts: bool,
    pub has_buildables: bool,
    pub requires: Requires,
}

impl ModZip {
    pub fn in_saves(&self) -> bool {
        self.has_parts || self.has_buildables
    }
}

// The load order -----------------------------------------------------------------------

struct Line {
    raw: String,
    id: Option<String>,
    on: bool,
}

/// DCTMods/load_order.txt: one id per line, "-Id" is off, "#" starts a comment.
/// Players group this file by hand, so every line we don't change stays where and as it is.
pub struct LoadOrder {
    new_line: &'static str,
    lines: Vec<Line>,
}

impl LoadOrder {
    pub fn read(text: &str) -> LoadOrder {
        let plain = |raw: &str| Line { raw: raw.to_string(), id: None, on: false };
        if text.is_empty() {
            let start = ["# DCT ModKit load order", "# One mod id per line, loaded from top to bottom. \"-ModId\" turns a mod off."];
            return LoadOrder { new_line: "\r\n", lines: start.map(plain).into() };
        }
        let lines = lines(text).into_iter().map(|raw| {
            let l = raw.trim();
            if l.is_empty() || l.starts_with('#') {
                return plain(&raw);
            }
            let (id, on) = l.strip_prefix('-').map_or((l, true), |id| (id.trim(), false));
            Line { id: Some(id.to_string()), on, raw }
        });
        LoadOrder { new_line: if text.contains('\n') && !text.contains("\r\n") { "\n" } else { "\r\n" }, lines: lines.collect() }
    }

    fn entry(id: &str, on: bool) -> Line {
        Line { raw: if on { id.to_string() } else { format!("-{id}") }, id: Some(id.to_string()), on }
    }

    pub fn index_of(&self, id: &str) -> Option<usize> {
        self.lines.iter().position(|l| l.id.as_deref() == Some(id))
    }
    /// If an id is listed twice, the ModKit lets "-Id" win.
    pub fn is_on(&self, id: &str) -> bool {
        self.lines.iter().all(|l| l.id.as_deref() != Some(id) || l.on)
    }

    pub fn set(&mut self, id: &str, on: bool) {
        let Some(i) = self.index_of(id) else {
            self.lines.push(LoadOrder::entry(id, on));
            return;
        };
        if self.is_on(id) == on {
            return;
        }
        self.lines[i] = LoadOrder::entry(id, on);
        let mut at = 0;
        self.lines.retain(|l| {
            at += 1;
            at <= i + 1 || l.id.as_deref() != Some(id)
        });
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.lines.len();
        self.lines.retain(|l| l.id.as_deref() != Some(id));
        self.lines.len() != before
    }

    /// Puts the mods in this order. Lines of other mods and comments keep their places.
    pub fn arrange(&mut self, ids: &[String]) {
        // Mods that are not listed are on and load last, so listing them changes nothing.
        for id in ids {
            if self.index_of(id).is_none() {
                self.lines.push(LoadOrder::entry(id, true));
            }
        }
        let mut slots: Vec<_> = ids.iter().filter_map(|id| self.index_of(id)).collect();
        slots.sort();
        for (id, slot) in ids.iter().zip(slots) {
            let now = self.index_of(id).unwrap();
            self.lines.swap(now, slot);
        }
    }

    pub fn text(&self) -> String {
        self.lines.iter().map(|l| l.raw.clone() + self.new_line).collect()
    }
}

// Reading mods ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct ModFolder {
    pub env: Arc<Env>,
    pub game: Game,
}

const MAX_UNPACKED: u64 = 256 * 1024 * 1024;

pub fn is_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// The number of a Workshop item.
pub fn is_item(id: &str) -> bool {
    !id.is_empty() && id.len() <= 20 && id.bytes().all(|c| c.is_ascii_digit())
}

pub fn order_file(g: &Game) -> PathBuf {
    g.mods().join("load_order.txt")
}

pub fn has_json(dir: &Path, sub: &str) -> bool {
    // In any upper and lower case, because the game finds it that way on Linux too.
    let all = dirs(dir).unwrap_or_default();
    all.iter().filter(|d| eq_ci(&name_of(d), sub)).any(|d| entries(d).is_ok_and(|all| all.iter().any(|f| f.is_file() && has_ending(&name_of(f), ".json"))))
}

/// "requires": { "OtherMod": "1.2.0" }, where "" means any version. Ids that are not valid are left out.
pub fn requires_of(m: &Value) -> Requires {
    let all = m.get("requires").and_then(Value::as_object).into_iter().flatten();
    all.filter(|(id, _)| is_id(id)).map(|(id, v)| (id.clone(), v.as_str().unwrap_or("").trim().to_string())).collect()
}

/// "descriptions": { "de": "..." } may hold the description in more languages.
fn description(m: &Value) -> String {
    let own = m.get("descriptions").and_then(|d| json::text(d, &lang::for_mods())).filter(|d| !d.trim().is_empty());
    own.or(json::text(m, "description")).unwrap_or("").to_string()
}

/// The mod id in a line of code_patches.txt, read like the ModKit does: "#" starts a comment anywhere.
fn approved_id(line: &str) -> &str {
    line.split('#').next().unwrap_or("").trim()
}

fn text_of(m: &Value, name: &str, otherwise: &str) -> String {
    json::text(m, name).unwrap_or(otherwise).to_string()
}

/// Mods that are installed here and subscribed to on the Workshop. Authors may use another id there, so the name counts too.
/// shortcut: two different mods with the same name look like one, compare the authors once that happens.
pub fn twice(here: &[Mod], workshop: &[Mod]) -> Vec<(Mod, Mod)> {
    let keys = |m: &Mod| [&m.id, &m.name].map(|s| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase());
    let same = |a: &Mod, b: &Mod| keys(a).iter().any(|k| !k.is_empty() && keys(b).contains(k));
    here.iter().filter_map(|m| Some((m.clone(), workshop.iter().find(|w| same(m, w))?.clone()))).collect()
}

impl ModFolder {
    fn approval_file(&self) -> PathBuf {
        self.game.mods().join("code_patches.txt")
    }
    fn approved(&self) -> Res<HashSet<String>> {
        let f = self.approval_file();
        let lines = if f.is_file() { read_lines(&f)? } else { vec![] };
        Ok(lines.iter().map(|l| approved_id(l).to_string()).filter(|id| !id.is_empty()).collect())
    }
    fn order(&self) -> Res<LoadOrder> {
        let f = order_file(&self.game);
        Ok(LoadOrder::read(&if f.is_file() { read_text(&f)? } else { String::new() }))
    }
    fn save_order(&self, order: &LoadOrder) -> Res<()> {
        Ok(write_text(&order_file(&self.game), &order.text())?)
    }

    pub fn list(&self) -> Res<Vec<Mod>> {
        let dir = self.game.mods();
        if !dir.is_dir() {
            return Ok(vec![]);
        }
        let (order, approved, kit) = (self.order()?, self.approved()?, installer::modkit_state(&self.game)?.version);
        let mut found: Vec<Mod> = vec![];
        for d in dirs(&dir)? {
            let folder = name_of(&d);
            let file = d.join("mod.json");
            if folder.starts_with(['_', '.']) || !file.is_file() {
                continue;
            }
            let m = match json::read(&file) {
                Ok(Ok(m)) if m.is_object() => m,
                _ => {
                    let problem = t("Its mod.json can't be read.");
                    found.push(Mod { id: folder.clone(), name: folder.clone(), folder, problem, blocked: true, ..Mod::default() });
                    continue;
                }
            };
            let id = text_of(&m, "id", &folder);
            let min = text_of(&m, "min_modkit", "");
            let problem = if !is_id(&id) {
                t("The id in its mod.json is not valid.")
            } else if found.iter().any(|x| x.id == id) {
                t("Another mod uses the same id.")
            } else if m.get("enabled") == Some(&Value::Bool(false)) {
                t("Turned off in its mod.json.")
            } else if !min.is_empty() && !kit.is_empty() && compare_versions(&kit, &min).is_lt() {
                tf("Needs DCT ModKit {0} or newer.", &[&min])
            } else {
                String::new()
            };
            let [patches, tweaks, has_parts, has_buildables] = ["patches", "tweaks", "parts", "buildables"].map(|sub| has_json(&d, sub));
            let has_script = find(&d, json::text(&m, "main").unwrap_or("main.lua")).is_file();
            let is_approved = approved.contains(&id);
            let allowed = !patches || is_approved;
            // Without permission only the patches stay off. A mod that has nothing else does nothing, so it counts as off.
            let only_patches = patches && !has_script && !tweaks && !has_parts && !has_buildables;
            let on = order.is_on(&id) && problem.is_empty() && (allowed || !only_patches);
            found.push(Mod {
                name: text_of(&m, "name", &id),
                description: description(&m),
                version: text_of(&m, "version", "0.0.0"),
                author: text_of(&m, "author", ""),
                changes_code: patches,
                approved: is_approved,
                blocked: !problem.is_empty(),
                has_settings: !settings::parse(&m, "en").is_empty(),
                partial: on && !allowed,
                requires: requires_of(&m),
                every_player: json::text(&m, "multiplayer") == Some("any"),
                coop: json::text(&m, "coop").and_then(Coop::read),
                min_modkit: min,
                id,
                folder,
                on,
                has_script,
                problem,
                has_parts,
                only_patches,
                has_buildables,
            });
        }
        let active: HashSet<_> = found.iter().filter(|m| m.on).map(|m| m.id.clone()).collect();
        for m in found.iter_mut().filter(|m| m.on) {
            if let Some((r, _)) = m.requires.iter().find(|(r, _)| !active.contains(r)) {
                m.problem = tf("Needs the mod {0}, which is missing or off.", &[r]);
            }
        }
        found.sort_by_key(|m| (order.index_of(&m.id).unwrap_or(usize::MAX), m.id.to_lowercase()));
        Ok(found)
    }

    /// Workshop mods on this PC. Steam and the game look after them, so they are only shown. folder is the item number.
    pub fn subscribed(&self) -> Res<Vec<Mod>> {
        let mut found: Vec<_> = dirs(&self.game.workshop())?.into_iter().filter_map(|d| {
            let m = json::read(&d.join("mod.json")).ok()?.ok()?;
            let (folder, id) = (name_of(&d), text_of(&m, "id", ""));
            Some(Mod { name: text_of(&m, "name", &id), description: description(&m), version: text_of(&m, "version", ""), author: text_of(&m, "author", ""), id, folder, ..Mod::default() })
        }).filter(|m| is_item(&m.folder)).collect();
        found.sort_by_key(|m| m.name.to_lowercase());
        Ok(found)
    }

    pub fn get(&self, id: &str) -> Res<Mod> {
        self.list()?.into_iter().find(|m| m.id == id).ok_or_else(gone)
    }
    pub fn dir_of(&self, m: &Mod) -> PathBuf {
        self.game.mods().join(&m.folder)
    }

    // Changing --------------------------------------------------------------------

    fn check_can_run(m: &Mod) -> Res<()> {
        if m.blocked {
            return user(tf("{0} can't be turned on. {1}", &[&m.name, &m.problem]));
        }
        if m.waits() { user(tf("{0} needs your permission first.", &[&m.name])) } else { Ok(()) }
    }

    /// Turns a mod on or off. Mods that change game code need approve first.
    pub fn set_on(&self, id: &str, on: bool) -> Res<()> {
        self.env.require_game_closed()?;
        let m = self.get(id)?;
        if on {
            ModFolder::check_can_run(&m)?;
        }
        let mut order = self.order()?;
        order.set(id, on);
        self.save_order(&order)
    }

    /// The changes the player collected and applied in one go: mods on or off, and the load order (all usable ids).
    /// Everything is checked before load_order.txt is written once. Saves must be backed up before, see goes_off_from_saves.
    pub fn apply(&self, on: &BTreeMap<String, bool>, order: Option<&[String]>) -> Res<()> {
        self.env.require_game_closed()?;
        let list = self.list()?;
        let mut file = self.order()?;
        for (id, want) in on {
            let m = list.iter().find(|m| m.id == *id).ok_or_else(gone)?;
            if *want && !m.on {
                ModFolder::check_can_run(m)?;
            }
            if *want != m.on {
                file.set(id, *want);
            }
        }
        if let Some(order) = order {
            let ids = usable_ids(&list);
            let same: HashSet<_> = order.iter().collect();
            if order.len() != ids.len() || same.len() != ids.len() || !ids.iter().all(|id| same.contains(id)) {
                return user(t("The mods changed in the meantime. Nothing was changed, look at your changes again."));
            }
            if order != ids {
                file.arrange(order);
            }
        }
        self.save_order(&file)
    }

    /// Mods with parts or buildables that are on now and would go off.
    pub fn goes_off_from_saves(&self, on: &BTreeMap<String, bool>) -> Res<Vec<Mod>> {
        Ok(self.list()?.into_iter().filter(|m| m.on && m.in_saves() && on.get(&m.id) == Some(&false)).collect())
    }

    pub fn approve(&self, id: &str) -> Res<()> {
        self.env.require_game_closed()?;
        self.get(id)?;
        let f = self.approval_file();
        let mut lines = if f.is_file() { read_lines(&f)? } else { vec!["# Mods that may change game code in memory. One mod id per line.".to_string()] };
        if !lines.iter().any(|l| approved_id(l) == id) {
            lines.push(id.to_string());
            write_text(&f, &join_lines(&lines))?;
        }
        Ok(())
    }

    fn revoke(&self, id: &str) -> Res<()> {
        let f = self.approval_file();
        if !f.is_file() {
            return Ok(());
        }
        let lines = read_lines(&f)?;
        let kept: Vec<_> = lines.iter().filter(|l| approved_id(l) != id).cloned().collect();
        if kept.len() != lines.len() {
            write_text(&f, &join_lines(&kept))?;
        }
        Ok(())
    }

    /// Moves the mod out of the game into "Removed mods", so nothing is lost.
    pub fn remove(&self, id: &str) -> Res<PathBuf> {
        self.env.require_game_closed()?;
        let m = self.get(id)?;
        let target = self.keep(&m)?;
        fs::remove_dir_all(self.dir_of(&m))?;
        self.revoke(id)?;
        let mut order = self.order()?;
        if order.remove(id) {
            self.save_order(&order)?;
        }
        Ok(target)
    }

    /// Copies the mod to "Removed mods".
    fn keep(&self, m: &Mod) -> Res<PathBuf> {
        let target = unique_dir(&self.env.removed_dir(), &format!("{}-{}", m.folder, stamp()));
        copy_dir(&self.dir_of(m), &target)?;
        Ok(target)
    }

    // Settings ----------------------------------------------------------------------

    pub fn config_file(&self, m: &Mod) -> PathBuf {
        self.dir_of(m).join("config.json")
    }

    fn described(&self, m: &Mod, lang: &str) -> Res<Vec<Setting>> {
        Ok(json::read(&self.dir_of(m).join("mod.json"))?.map(|j| settings::parse(&j, lang)).unwrap_or_default())
    }

    pub fn settings(&self, id: &str, lang: &str) -> Res<Vec<Setting>> {
        let m = self.get(id)?;
        settings::with_current(self.described(&m, lang)?, settings::read_config(&self.config_file(&m))?.as_deref())
    }

    pub fn save_settings(&self, id: &str, values: &Map<String, Value>, lang: &str) -> Res<()> {
        self.env.require_game_closed()?;
        let m = self.get(id)?;
        settings::save(self.described(&m, lang)?, values, &self.config_file(&m))
    }

    /// The settings of a mod as a config.json text would set them. A broken text counts as default values.
    pub fn settings_from(&self, m: &Mod, config: Option<&str>) -> Res<Vec<Setting>> {
        let described = self.described(m, "en")?;
        Ok(settings::with_current(described.clone(), config).unwrap_or(described))
    }

    /// The text config.json would have after setting these values, starting from config. Values the mod does not allow are left out.
    pub fn config_with(&self, m: &Mod, config: Option<String>, values: &Map<String, Value>) -> Res<Option<String>> {
        let described = self.described(m, "en")?;
        let wanted: Map<_, _> =
            described.iter().map(|s| (s.key.clone(), values.get(&s.key).and_then(|v| s.accept(v)).unwrap_or(s.default.clone()).json())).collect();
        match settings::changed(described.clone(), &wanted, config.as_deref()) {
            Ok(text) => Ok(text.or(config)),
            Err(_) => settings::changed(described, &wanted, None), // broken config.json: start new
        }
    }

    // Installing from a ZIP -------------------------------------------------------

    pub fn inspect(&self, zip_file: &Path) -> Res<ModZip> {
        let read = || -> Res<ModZip> {
            let mut zip = open_zip(zip_file)?;
            let names = names_in(&zip)?;
            let prefix = find_mod(&names)?;
            let mut text = vec![];
            zip.by_name(&format!("{prefix}mod.json")).map_err(damaged)?.take(MAX_UNPACKED).read_to_end(&mut text)?;
            let m = json::parse(String::from_utf8_lossy(&text).trim_start_matches('\u{feff}')).map_err(|e| Error::Other(e.to_string()))?;
            if !m.is_object() {
                return Err(Error::Other(String::new()));
            }
            let id = text_of(&m, "id", prefix.trim_end_matches('/').rsplit('/').next().unwrap_or(""));
            if !is_id(&id) {
                return user(t("This mod has no valid id in its mod.json."));
            }
            let files: Vec<_> = names.iter().filter(|n| !is_folder(n)).filter_map(|n| n.strip_prefix(&prefix)).map(str::to_lowercase).collect();
            let json = |folder: &str| files.iter().any(|f| f.starts_with(folder) && f.ends_with(".json"));
            let old = self.list()?.into_iter().find(|x| eq_ci(&x.id, &id));
            Ok(ModZip {
                name: text_of(&m, "name", &id),
                version: text_of(&m, "version", "0.0.0"),
                author: text_of(&m, "author", ""),
                changes_code: files.iter().any(|f| f.starts_with("patches/")),
                has_script: files.iter().any(|f| f.ends_with(".lua")),
                replaces: old.map_or(String::new(), |o| if o.version.is_empty() { t("unknown") } else { o.version }),
                has_parts: json("parts/"),
                has_buildables: json("buildables/"),
                requires: requires_of(&m),
                id,
            })
        };
        read().or_else(|e| match e {
            Error::User(_) => Err(e),
            _ => user(t("This file is not a readable mod ZIP.")),
        })
    }

    /// Installs or updates a mod. config.json, the mod's place in the order and on/off are kept.
    /// expected: the id the player chose. A ZIP with another mod inside is refused.
    pub fn install(&self, zip_file: &Path, expected: Option<&str>) -> Res<Mod> {
        self.env.require_game_closed()?;
        let info = self.inspect(zip_file)?;
        if let Some(want) = expected.filter(|want| *want != info.id) {
            return user(tf("This download contains the mod {0} instead of {1}. Nothing was installed.", &[&info.id, &want]));
        }
        let dir = self.game.mods();
        let old = self.list()?.into_iter().find(|m| eq_ci(&m.id, &info.id));
        let target = dir.join(old.as_ref().map_or(&info.id, |o| &o.folder));
        if old.is_none() && target.is_dir() {
            return user(tf("The folder DCTMods\\{0} already exists but holds something else. Nothing was changed.", &[&info.id]));
        }
        fs::create_dir_all(&dir)?;
        let staging = unique_dir(&dir, &format!("_new-{}", info.id));
        let done = (|| {
            unpack(zip_file, &staging)?;
            if let Some(old) = &old {
                let config = target.join("config.json");
                if config.is_file() {
                    fs::copy(config, staging.join("config.json"))?;
                }
                self.keep(old)?;
            }
            self.put(&staging, &target, old.as_ref(), &info.id, info.changes_code, info.in_saves())
        })();
        if staging.is_dir() {
            _ = fs::remove_dir_all(&staging);
        }
        done
    }

    fn put(&self, staging: &Path, target: &Path, old: Option<&Mod>, id: &str, changes_code: bool, in_saves: bool) -> Res<Mod> {
        swap_dir(staging, target)?;
        // Windows can give a new folder the time of the old one. The report compares it with the last game.
        crate::win::set_created(target, SystemTime::now())?;
        // New game code needs a new permission.
        if changes_code {
            self.revoke(id)?;
        }
        if old.is_none() || changes_code {
            let mut order = self.order()?;
            // Turning a mod with parts or buildables off would take them out of the save, so it stays on without its patches.
            order.set(id, !changes_code || (old.is_some_and(|o| o.on && o.in_saves()) && in_saves));
            self.save_order(&order)?;
        }
        self.get(id)
    }

    // Going back to an older version ----------------------------------------------

    /// The newest older version of each installed mod that an update or removal left in "Removed mods".
    pub fn older(&self, mods: &[Mod]) -> Res<HashMap<String, (String, PathBuf)>> {
        static STAMP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(.*)-(\d{8}-\d{6}(?:-\d+)?)$").unwrap());
        let mut found: HashMap<String, (String, PathBuf, String)> = HashMap::new();
        for dir in dirs(&self.env.removed_dir())? {
            let folder = name_of(&dir);
            let Some(m) = STAMP.captures(&folder) else { continue };
            let Ok(Ok(j)) = json::read(&dir.join("mod.json")) else { continue }; // not a usable copy
            let (id, version, stamp) = (text_of(&j, "id", &m[1]), text_of(&j, "version", "0.0.0"), m[2].to_string());
            let Some(now) = mods.iter().find(|x| x.id == id) else { continue };
            if compare_versions(&version, &now.version).is_ge() || found.get(&id).is_some_and(|f| f.2 > stamp) {
                continue;
            }
            found.insert(id, (version, dir, stamp));
        }
        Ok(found.into_iter().map(|(id, (version, dir, _))| (id, (version, dir))).collect())
    }

    /// Puts the older version back with the settings it had. The current one goes to "Removed mods".
    pub fn go_back(&self, id: &str) -> Res<Mod> {
        self.env.require_game_closed()?;
        let mods = self.list()?;
        let now = mods.iter().find(|m| m.id == id).ok_or_else(gone)?;
        let Some((_, old)) = self.older(&mods)?.remove(id) else {
            return user(t("There is no older version of this mod."));
        };
        let staging = unique_dir(&self.game.mods(), &format!("_new-{id}"));
        let done = (|| {
            copy_dir(&old, &staging)?;
            self.keep(now)?;
            let [patches, parts, buildables] = ["patches", "parts", "buildables"].map(|sub| has_json(&staging, sub));
            self.put(&staging, &self.dir_of(now), Some(now), id, patches, parts || buildables)
        })();
        if staging.is_dir() {
            _ = fs::remove_dir_all(&staging);
        }
        done
    }
}

fn gone() -> Error {
    Error::User(t("This mod is no longer installed."))
}

/// Mods the launcher can name in load_order.txt. If two share an id, the first one counts.
pub fn usable(mods: &[Mod]) -> Vec<&Mod> {
    let mut seen = HashSet::new();
    mods.iter().filter(|m| is_id(&m.id) && seen.insert(&m.id)).collect()
}
pub fn usable_ids(mods: &[Mod]) -> Vec<String> {
    usable(mods).iter().map(|m| m.id.clone()).collect()
}

// ZIP files -----------------------------------------------------------------------------

pub type Zip = zip::ZipArchive<io::BufReader<fs::File>>;

pub fn damaged(e: zip::result::ZipError) -> Error {
    match e {
        zip::result::ZipError::Io(e) => Error::Io(e),
        other => Error::Io(io::Error::new(io::ErrorKind::InvalidData, other.to_string())),
    }
}

pub fn open_zip(file: &Path) -> Res<Zip> {
    zip::ZipArchive::new(io::BufReader::new(fs::File::open(file)?)).map_err(damaged)
}

fn names_in(zip: &Zip) -> Res<Vec<String>> {
    zip.file_names().map(|n| n.map(|n| n.into_owned()).map_err(damaged)).collect()
}

pub fn is_folder(name: &str) -> bool {
    name.ends_with(['/', '\\'])
}

/// The folder of the only mod.json in a ZIP, "" or with a "/" at the end.
fn find_mod(names: &[String]) -> Res<String> {
    let mut found = names.iter().filter(|n| (*n == "mod.json" || n.ends_with("/mod.json")) && n.matches('/').count() <= 2);
    match (found.next(), found.next()) {
        (Some(one), None) => Ok(one[..one.len() - "mod.json".len()].to_string()),
        (None, _) => user(t("This ZIP has no mod.json, so it is not a DCT ModKit mod.")),
        _ => user(t("This ZIP contains several mods. Install them one at a time.")),
    }
}

/// Where a file of a ZIP goes. Refuses everything outside of root.
pub fn safe_path(root: &Path, relative: &str) -> Res<PathBuf> {
    // Some ZIPs from Windows use "\\". For Linux that is a letter like any other, and so is the ":" of a drive.
    let file = full(&root.join(relative.replace('\\', "/")));
    let drive = !cfg!(windows) && relative.contains(':');
    if is_inside(&file, root) && !drive { Ok(file) } else { user(t("This ZIP contains unsafe file paths. Nothing was installed.")) }
}

/// Writes one file of a ZIP. Its checksum is checked on the way.
pub fn extract(from: &mut impl Read, to: &Path) -> io::Result<u64> {
    fs::create_dir_all(to.parent().unwrap())?;
    io::copy(from, &mut fs::File::create(to)?)
}

fn unpack(zip_file: &Path, staging: &Path) -> Res<()> {
    let mut zip = open_zip(zip_file)?;
    let prefix = find_mod(&names_in(&zip)?)?;
    let mut total = 0;
    let done = (0..zip.len()).try_for_each(|i| {
        let mut e = zip.by_index(i).map_err(damaged)?;
        let name = e.name().map_err(damaged)?.into_owned();
        let Some(inner) = name.strip_prefix(&prefix).filter(|_| !is_folder(&name)) else { return Ok(()) };
        // Helper scripts for the mod's author or reviewers. Nothing in the game uses them, so they are not installed.
        if inner.replace('\\', "/").to_lowercase().starts_with("tools/") {
            return Ok(());
        }
        // Counted while it is unpacked, because the size a ZIP names can be wrong.
        total += extract(&mut e.by_ref().take(MAX_UNPACKED - total + 1), &safe_path(staging, inner)?)?;
        if total > MAX_UNPACKED { user(t("This mod is unusually large and was not installed.")) } else { Ok(()) }
    });
    match done {
        Err(Error::Io(e)) if matches!(e.kind(), io::ErrorKind::InvalidData | io::ErrorKind::InvalidInput | io::ErrorKind::UnexpectedEof) => {
            user(t("This ZIP is damaged. Nothing was installed."))
        }
        other => other,
    }
}
