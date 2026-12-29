//! Release lists and downloads from GitHub. Nothing is used before its checksum matches.
use crate::common::*;
use crate::json;
use crate::lang::{self, t, tf};
use crate::mods::is_item;
use chrono::{DateTime, Local, Utc};
use regex::Regex;
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

macro_rules! regex {
    ($name:ident, $text:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($text).unwrap());
    };
}

#[derive(Clone, Debug, Default)]
pub struct Release {
    pub id: String,
    pub version: String,
    pub title: String,
    pub summary: String,
    pub experimental: bool,
    pub url: String,
    pub sha256: String,
    pub page: String,
    pub repo: String,
    pub author: String,
    pub community: bool,
    pub news: Vec<News>,
    /// Downloads of all versions together: download_count of every asset Id-v*.zip in the release list.
    pub downloads: i64,
    /// When the offered version was published, for sorting by newest.
    pub published: Option<DateTime<Utc>>,
    /// Game builds the author tested the offered version with, from a line like "Game build: 27393617".
    pub builds: Vec<String>,
    /// What the author says about co-op in the offered version, from a line like "Co-op: working".
    pub coop: Option<Coop>,
}

impl Release {
    /// From the Steam Workshop, so Steam installs it. Every other release has a repo.
    pub fn on_steam(&self) -> bool {
        self.repo.is_empty()
    }
}

/// What a release text says about its changes. Lines that start with "- " are a list.
#[derive(Clone, Debug, Default)]
pub struct News {
    pub version: String,
    pub lines: Vec<String>,
    pub published: Option<DateTime<Utc>>,
    pub experimental: bool,
}

/// Does a mod work in co-op? Only its author can say: in a line of the release text ("Co-op: working") and as "coop" in mod.json.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Coop {
    Working,
    Testing,
    NotSupported,
}

// The whole line, so that a sentence such as "Co-op: every player needs this mod" says nothing. Markdown around it is allowed.
regex!(COOP, r"(?i)^[-*>_\s]*co-?op[*_]*\s*:[*_]*\s*(?<s>[a-z _-]+?)[*_.\s]*$");

impl Coop {
    pub fn read(text: &str) -> Option<Coop> {
        let words: Vec<_> = text.split(|c: char| c.is_whitespace() || c == '_' || c == '-').filter(|w| !w.is_empty()).map(str::to_lowercase).collect();
        match words.join(" ").as_str() {
            "working" | "works" | "supported" => Some(Coop::Working),
            "testing" | "test" | "in testing" => Some(Coop::Testing),
            "not supported" | "unsupported" | "not working" => Some(Coop::NotSupported),
            _ => None,
        }
    }
    fn of_line(line: &str) -> Option<Coop> {
        Coop::read(&COOP.captures(line.trim())?["s"])
    }
    fn of_text(body: &str) -> Option<Coop> {
        body.lines().find_map(Coop::of_line)
    }
}

// Projects --------------------------------------------------------------------------------

/// A GitHub repo with mods.
#[derive(Clone, Debug)]
pub struct Source {
    pub repo: String,
    pub author: String,
    /// The only ids it may offer, or None for our own repos.
    pub mods: Option<Vec<String>>,
}

/// The GitHub accounts of MajinBarx. Repos may move between them with a GitHub transfer.
const OWN_ACCOUNTS: [&str; 2] = ["ModworksDCT", "MajinBarx"];
const OWN_NAME: &str = "MajinBarx";

impl Source {
    pub fn new(repo: &str, author: &str) -> Source {
        Source { repo: repo.into(), author: author.into(), mods: None }
    }
    pub fn own() -> Source {
        Source::new("ModworksDCT/DCT-Mods", OWN_NAME)
    }
    pub fn kit() -> Source {
        Source::new("ModworksDCT/DCTModKit", OWN_NAME)
    }
    pub fn launcher() -> Source {
        Source::new("ModworksDCT/DCT-Launcher", OWN_NAME)
    }

