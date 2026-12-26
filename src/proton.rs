//! On Linux, Steam runs the game in Proton. Proton keeps a small Windows for each game in "compatdata", with the saves in it.
//! It prefers its own dwmapi.dll over the one of UE4SS, so mods only load after a setting in the registry of that Windows.
use crate::common::{Res, eq_ci, user, write_text};
use crate::game::{Game, STEAM_APP_ID};
use crate::lang::t;
use crate::win;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Only for the game itself, not for other programs in its Proton folder.
const SECTION: &str = r"[Software\\Wine\\AppDefaults\\AITycoon-Win64-Shipping.exe\\DllOverrides]";
const NAME: &str = "\"dwmapi\"=";
const VALUE: &str = "\"dwmapi\"=\"native,builtin\"";

/// The Windows folder of the game. It is missing until the game was started once.
pub fn prefix(g: &Game) -> PathBuf {
    g.steamapps().join("compatdata").join(STEAM_APP_ID).join("pfx")
}

pub fn saves(g: &Game) -> PathBuf {
    prefix(g).join("drive_c/users/steamuser/AppData/Local/AITycoon/Saved/SaveGames")
}

/// Lets UE4SS load, or takes that setting back. False if the game has no Proton folder yet.
pub fn set_loader(g: &Game, on: bool) -> Res<bool> {
    let file = prefix(g).join("user.reg");
    if !file.is_file() {
        return Ok(false);
    }
    if changed(&fs::read_to_string(&file)?, on).is_none() {
        return Ok(true);
    }
    // Wine keeps the registry in memory for a moment after the last program, and then writes the file again.
    if !(0..50).any(|i| {
        if i > 0 {
            std::thread::sleep(Duration::from_millis(200));
        }
        !in_use()
    }) {
        return user(t("Proton is still busy with DataCenter Tycoon. Close the game and its tools, then try again."));
    }
    if let Some(text) = changed(&fs::read_to_string(&file)?, on) {
        write_text(&file, &text)?;
    }
    Ok(true)
}

/// Only the end of the path counts: in Flatpak, Steam sees its folders in another place than the launcher.
fn in_use() -> bool {
    let same = |p: PathBuf| p.ends_with(Path::new("compatdata").join(STEAM_APP_ID).join("pfx"));
    // Some packages of Wine call it wineserver64.
    ["wineserver", "wineserver64"].into_iter().flat_map(win::process_ids).any(|id| win::variable_of(id, "WINEPREFIX").is_some_and(same))
}

/// The registry file with or without the setting. None if it already is that way, or if this is no registry file.
pub fn changed(text: &str, on: bool) -> Option<String> {
    if !text.starts_with("WINE REGISTRY") {
        return None;
    }
    let mut lines: Vec<&str> = text.lines().collect();
    // Behind the name of a section stands the time of its last change.
    let start = lines.iter().position(|l| l.get(..SECTION.len()).is_some_and(|s| eq_ci(s, SECTION)));
    let own = start.and_then(|s| {
        let of_section = lines[s + 1..].iter().take_while(|l| !l.starts_with('['));
        of_section.enumerate().find(|(_, l)| l.get(..NAME.len()).is_some_and(|n| eq_ci(n, NAME))).map(|(i, _)| s + 1 + i)
    });
    let title = format!("{SECTION} {}", SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_secs());
    match (on, start, own) {
        (true, _, Some(i)) if lines[i] == VALUE => return None,
        (true, _, Some(i)) => lines[i] = VALUE,
        (true, Some(s), None) => lines.insert(s + 1, VALUE),
        (true, None, None) => lines.extend(["", &title, VALUE]),
        (false, _, Some(i)) => _ = lines.remove(i),
        (false, _, None) => return None,
    }
    Some(lines.join("\n") + "\n")
}
