use crate::common::{full, read_text};
use crate::win;
use regex::Regex;
use std::path::{Path, PathBuf};

/// The game folder and the places inside it that matter for mods.
#[derive(Clone, Debug)]
pub struct Game {
    pub root: PathBuf,
}

pub const STEAM_APP_ID: &str = "5458740";
const EXE: &str = "AITycoon-Win64-Shipping.exe";

fn value(file: &Path, name: &str) -> Option<String> {
    let text = read_text(file).ok()?;
    Some(Regex::new(&format!(r#""{name}"\s+"([^"]+)""#)).unwrap().captures(&text)?[1].to_string())
}

impl Game {
    pub fn new(root: impl Into<PathBuf>) -> Game {
        Game { root: root.into() }
    }
    pub fn win64(&self) -> PathBuf {
        self.root.join("AITycoon").join("Binaries").join("Win64")
    }
    pub fn ue4ss(&self) -> PathBuf {
        self.win64().join("ue4ss")
    }
    pub fn lua_mods(&self) -> PathBuf {
        self.ue4ss().join("Mods")
    }
    pub fn modkit(&self) -> PathBuf {
        self.lua_mods().join("DCTModKit")
    }
    pub fn mods_txt(&self) -> PathBuf {
        self.lua_mods().join("mods.txt")
    }
    pub fn mods(&self) -> PathBuf {
        self.root.join("DCTMods")
    }
    /// Where Steam puts the Workshop mods the player subscribed to, one folder per item number.
    pub fn workshop(&self) -> PathBuf {
        self.steamapps().join("workshop").join("content").join(STEAM_APP_ID)
    }
    pub fn log(&self) -> PathBuf {
        self.ue4ss().join("UE4SS.log")
    }

    /// The folder of the Steam library that holds "common" with the game.
    pub fn steamapps(&self) -> PathBuf {
        full(&self.root).parent().and_then(Path::parent).map(Path::to_path_buf).unwrap_or_default()
    }

    /// The Steam build of the game, from appmanifest_5458740.acf next to "common". "" if Steam has no such file.
    pub fn build(&self) -> String {
        value(&manifest(&self.steamapps()), "buildid").filter(|b| b.bytes().all(|c| c.is_ascii_digit())).unwrap_or_default()
    }

    pub fn is_game(root: &Path) -> bool {
        !root.as_os_str().is_empty() && Game::new(root).win64().join(EXE).is_file()
    }

    /// Looks through every Steam library for the game.
    pub fn find() -> Option<PathBuf> {
        win::steam_folders().into_iter().flat_map(|s| libraries(&full(&s))).map(|l| in_library(&l)).find(|p| Game::is_game(p))
    }
}

fn manifest(apps: &Path) -> PathBuf {
    apps.join(format!("appmanifest_{STEAM_APP_ID}.acf"))
}

pub fn libraries(steam: &Path) -> Vec<PathBuf> {
    let vdf = read_text(&steam.join("steamapps").join("libraryfolders.vdf")).unwrap_or_default();
    let more = Regex::new(r#""path"\s+"([^"]+)""#).unwrap();
    let named = more.captures_iter(&vdf).map(|m| PathBuf::from(m[1].replace(r"\\", r"\")));
    std::iter::once(steam.to_path_buf()).chain(named.flat_map(|l| [outside_flatpak(steam, &l), Some(l)]).flatten()).collect()
}

/// In Flatpak, Steam takes its own folder ~/.var/app/com.valvesoftware.Steam for the home folder, and names libraries that way.
fn outside_flatpak(steam: &Path, library: &Path) -> Option<PathBuf> {
    let inner = steam.ancestors().find(|p| p.ends_with(".var/app/com.valvesoftware.Steam"))?;
    let homes = [inner.ancestors().nth(3)?.to_path_buf(), win::user_profile()];
    homes.iter().find_map(|h| library.strip_prefix(h).ok()).map(|rest| inner.join(rest))
}

pub fn in_library(library: &Path) -> PathBuf {
    let apps = library.join("steamapps");
    let dir = value(&manifest(&apps), "installdir").unwrap_or("DataCenter Tycoon".into());
    apps.join("common").join(dir)
}