    fn parts(&self) -> (&str, &str) {
        self.repo.split_once('/').unwrap_or((&self.repo, ""))
    }
    /// Decided by the GitHub account, because anyone could write any author into the list.
    pub fn community(&self) -> bool {
        !OWN_ACCOUNTS.iter().any(|a| eq_ci(a, self.parts().0))
    }
    /// Where the repo may be: for an own repo the same name under each own account, otherwise only the repo itself.
    fn homes(&self) -> Vec<String> {
        if self.community() { vec![self.repo.clone()] } else { OWN_ACCOUNTS.iter().map(|a| format!("{a}/{}", self.parts().1)).collect() }
    }
    /// True if the link points into this repo (or, for an own repo, the same repo under the other own account).
    pub fn holds(&self, url: &str, path: &str) -> bool {
        let url = url.to_lowercase();
        self.homes().iter().any(|h| url.starts_with(&format!("https://github.com/{h}/{path}").to_lowercase()))
    }

    /// Reads sources.json. Entries that are not valid are left out, so one mistake never hides the others.
    pub fn parse_list(text: &str) -> Result<Vec<Source>, String> {
        regex!(REPO, r"^[A-Za-z0-9-]+/[A-Za-z0-9._-]+\z");
        let all = json::parse(text).map_err(|e| e.to_string())?;
        let mut list: Vec<Source> = vec![];
        for e in all.as_array().ok_or("sources.json must be a list.")? {
            let repo = json::text(e, "repo").unwrap_or("");
            if !REPO.is_match(repo) || repo.split('/').nth(1).unwrap().trim_matches('.').is_empty() || list.iter().any(|s| eq_ci(&s.repo, repo)) {
                continue;
            }
            let mods: Vec<_> = e.get("mods").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
            if mods.is_empty() {
                continue;
            }
            let mut s = Source { repo: repo.into(), author: json::text(e, "author").unwrap_or("").trim().into(), mods: Some(mods) };
            if !s.community() {
                s.author = OWN_NAME.into();
            } else if s.author.is_empty() || eq_ci(&s.author, OWN_NAME) {
                s.author = s.parts().0.to_string();
            }
            list.push(s);
        }
        Ok(list)
    }
}

/// All mods on offer. missing: authors whose mods could not be loaded this time.
#[derive(Clone, Debug, Default)]
pub struct Store {
    pub mods: Vec<Release>,
    /// Mods in the game's Steam Workshop. id is the item number, downloads the subscribers. Steam installs them, not the launcher.
    pub workshop: Vec<Release>,
    pub missing: Vec<String>,
}

/// Tested with this exact build; later UE4SS builds may behave differently.
pub fn ue4ss() -> Release {
    Release {
        id: "UE4SS".into(),
        version: "4.0.0".into(),
        title: "UE4SS".into(),
        url: "https://github.com/UE4SS-RE/RE-UE4SS/releases/download/v4.0.0/UE4SS_v4.0.0.zip".into(),
        sha256: "251ad0d1381a241750e036f5918cbf2b5d7ec58ebc608cb2dd09d459d0c81e45".into(),
        ..Release::default()
    }
}
pub const UE4SS_DLL_SHA: &str = "3843d81a8280096b0de3c750eebf15507e374c250dc551cbf07e7be7acc1e2ba";

/// The file is ModRack-Launcher.exe from 1.0.0 on. Releases also carry DCT-Launcher.exe, which older launchers look for.
pub const EXE_NAME: &str = if cfg!(windows) { "ModRack-Launcher.exe" } else { "ModRack-Launcher-linux-x86_64" };
pub const OLD_EXE_NAME: &str = "DCT-Launcher.exe";
pub const EXE_ENDING: &str = if cfg!(windows) { ".exe" } else { ".bin" };

// Network ---------------------------------------------------------------------------------

pub struct Answer {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Box<dyn Read + Send>,
}

impl Answer {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
    fn text(self) -> io::Result<String> {
        if !(200..300).contains(&self.status) {
            return Err(io::Error::other(format!("GitHub answered {}", self.status)));
        }
        let mut text = vec![];
        self.body.take(32 * 1024 * 1024).read_to_end(&mut text)?;
        Ok(String::from_utf8_lossy(&text).trim_start_matches('\u{feff}').to_string())
    }
}

/// Tests answer themselves instead of asking GitHub.
pub trait Net: Send + Sync {
    /// Any status is an answer. An error means that nobody answered.
    fn get(&self, url: &str, timeout: Duration) -> io::Result<Answer>;
}

pub struct Web(ureq::Agent);

