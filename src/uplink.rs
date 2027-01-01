//! ModUplink: lists the player's own mods on the Steam Workshop and uploads new versions.
//! Steam shows the game as running until the process that asked it has ended. So a second, short run of the launcher asks Steam.
//! It uses the steam_api64.dll of the game, so the launcher stays one file and starts without it.
use crate::app::Core;
use crate::common::{Error, Res, dirs, full, has_ending, name_of, read_text, user, write_text};
use crate::game::Game;
use crate::json;
use crate::lang::{self, t, tf};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const HELPER: &str = "--steam-helper";
pub const COMMAND: &str = "--workshop";
/// The categories of the game's Workshop.
pub const CATEGORIES: [&str; 9] = ["Content", "Machines", "Decor", "Cosmetics", "Systems", "Layouts", "Translation", "QoL", "Tweaks"];
const ALLOWED: [&str; 11] = ["json", "txt", "md", "png", "jpg", "uplugin", "pak", "utoc", "ucas", "wav", "ogg"];
const MAX_MOD: u64 = 2 * 1024 * 1024 * 1024;
const MAX_PREVIEW: u64 = 1024 * 1024;
const MAX_TITLE: usize = 128;
const MAX_TEXT: usize = 8000;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Visibility {
    Private,
    Friends,
    Unlisted,
    Public,
}

/// A mod of the player on the Workshop.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: u64,
    pub title: String,
    pub text: String,
    pub picture: String,
    pub visibility: Visibility,
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Upload {
    pub folder: PathBuf,
    /// None makes a new item.
    pub item: Option<u64>,
    pub title: String,
    pub text: String,
    pub tags: Vec<String>,
    pub visibility: Visibility,
    pub preview: Option<PathBuf>,
    pub note: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Done {
    pub id: u64,
    /// Steam hides new items until the player accepts the Workshop agreement.
    pub agreed: bool,
    /// The number of the item is in mod.json, so the next upload finds it.
    pub saved: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Request {
    Mine,
    /// The upload, and a folder for the copy that Steam reads.
    Upload(Upload, PathBuf),
}
#[derive(Debug, Serialize, Deserialize)]
pub enum Reply {
    Mine(Vec<Item>),
    Done(Done),
}

/// What the folder of a mod says about it.
#[derive(Clone, Debug)]
pub struct Folder {
    pub path: PathBuf,
    pub files: usize,
    pub bytes: u64,
    pub name: String,
    pub text: String,
    /// Only those the Workshop has.
    pub tags: Vec<String>,
    /// The number of its Workshop item, or 0.
    pub item: u64,
    pub preview: Option<PathBuf>,
}

fn allowed(file: &Path) -> bool {
    let ending = file.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    ALLOWED.contains(&ending.as_str())
}

/// The files of a mod, relative to its folder. Links are left out, because they may lead to anything on the PC.
fn mod_files(root: &Path) -> io::Result<Vec<PathBuf>> {
    let (mut all, mut open) = (vec![], vec![PathBuf::new()]);
    while let Some(dir) = open.pop() {
        for e in fs::read_dir(root.join(&dir))? {
            let e = e?;
            let (kind, path) = (e.file_type()?, dir.join(e.file_name()));
            let name = name_of(&path).to_lowercase();
            if kind.is_dir() && name != "__macosx" {
                open.push(path);
            } else if kind.is_file() && !["thumbs.db", "desktop.ini", ".ds_store"].contains(&name.as_str()) {
                all.push(path);
            }
        }
    }
    Ok(all)
}

fn item_of(json: &Value) -> u64 {
    match &json["workshop_id"] {
        Value::String(n) => n.trim().parse().unwrap_or(0),
        n => n.as_u64().unwrap_or(0),
    }
}

/// A packed mod on this PC.
#[derive(Clone, Debug)]
pub struct Local {
    pub path: PathBuf,
    pub name: String,
    pub item: u64,
}
/// The mods in a folder, by name. What is wrong with one is said once the player chooses it.
pub fn locals(dir: &Path) -> Vec<Local> {
    let read = |path: PathBuf| {
        let json = json::read(&path.join("mod.json")).ok()?.unwrap_or_default();
        Some(Local { name: json::text(&json, "name").map_or_else(|| name_of(&path), str::to_string), item: item_of(&json), path })
    };
    let mut all: Vec<_> = dirs(dir).unwrap_or_default().into_iter().filter_map(read).collect();
    all.sort_by_key(|m| m.name.to_lowercase());
    all
}

pub fn read_folder(path: &Path) -> Res<Folder> {
    let manifest = path.join("mod.json");
    if !manifest.is_file() {
        return user(t("This folder has no mod.json. Choose the folder of one mod."));
    }
    let files = mod_files(path)?;
    if let Some(bad) = files.iter().find(|f| !allowed(f)) {
        return user(tf("The Workshop does not allow this kind of file: {0}", &[&bad.display()]));
    }
    let mut bytes = 0;
    for f in &files {
        bytes += path.join(f).metadata()?.len();
    }
    if bytes > MAX_MOD {
        return user(t("The mod is larger than 2 GB."));
    }
    let json = match json::read(&manifest)? {
        Ok(j) if j.is_object() => j,
        Ok(_) => return user(tf("mod.json has a mistake: {0}", &[&"{ }"])),
        Err(e) => return user(tf("mod.json has a mistake: {0}", &[&e])),
    };
    let preview = ["preview.png", "preview.jpg"].map(|n| path.join(n)).into_iter().find(|p| p.is_file());
    preview.as_deref().map_or(Ok(()), check_preview)?;
    Ok(Folder {
        name: json::text(&json, "name").map_or_else(|| name_of(path), str::to_string),
        text: json::text(&json, "description").unwrap_or_default().into(),
        tags: json["tags"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).filter(|x| CATEGORIES.contains(x)).map(str::to_string).collect(),
        item: item_of(&json),
        path: path.into(), files: files.len(), bytes, preview,
    })
}

pub fn check_preview(file: &Path) -> Res<()> {
    let picture = [".png", ".jpg", ".jpeg"].iter().any(|e| has_ending(&name_of(file), e));
    if !picture || !(1..MAX_PREVIEW).contains(&file.metadata()?.len()) {
        return user(t("The preview picture has to be a PNG or JPG file smaller than 1 MB."));
    }
    Ok(())
}

/// Everything that can be said about an upload without Steam.
pub fn check(u: &Upload) -> Res<()> {
    let title = u.title.trim();
    if title.is_empty() || title.len() > MAX_TITLE {
        return user(tf("The title needs 1 to {0} characters. Letters like ä or 日 count more than once.", &[&MAX_TITLE]));
    }
    if u.text.len() > MAX_TEXT || u.note.len() > MAX_TEXT {
        return user(tf("The description and the change note may have up to {0} characters.", &[&MAX_TEXT]));
    }
    if [&u.title, &u.text, &u.note].iter().any(|s| s.contains('\0')) {
        return user(t("The texts contain a character that Steam does not allow."));
    }
    let folder = read_folder(&u.folder)?;
    if folder.item != 0 && u.item != Some(folder.item) {
        return user(tf(
            "This mod.json belongs to another Workshop item: {0}. If that is an old one, take \"workshop_id\" out of mod.json.", &[&folder.item],
        ));
    }
    u.preview.as_deref().map_or(Ok(()), check_preview)
}

/// Writes the number of the item into mod.json, as text like the game does. Comments and everything else stay.
pub fn save_item(folder: &Path, item: u64) -> io::Result<()> {
    let file = folder.join("mod.json");
    write_text(&file, &json::set(&read_text(&file)?, &["workshop_id"], &format!("\"{item}\"")))
}

/// Copies what is uploaded, so nothing changes while Steam reads it.
pub fn stage(folder: &Path, to: &Path) -> io::Result<()> {
    for f in mod_files(folder)?.iter().filter(|f| allowed(f)) {
        let target = to.join(f);
        fs::create_dir_all(target.parent().unwrap_or(to))?;
        fs::copy(folder.join(f), target)?;
    }
    Ok(())
}

fn library(game: &Game) -> Option<PathBuf> {
    let all = dirs(&game.root.join("Engine/Binaries/ThirdParty/Steamworks")).ok()?;
    all.into_iter().rev().map(|d| d.join("Win64/steam_api64.dll")).find(|f| f.is_file())
}

/// Starts the launcher a second time to ask Steam, and waits for the answer.
pub fn ask(game: &Game, request: &Request) -> Res<Reply> {
    let Some(dll) = library(game) else {
        return user(t("The Steam library of the game was not found. Let Steam check the game files."));
    };
    let mut p = Command::new(std::env::current_exe()?).arg(HELPER).arg(dll).arg(lang::shown()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    if let Some(mut to) = p.stdin.take() {
        // If it ended early, its missing answer says so below.
        _ = to.write_all(&serde_json::to_vec(request).map_err(|e| Error::Other(e.to_string()))?);
    }
    answer_in(&p.wait_with_output()?.stdout)
}

/// The Steam library may print lines of its own.
pub fn answer_in(output: &[u8]) -> Res<Reply> {
    match output.split(|b| *b == b'\n').rev().find_map(|l| serde_json::from_slice::<Result<Reply, String>>(l).ok()) {
        Some(reply) => reply.map_err(Error::User),
        None => user(t("The connection to Steam broke off. Look at your mods on the Workshop before you try again.")),
    }
}

/// ModUplink without a window, for scripts and AI assistants. Answers in JSON, see the README.
pub fn command(core: &Core, args: &[String]) -> Res<String> {
    let (mut words, mut new, mut text, mut note) = (vec![], false, None, None);
    let mut rest = args.iter();
    while let Some(a) = rest.next() {
        let mut value = || rest.next().ok_or_else(|| Error::User(format!("{a} needs a value.")));
        match a.as_str() {
            "--new" => new = true,
            "--text" => text = Some(read_text(Path::new(value()?))?),
            "--note" => note = Some(read_text(Path::new(value()?))?),
            "--game" | "--data" | "--sources" => _ = value()?,
            _ if a.starts_with("--") => return user(format!("Unknown option: {a}")),
            _ => words.push(a.as_str()),
        }
    }
    let json = match words[..] {
        ["list"] => serde_json::to_string_pretty(&core.my_items()?),
        ["upload", folder] => {
            let f = read_folder(&full(Path::new(folder)))?;
            let mine = core.my_items()?;
            let old = mine.into_iter().find(|x| x.id == f.item);
            // A lost workshop_id must not put the same mod on the Workshop twice.
            if old.is_none() && (!new || f.item != 0) {
                return user(if f.item == 0 {
                    "mod.json has no workshop_id. Add it, or use --new for a mod that is not on the Workshop yet.".into()
                } else {
                    format!("None of your Workshop mods has the workshop_id {} from mod.json.", f.item)
                });
            }
            // What is on the Workshop stays, unless it was given. Only the player makes a new mod public.
            let (item, title, now, tags, visibility) = match old {
                Some(x) => (Some(x.id), x.title, x.text, x.tags, x.visibility),
                None => (None, f.name, f.text, f.tags, Visibility::Private),
            };
            let u = Upload { folder: f.path, item, title, text: text.unwrap_or(now), tags, visibility, preview: f.preview, note: note.unwrap_or_default() };
            check(&u)?;
            serde_json::to_string_pretty(&core.upload(u)?)
        }
        _ => return user("Use: --workshop list, or --workshop upload <mod folder> [--new] [--text <file>] [--note <file>]"),
    };
    json.map_err(|e| Error::Other(e.to_string()))
}

/// The second run. Returns false if this is a normal start.
pub fn handle(args: &[String]) -> bool {
    let [first, dll, language] = args else { return false };
    if first != HELPER {
        return false;
    }
    lang::choose(language);
    let mut text = String::new();
    let reply = io::stdin().read_to_string(&mut text).map_err(|e| e.to_string());
    let reply = reply.and_then(|_| serde_json::from_str(&text).map_err(|e| e.to_string())).and_then(|r| steam::answer(Path::new(dll), r));
    // The line break in front ends an unfinished line of the Steam library.
    _ = writeln!(io::stdout(), "\n{}", serde_json::to_string(&reply).unwrap_or_default());
    true
}

mod steam {
    use super::*;
    use crate::game::STEAM_APP_ID;
    use std::os::windows::ffi::OsStrExt;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::mpsc::{Receiver, TryRecvError, channel};
    use std::time::{Duration, Instant};
    use steamworks::{AppIDs, AppId, Client, FileType, PublishedFileId, PublishedFileVisibility as Seen, QueryHandle, RESULTS_PER_PAGE, UGCType, UpdateStatus, UserList, UserListOrder};
    use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;

    type Said<T> = Result<T, String>;

    pub fn answer(dll: &Path, request: Request) -> Said<Reply> {
        let name: Vec<u16> = dll.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: the name ends with a zero. The exe loads this library late (see build.rs), so it uses the one loaded here.
        if unsafe { LoadLibraryW(name.as_ptr()) }.is_null() {
            return Err(t("The Steam library of the game was not found. Let Steam check the game files."));
        }
        // The steamworks crate panics when Steam rejects a value.
        catch_unwind(AssertUnwindSafe(|| {
            let steam = connect()?;
            match request {
                Request::Mine => mine(&steam).map(Reply::Mine),
                Request::Upload(u, copy) => upload(&steam, &u, &copy).map(Reply::Done),
            }
        })).unwrap_or_else(|_| Err(refused("-")))
    }

    fn refused(why: impl std::fmt::Display) -> String {
        tf("Steam did not do this: {0}", &[&why])
    }
    fn app() -> AppId {
        AppId(STEAM_APP_ID.parse().unwrap())
    }

    fn connect() -> Said<Client> {
        let ready = Client::init_app(app()).ok().filter(|c| c.user().logged_on() && c.apps().is_subscribed_app(app()));
        ready.ok_or_else(|| t("Steam is not ready. Start Steam and sign in with an account that owns DataCenter Tycoon."))
    }

    /// Waits for an answer. The time does not count while Steam is busy.
    fn wait<T>(steam: &Client, answer: &Receiver<T>, minutes: u64, busy: impl Fn() -> bool) -> Said<T> {
        let mut since = Instant::now();
        loop {
            steam.run_callbacks();
            match answer.try_recv() {
                Ok(x) => return Ok(x),
                Err(TryRecvError::Empty) if busy() => since = Instant::now(),
                Err(TryRecvError::Empty) if since.elapsed() < Duration::from_secs(60 * minutes) => {}
                Err(_) => return Err(t("Steam did not answer. Try again later.")),
            }
            std::thread::sleep(Duration::from_millis(15));
        }
    }

    /// The items with their owners, and how many Steam returned.
    fn fetch(steam: &Client, query: QueryHandle) -> Said<(Vec<(u64, Item)>, u32)> {
        let (tx, rx) = channel();
        // Steam shortens descriptions otherwise, and the next upload would write the short one back.
        query.set_return_long_description(true).fetch(move |r| {
            _ = tx.send(r.map(|all| {
                let items = (0..all.returned_results()).filter_map(|i| {
                    let x = all.get(i)?;
                    let visibility = match x.visibility {
                        Seen::Public => Visibility::Public,
                        Seen::FriendsOnly => Visibility::Friends,
                        Seen::Unlisted => Visibility::Unlisted,
                        Seen::Private => Visibility::Private,
                    };
                    let picture = all.preview_url(i).unwrap_or_default();
                    Some((x.owner.raw(), Item { id: x.published_file_id.0, title: x.title, text: x.description, picture, visibility, tags: x.tags }))
                });
                (items.collect(), all.returned_results())
            }));
        });
        wait(steam, &rx, 1, || false)?.map_err(refused)
    }

    fn mine(steam: &Client) -> Said<Vec<Item>> {
        let (mut all, me) = (vec![], steam.user().steam_id().account_id());
        for page in 1.. {
            let ids = AppIDs::Both { creator: app(), consumer: app() };
            let query = steam.ugc().query_user(me, UserList::Published, UGCType::Items, UserListOrder::TitleAsc, ids, page).map_err(refused)?;
            let (items, n) = fetch(steam, query)?;
            all.extend(items.into_iter().map(|x| x.1));
            if n < RESULTS_PER_PAGE {
                break;
            }
        }
        Ok(all)
    }

    fn upload(steam: &Client, u: &Upload, copy: &Path) -> Said<Done> {
        check(u).map_err(|e| e.shown())?;
        let ugc = steam.ugc();
        let (id, saved) = match u.item {
            Some(id) => {
                let me = steam.user().steam_id().raw();
                let found = fetch(steam, ugc.query_item(PublishedFileId(id)).map_err(refused)?)?.0;
                if !found.iter().any(|x| x.0 == me) {
                    return Err(t("This Workshop item does not belong to your Steam account."));
                }
                (id, true)
            }
            None => {
                let (tx, rx) = channel();
                ugc.create_item(app(), FileType::Community, move |r| _ = tx.send(r));
                let id = wait(steam, &rx, 1, || false)?.map_err(refused)?.0.0;
                // Before the upload, so that after a mistake the next try updates this item instead of making another one.
                (id, save_item(&u.folder, id).is_ok())
            }
        };
        let agreed = send(steam, u, id, copy).map_err(|e| if u.item.is_none() { format!("{e} {}", tf("The mod already has its place on the Workshop: {0}", &[&id])) } else { e })?;
        let saved = if u.item.is_some() { save_item(&u.folder, id).is_ok() } else { saved };
        Ok(Done { id, agreed, saved })
    }

    fn send(steam: &Client, u: &Upload, id: u64, copy: &Path) -> Said<bool> {
        stage(&u.folder, copy).map_err(|e| Error::Io(e).shown())?;
        let visibility = match u.visibility {
            Visibility::Public => Seen::Public,
            Visibility::Friends => Seen::FriendsOnly,
            Visibility::Unlisted => Seen::Unlisted,
            Visibility::Private => Seen::Private,
        };
        // The language comes before the texts.
        let mut to = steam.ugc().start_item_update(app(), PublishedFileId(id)).language("english").title(u.title.trim()).content_path(copy).visibility(visibility).tags(u.tags.clone(), false);
        // An empty description leaves the one on the Workshop as it is.
        if !u.text.trim().is_empty() {
            to = to.description(&u.text);
        }
        if let Some(p) = &u.preview {
            to = to.preview_path(p);
        }
        let (tx, rx) = channel();
        let watch = to.submit(Some(&u.note), move |r| _ = tx.send(r));
        let (_, open) = wait(steam, &rx, 10, || watch.progress().0 != UpdateStatus::Invalid)?.map_err(refused)?;
        Ok(!open)
    }
}