impl Web {
    pub fn new() -> Web {
        let mut c = ureq::Agent::config_builder().user_agent("ModRack-Launcher").https_only(true).http_status_as_error(false)
            .tls_config(ureq::tls::TlsConfig::builder().provider(if cfg!(windows) { ureq::tls::TlsProvider::NativeTls } else { ureq::tls::TlsProvider::Rustls }).root_certs(ureq::tls::RootCerts::PlatformVerifier).build());
        if let Some(p) = crate::win::proxy().and_then(|p| ureq::Proxy::new(&format!("http://{p}")).ok()) {
            c = c.proxy(Some(p));
        }
        Web(c.build().new_agent())
    }
}

impl Default for Web {
    fn default() -> Self {
        Web::new()
    }
}

impl Net for Web {
    fn get(&self, url: &str, timeout: Duration) -> io::Result<Answer> {
        let res = self.0.get(url).config().timeout_global(Some(timeout)).build().call().map_err(io::Error::other)?;
        let headers = res.headers().iter().map(|(n, v)| (n.to_string(), String::from_utf8_lossy(v.as_bytes()).into_owned())).collect();
        Ok(Answer { status: res.status().as_u16(), headers, body: Box::new(res.into_body().into_reader()) })
    }
}

// Lists and downloads ---------------------------------------------------------------------

const MINUTE: Duration = Duration::from_secs(60);
/// GitHub may start the Action hours late. New versions then show up later, which is better than using up the limit,
/// so only a much older index counts as given up. The projects are asked directly then.
const MAX_INDEX_AGE: Duration = Duration::from_secs(24 * 3600);
const MAX_DOWNLOAD: u64 = 64 * 1024 * 1024;
const MAX_LAUNCHER: u64 = 256 * 1024 * 1024;
const LAUNCHER_ID: &str = "DCT-Launcher";
const QUICK: Duration = Duration::from_secs(20);
const PAUSE: Duration = Duration::from_secs(5 * 60);
// Every look for new mods asks once per repo, and GitHub allows 60 requests per hour. So a list this new is not asked for again.
const JUST_LOADED: Duration = Duration::from_secs(2 * 60);
const STILL_NEW: Duration = Duration::from_secs(15 * 60);

/// Files on GitHub itself don't count towards its limit of 60 API requests per hour.
/// After a move to the other own account the old address may be gone, so the new one is asked then.
fn raw(file: &str) -> Vec<String> {
    OWN_ACCOUNTS.iter().map(|a| format!("https://raw.githubusercontent.com/{a}/DCT-Mods/{file}")).collect()
}

struct Failure {
    at: SystemTime,
    /// When GitHub allows requests again, or None if something else went wrong.
    until: Option<SystemTime>,
}

/// The release lists of all projects in one file, written about every 20 minutes by a GitHub Action in DCT-Mods (tools/build_index.py).
struct Index {
    time: SystemTime,
    repos: HashMap<String, Value>,
    workshop: Value,
}

#[derive(Default)]
struct IndexState {
    index: Option<Arc<Index>>,
    asked: Option<SystemTime>,
}

pub struct Releases {
    net: Box<dyn Net>,
    cache: PathBuf,
    /// A local sources.json to use instead of the published one, for testing.
    sources_file: Option<PathBuf>,
    failed: Mutex<HashMap<String, Failure>>,
    limit: Mutex<Option<SystemTime>>,
    index: Mutex<IndexState>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// How long ago, or None for a time in the future.
fn age(time: SystemTime) -> Option<Duration> {
    SystemTime::now().duration_since(time).ok()
}

fn reason(until: Option<SystemTime>) -> String {
    match until {
        // Rounded up to the next full minute. GitHub resets on the full second, so a few seconds for the answer don't count.
        Some(u) => {
            let time = DateTime::<Local>::from(u + Duration::from_secs(55)).format("%H:%M");
            tf("GitHub doesn't allow more requests right now. Try again after {0}.", &[&time])
        }
        None => t("GitHub can't be reached right now. Check your connection and try again."),
    }
}

impl Releases {
    pub fn new(env: &Env, net: impl Net + 'static, sources_file: Option<PathBuf>) -> Releases {
        Releases {
            net: Box::new(net),
            cache: env.data_dir.join("cache"),
            sources_file,
            failed: Mutex::default(),
            limit: Mutex::default(),
            index: Mutex::default(),
        }
    }

    /// True if the last request failed and an older list is used instead.
    pub fn failed(&self, s: &Source) -> bool {
        lock(&self.failed).contains_key(&s.repo)
    }

    /// Why the lists may be older than they should be, or "". A single community repo that is gone doesn't count.
    pub fn problem(&self) -> String {
        if let Some(until) = lock(&self.failed).values().filter_map(|f| f.until).max() {
            return reason(Some(until));
        }
        if [Source::own(), Source::kit(), Source::launcher()].iter().any(|s| self.failed(s)) { reason(None) } else { String::new() }
    }

    /// The newest finished ModKit. Every mod depends on it, so pre-releases are never offered.
    pub fn modkit(&self, refresh: bool) -> Res<Option<Release>> {
        let list = parse(&self.list_of(&Source::kit(), refresh, false)?, &Source::kit(), Some("DCTModKit"), None).map_err(Error::Other)?;
        Ok(list.into_iter().find(|r| !r.experimental))
    }

    /// The newest launcher. A pre-release is only offered while there is no finished version.
    pub fn launcher(&self, refresh: bool) -> Res<Option<Release>> {
        Ok(parse_launcher(&self.list_of(&Source::launcher(), refresh, false)?))
    }

    /// Deletes launchers that were downloaded for an update.
    pub fn remove_old_launchers(&self) {
        for f in entries(&self.cache).unwrap_or_default() {
            let name = name_of(&f);
            if name.starts_with(&format!("{LAUNCHER_ID}-")) && name.ends_with(EXE_ENDING) {
                _ = fs::remove_file(f);
            }
        }
    }

    /// Our own mods first, then the approved community repos. An id that is taken can't be offered again.
    pub fn mods(&self, refresh: bool) -> Res<Store> {
        let mut mods = parse(&self.list_of(&Source::own(), refresh, false)?, &Source::own(), None, None).map_err(Error::Other)?;
        let mut missing = vec![];
        let sources = self.sources(refresh).unwrap_or_else(|_| {
            missing.push(t("the community"));
            vec![]
        });
        let found: Vec<_> = std::thread::scope(|scope| {
            let mut all = vec![];
            for s in &sources {
                all.push(scope.spawn(move || {
                    // GitHub allows 60 requests per hour, so a repo that failed is not asked again right away.
                    let paused = lock(&self.failed).get(&s.repo).is_some_and(|f| age(f.at).is_some_and(|a| a < PAUSE));
                    parse(&self.list_of(s, refresh, paused).ok()?, s, None, None).ok()
                }));
            }
            all.into_iter().map(|h| h.join().ok().flatten()).collect()
        });
        for (s, found) in sources.into_iter().zip(found) {
            let Some(list) = found else {
                missing.push(s.author);
                continue;
            };
            for r in list {
                if !["DCTModKit", "UE4SS"].iter().any(|x| eq_ci(x, &r.id)) && !mods.iter().any(|m| eq_ci(&m.id, &r.id)) {
                    mods.push(r);
                }
            }
        }
        Ok(Store { mods, workshop: self.workshop(refresh), missing })
    }

    /// From the index, or the last list if there is none now.
    fn workshop(&self, refresh: bool) -> Vec<Release> {
        let file = self.cache_file("workshop");
        if let Some(index) = self.index(refresh) {
            let list = parse_workshop(&index.workshop);
            if !list.is_empty() {
                _ = write_text(&file, &index.workshop.to_string());
                return list;
            }
        }
        read_text(&file).ok().and_then(|x| serde_json::from_str(&x).ok()).map(|x| parse_workshop(&x)).unwrap_or_default()
    }

    fn sources(&self, refresh: bool) -> Res<Vec<Source>> {
        let Some(file) = &self.sources_file else {
            let text = self.fetch("sources", &raw("main/sources.json"), &|j| Source::parse_list(j).map(drop), refresh, false, Some("[]"))?;
            return Source::parse_list(&text).map_err(Error::Other);
        };
        let list = read_text(file).map_err(|e| e.to_string()).and_then(|x| Source::parse_list(&x));
        list.or_else(|e| user(tf("The local sources.json can't be read. {0}", &[&e])))
    }

    fn cache_file(&self, name: &str) -> PathBuf {
        self.cache.join(format!("{}.json", name.replace('/', "~")))
    }

    fn list_of(&self, s: &Source, refresh: bool, paused: bool) -> Res<String> {
        let file = self.cache_file(&s.repo);
        if is_new(&file, refresh) {
            return Ok(read_text(&file)?);
        }
        if let Some(index) = self.index(refresh)
            && let Some(found) = s.homes().iter().find_map(|h| index.repos.get(&h.to_lowercase()))
        {
            // A list that was asked for directly may be newer than the index. The file gets the time of the index, so this can be compared.
            if modified(&file).is_some_and(|m| m >= index.time) {
                lock(&self.failed).remove(&s.repo);
                return Ok(read_text(&file)?);
            }
            let text = found.to_string();
            if parse(&text, s, None, None).is_ok() {
                write_text(&file, &text)?;
                // Never in the future: with a wrong clock the file would count as new for too long.
                if age(index.time).is_some() {
                    fs::OpenOptions::new().write(true).open(&file)?.set_modified(index.time)?;
                }
                lock(&self.failed).remove(&s.repo);
                return Ok(text);
            }
        }
        // Asks GitHub's API for one project, first where it is expected.
        let mut homes = s.homes();
        homes.sort_by_key(|h| !eq_ci(h, &s.repo));
        let urls: Vec<_> = homes.iter().map(|h| format!("https://api.github.com/repos/{h}/releases?per_page=100")).collect();
        self.fetch(&s.repo, &urls, &|j| parse(j, s, None, None).map(drop), refresh, paused, None)
    }

    /// The index, or None if there is none that can be used. Asked for once for all projects, also when that fails.
    fn index(&self, refresh: bool) -> Option<Arc<Index>> {
        let mut state = lock(&self.index);
        let still_good = if refresh { JUST_LOADED } else { STILL_NEW };
        if state.asked.and_then(age).is_none_or(|a| a >= still_good) {
            state.index = self.load_index().map(Arc::new);
            state.asked = Some(SystemTime::now());
        }
        state.index.clone().filter(|i| age(i.time).is_none_or(|a| a < MAX_INDEX_AGE))
    }

    fn load_index(&self) -> Option<Index> {
        for url in raw("index/index.json") {
            let answer = self.net.get(&url, QUICK).ok()?;
            if answer.status == 404 {
                continue;
            }
            let all: Value = serde_json::from_str(&answer.text().ok()?).ok()?;
            let time = DateTime::parse_from_rfc3339(json::text(&all, "time")?).ok()?.into();
            let repos = all.get("repos")?.as_object()?.iter().map(|(k, v)| (k.to_lowercase(), v.clone())).collect();
            return Some(Index { time, repos, workshop: all.get("workshop").cloned().unwrap_or_default() });
        }
        None
    }

    /// urls: asked in turn while the answer is "not found". The first one is the usual address.
    fn fetch(&self, name: &str, urls: &[String], check: &dyn Fn(&str) -> Result<(), String>, refresh: bool, paused: bool, if_missing: Option<&str>) -> Res<String> {
        let file = self.cache_file(name);
        if is_new(&file, refresh) {
            return Ok(read_text(&file)?);
        }
        if paused && !refresh {
            return if file.is_file() { Ok(read_text(&file)?) } else { user(t("Not asked again yet.")) };
        }
        let api = urls[0].starts_with("https://api.github.com/");
        let mut until = lock(&self.limit).filter(|u| api && *u > SystemTime::now());
        let loaded = (|| -> io::Result<String> {
            if until.is_some() {
                return Err(io::Error::other("GitHub's limit is used up."));
            }
            let mut answer = self.net.get(&urls[0], QUICK)?;
            for other in &urls[1..] {
                if answer.status == 404 {
                    answer = self.net.get(other, QUICK)?;
                }
            }
            if api {
                until = limited_until(&answer);
                if until.is_some() {
                    *lock(&self.limit) = until;
                }
            }
            let text = match if_missing {
                Some(text) if answer.status == 404 => text.to_string(),
                _ => answer.text()?,
            };
            check(&text).map_err(io::Error::other)?;
            Ok(text)
        })();
        match loaded {
            Ok(text) => {
                write_text(&file, &text)?;
                lock(&self.failed).remove(name);
                Ok(text)
            }
            Err(_) => {
                lock(&self.failed).insert(name.to_string(), Failure { at: SystemTime::now(), until });
                if file.is_file() { Ok(read_text(&file)?) } else { user(reason(until)) }
            }
        }
    }

    /// A preview picture from the Workshop. Steam allows 1 MB.
    pub fn picture(&self, url: &str) -> io::Result<Vec<u8>> {
        let mut data = vec![];
        self.net.get(url, QUICK)?.body.take(2 * 1024 * 1024).read_to_end(&mut data)?;
        Ok(data)
    }

    pub fn download(&self, r: &Release) -> Res<PathBuf> {
        let launcher = r.id == LAUNCHER_ID;
        fs::create_dir_all(&self.cache)?;
        let file = self.cache.join(format!("{}-{}{}", r.id, &r.sha256[..12], if launcher { EXE_ENDING } else { ".zip" }));
        if file.is_file() && sha256(&file)? == r.sha256 {
            return Ok(file);
        }
        let part = with_ending(&file, ".part");
        let done = self.download_to(r, &part, if launcher { MAX_LAUNCHER } else { MAX_DOWNLOAD }).and_then(|_| Ok(fs::rename(&part, &file)?));
        _ = fs::remove_file(&part);
        match done {
            Ok(()) => Ok(file),
            Err(Error::User(text)) => user(text),
            Err(_) => user(tf("{0} could not be downloaded. Check your connection and try again.", &[&r.title])),
        }
    }

    fn download_to(&self, r: &Release, part: &Path, max: u64) -> Res<()> {
        let answer = self.net.get(&r.url, 5 * MINUTE)?;
        if !(200..300).contains(&answer.status) {
            return Err(io::Error::other("not found").into());
        }
        let mut to = fs::File::create(part)?;
        let size = io::copy(&mut answer.body.take(max + 1), &mut to)?;
        to.flush()?;
        drop(to);
        if size > max {
            return user(tf("The download of {0} is larger than expected and was stopped.", &[&r.title]));
        }
        if sha256(part)? != r.sha256 {
            return user(tf("The download of {0} is damaged or was changed. Nothing was installed. Try again.", &[&r.title]));
        }
        Ok(())
    }
}

fn modified(file: &Path) -> Option<SystemTime> {
    file.metadata().ok()?.modified().ok()
}

fn is_new(file: &Path, refresh: bool) -> bool {
    let Some(m) = modified(file) else { return false };
    match age(m) {
        Some(a) => a < if refresh { JUST_LOADED } else { STILL_NEW },
        None => !refresh,
    }
}

/// When GitHub answers again if it refused because of too many requests.
fn limited_until(a: &Answer) -> Option<SystemTime> {
    if a.status != 403 && a.status != 429 {
        return None;
    }
    let number = |name: &str| a.header(name).and_then(|v| v.trim().parse::<i64>().ok());
    let wait = if let Some(seconds) = number("retry-after") {
        seconds
    } else if let (Some(0), Some(reset)) = (number("x-ratelimit-remaining"), number("x-ratelimit-reset")) {
        // Measured with GitHub's own clock, because the one of this PC may be wrong.
        let now = a.header("date").and_then(|d| DateTime::parse_from_rfc2822(d).ok()).map_or_else(|| Utc::now().timestamp(), |d| d.timestamp());
        reset - now
    } else if a.status == 429 {
        60
    } else {
        return None;
    };
    Some(SystemTime::now() + Duration::from_secs(wait.clamp(1, 3600) as u64))
}

// Reading releases -------------------------------------------------------------------------

/// Entries that are not valid are left out.
fn parse_workshop(list: &Value) -> Vec<Release> {
    let read = |m: &Value| {
        let text = |name: &str| json::text(m, name).unwrap_or_default().to_string();
        let number = |name: &str| m.get(name).and_then(Value::as_i64).unwrap_or_default();
        let (id, title) = (text("id"), text("title"));
        (is_item(&id) && !title.is_empty()).then(|| Release {
            id, title, author: text("author"), summary: text("summary"), downloads: number("subscribers"),
            published: DateTime::from_timestamp(number("updated"), 0), ..Release::default()
        })
    };
    list.as_array().into_iter().flatten().filter_map(read).collect()
}

pub fn parse_launcher(json: &str) -> Option<Release> {
    // Linux had no launcher under the old name.
    let names: &[&str] = if cfg!(windows) { &[EXE_NAME, OLD_EXE_NAME] } else { &[EXE_NAME] };
    let mut all: Vec<_> =
        names.iter().flat_map(|name| parse(json, &Source::launcher(), Some(LAUNCHER_ID), Some(name)).unwrap_or_default()).collect();
    all.sort_by(|a, b| a.experimental.cmp(&b.experimental).then(compare_versions(&b.version, &a.version)));
    all.into_iter().next()
}

/// Newest release per id; a pre-release only counts if there is no finished one.
/// Tags are "Id-v1.2.3", or "v1.2.3" when the repo holds one thing (sole_id).
pub fn parse(json: &str, source: &Source, sole_id: Option<&str>, asset: Option<&str>) -> Result<Vec<Release>, String> {
    regex!(TAG, r"^(?:(?<id>[A-Za-z0-9_-]+)-)?v(?<v>\d+(\.\d+)*)$");
    regex!(VERSION, r"^\d+(\.\d+)*$");
    regex!(DIGEST, r"^sha256:[0-9a-fA-F]{64}$");
    regex!(TITLE_END, r"\s*[-–]?\s*v?\d+\.\d+(\.\d+)?.*$");
    let all: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let mut best: Vec<Release> = vec![];
    let mut news: HashMap<String, Vec<News>> = HashMap::new();
    let mut downloads: HashMap<String, i64> = HashMap::new();
    for r in all.as_array().ok_or("not a list of releases")? {
        let Some(m) = TAG.captures(json::text(r, "tag_name").unwrap_or("")) else { continue };
        let id = sole_id.or(m.name("id").map(|x| x.as_str())).unwrap_or("");
        if id.is_empty() || r.get("draft") == Some(&Value::Bool(true)) || source.mods.as_ref().is_some_and(|mods| !mods.iter().any(|x| eq_ci(x, id))) {
            continue;
        }
        let (version, key) = (&m["v"], id.to_lowercase());
        let assets = r.get("assets").and_then(Value::as_array).ok_or("a release without assets")?;
        // Every version counts, also those whose asset is not offered any more.
        for a in assets {
            let name = json::text(a, "name").unwrap_or("").to_lowercase();
            if name.strip_prefix(&format!("{key}-v")).and_then(|n| n.strip_suffix(".zip")).is_some_and(|v| VERSION.is_match(v)) {
                *downloads.entry(key.clone()).or_default() += a.get("download_count").and_then(Value::as_i64).unwrap_or(0).max(0);
            }
        }
        let body = json::text(r, "body").unwrap_or("");
        for a in assets {
            let (digest, url) = (json::text(a, "digest").unwrap_or(""), json::text(a, "browser_download_url").unwrap_or(""));
            let wanted = asset.map_or_else(|| format!("{id}-v{version}.zip"), str::to_string);
            if json::text(a, "name") != Some(&wanted) || !DIGEST.is_match(digest) || !source.holds(url, "releases/download/") {
                continue;
            }
            let pre = r.get("prerelease") == Some(&Value::Bool(true));
            let published = json::text(r, "published_at").and_then(|x| DateTime::parse_from_rfc3339(x).ok()).map(|x| x.to_utc());
            news.entry(key.clone()).or_default().push(News { version: version.into(), lines: changes(body), published, experimental: pre });
            let old = best.iter().position(|b| eq_ci(&b.id, id));
            if old.is_some_and(|i| if best[i].experimental == pre { compare_versions(&best[i].version, version).is_ge() } else { pre }) {
                continue;
            }
            let title = TITLE_END.replace(json::text(r, "name").unwrap_or(id), "").trim().to_string();
            let new = Release {
                id: id.into(),
                version: version.into(),
                title: short(if title.is_empty() { id } else { &title }, 60),
                summary: short(&summary(body), 240),
                experimental: pre,
                url: url.into(),
                sha256: digest[7..].to_lowercase(),
                page: json::text(r, "html_url").unwrap_or("").into(),
                repo: source.repo.clone(),
                author: source.author.clone(),
                community: source.community(),
                published,
                builds: builds(body),
                coop: Coop::of_text(body),
                ..Release::default()
            };
            match old {
                Some(i) => best[i] = new,
                None => best.push(new),
            }
        }
    }
    for r in &mut best {
        let key = r.id.to_lowercase();
        r.downloads = downloads.get(&key).copied().unwrap_or(0);
        r.news = news.remove(&key).unwrap_or_default();
        r.news.retain(|n| compare_versions(&n.version, &r.version).is_le());
        r.news.sort_by(|a, b| compare_versions(&b.version, &a.version));
    }
    Ok(best)
}

// "Game build: 27393617", also "Game builds: 1, 2" or "Tested with game build 27393617". Markdown around it is allowed.
regex!(BUILD, r"(?i)^[-*>_\s]*(tested with\s+)?game\s+builds?[*_]*\s*:?[*_]*\s*(?<b>\d{4,12}(\s*(,|/|and|&)\s*\d{4,12})*)[*_.\s]*$");

/// Lines the launcher shows in their own place, so they are not part of the text.
fn is_fact(line: &str) -> bool {
    BUILD.is_match(line) || Coop::of_line(line).is_some()
}

/// The game builds a release text names in a line of its own. Empty if it names none.
fn builds(body: &str) -> Vec<String> {
    let mut all = vec![];
    for m in body.lines().filter_map(|l| BUILD.captures(l.trim())) {
        for b in m["b"].split(|c: char| !c.is_ascii_digit()).filter(|b| !b.is_empty()) {
            if all.len() < 20 && !all.iter().any(|x| x == b) {
                all.push(b.to_string());
            }
        }
    }
    all
}

/// The part of a release text under a title like "New in 1.2.0". Empty if there is none.
pub fn changes(body: &str) -> Vec<String> {
    // "## Title", "**Title**" or a short line such as "Update;" of its own.
    regex!(TITLE, r"^(?:#+\s+(.+?)|\*\*([^*]+)\*\*.*|([^-*>|].{0,40}))$");
    regex!(CHANGES, r"(?i)^(new\b|what'?s new|neu\b|was ist neu|updates?\b|changes?\b|changelog|fixe[sd]\b|added\b|improved\b)([^.!?]|\.\d){0,30}$");
    regex!(END, r"^(#|\*\*|>|\||```|---)");
    regex!(ITEM, r"^[-*+]\s+(.+)$");
    regex!(SHA, r"[0-9a-fA-F]{64}");
    let mut lines: Vec<String> = vec![];
    let (mut inside, mut open) = (false, false);
    for line in body.lines().map(str::trim) {
        if line.is_empty() {
            open = false;
            continue;
        }
        if is_fact(line) {
            continue;
        }
        let title = TITLE.captures(line).and_then(|m| m.iter().skip(1).flatten().next()).map_or("", |m| m.as_str());
        if CHANGES.is_match(title.trim_matches([' ', '*', '#', ':', ';'])) {
            (inside, open) = (true, false);
            continue;
        }
        if !inside {
            continue;
        }
        let item = ITEM.captures(line).map(|m| m.get(1).unwrap().as_str());
        // Text after a list belongs to the description again.
        if END.is_match(line) || (item.is_none() && !open && lines.last().is_some_and(|l| l.starts_with("- "))) {
            inside = false;
            continue;
        }
        let text = plain(item.unwrap_or(line));
        if text.is_empty() || SHA.is_match(&text) {
            continue;
        }
        match lines.last_mut() {
            Some(last) if open && item.is_none() => *last += &format!(" {text}"),
            _ => lines.push(if item.is_some() { format!("- {text}") } else { text }),
        }
        open = true;
        if lines.len() == 30 {
            break;
        }
    }
    lines.iter().map(|l| short(l, 400)).collect()
}

fn plain(text: &str) -> String {
    regex!(LINK, r"!?\[([^\]]*)\]\([^)]*\)");
    regex!(MARKS, r"\*\*|`|<[^>]{1,20}>");
    MARKS.replace_all(&LINK.replace_all(text, "$1"), "").trim().to_string()
}

/// The first line of a release text that starts with a letter. A line like "DE: ..." anywhere in the text
/// is used instead if the launcher runs in that language.
fn summary(body: &str) -> String {
    // Also "**DE:** ..." and "- DE: ...".
    regex!(LANGUAGE, r"^[-*>_\s]*(?<code>[A-Z]{2})[*_]*:[*_]*\s+(?<text>\S.*)$");
    let wanted = lang::for_mods();
    let mut first = "";
    for line in body.lines().map(str::trim).filter(|l| !is_fact(l)) {
        let m = LANGUAGE.captures(line).map(|m| (m["code"].to_lowercase(), m.name("text").unwrap().as_str()));
        match m {
            Some((code, text)) if code == wanted => return text.to_string(),
            Some((code, text)) if lang::knows(&code) => {
                if code == "en" {
                    first = text;
                }
            }
            _ if first.is_empty() && line.starts_with(char::is_alphabetic) => first = line,
            _ => {}
        }
    }
    first.to_string()
}
