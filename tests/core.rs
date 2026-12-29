//! Runs the launcher core against a made-up game folder. Downloads are real, but the release lists come from tests/index.json:
//! GitHub allows only 60 API requests per hour, so the tests never use its API.
//! Usage: cargo test
use chrono::{DateTime, Duration as Span, Local, TimeZone, Utc};
use launcher::backups::{Backups, reason_text};
use launcher::common::*;
use launcher::game::{self, Game};
use launcher::game_log::log_lines;
use launcher::installer::{self, Installer, State};
use launcher::lang;
use launcher::mods::{self, Mod, ModFolder, order_file, usable_ids};
use launcher::options::Options;
use launcher::profiles::{ProfileInfo, Profiles};
use launcher::releases::{self, Answer, Coop, Net, Release, Releases, Source, Store, Web, ue4ss};
use launcher::report::Report;
use launcher::resets::Resets;
use launcher::settings::{Setting, Val};
use launcher::uplink::{self, Reply, Upload, Visibility};
use regex::Regex;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Write};
#[cfg(windows)]
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

static PASS: AtomicUsize = AtomicUsize::new(0);
static FAIL: AtomicUsize = AtomicUsize::new(0);
static RUNNING: AtomicBool = AtomicBool::new(false);
/// dctmk_mcp.exe started by an AI assistant from the ModKit folder
static MCP: AtomicUsize = AtomicUsize::new(0);

fn ok(good: bool, name: impl AsRef<str>) {
    if good { &PASS } else { &FAIL }.fetch_add(1, SeqCst);
    println!("{}{}", if good { "ok    " } else { "FAIL  " }, name.as_ref());
}
/// What the player is told, "" if it worked.
fn says<T>(r: Res<T>) -> String {
    match r {
        Ok(_) => String::new(),
        Err(Error::User(text)) => text,
        Err(e) => panic!("{e:?}"),
    }
}
fn while_running<T>(work: impl FnOnce() -> Res<T>) -> String {
    RUNNING.store(true, SeqCst);
    let text = says(work());
    RUNNING.store(false, SeqCst);
    text
}
fn while_mcp<T>(work: impl FnOnce() -> Res<T>) -> String {
    MCP.store(1, SeqCst);
    let text = says(work());
    MCP.store(0, SeqCst);
    text
}
fn write(file: impl AsRef<Path>, text: impl AsRef<[u8]>) {
    fs::create_dir_all(file.as_ref().parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
}
fn read(file: impl AsRef<Path>) -> String {
    fs::read_to_string(file).unwrap()
}
fn all_files(dir: impl AsRef<Path>) -> Vec<PathBuf> {
    files(dir.as_ref()).unwrap()
}
fn has_dir(dir: impl AsRef<Path>, good: impl Fn(&Path) -> bool) -> bool {
    dirs(dir.as_ref()).unwrap().iter().any(|d| good(d))
}
fn set_modified(f: &Path, time: SystemTime) {
    fs::OpenOptions::new().write(true).open(f).unwrap().set_modified(time).unwrap();
}
fn ago(minutes: i64) -> DateTime<Utc> {
    Utc::now() - Span::minutes(minutes)
}
/// Others can read the file, but not change it. Linux has no such thing.
#[cfg(windows)]
fn in_use(f: &Path) -> fs::File {
    fs::OpenOptions::new().read(true).share_mode(1).open(f).unwrap()
}
fn tree(dir: &Path) -> Vec<String> {
    let line = |p: PathBuf| format!("{} {}", relative(&p, dir).display(), if p.is_file() { sha256(&p).unwrap() } else { String::new() });
    walk(dir).unwrap().into_iter().map(line).collect()
}
fn on<const N: usize>(all: [(&str, bool); N]) -> BTreeMap<String, bool> {
    all.map(|(id, on)| (id.to_string(), on)).into()
}
fn ids(all: &[Mod]) -> Vec<&str> {
    all.iter().map(|m| m.id.as_str()).collect()
}

struct Zips(PathBuf);
impl Zips {
    fn make(&self, name: &str, files: &[(&str, &str)]) -> PathBuf {
        let f = self.0.join(name);
        let mut z = zip::ZipWriter::new(fs::File::create(&f).unwrap());
        for (path, text) in files {
            z.start_file(*path, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(text.as_bytes()).unwrap();
        }
        z.finish().unwrap();
        f
    }
    fn of_dir(&self, dir: &Path) -> PathBuf {
        let root = name_of(dir);
        let all: Vec<_> = all_files(dir).iter().map(|f| (format!("{root}/{}", relative(f, dir).display()).replace('\\', "/"), read(f))).collect();
        self.make(&format!("{root}.zip"), &all.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect::<Vec<_>>())
    }
}

// Networks -----------------------------------------------------------------------------

fn answer(status: u16, text: impl Into<Vec<u8>>, headers: Vec<(String, String)>) -> io::Result<Answer> {
    Ok(Answer { status, headers, body: Box::new(io::Cursor::new(text.into())) })
}

struct Fake(String);
impl Net for Fake {
    fn get(&self, _: &str, _: Duration) -> io::Result<Answer> {
        answer(200, self.0.clone(), vec![])
    }
}

/// Real downloads, but the release lists come from a file and GitHub's API is never asked.
struct NoApi(Web, String, Arc<AtomicUsize>);
impl Net for NoApi {
    fn get(&self, url: &str, timeout: Duration) -> io::Result<Answer> {
        if url.ends_with("/index.json") {
            return answer(200, self.1.replace("%TIME%", &Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()), vec![]);
        }
        if url.ends_with("/sources.json") {
            return answer(200, "[]", vec![]);
        }
        if !url.starts_with("https://api.github.com/") {
            return self.0.get(url, timeout);
        }
        self.2.fetch_add(1, SeqCst);
        Err(io::Error::other(format!("The tests must not use GitHub's API: {url}")))
    }
}

/// Answers by a part of the address. Everything else is "not found".
#[derive(Clone, Default)]
struct FakeNet(Arc<Mutex<FakeState>>);
#[derive(Default)]
struct FakeState {
    answers: Vec<(String, String)>,
    urls: Vec<String>,
    down: bool,
    refuse: bool,
    reset: Option<DateTime<Utc>>,
}
impl FakeNet {
    fn new(answers: &[(&str, String)]) -> FakeNet {
        let net = FakeNet::default();
        net.with(|s| s.answers = answers.iter().map(|(a, b)| (a.to_string(), b.clone())).collect());
        net
    }
    fn with<T>(&self, work: impl FnOnce(&mut FakeState) -> T) -> T {
        work(&mut self.0.lock().unwrap())
    }
    fn count(&self) -> usize {
        self.with(|s| s.urls.len())
    }
    fn api(&self) -> usize {
        self.with(|s| s.urls.iter().filter(|u| u.starts_with("https://api.github.com/")).count())
    }
}
impl Net for FakeNet {
    fn get(&self, url: &str, _: Duration) -> io::Result<Answer> {
        self.with(|s| {
            s.urls.push(url.to_string());
            if s.down {
                return Err(io::Error::other("down"));
            }
            if (s.reset.is_some() || s.refuse) && url.starts_with("https://api.github.com/") {
                let head = |n: &str, v: String| (n.to_string(), v);
                let limit = |at: DateTime<Utc>| vec![head("x-ratelimit-remaining", "0".into()), head("x-ratelimit-reset", at.timestamp().to_string())];
                return answer(403, "{}", s.reset.map(limit).unwrap_or_default());
            }
            match s.answers.iter().find(|(part, _)| url.contains(part.as_str())) {
                Some((_, body)) => answer(200, body.clone(), vec![]),
                None => answer(404, "", vec![]),
            }
        })
    }
}

// Releases -----------------------------------------------------------------------------

fn rel_in(tag: &str, pre: bool, repo: &str) -> Value {
    let kit = tag.starts_with('v');
    let (file, repo) = if kit { (format!("DCTModKit-{tag}"), if repo == OWN { "MajinBarx/DCTModKit" } else { repo }) } else { (tag.to_string(), repo) };
    json!({"tag_name": tag, "prerelease": pre, "assets": [{"name": format!("{file}.zip"), "size": 1, "digest": format!("sha256:{}", "0".repeat(64)),
        "browser_download_url": format!("https://github.com/{repo}/releases/download/x")}]})
}
const OWN: &str = "MajinBarx/DCT-Mods";
fn rel(tag: &str, pre: bool) -> Value {
    rel_in(tag, pre, OWN)
}
fn list(all: &[Value]) -> String {
    json!(all).to_string()
}
fn parse(all: &[Value], source: &Source) -> Vec<Release> {
    releases::parse(&list(all), source, None, None).unwrap()
}
fn parse_kit(all: &[Value]) -> Vec<Release> {
    releases::parse(&list(all), &Source::kit(), Some("DCTModKit"), None).unwrap()
}
fn index(time: DateTime<Utc>, repos: &[(&str, Vec<Value>)]) -> String {
    let repos: serde_json::Map<_, _> = repos.iter().map(|(r, all)| (r.to_string(), json!(all))).collect();
    json!({"time": time.format("%Y-%m-%dT%H:%M:%SZ").to_string(), "repos": repos}).to_string()
}
fn names(s: Store) -> String {
    s.mods.iter().map(|m| format!("{}={}", m.id, m.version)).collect::<Vec<_>>().join(" ")
}

fn main() {
    let root = std::env::temp_dir().join(format!("dct-launcher-test-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let done = std::panic::catch_unwind(|| run(&root));
    for f in all_files(&root) {
        writable(&f);
    }
    fs::remove_dir_all(&root).unwrap();
    println!("\n{} passed, {} failed", PASS.load(SeqCst), FAIL.load(SeqCst));
    std::process::exit((done.is_err() || FAIL.load(SeqCst) > 0) as i32);
}

fn writable(f: &Path) {
    let mut p = f.metadata().unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    p.set_readonly(false);
    fs::set_permissions(f, p).unwrap();
}

fn env_at(root: &Path, data: &str, docs: &str) -> Env {
    let mut env = Env::new(root.join(data), root.join(docs), root.join("saves"));
    env.is_game_running = Box::new(|| RUNNING.load(SeqCst));
    env.mcp_running_in = Box::new(|_| MCP.load(SeqCst));
    env
}

fn run(root: &Path) {
    lang::choose("en");
    let zips = Zips(root.to_path_buf());
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let env = Arc::new(env_at(root, "data", "docs"));
    let at = |dir: &str| env_at(root, dir, "docs");
    let lib = root.join("lib");
    let game = Game::new(lib.join("steamapps/common/DataCenter Tycoon"));
    let exe = game.win64().join("AITycoon-Win64-Shipping.exe");
    write(&exe, "fake");
    write(env.saves_dir().join("a.sav"), "one");

    // Finding the game
    write(root.join("steam/steamapps/libraryfolders.vdf"), format!("\"0\" {{ \"path\"  \"{}\" }}", lib.display().to_string().replace('\\', r"\\")));
    let found = game::libraries(&root.join("steam")).iter().map(|l| game::in_library(l)).find(|p| Game::is_game(p));
    ok(found.as_ref() == Some(&game.root), "finds the game in a second Steam library");
    ok(!Game::is_game(root), "rejects a folder without the game");

    // Setup
    let refused = Arc::new(AtomicUsize::new(0));
    let rels = Arc::new(Releases::new(&env, NoApi(Web::new(), read(here.join("tests/index.json")), refused.clone()), None));
    let backups = Backups { env: env.clone() };
    let inst = Installer { env: env.clone(), releases: rels.clone(), backups: backups.clone() };
    let install = || inst.install(&game, &|_| {});
    ok(while_running(install).starts_with("Close DataCenter") && !game.ue4ss().exists(), "setup refuses while the game runs");
    ok(while_mcp(install).starts_with("An AI assistant") && !game.ue4ss().exists(), "setup refuses while an AI assistant uses the ModKit");
    {
        // The real search: a program called dctmk_mcp.exe in one folder, but not in another.
        let (inside, outside) = (root.join("mcp/Win64"), root.join("mcp/Win64x"));
        let program = inside.join("ue4ss/dctmk_mcp.exe");
        let mut p = std::process::Command::new(&program);
        #[cfg(windows)]
        {
            let ping = Path::new(&std::env::var("SystemRoot").unwrap()).join("System32/PING.EXE");
            write(&program, fs::read(ping).unwrap());
            std::os::windows::process::CommandExt::creation_flags(p.args(["-n", "30", "127.0.0.1"]), 0x0800_0000);
        }
        #[cfg(not(windows))]
        {
            write(&program, fs::read("/bin/sleep").unwrap());
            launcher::win::make_runnable(&program).unwrap();
            p.arg("30");
        }
        let mut p = p.stdout(std::process::Stdio::null()).spawn().unwrap();
        let count = Env::new(root.into(), root.into(), root.into()).mcp_running_in;
        ok(count(&inside) == 1 && count(&outside) == 0 && count(&root.join("mcp/Win")) == 0, "finds dctmk_mcp.exe only inside the game folder");
        p.kill().unwrap();
        p.wait().unwrap();
    }
    let loader = game.win64().join("dwmapi.dll");
    write(&loader, "other tool");
    ok(says(install()).starts_with("Another tool") && read(&loader) == "other tool", "keeps a foreign dwmapi.dll");
    fs::remove_file(&loader).unwrap();
    let steps = Mutex::new(vec![]);
    inst.install(&game, &|n| steps.lock().unwrap().push(n)).unwrap();
    ok(*steps.lock().unwrap() == [0, 1, 2, 3, 4], "setup runs all steps");
    let ue = installer::ue4ss_state(&game).unwrap();
    ok(ue.state == State::Ok && ue.version == "4.0.0", "UE4SS 4.0.0 installed");
    let kit_state = || installer::modkit_state(&game).unwrap().state;
    let ue_state = || installer::ue4ss_state(&game).unwrap().state;
    ok(kit_state() == State::Ok, format!("ModKit installed: {}", installer::modkit_state(&game).unwrap().version));
    let txt = read_lines(&game.mods_txt()).unwrap();
    ok(txt.iter().position(|l| l == "DCTModKit : 1").is_some_and(|a| a < txt.iter().position(|l| l.starts_with("Keybinds")).unwrap()), "mods.txt: ModKit before Keybinds");
    ok(entries(&game.mods()).unwrap().is_empty(), "no example mods for players");
    ok(backups.list().unwrap().len() == 1, "backup made before setup");

    // Damaged download
    let bad = Releases::new(&at("data2"), Fake("changed".into()), None);
    ok(says(bad.download(&ue4ss())).contains("damaged") && all_files(root.join("data2/cache")).is_empty(), "rejects a download with a wrong checksum");

    // Pre-releases
    let one = parse_kit(&[rel("v0.3.0", true), rel("v0.2.0", false), rel("v0.1.0", false)]);
    ok(one.len() == 1 && one[0].version == "0.2.0", "a newer pre-release is not offered");
    let moved_kit = rel_in("v0.6.1", false, "ModworksDCT/DCTModKit");
    let one = parse_kit(std::slice::from_ref(&moved_kit));
    ok(one.len() == 1 && one[0].version == "0.6.1" && !one[0].community && one[0].author == "MajinBarx", "moved ModKit: downloads under ModworksDCT for MajinBarx/DCTModKit are taken, not as community");
    ok(parse_kit(&[rel_in("v0.6.1", false, "eve/DCTModKit")]).is_empty(), "moved ModKit: downloads from a third account are refused");
    let kit = Releases::new(&at("data-kit"), FakeNet::new(&[("repos/ModworksDCT/DCTModKit/", list(&[moved_kit]))]), None).modkit(true).unwrap();
    ok(kit.is_some_and(|k| k.version == "0.6.1" && !k.community), "moved ModKit: found under ModworksDCT when the old address is gone");
    let two = parse(&[rel("A-v1.0.0", false), rel("A-v2.0.0", true), rel("B-v0.1.0", true), rel("B-v0.2.0", true)], &Source::own());
    ok(two.len() == 2 && two[0].version == "1.0.0" && two[1].version == "0.2.0" && two[1].experimental, "a mod with only pre-releases stays available");
    ok(Releases::new(&at("data3"), Fake(list(&[rel("v0.3.0", true)])), None).modkit(true).unwrap().is_none(), "never installs a ModKit pre-release");

    // Community repos
    let sources = |text: &str| Source::parse_list(text).unwrap().into_iter().map(|s| (s.repo.clone(), s.author.clone(), s.community())).collect::<Vec<_>>();
    let s = |repo: &str, author: &str, community: bool| (repo.to_string(), author.to_string(), community);
    ok(sources(r#"[{"repo":"a/b","mods":["X"]},{"repo":"../evil","mods":["X"]},{"repo":"a/..","mods":["X"]},{"repo":"c/d"},{"repo":"A/B","mods":["Y"]},7,{"repo":"e/f","author":"Eve","mods":["Z"]}]"#)
        == [s("a/b", "a", true), s("e/f", "Eve", true)], "sources.json: bad entries are skipped, the others stay");
    const SOURCES: &str = "MajinBarx/DCT-Mods/main/sources.json";
    let community = r#"[{"repo":"amy/mods","author":"Amy","mods":["Cool","LongerCables","UE4SS"]},{"repo":"bob/mods","author":"Bob","mods":["Cool","Bobs","Foreign"]},{"repo":"gone/mods","author":"Gone","mods":["Gone"]}]"#;
    let net = FakeNet::new(&[
        ("repos/MajinBarx/DCT-Mods/", list(&[rel("LongerCables-v1.0.0", false)])),
        ("repos/amy/mods/", list(&["Cool-v1.0.0", "LongerCables-v9.0.0", "UE4SS-v9.0.0", "Hidden-v1.0.0"].map(|t| rel_in(t, false, "amy/mods")))),
        ("repos/bob/mods/", list(&[rel_in("Cool-v2.0.0", false, "bob/mods"), rel_in("Bobs-v1.0.0", false, "bob/mods"), rel_in("Foreign-v1.0.0", false, "eve/mods")])),
        (SOURCES, community.into()),
    ]);
    let copy = || FakeNet::new(&net.with(|s| s.answers.clone()).iter().map(|(a, b)| (a.as_str(), b.clone())).collect::<Vec<_>>());
    let many = Releases::new(&at("data4"), net.clone(), None);
    let all = many.mods(true).unwrap();
    ok(all.mods.iter().map(|m| format!("{} {} {} {}", m.id, m.version, m.author, m.community)).collect::<Vec<_>>()
        == ["LongerCables 1.0.0 MajinBarx false", "Cool 1.0.0 Amy true", "Bobs 1.0.0 Bob true"], "community: only approved ids, own mods and the first repo win, links to other repos are refused");
    ok(all.missing == ["Gone"], "a repo that fails does not hide the others");
    let asked = net.count();
    many.mods(false).unwrap();
    ok(net.count() == asked, "a failed repo is not asked again right away");
    net.with(|s| s.answers.retain(|a| a.0 != SOURCES));
    let early = Releases::new(&at("data5"), copy(), None).mods(false).unwrap();
    ok(early.mods.len() == 1 && early.missing.is_empty(), "works before a list is published");
    let asked = net.count();
    many.mods(true).unwrap();
    ok(net.count() == asked + 1, "looking again right away only asks for what is missing");
    ok(many.problem().is_empty(), "a community repo that is gone is no general problem");
    for f in all_files(root.join("data4/cache")) {
        set_modified(&f, ago(3).into());
    }
    net.with(|s| s.down = true);
    ok(many.mods(true).unwrap().mods.len() == 3 && many.problem().starts_with("GitHub can't be reached"), "without a connection the last lists are used");

    // GitHub's limit of 60 requests per hour
    let reset = Utc::now() + Span::minutes(20);
    net.with(|s| {
        (s.down, s.reset) = (false, Some(reset));
        s.answers.push((SOURCES.into(), community.into()));
    });
    ok(many.mods(true).unwrap().mods.len() == 3 && many.problem().starts_with("GitHub doesn't allow more"), "limit: the last lists are used, with the right reason");
    let problem = many.problem();
    let shown = &problem[problem.len() - 6..problem.len() - 1];
    ok((0..2).any(|m| (reset + Span::minutes(m)).with_timezone(&Local).format("%H:%M").to_string() == shown), format!("limit: names the time when it works again: {shown}"));
    net.with(|s| s.answers.retain(|a| a.0 != SOURCES));
    let last = net.count();
    ok(says(many.modkit(true)).starts_with("GitHub doesn't allow more"), "limit: a missing list names the reason too");
    ok(net.count() == last, "limit: GitHub is not asked again before that time");
    let soon = copy();
    soon.with(|s| s.reset = Some(Utc::now()));
    let back = Releases::new(&at("data9"), soon.clone(), None);
    says(back.mods(true));
    soon.with(|s| s.reset = None);
    std::thread::sleep(Duration::from_millis(2500));
    ok(back.mods(true).unwrap().mods.len() == 1 && back.problem().is_empty(), "limit: works again afterwards");
    let no = copy();
    no.with(|s| s.refuse = true);
    ok(says(Releases::new(&at("data10"), no, None).mods(true)).starts_with("GitHub can't be reached"), "a refusal without the limit is not called a limit");

    // The index: all release lists in one file, without GitHub's API
    const INDEX: &str = "ModworksDCT/DCT-Mods/index/index.json";
    let own_1 = || ("ModworksDCT/DCT-Mods", vec![rel("LongerCables-v1.0.0", false)]);
    let bobs_1 = || ("bob/mods", vec![rel_in("Bobs-v1.0.0", false, "bob/mods")]);
    let full_index = |time| {
        let amy = vec![rel_in("Cool-v1.0.0", false, "amy/mods"), rel_in("Late-v1.0.0", false, "eve/mods"), rel_in("Hidden-v1.0.0", false, "amy/mods")];
        index(time, &[own_1(), ("ModworksDCT/DCTModKit", vec![rel("v0.6.1", false)]), ("Amy/Mods", amy), bobs_1()])
    };
    let cool_2 = list(&[rel_in("Cool-v2.0.0", false, "amy/mods")]);
    let lists = [
        ("DCT-Mods/main/sources.json", r#"[{"repo":"amy/mods","author":"Amy","mods":["Cool","Late"]},{"repo":"bob/mods","author":"Bob","mods":["Bobs"]}]"#.to_string()),
        ("repos/bob/mods/", list(&[rel_in("Bobs-v2.0.0", false, "bob/mods")])),
        ("repos/ModworksDCT/DCT-Mods/", list(&[rel("LongerCables-v2.0.0", false)])),
        ("repos/amy/mods/", cool_2.clone()),
    ];
    let with_index = |text: Option<String>| FakeNet::new(&lists.iter().cloned().chain(text.map(|t| (INDEX, t))).collect::<Vec<_>>());
    const OLD_LISTS: &str = "LongerCables=1.0.0 Cool=1.0.0 Bobs=1.0.0";
    let via = with_index(Some(full_index(ago(20))));
    let indexed = Releases::new(&at("index1"), via.clone(), None);
    ok(names(indexed.mods(true).unwrap()) == OLD_LISTS && indexed.modkit(true).unwrap().is_some_and(|k| k.version == "0.6.1") && via.api() == 0
        && via.with(|s| s.urls.iter().filter(|u| u.contains("index.json")).count()) == 1, "index: loaded once for all lists, without an API request, and checked like an answer from GitHub");
    via.with(|s| s.down = true);
    ok(names(Releases::new(&at("index1"), via, None).mods(true).unwrap()) == OLD_LISTS, "index: its lists are still there without a connection");
    let limited = with_index(Some(full_index(ago(20))));
    limited.with(|s| s.reset = Some(Utc::now() + Span::minutes(20)));
    let under = Releases::new(&at("index2"), limited, None);
    ok(under.mods(true).unwrap().missing.is_empty() && under.problem().is_empty(), "index: works while GitHub's limit is used up");
    let with = |dir: &str, text: Option<String>| {
        let net = with_index(text);
        (names(Releases::new(&at(dir), net.clone(), None).mods(true).unwrap()), net.api())
    };
    let direct = ("LongerCables=2.0.0 Cool=2.0.0 Bobs=2.0.0".to_string(), 3);
    ok(with("index3", None) == direct, "index: without one, the projects are asked directly");
    ok(with("index4", Some(index(ago(25 * 60), &[own_1()]))) == direct, "index: one that is more than a day old is not used");
    for hours in [4, 6, 23] {
        ok(with(&format!("index-late{hours}"), Some(full_index(ago(hours * 60)))) == (OLD_LISTS.into(), 0), format!("index: {hours} hours old, because the Action is late: used, without an API request"));
    }
    ok(with("index-late-part", Some(index(ago(300), &[own_1(), bobs_1()]))) == ("LongerCables=1.0.0 Cool=2.0.0 Bobs=1.0.0".into(), 1), "index: 5 hours old and one project missing: only that one is asked directly");
    ok(["<html>", "[]", r#"{"time":"x","repos":{}}"#].iter().enumerate().all(|(i, text)| with(&format!("index{}", i + 5), Some(text.to_string())) == direct), "index: a broken one is not used");
    let part = index(Utc::now(), &[own_1(), ("amy/mods", vec![])]).replace(r#""amy/mods":[]"#, r#""amy/mods":[{"tag_name":"Cool-v1.0.0"}]"#);
    ok(with("index8", Some(part)) == ("LongerCables=1.0.0 Cool=2.0.0 Bobs=2.0.0".into(), 2), "index: only projects that are missing or broken in it are asked directly");
    // The Steam Workshop is listed in the index too.
    let steam = r#""workshop":[{"id":"386","title":"Cat","author":"Kim","summary":"Meow.","subscribers":5,"updated":1798394021},{"id":"../3","title":"Evil"},{"id":"387"},7],"repos""#;
    let steam_net = with_index(Some(full_index(ago(20)).replace(r#""repos""#, steam)));
    let cats = |net: &FakeNet| Releases::new(&at("index-steam"), net.clone(), None).mods(true).unwrap().workshop;
    let cat = cats(&steam_net);
    ok(cat.len() == 1 && cat[0].id == "386" && cat[0].on_steam() && cat[0].author == "Kim" && cat[0].downloads == 5 && cat[0].published.is_some(), "Workshop: listed from the index, broken entries are left out");
    steam_net.with(|s| s.down = true);
    ok(cats(&steam_net).len() == 1 && cats(&with_index(Some(full_index(ago(5))))).len() == 1, "Workshop: the last list stays without a connection, or when the index has none");
    ok(indexed.mods(false).unwrap().workshop.is_empty(), "Workshop: an index without it is fine");
    // Cool 2.0.0 was asked for directly ten minutes ago, the index is 20 minutes old.
    let newer = root.join("index9/cache/amy~mods.json");
    write(&newer, &cool_2);
    set_modified(&newer, ago(10).into());
    ok(with("index9", Some(full_index(ago(20)))) == ("LongerCables=1.0.0 Cool=2.0.0 Bobs=1.0.0".into(), 0), "index: never replaces a newer list");

    // Mods from GitHub
    let store = rels.mods(false).unwrap().mods;
    ok(["LongerCables", "FewerRepairs", "QuickHands", "LongReach", "BetterBots", "SameKindStacking"].iter().all(|i| store.iter().any(|r| r.id == *i)), "catalogue has all six mods");
    let download = |id: &str| rels.download(store.iter().find(|r| r.id == id).unwrap()).unwrap();
    let mods = ModFolder { env: env.clone(), game: game.clone() };
    ok(mods.subscribed().unwrap().is_empty(), "Workshop: nothing subscribed");
    let item = lib.join("steamapps/workshop/content/5458740");
    write(item.join("386/mod.json"), r#"{"id":"Cat","name":"Office Cat","version":"0.3.0","author":"Kim",}"#);
    write(item.join("387/readme.txt"), "no mod.json");
    write(item.join("388/mod.json"), "broken");
    write(item.join("notes/mod.json"), r#"{"id":"X"}"#);
    ok(mods.subscribed().unwrap().iter().map(|m| format!("{} {} {}", m.folder, m.name, m.version)).collect::<Vec<_>>() == ["386 Office Cat 0.3.0"] && !mods.list().unwrap().iter().any(|m| m.id == "Cat"),
        "Workshop: subscribed mods are found, and stay out of the launcher's own list");
    let get = |id: &str| mods.get(id).unwrap();
    for id in ["LongerCables", "FewerRepairs", "SameKindStacking"] {
        mods.install(&download(id), None).unwrap();
    }
    let l = mods.list().unwrap();
    ok(ids(&l) == ["LongerCables", "FewerRepairs", "SameKindStacking"], "mods listed in install order");
    ok(l[0].on && l[1].on && !l[2].on && l[2].changes_code, "code patch mod starts off");
    ok(says(mods.set_on("SameKindStacking", true)).contains("permission") && !get("SameKindStacking").on, "code patch mod needs permission");
    let allow = |id: &str| {
        mods.approve(id).unwrap();
        mods.set_on(id, true).unwrap();
    };
    allow("SameKindStacking");
    let allowed = game.mods().join("code_patches.txt");
    ok(get("SameKindStacking").on && read_lines(&allowed).unwrap().iter().any(|l| l == "SameKindStacking"), "permission turns it on");
    write(&allowed, "# mine\r\nOther # SameKindStacking\r\n  SameKindStacking # tested, works\r\n");
    ok(get("SameKindStacking").approved && get("SameKindStacking").on, "a comment after the id in code_patches.txt is fine");
    mods.approve("SameKindStacking").unwrap();
    ok(read_lines(&allowed).unwrap().len() == 3, "an allowed mod is not listed twice");
    mods.install(&download("SameKindStacking"), None).unwrap();
    ok(!get("SameKindStacking").on && !get("SameKindStacking").approved, "an update of game code asks again");
    ok(read(&allowed).replace('\r', "").trim_end() == "# mine\nOther # SameKindStacking", "other lines in code_patches.txt stay");

    // Copied into the folder by hand, so load_order.txt doesn't know them.
    let copied = game.mods().join("Copied");
    let runs = |id: &str| (get(id).on, get(id).partial);
    write(copied.join("mod.json"), r#"{"id":"Copied","version":"1.0.0"}"#);
    write(copied.join("patches/a.json"), r#"{"patches":[]}"#);
    ok(runs("Copied") == (false, false), "a mod with only code patches does nothing without permission");
    write(copied.join("main.lua"), "");
    ok(runs("Copied") == (true, true), "a mod with Lua code runs without its code patches");
    fs::remove_file(copied.join("main.lua")).unwrap();
    write(copied.join("tweaks/a.json"), "{}");
    ok(runs("Copied") == (true, true), "a mod with changed values runs without its code patches");
    mods.set_on("Copied", false).unwrap();
    ok(runs("Copied") == (false, false), "it can be turned off completely");
    ok(says(mods.set_on("Copied", true)).contains("permission"), "turning it on again needs permission");
    allow("Copied");
    ok(runs("Copied") == (true, false), "with permission everything runs");
    fs::remove_dir_all(copied.join("tweaks")).unwrap();
    write(copied.join("parts/a.json"), r#"{"parts":[]}"#);
    write(&allowed, "");
    ok(runs("Copied") == (true, true) && get("Copied").has_parts, "a mod with new parts runs without its code patches");
    mods.approve("Copied").unwrap();
    let parts_zip = zips.of_dir(&copied);
    let info = mods.inspect(&parts_zip).unwrap();
    let m = mods.install(&parts_zip, None).unwrap();
    ok(info.has_parts && info.changes_code && m.on && m.partial && !m.approved, "an update keeps new parts on, only the code patches need permission again");
    mods.set_on("Copied", false).unwrap();
    ok(!mods.install(&parts_zip, None).unwrap().on, "an update does not turn a mod on that was off");
    mods.remove("Copied").unwrap();
    ok(!mods.install(&parts_zip, None).unwrap().on, "a new mod with code patches still starts off");
    mods.remove("Copied").unwrap();
    mods.set_on("FewerRepairs", false).unwrap();
    let order = order_file(&game);
    ok(read_lines(&order).unwrap().iter().any(|l| l == "-FewerRepairs") && !get("FewerRepairs").on, "turning a mod off");
    let move_up = |id: &str| {
        let mut all = usable_ids(&mods.list().unwrap());
        let i = all.iter().position(|x| x == id).unwrap();
        all.swap(i, i - 1);
        mods.apply(&BTreeMap::new(), Some(&all)).unwrap();
    };
    move_up("FewerRepairs");
    let top = mods.list().unwrap().remove(0);
    ok(top.id == "FewerRepairs" && !top.on, "moving up keeps the mod off");
    ok(while_running(|| mods.remove("LongerCables")).starts_with("Close") && mods.list().unwrap().len() == 3, "no changes while the game runs");

    // ZIP files
    let cables = game.mods().join("LongerCables");
    write(cables.join("config.json"), r#"{"mine":1}"#);
    mods.install(&zips.make("u.zip", &[("LongerCables/mod.json", r#"{"version":"9.0.0"}"#), ("LongerCables/config.json", "{}"), ("LongerCables/main.lua", "")]), None).unwrap();
    ok(get("LongerCables").version == "9.0.0" && get("LongerCables").on && read(cables.join("config.json")).contains("mine"), "update keeps config.json");
    ok(!cables.join("tweaks").exists() && has_dir(env.removed_dir(), |d| name_of(d).starts_with("LongerCables-")), "update keeps a copy of the old version");
    let evil = zips.make("e.zip", &[("X/mod.json", "{}"), ("X/../../../evil.txt", "x")]);
    ok(says(mods.install(&evil, None)).contains("unsafe") && !game.mods().join("X").exists() && !all_files(root).iter().any(|f| name_of(f) == "evil.txt"), "refuses paths outside the mod");
    let evil = zips.make("e2.zip", &[("X/mod.json", "{}"), ("X/C:\\evil.txt", "x")]);
    ok(says(mods.install(&evil, None)).contains("unsafe") && !Path::new(r"C:\evil.txt").exists(), "refuses paths with a drive");
    ok(says(mods.inspect(&zips.make("n.zip", &[("readme.txt", "")]))).contains("no mod.json"), "refuses a ZIP without a mod");
    ok(says(mods.install(&zips.make("s.zip", &[("FewerRepairs/mod.json", r#"{"version":"6.6.6"}"#)]), Some("Cool"))).contains("instead of Cool") && get("FewerRepairs").version != "6.6.6", "a download can't replace another mod");
    write(root.join("t.zip"), "not a zip");
    ok(says(mods.inspect(&root.join("t.zip"))).contains("not a readable"), "refuses a broken ZIP");
    let whole = zips.make("d.zip", &[("Dmg/mod.json", "{}"), ("Dmg/main.lua", &"some text ".repeat(50))]);
    let mut bytes = fs::read(&whole).unwrap();
    let hit = bytes.windows(12).position(|w| w == b"Dmg/main.lua").unwrap() + 16;
    bytes[hit] ^= 0x55;
    write(root.join("d2.zip"), bytes);
    ok(says(mods.install(&root.join("d2.zip"), None)).contains("damaged") && !game.mods().join("Dmg").exists(), "refuses a ZIP with damaged content");
    ok(says(mods.inspect(&zips.make("i.zip", &[("mod.json", r#"{"id":"../x"}"#)]))).contains("valid id"), "refuses a bad id");
    ok(!has_dir(game.mods(), |d| name_of(d).starts_with('_')), "no leftovers in DCTMods");

    // Comments and unknown lines in load_order.txt
    write(&order, "# mine\r\nNotInstalled\r\n-LongerCables\r\nLongerCables\r\n");
    ok(!get("LongerCables").on, "\"-Id\" wins like in the ModKit");
    mods.set_on("LongerCables", true).unwrap();
    ok(read(&order) == "# mine\r\nNotInstalled\r\nLongerCables\r\n", "keeps comments and other lines");
    write(&order, "# cables\r\nLongerCables\r\n\r\n# repairs\r\n  FewerRepairs\r\n\r\n# not here\r\nNotInstalled\r\n");
    mods.set_on("LongerCables", false).unwrap();
    ok(read(&order) == "# cables\r\n-LongerCables\r\n\r\n# repairs\r\n  FewerRepairs\r\n\r\n# not here\r\nNotInstalled\r\n", "on/off keeps groups, blank lines and indents");
    let mut two = usable_ids(&mods.list().unwrap());
    two.swap(0, 1);
    mods.apply(&BTreeMap::new(), Some(&two)).unwrap();
    ok(read(&order).starts_with("# cables\r\n  FewerRepairs\r\n\r\n# repairs\r\n-LongerCables\r\n\r\n# not here\r\nNotInstalled\r\n") && mods.list().unwrap()[0].id == "FewerRepairs", "moving swaps two mods, comments stay");
    write(&order, "# only one\nLongerCables\n");
    move_up("SameKindStacking");
    ok(read(&order) == "# only one\nLongerCables\nSameKindStacking\nFewerRepairs\n" && ids(&mods.list().unwrap()) == ["LongerCables", "SameKindStacking", "FewerRepairs"], "moving an unlisted mod, keeps line ends");
    write(game.mods().join("Broken/mod.json"), "{ nope");
    ok(!get("Broken").on && get("Broken").blocked, "a broken mod.json is shown, not fatal");

    // Removing
    let kept = mods.remove("LongerCables").unwrap();
    ok(kept.join("mod.json").is_file() && !cables.exists(), "removed mod is kept outside the game");

    // Backups
    let (a, b) = (env.saves_dir().join("a.sav"), env.saves_dir().join("b.sav"));
    write(&b, "new");
    write(&a, "two");
    let first = backups.list().unwrap().pop().unwrap();
    backups.restore(&first.id).unwrap();
    ok(read(&a) == "one" && b.is_file(), "restore brings the old save back, keeps others");
    ok(read(env.backups_dir().join(&backups.list().unwrap()[0].id).join("SaveGames/a.sav")) == "two", "restore backs up the current save first");
    ok(!says(backups.restore(r"..\..\x")).is_empty(), "restore refuses unknown ids");

    // Game log
    write(game.log(), "[2026-12-12 23:11:42.4448620] Console created\nnot ours\n[2026-12-12 23:11:45.0093954] [Lua] [DCTModKit] \nLongerCables on\n\n  QuickHands off\n[2026-12-12 23:11:47.9463130] [Lua] [Other] Hi\n");
    let of_mods = log_lines(&game, true).unwrap();
    ok(of_mods.len() == 3 && of_mods[1] == "LongerCables on" && of_mods[2] == "  QuickHands off", "log of mods keeps messages with several lines");
    ok(log_lines(&game, false).unwrap().len() == 6, "the whole log is shown too");

    // New hardware parts
    let dir = |id: &str| game.mods().join(id);
    let make = |id: &str, more: &str, files: &[(&str, &str)]| {
        write(dir(id).join("mod.json"), format!(r#"{{"id":"{id}","version":"1.0.0"{more}}}"#));
        files.iter().for_each(|(f, x)| write(dir(id).join(f), x));
    };
    // The ModKit on GitHub may be older than 0.3.0, so the test pretends.
    let api = game.modkit().join("Scripts/dctmk/api.lua");
    let api_text = read(&api);
    write(&api, "VERSION = \"0.3.0\"");
    make("PartsA", r#","min_modkit":"0.3.0""#, &[("parts/a.json", r#"{"parts":[]}"#)]);
    ok(get("PartsA").has_parts && get("PartsA").in_saves(), "parts: a mod with parts/*.json is known");
    mods.remove("PartsA").unwrap();
    make("Future", r#","min_modkit":"0.4.0""#, &[("main.lua", "")]);
    ok(get("Future").blocked && get("Future").problem.contains("0.4.0") && says(mods.set_on("Future", true)).contains("can't be turned on"), "a mod for a newer ModKit is blocked and says why");
    mods.remove("Future").unwrap();

    // New buildables (ModKit 0.6.0)
    write(&api, "VERSION = \"0.6.0\"");
    make("BuildA", r#","min_modkit":"0.6.0""#, &[("buildables/a.json", r#"{"buildables":[]}"#)]);
    let m = get("BuildA");
    ok(m.has_buildables && m.in_saves() && !m.has_parts && m.min_modkit == "0.6.0", "buildables: a mod with buildables/*.json is known");
    // Without the mod, a save loses the buildables, so an update with code patches keeps it on like a mod with parts.
    write(dir("BuildA").join("patches/a.json"), r#"{"patches":[]}"#);
    let build_zip = zips.of_dir(&dir("BuildA"));
    let info = mods.inspect(&build_zip).unwrap();
    let m = mods.install(&build_zip, None).unwrap();
    ok(info.has_buildables && info.in_saves() && info.changes_code && m.on && m.partial, "buildables: an update keeps the mod on, only the code patches wait");
    mods.remove("BuildA").unwrap();
    write(&api, api_text);

    // Mod settings
    let conf = dir("SetMod").join("config.json");
    let manifest = |s: &str| write(dir("SetMod").join("mod.json"), format!(r#"{{ "id": "SetMod", "name": "Set Mod", "version": "1.0.0", "settings": {s} }}"#));
    let save_all = |json: &str| mods.save_settings("SetMod", serde_json::from_str::<Value>(json).unwrap().as_object().unwrap(), "en");
    let save = |json: &str| says(save_all(json));
    let setting = |key: &str, lang: &str| -> Setting { mods.settings("SetMod", lang).unwrap().into_iter().find(|s| s.key == key).unwrap() };
    manifest(r#"
        [ { "key": "lang", "type": "choice", "default": "auto", "label": { "en": "Language", "de": "Sprache" }, "options": [ { "value": "auto", "label": { "en": "Like the game", "de": "Wie im Spiel" } }, "de", "en" ] },
          { "key": "cable_values.ShelfLaneWidth", "type": "number", "default": 25, "min": 20, "max": 25, "step": 0.1, "unit": "cm", "label": "Lane" },
          { "key": "stacking", "type": "bool", "default": true },
          { "key": "up", "type": "key", "default": "PAGE_UP" },
          { "key": "bad1", "type": "number", "default": 5 }, { "key": "bad2", "type": "number", "default": 9, "min": 1, "max": 5 },
          { "key": "../x", "type": "bool", "default": true }, { "key": "stacking", "type": "bool", "default": false }, 7 ]
        "#);
    let shipped = "{\n  // keep me\n  \"stacking\": true, // and me\n  \"cable_values\": { \"ShelfLaneWidth\": 40, \"BundleGap\": 0 },\n  \"lang\": \"auto\",\n  \"dev\": false,\n}\n";
    write(&conf, shipped);
    ok(get("SetMod").has_settings && mods.settings("SetMod", "en").unwrap().len() == 4, "settings: shows the valid ones only, dev stays hidden");
    ok(setting("lang", "de").label == "Sprache" && setting("lang", "de").options[0].1 == "Wie im Spiel" && setting("lang", "fr").label == "Language", "settings: texts in two languages, English as fallback");
    let lane = setting("cable_values.ShelfLaneWidth", "en");
    ok(lane.not_allowed == "40" && lane.current == Val::Num(25.0), "settings: names a value above the maximum");
    ok(lane.snap(22.349) == 22.3 && lane.snap(99.0) == 25.0 && lane.snap(-1.0) == 20.0, "settings: a typed number goes to the nearest allowed one");
    for bad in [r#"{"cable_values.ShelfLaneWidth":25.1}"#, r#"{"cable_values.ShelfLaneWidth":22.55}"#, r#"{"cable_values.ShelfLaneWidth":"25"}"#, r#"{"lang":"fr"}"#, r#"{"stacking":1}"#, r#"{"up":"NOKEY"}"#, r#"{"dev":true}"#] {
        ok(!save(bad).is_empty() && read(&conf) == shipped, format!("settings: refuses {bad}"));
    }
    ok(save(r#"{"cable_values.ShelfLaneWidth":22.3,"lang":"de","stacking":true,"up":"PAGE_UP"}"#).is_empty() && read(&conf) == shipped.replace("40", "22.3").replace("\"auto\"", "\"de\""), "settings: saves and keeps comments, order and other values");
    ok(save(r#"{"up":"F6"}"#).is_empty() && setting("up", "en").current == Val::Text("F6".into()) && read(&conf).contains("// keep me"), "settings: adds a missing value");
    fs::remove_file(&conf).unwrap();
    ok(save(r#"{"cable_values.ShelfLaneWidth":21}"#).is_empty() && setting("cable_values.ShelfLaneWidth", "en").current == Val::Num(21.0) && !read(&conf).contains("21.0"), "settings: creates config.json");
    write(&conf, "{ oops");
    ok(says(mods.settings("SetMod", "en")).contains("config.json") && !save(r#"{"stacking":false}"#).is_empty() && read(&conf) == "{ oops", "settings: leaves a broken config.json alone");
    write(&conf, shipped);
    ok(while_running(|| save_all(r#"{"stacking":false}"#)).starts_with("Close") && read(&conf) == shipped, "settings: refuses while the game runs");
    manifest("\"x\"");
    ok(!get("SetMod").has_settings && get("SetMod").problem.is_empty(), "settings: a wrong list does not break the mod");
    fs::remove_dir_all(dir("SetMod")).unwrap();

    // MajinBarx's own repos
    ok(sources(r#"[{"repo":"majinbarx/Extra","author":"Nobody","mods":["X"]},{"repo":"eve/mods","author":"MajinBarx","mods":["Y"]}]"#) == [s("majinbarx/Extra", "MajinBarx", false), s("eve/mods", "eve", true)], "own repos count as own mods, and nobody else can use the name");

    // ModworksDCT is MajinBarx's second account: repos may move there with a GitHub transfer
    let old_own = Source::new(OWN, "MajinBarx");
    let one = parse(&[rel_in("A-v1.0.0", false, "ModworksDCT/DCT-Mods")], &old_own);
    ok(one.len() == 1 && !one[0].community && one[0].author == "MajinBarx", "moved repo: a download from ModworksDCT for MajinBarx/DCT-Mods is taken");
    ok(parse(&[rel_in("A-v1.0.0", false, "eve/DCT-Mods"), rel_in("B-v1.0.0", false, "ModworksDCT/Other")], &old_own).is_empty(), "moved repo: a download from a third account or another repo is refused");
    let amy = Source { mods: Some(vec!["A".into()]), ..Source::new("amy/mods", "Amy") };
    ok(parse(&[rel("A-v1.0.0", false)], &Source::new("ModworksDCT/DCT-Mods", "MajinBarx")).len() == 1 && parse(&[rel_in("A-v1.0.0", false, "ModworksDCT/mods")], &amy).is_empty(), "moved repo: works both ways between the own accounts, never for community repos");
    ok(sources(r#"[{"repo":"ModworksDCT/DCT-OutdoorArea","author":"Nobody","mods":["OutdoorArea"]}]"#) == [s("ModworksDCT/DCT-OutdoorArea", "MajinBarx", false)], "moved repo: ModworksDCT counts as own, not as community");
    ok(old_own.holds("https://github.com/ModworksDCT/DCT-Mods/releases/tag/A-v1.0.0", "") && !old_own.holds("https://github.com/eve/DCT-Mods/releases/tag/A-v1.0.0", ""), "moved repo: the release page opens");
    let moved = FakeNet::new(&[
        ("ModworksDCT/DCT-Mods/main/sources.json", r#"[{"repo":"amy/mods","author":"Amy","mods":["Cool"]}]"#.into()),
        ("repos/ModworksDCT/DCT-Mods/", list(&[rel_in("LongerCables-v1.0.0", false, "ModworksDCT/DCT-Mods")])),
        ("repos/amy/mods/", list(&[rel_in("Cool-v1.0.0", false, "amy/mods")])),
    ]);
    let all = Releases::new(&at("moved"), moved, None).mods(true).unwrap().mods;
    ok(all.iter().map(|m| (m.id.as_str(), m.community)).collect::<Vec<_>>() == [("LongerCables", false), ("Cool", true)], "moved repo: list and releases are found under ModworksDCT when the old address is gone");

    // What's new
    ok(releases::changes("Text.\n\n**New in 0.2.0**\n\n- One thing that\n  goes on.\n- `Two` in [a file](https://x.y)\n\nStack them.\n**Fixed**\n- Three\n\n## Install\n- no\n") == ["- One thing that goes on.", "- Two in a file", "- Three"], "news: takes the changes, not the rest");
    ok(releases::changes("Text.\n\nUpdate;\n\nNow with repeaters.\n") == ["Now with repeaters."] && releases::changes("A mod.\n\n**Status:** new and tested.\n- x").is_empty(), "news: a plain title works, a text without changes gives nothing");
    let note = |version: &str, body: &str, pre: bool| {
        let mut r = rel(&format!("A-v{version}"), pre);
        r["body"] = body.into();
        r
    };
    let one = parse(&[note("2.0.0", "**New**\n- c", true), note("1.9.0", "**New**\n- a", false), note("1.10.0", "**New**\n- b", false)], &Source::own()).remove(0);
    ok(one.version == "1.10.0" && one.news.len() == 2 && one.news[0].version == "1.10.0" && one.news[0].lines == ["- b"] && one.news[1].version == "1.9.0", "news: all versions up to the offered one, newest first");
    let mut dated = note("1.1.0", "**New**\n- b", false);
    dated["published_at"] = "2026-12-14T10:00:00Z".into();
    let day = Utc.with_ymd_and_hms(2026, 12, 14, 10, 0, 0).unwrap();
    let n = parse(&[dated, note("1.0.0", "**New**\n- a", true)], &Source::own()).remove(0).news;
    ok(n[0].version == "1.1.0" && !n[0].experimental && n[0].published == Some(day) && n[1].experimental && n[1].published.is_none(), "news: each version knows when it came out and whether it is experimental");

    // Going back to an older version
    let older = |id: &str| mods.older(&mods.list().unwrap()).unwrap().remove(id).map(|o| o.0);
    let b1 = zips.make("b1.zip", &[("Backy/mod.json", r#"{"version":"1.0.0"}"#), ("Backy/main.lua", "one")]);
    let b2 = zips.make("b2.zip", &[("Backy/mod.json", r#"{"version":"1.1.0"}"#), ("Backy/main.lua", "two"), ("Backy/patches/a.json", r#"{"patches":[]}"#)]);
    let b3 = zips.make("b3.zip", &[("Backy/mod.json", r#"{"version":"1.2.0"}"#), ("Backy/main.lua", "three")]);
    let backy = dir("Backy");
    mods.install(&b1, None).unwrap();
    write(backy.join("config.json"), r#"{"old":1}"#);
    ok(older("Backy").is_none(), "back: nothing to go back to at first");
    mods.install(&b2, None).unwrap();
    write(backy.join("config.json"), r#"{"new":1}"#);
    allow("Backy");
    ok(older("Backy").as_deref() == Some("1.0.0"), "back: offers the version before the update");
    ok(while_running(|| mods.go_back("Backy")).starts_with("Close"), "back: not while the game runs");
    let m = mods.go_back("Backy").unwrap();
    ok(m.version == "1.0.0" && m.on && !m.changes_code && read(backy.join("main.lua")) == "one" && read(backy.join("config.json")).contains("old"), "back: brings files and settings of that version");
    ok(older("Backy").is_none() && has_dir(env.removed_dir(), |d| name_of(d).starts_with("Backy-") && d.join("main.lua").is_file() && read(d.join("main.lua")) == "two"), "back: a newer version is kept, but not offered as older");
    mods.install(&b2, None).unwrap();
    allow("Backy");
    mods.install(&b3, None).unwrap();
    let m = mods.go_back("Backy").unwrap();
    ok(m.version == "1.1.0" && !m.on && !m.approved, "back: game code needs permission again");

    // How the last game went
    let report = Report { env: &env, game: &game };
    let last = || report.last(&mods.list().unwrap()).unwrap();
    make("Good", r#","name":"Good Mod""#, &[]);
    let write_log = |text: String| {
        write(game.log(), text);
        set_modified(&game.log(), SystemTime::now() + Duration::from_secs(5));
    };
    fs::remove_file(game.log()).unwrap();
    ok(last().is_none(), "report: nothing before the first game");
    let begin = (Local::now() - Span::minutes(1)).format("%Y-%m-%d %H:%M:%S").to_string();
    let l = |text: &str| format!("[{begin}.1234567] {text}\n");
    let k = |text: &str| l(&format!("[Lua] [DCTModKit] {text}"));
    let path_error = format!("ERROR: deliveries: {}/DCTMods/a.lua C:\\Users\\Jane Doe\\x", game.root.display().to_string().replace('\\', "/"));
    write_log([l("UE4SS - v4.0.0"), k("ERROR: [Good] from an earlier load"), k("DCT ModKit 0.4.0 starting, mods folder: x"), l("FArchiveState::ArIsError = 0x29"),
        k("ERROR: [Good] main.lua: line 4\nstack one\nstack two"), k("ERROR: [Good] timer: oops"), k("ERROR: [Good] timer: oops"), k("loaded Good 1.0.0 (0 tweaks)"),
        k("ERROR: mod 'Good' failed in event 'x': bad"), k("ERROR: mod 'Gone' not loaded: x"), k("WARN: [Good] wants to change game code"), k("[Good] my own error"), k(&path_error)].concat());
    let ran = last().unwrap();
    ok(!ran.crashed && ran.errors.len() == 2 && ran.errors[0].id == "Good" && ran.errors[0].name == "Good Mod"
        && ran.errors[0].messages == ["main.lua: line 4\nstack one\nstack two", "timer: oops (x2)", "mod 'Good' failed in event 'x': bad"] && ran.errors[1].id.is_empty() && ran.errors[1].messages.len() == 1,
        "report: errors since the last start, per mod, equal ones once, nothing about mods that are gone");
    let text = || report.text("9.9.9", &mods.list().unwrap()).unwrap();
    let sent = text();
    ok(["- Good 1.0.0\n", "Backy 1.1.0 (off)", "(x2)", "deliveries: DCTMods/a.lua <user>\\x"].iter().all(|x| sent.contains(x)) && !sent.contains("Jane") && !sent.contains(&game.root.display().to_string()), "report: text with mods and errors, without private folders");
    lang::choose("de");
    ok(text() == sent, "report: always in English");
    lang::choose("en");
    let crash = root.join("Crashes/UECC-Windows-1");
    write(crash.join("CrashContext.runtime-xml"), "<CrashType>Ensure</CrashType>");
    ok(!last().unwrap().crashed, "report: an ensure is no crash");
    write(crash.join("CrashContext.runtime-xml"), "<CrashType>GPUCrash</CrashType>");
    ok(last().unwrap().crashed, "report: sees a crash after the start");
    if cfg!(windows) {
        launcher::win::set_created(&crash, ago(24 * 60).into()).unwrap();
        ok(!last().unwrap().crashed, "report: an older crash does not count");
    }
    set_modified(&game.log(), SystemTime::now() - Duration::from_secs(3));
    mods.install(&zips.make("g2.zip", &[("Good/mod.json", r#"{"id":"Good","version":"1.1.0"}"#)]), None).unwrap();
    ok(last().unwrap().errors.iter().all(|e| e.id != "Good"), "report: old errors are gone after an update");
    write_log(l("UE4SS - v4.0.0"));
    ok(last().is_none(), "report: a game without the ModKit has none");

    // Removing everything and bringing it back
    let resets = Resets { env: env.clone(), backups: backups.clone() };
    let foreign = game.lua_mods().join("Foreign/main.lua");
    write(&foreign, "x");
    let mut p = foreign.metadata().unwrap().permissions();
    p.set_readonly(true);
    fs::set_permissions(&foreign, p).unwrap();
    let before = (tree(&game.root), tree(&env.saves_dir()), backups.list().unwrap().len(), mods.list().unwrap().len());
    let listed = || resets.list(&game).unwrap();
    ok(while_running(|| resets.create(&game)).starts_with("Close") && tree(&game.root) == before.0, "reset: not while the game runs");
    ok(while_mcp(|| resets.create(&game)).starts_with("An AI assistant") && tree(&game.root) == before.0, "reset: not while an AI assistant uses the ModKit");
    #[cfg(windows)]
    {
        let _open = in_use(&game.mods_txt());
        ok(matches!(resets.create(&game), Err(Error::Io(_))) && listed().is_empty() && !has_dir(env.resets_dir(), |_| true), "reset: a file in use stops it");
    }
    ok(tree(&game.root) == before.0, "reset: and then nothing is changed");
    ok(resets.create(&game).unwrap() && all_files(&game.root) == [exe.clone()] && !game.mods().exists() && !game.ue4ss().exists(), "reset: only the game is left");
    ok(tree(&env.saves_dir()) == before.1 && backups.list().unwrap().len() == before.2 + if cfg!(windows) { 2 } else { 1 }, "reset: saves stay and are backed up");
    ok(ue_state() == State::Missing && kit_state() == State::Missing && mods.list().unwrap().is_empty() && says(resets.create(&game)).starts_with("There are no"), "reset: nothing left to remove");
    ok(listed().len() == 1 && listed()[0].mods == before.3 && resets.list(&Game::new(root)).unwrap().is_empty(), "reset: can be undone, only for this game folder");
    install().unwrap();
    mods.install(&b1, None).unwrap();
    resets.restore(&game, &listed()[0].id).unwrap();
    ok(tree(&game.root) == before.0, "reset: everything comes back exactly as it was");
    ok(listed().is_empty() && has_dir(env.resets_dir(), |d| name_of(d).ends_with(" replaced") && d.join("DCTMods/Backy/mod.json").is_file()), "reset: what was installed in between is kept");
    writable(&foreign);
    fs::remove_dir_all(foreign.parent().unwrap()).unwrap();
    ["Backy", "Good"].iter().for_each(|id| drop(mods.remove(id).unwrap()));

    // Helper scripts in tools/ stay out of the game
    mods.install(&zips.make("tools.zip", &[("Tooly/mod.json", r#"{"id":"Tooly","version":"1.0.0"}"#), ("Tooly/main.lua", ""), ("Tooly/Tools/build.ps1", "x"), ("Tooly/tools/a/b.js", "x"), ("Tooly/toolsx/keep.txt", "x"), ("Tooly/src/tools/keep.txt", "x")]), None).unwrap();
    let t = dir("Tooly");
    ok(!t.join("Tools").exists() && ["toolsx/keep.txt", "src/tools/keep.txt", "main.lua"].iter().all(|f| t.join(f).is_file()), "install: leaves out tools/, keeps everything else");
    mods.remove("Tooly").unwrap();

    // Profiles
    let profiles = Profiles { mods: mods.clone(), backups: backups.clone() };
    let pfile = profiles.file();
    let plist = || profiles.list(&mods.list().unwrap()).unwrap();
    let profile = |name: &str| -> ProfileInfo { plist().unwrap().all.into_iter().find(|p| p.name == name).unwrap() };
    let switch = |name: &str| profiles.switch(&profile(name).id).unwrap();
    let conf = |id: &str| fs::read_to_string(dir(id).join("config.json")).unwrap_or("none".into());
    let set_conf = |id: &str, text: &str| write(dir(id).join("config.json"), text);
    let ons = || mods.list().unwrap().iter().filter(|m| m.on && m.id.starts_with('P')).map(|m| m.id.clone()).collect::<Vec<_>>().join(",");
    let without_list = || tree(&game.mods()).into_iter().filter(|l| !l.starts_with("profiles.json")).collect::<Vec<_>>();
    make("PA", "", &[("main.lua", "")]);
    make("PB", "", &[("main.lua", "")]);
    make("PParts", "", &[("parts/a.json", "{}")]);
    make("PCode", "", &[("patches/a.json", "{}"), ("main.lua", "")]);
    mods.approve("PCode").unwrap();
    write(&order, "# my group\nPB\nPA\nPParts\n-PCode\n");
    set_conf("PA", "{ // mine\n \"speed\": 1 }");
    ok(plist().is_none() && !pfile.exists(), "profiles: none at first");
    let solo = without_list();
    ok(while_running(|| profiles.create("Co-op", false)).starts_with("Close") && without_list() == solo, "profiles: not while the game runs");
    ok(says(profiles.create("  ", false)).starts_with("Give") && says(profiles.create("default", false)).starts_with("There is already") && says(profiles.create(&"x".repeat(41), false)).contains("40") && !pfile.exists(), "profiles: names are checked");
    let c = profiles.create(" Co-op ", false).unwrap();
    ok(c.name == "Co-op" && !c.saved && c.ask.is_empty(), "profiles: the first one");
    let p = plist().unwrap();
    ok(p.active == "2" && p.all.iter().map(|p| p.name.as_str()).collect::<Vec<_>>() == ["Default", "Co-op"], "profiles: what was there becomes Default");
    ok(without_list() == solo, "profiles: a copy changes nothing in the game");
    mods.set_on("PA", false).unwrap();
    mods.set_on("PCode", true).unwrap();
    move_up("PA");
    set_conf("PA", r#"{"speed":9}"#);
    set_conf("PB", "{}");
    let coop = read(&order);
    let count0 = backups.list().unwrap().len();
    switch("Default");
    ok(without_list() == solo, "profiles: on/off, order, comments and settings come back exactly");
    ok(!switch("Co-op").saved && read(&order) == coop && conf("PA") == r#"{"speed":9}"# && conf("PB") == "{}" && ons() == "PB,PParts,PCode", "profiles: and the other way round");
    ok(backups.list().unwrap().len() == count0, "profiles: no backup if no parts are lost");
    let count_on = || mods.list().unwrap().iter().filter(|m| m.on).count();
    let on_before = count_on();
    ok(profiles.create("Empty", true).unwrap().saved && ons().is_empty() && count_on() == 0 && conf("PA") == r#"{"speed":9}"#, "profiles: can start with all mods off");
    ok(backups.list().unwrap()[0].reason == "Before switching to the profile Empty", "profiles: saves are backed up before parts go off");
    ok(profile("Co-op").loses_parts.is_empty() && profile("Co-op").on == on_before, "profiles: shows how many mods are on");
    make("PNew", "", &[("main.lua", "")]);
    ok(ons() == "PNew", "profiles: a new mod is on where it was added");
    // New game code needs a new permission, in every profile.
    write(&allowed, "# none\n");
    ok(switch("Co-op").ask == ["PCode"] && ons() == "PB,PParts", "profiles: mods without permission and unknown mods stay off");
    ok(!read(&allowed).contains("PCode"), "profiles: never gives a permission");
    ok(profile("Empty").loses_parts == ["PParts"], "profiles: knows which mods with parts would go off");
    write(&order, "PCode\nPB\nPParts\n-PA\n-PNew\n");
    ok(get("PCode").partial && switch("Default").ask.is_empty() && switch("Co-op").ask.is_empty() && get("PCode").partial, "profiles: what ran without its patches does so again");

    // Removed here, installed again elsewhere
    set_conf("PB", r#"{"keep":1}"#);
    switch("Default");
    switch("Co-op");
    mods.remove("PB").unwrap();
    switch("Default");
    make("PB", "", &[("main.lua", "")]);
    switch("Co-op");
    ok(!get("PB").on && conf("PB") == r#"{"keep":1}"#, "profiles: a mod removed in one profile stays off there, its settings are kept");

    // A file in use
    let mid = tree(&game.mods());
    let default = profile("Default").id;
    {
        #[cfg(windows)]
        let _open = in_use(&order);
        // Linux locks no files, so something else is in the way of writing.
        #[cfg(not(windows))]
        fs::create_dir(with_ending(&order, ".tmp")).unwrap();
        ok(matches!(profiles.switch(&default), Err(Error::Io(_))), "profiles: a file in use stops the switch");
        #[cfg(not(windows))]
        fs::remove_dir(with_ending(&order, ".tmp")).unwrap();
    }
    all_files(game.mods()).iter().filter(|f| name_of(f).ends_with(".tmp")).for_each(|f| fs::remove_file(f).unwrap());
    ok(tree(&game.mods()) == mid, "profiles: and then nothing is changed");

    let active = profile("Co-op").id;
    ok(says(profiles.delete(&active)).starts_with("Switch") && says(profiles.rename(&active, "EMPTY")).starts_with("There is already"), "profiles: the active one can't be deleted, names stay unique");
    let mid = without_list();
    profiles.rename(&active, "CO-OP").unwrap();
    profiles.delete(&profile("Empty").id).unwrap();
    ok(without_list() == mid && plist().unwrap().all.iter().map(|p| p.name.as_str()).collect::<Vec<_>>() == ["Default", "CO-OP"], "profiles: rename and delete only touch the list");
    ok(says(profiles.switch("77")).starts_with("This profile"), "profiles: unknown profile");
    for broken in ["{", "null", "[]", r#"{"active":"9","profiles":[]}"#, r#"{"active":"1","profiles":[null]}"#, r#"{"active":"1"}"#] {
        write(&pfile, broken);
        ok(says(profiles.create("X", false)).contains("profiles.json") && read(&pfile) == broken, format!("profiles: a damaged file is named and kept: {broken}"));
    }
    fs::remove_file(&pfile).unwrap();
    ["PA", "PB", "PParts", "PCode", "PNew"].iter().for_each(|id| drop(mods.remove(id).unwrap()));

    // Changes applied in one go
    let lua = [("main.lua", "")];
    make("QA", "", &lua);
    make("QB", r#","requires":{"QA":"1.0.0","bad id":""},"multiplayer":"any""#, &[("main.lua", ""), ("parts/a.json", "{}")]);
    make("QC", r#","settings":[{"key":"speed","type":"number","default":1,"min":1,"max":5}]"#, &[("main.lua", ""), ("config.json", r#"{"speed":3}"#)]);
    write(&order, format!("# mine\r\n{}", read(&order)));
    ok(get("QB").every_player && get("QB").requires == [("QA".into(), "1.0.0".into())] && !get("QA").every_player, "mod.json: requires and multiplayer are read");
    make("QD", r#","coop":"not_supported""#, &lua);
    make("QE", r#","coop":"testing""#, &lua);
    make("QF", r#","coop":5"#, &lua);
    ok(get("QD").coop == Some(Coop::NotSupported) && get("QE").coop == Some(Coop::Testing) && get("QF").coop.is_none() && !get("QF").blocked && get("QA").coop.is_none(), "mod.json: the co-op state is read, anything else is ignored");
    ok(mods::requires_of(&json!({"requires": {"QA": "", "QX": " "}})) == [("QA".into(), String::new()), ("QX".into(), String::new())], "mod.json: an empty version in requires means any version");
    let now = || usable_ids(&mods.list().unwrap());
    let wanted = || ["QC", "QB", "QA"].map(String::from).into_iter().chain(now().into_iter().filter(|i| !["QA", "QB", "QC"].contains(&i.as_str()))).collect::<Vec<_>>();
    let before = read(&order);
    ok(says(mods.apply(&BTreeMap::new(), Some(&wanted()[1..]))).contains("changed") && read(&order) == before, "apply: refuses an order that misses a mod");
    make("QP", "", &[("main.lua", ""), ("patches/a.json", "{}")]);
    mods.set_on("QP", false).unwrap();
    ok(says(mods.apply(&on([("QA", false), ("QP", true)]), None)).contains("permission") && get("QA").on, "apply: checks permissions before writing anything");
    mods.remove("QP").unwrap();
    let want = wanted();
    ok(ids(&mods.goes_off_from_saves(&on([("QB", false), ("QA", false)])).unwrap()) == ["QB"], "apply: knows which mods take something out of the saves");
    mods.apply(&on([("QA", false)]), Some(&want)).unwrap();
    ok(now() == want && !get("QA").on && read(&order).starts_with("# mine\r\n"), "apply: order and on/off in one step, comments stay");
    mods.apply(&on([("QA", true)]), None).unwrap();

    // Profile codes
    let code = profiles.code("").unwrap();
    ok(code.starts_with("MRL1-") && !code.to_lowercase().contains(&root.display().to_string().to_lowercase()) && code.len() < 2000, format!("profile code: short and without paths: {}", code.len()));
    set_conf("QC", r#"{"speed":5}"#);
    mods.apply(&on([("QA", false)]), None).unwrap();
    let qa = mods.remove("QA").unwrap();
    let i = profiles.import(&format!(" {}\r\n{}", &code[..20], &code[20..])).unwrap();
    ok(i.name == "Default 2" && i.missing.len() == 1 && i.missing[0].id == "QA" && i.missing[0].on && i.missing[0].version.as_deref() == Some("1.0.0"), "profile code: makes a profile and names missing mods");
    ok(conf("QC").contains('3') && now() == want.iter().filter(|i| *i != "QA").cloned().collect::<Vec<_>>(), "profile code: settings and order come along");
    ok(plist().unwrap().all.len() == 2, "profile code: the old mods are kept as a profile");
    ok(says(profiles.import("hello")).contains("MRL1-") && says(profiles.import("MRL1-abc")).contains("not complete") && plist().unwrap().all.len() == 2, "profile code: refuses text that is not a code");
    ok(profiles.code("1").unwrap().starts_with("MRL1-"), "profile code: also for a profile that is not active");
    fs::remove_file(&pfile).unwrap();
    // Written by the C# launcher 1.0.4.
    let old = profiles.import(include_str!("code-1.0.4.txt")).unwrap();
    ok(old.name == "Solo Ä" && old.missing.iter().map(|m| (m.id.as_str(), m.on)).collect::<Vec<_>>() == [("Gone", true)] && conf("QC").contains('4') && now()[..2] == ["QB", "QC"], "profile code: codes of 1.0.4 still work");
    fs::remove_file(&pfile).unwrap();
    copy_dir(&qa, &dir("QA")).unwrap();
    fs::remove_dir_all(qa).unwrap();
    ["QA", "QB", "QC"].iter().for_each(|id| drop(mods.remove(id).unwrap()));

    // Daily backup and options
    ok(backups.daily().unwrap().is_none(), "daily backup: not when there is one from today");
    let other = Arc::new(env_at(root, "opt", "docs2"));
    let fresh = Backups { env: other.clone() };
    ok(fresh.daily().unwrap().is_some_and(|b| b.reason == "Daily backup") && fresh.daily().unwrap().is_none(), "daily backup: once a day");
    ok(Options::load(&other) == Options { daily_backup: true, close_on_play: false }, "options: defaults");
    let chosen = Options { daily_backup: false, close_on_play: true };
    chosen.save(&other).unwrap();
    ok(Options::load(&other) == chosen, "options: are remembered");
    write(root.join("opt/options.json"), r#"{"dailyBackup": false, "closeOnPlay": true}"#);
    ok(Options::load(&other) == chosen, "options: the file of 1.0.4 is read");
    write(root.join("opt/options.json"), "{oops");
    ok(Options::load(&other) == Options::default(), "options: a broken file means defaults");

    // Release data: downloads, date and game build
    let file = |name: &str, count: i32| json!({"name": name, "size": 1, "download_count": count, "digest": format!("sha256:{}", "a".repeat(64)), "browser_download_url": "https://github.com/MajinBarx/DCT-Mods/releases/download/x"});
    let with_body = |body: &str| parse(&[
        json!({"tag_name": "X-v1.1.0", "published_at": "2026-12-14T10:00:00Z", "body": body, "assets": [file("X-v1.1.0.zip", 7), file("X-v1.1.0-src.zip", 100)]}),
        json!({"tag_name": "X-v1.0.0", "published_at": "2026-12-01T10:00:00Z", "body": "Old.", "assets": [file("X-v1.0.0.zip", 5)]}),
        json!({"tag_name": "Y-v1.0.0", "body": "Tested with game build 1234", "assets": [file("Y-v1.0.0.zip", 3)]})], &Source::own());
    const BODY: &str = "New stuff.\n\n**Game build:** 27393617, 27400000\n\n## New\n- faster\n- Game build: 27393617";
    let xy = with_body(BODY);
    ok(xy[0].version == "1.1.0" && xy[0].downloads == 12 && xy[0].summary == "New stuff." && xy[0].builds == ["27393617", "27400000"] && xy[0].published == Some(day), "releases: downloads of all versions, date and game builds");
    ok(xy[0].news[0].lines == ["- faster"] && xy[1].downloads == 3 && xy[1].summary.is_empty() && xy[1].builds == ["1234"], "releases: the build line is not part of the text");
    let coop_of = |line: &str| with_body(&BODY.replace("New stuff.", &format!("New stuff.\n{line}")))[0].coop;
    ok(["Co-op: working", "**Co-op:** works", "- coop: Supported."].iter().all(|l| coop_of(l) == Some(Coop::Working)) && ["Co-op: testing", "Co-op: in testing"].iter().all(|l| coop_of(l) == Some(Coop::Testing))
        && ["Co-op: not supported", "**Co-op: not_supported**", "Co-op: unsupported"].iter().all(|l| coop_of(l) == Some(Coop::NotSupported)), "co-op: the three states are read from a line of the release text");
    ok(["", "Co-op: every player needs this mod", "Tested in co-op.", "Co-op: update together", "Co-op works", "Co-op:"].iter().all(|l| coop_of(l).is_none()), "co-op: other sentences about it say nothing");
    let x = with_body(&BODY.replace("New stuff.", "Co-op: working\nNew stuff.").replace("- faster", "- faster\n- Co-op: working")).remove(0);
    ok(x.summary == "New stuff." && x.coop == Some(Coop::Working) && x.news[0].lines == ["- faster"], "co-op: the line is not part of the text");
    ok(game.build().is_empty(), "game build: empty without Steam's file");
    write(lib.join("steamapps/appmanifest_5458740.acf"), "\"AppState\"\n{\n\t\"appid\"\t\t\"5458740\"\n\t\"buildid\"\t\t\"27393617\"\n}\n");
    ok(game.build() == "27393617", "game build: read from Steam's appmanifest");
    fs::remove_file(lib.join("steamapps/appmanifest_5458740.acf")).unwrap();

    // ModUplink: what is checked and changed around an upload. Steam itself is never asked.
    let up = root.join("up/Rack");
    const MANIFEST: &str = "{\n  // my mod\n  \"name\": \"Rack\",\n  \"tags\": [\"Decor\", \"QoL\", \"v1\"],\n}";
    write(up.join("mod.json"), MANIFEST);
    write(up.join("Content/a.PAK"), "12345");
    write(up.join("Thumbs.db"), "x");
    let f = uplink::read_folder(&up).unwrap();
    ok(f.name == "Rack" && f.tags == ["Decor", "QoL"] && f.item == 0 && f.files == 2, "uplink: reads the folder of a mod");
    let mut u = Upload { folder: up.clone(), item: None, title: "é".repeat(64), text: "d".repeat(8000), tags: vec![], visibility: Visibility::Private, preview: None, note: String::new() };
    ok(says(uplink::check(&u)).is_empty() && !says(uplink::check(&Upload { title: "é".repeat(65), ..u.clone() })).is_empty() && !says(uplink::check(&Upload { title: " ".into(), ..u.clone() })).is_empty()
        && !says(uplink::check(&Upload { text: "d".repeat(8001), ..u.clone() })).is_empty() && !says(uplink::check(&Upload { note: "\0".into(), ..u.clone() })).is_empty(), "uplink: the limits of Steam");
    uplink::save_item(&up, u64::MAX).unwrap();
    ok(read(up.join("mod.json")).contains("// my mod") && read(up.join("mod.json")).contains(&format!("\"{}\"", u64::MAX)) && uplink::read_folder(&up).unwrap().item == u64::MAX, "uplink: the number is saved, comments stay");
    write(root.join("up/Zebra/mod.json"), r#"{"name":"a mod"}"#);
    fs::create_dir_all(root.join("up/no mod")).unwrap();
    let local = uplink::locals(&root.join("up"));
    ok(local.iter().map(|m| m.name.as_str()).collect::<Vec<_>>() == ["a mod", "Rack"] && local[1].item == u64::MAX && uplink::locals(&root.join("nope")).is_empty(), "uplink: finds the packed mods on this PC");
    let other = says(uplink::check(&u));
    u.item = Some(7);
    ok(other.contains(&u64::MAX.to_string()) && says(uplink::check(&u)) == other, "uplink: never a second item or a wrong one for the same mod");
    u.item = Some(u64::MAX);
    ok(says(uplink::check(&u)).is_empty(), "uplink: an update of its own item");
    uplink::stage(&up, &root.join("up/copy")).unwrap();
    ok(all_files(root.join("up/copy")).len() == 2, "uplink: only files of the mod are copied");
    write(up.join("preview.png"), vec![0; 1024 * 1024]);
    ok(says(uplink::read_folder(&up)).contains("1 MB"), "uplink: a preview picture that is too large");
    write(up.join("preview.png"), "x");
    write(up.join("run.exe"), "x");
    ok(says(uplink::read_folder(&up)).contains("run.exe") && says(uplink::read_folder(&root)).contains("mod.json"), "uplink: folders that can't be uploaded");
    ok(matches!(uplink::answer_in(b"Setting breakpad\n{\"Ok\":{\"Mine\":[]}}\n"), Ok(Reply::Mine(x)) if x.is_empty()) && says(uplink::answer_in(b"{\"Err\":\"No\"}\n")) == "No" && !says(uplink::answer_in(b"noise")).is_empty(), "uplink: finds the answer between other lines");
    ok(says(uplink::ask(&game, &uplink::Request::Mine)).contains("Steam library"), "uplink: a game without the Steam library");

    let named = |id: &str, name: &str| Mod { id: id.into(), name: name.into(), ..Mod::default() };
    let pairs = mods::twice(&[named("BigUPS", "UPS"), named("Chat", "Chat"), named("Cat", "Office Cat"), named("日", "日")], &[named("x", "Big UPS"), named("y", "Chat 2"), named("DerpTheCat", "office-cat"), named("", "")]);
    ok(pairs.iter().map(|(a, b)| (a.id.as_str(), b.id.as_str())).collect::<Vec<_>>() == [("BigUPS", "x"), ("Cat", "DerpTheCat")], "duplicates: the same id or name here and on the Workshop");

    // Language
    let calls = Regex::new(r#"\b(?:t|tf|mark|create)\(\s*"((?:[^"\\]|\\.)*)""#).unwrap();
    let mut used = BTreeSet::new();
    for f in all_files(here.join("src")).iter().filter(|f| has_ending(&name_of(f), ".rs")) {
        for m in calls.captures_iter(&read(f)) {
            used.insert(serde_json::from_str::<String>(&format!("\"{}\"", &m[1])).unwrap());
        }
    }
    ok(lang::all().len() >= 2 && used.len() > 290, format!("language: {} texts found in the code", used.len()));
    let slots = |x: &str| Regex::new(r"\{\d\}").unwrap().find_iter(x).map(|m| m.as_str().to_string()).collect::<BTreeSet<_>>();
    for (code, _) in lang::all().iter().skip(1) {
        let texts = lang::texts(code).unwrap();
        let missing: Vec<_> = used.iter().filter(|u| !texts.contains_key(*u)).map(|u| format!("+ {u}")).chain(texts.keys().filter(|k| *k != "_name" && !used.contains(*k)).map(|k| format!("- {k}"))).collect();
        ok(missing.is_empty(), format!("language {code}: complete, nothing left over\n{}", missing.join("\n")));
        ok(texts.iter().all(|(k, v)| slots(k) == slots(v) && !v.trim().is_empty()), format!("language {code}: every value has its place"));
    }
    lang::save(&env, "de").unwrap();
    ok(says(mods.get("Nope")) == "Dieser Mod ist nicht mehr installiert.", "language: errors are translated");
    ok(reason_text("Before allowing Cool") == "Bevor Cool erlaubt wurde" && reason_text("Before turning off Cool") == "Bevor Cool ausgeschaltet wurde" && reason_text("Before removing Cool") == "Bevor Cool entfernt wurde"
        && reason_text("My own words") == "My own words" && read(env.backups_dir().join(&first.id).join("reason.txt")).starts_with("Before"), "language: backup reasons are stored in English");
    lang::choose("en");
    lang::load(&env);
    ok(lang::shown() == "de" && lang::chosen() == "de" && lang::for_mods() == "de", "language: the choice is remembered");
    lang::choose("en");
    ok(lang::tf("{0} and {1} {x}", &[&"{1}", &2]) == "{1} and 2 {x}", "language: values are put in once");
    let summary = |body: &str, lang: &str| {
        lang::choose(lang);
        let mut r = rel("X-v1.0.0", false);
        r["body"] = body.into();
        parse(&[r], &Source::own()).remove(0).summary
    };
    let both = "More cables.\r\n\r\n**DE:** Mehr Kabel: viel mehr.\r\n\r\nInstall: unzip.";
    ok(summary(both, "de") == "Mehr Kabel: viel mehr." && summary(both, "en") == "More cables.", "descriptions: release text in two languages");
    ok(summary("DE: Mehr Kabel.\nMore cables.", "en") == "More cables." && summary("DE: Mehr.\nEN: More.", "en") == "More." && summary("- DE: Mehr.\nMore.", "de") == "Mehr.", "descriptions: the order does not matter");
    ok(summary("More cables.\nDE:\nNote: x", "de") == "More cables." && summary("UI: nicer buttons.", "de") == "UI: nicer buttons.", "descriptions: English if there is no German text");
    let two = |more: &str| write(dir("TwoLang").join("mod.json"), format!(r#"{{ "author": "x", "description": "Hello"{more} }}"#));
    let shows = |lang: &str| {
        lang::choose(lang);
        get("TwoLang").description
    };
    two(r#", "descriptions": { "de": "Hallo" }"#);
    ok(shows("de") == "Hallo" && shows("en") == "Hello", "descriptions: mod.json in two languages");
    for wrong in ["", r#", "descriptions": "Hallo" "#, r#", "descriptions": { "de": 5 }"#, r#", "descriptions": { "de": " " }"#] {
        two(wrong);
        ok(shows("de") == "Hello", format!("descriptions: falls back to English{wrong}"));
    }
    two(r#", "descriptions": "Hallo" "#);
    lang::choose("en");
    ok(!get("TwoLang").blocked, "descriptions: a wrong field does not block the mod");
    fs::remove_dir_all(dir("TwoLang")).unwrap();
    lang::save(&env, "xx").unwrap();
    let windows = launcher::win::language();
    ok(lang::chosen() == "auto" && lang::shown() == if lang::knows(&windows) { &windows } else { "en" } && lang::for_mods() == windows, "language: anything unknown follows Windows");
    lang::save(&env, "en").unwrap();
    ok(says(mods.get("Nope")) == "This mod is no longer installed.", "language: back to English");

    // Launcher updates
    // Only Windows knows the old name, so on Linux the same tests run with the new one.
    const NEW: &str = releases::EXE_NAME;
    const OLD: &str = if cfg!(windows) { "DCT-Launcher.exe" } else { NEW };
    write(root.join("new.exe"), "new exe");
    let sha = sha256(&root.join("new.exe")).unwrap();
    let exe_in = |tag: &str, pre: bool, name: &str, repo: &str| json!({"tag_name": tag, "prerelease": pre, "draft": false, "name": "x", "assets": [{"name": name, "size": 7, "digest": format!("sha256:{}", sha.to_uppercase()),
        "browser_download_url": format!("https://github.com/{repo}/releases/download/{tag}/{name}")}]});
    let exe_of = |tag: &str, pre: bool, name: &str| exe_in(tag, pre, name, "MajinBarx/DCT-Launcher");
    let offered = |all: &[Value]| releases::parse_launcher(&list(all));
    let version = |all: &[Value]| offered(all).map(|r| r.version);
    let v = |x: &str| Some(x.to_string());
    ok(version(&[exe_of("v0.9.0", true, OLD), exe_of("v0.10.0", true, OLD)]) == v("0.10.0"), "launcher: offers the newest pre-release while there is nothing else");
    ok(version(&[exe_of("v1.1.0", true, OLD), exe_of("v1.0.0", false, OLD)]) == v("1.0.0"), "launcher: prefers a finished version");
    ok(version(&[exe_of("v2.0.0", false, "Other.exe"), exe_in("v2.0.0", false, OLD, "MajinBarx/Elsewhere")]).is_none(), "launcher: ignores other files and other repos");
    ok(offered(&[exe_of("v1.0.0", false, NEW), exe_of("v1.0.0", false, OLD)]).is_some_and(|r| r.version == "1.0.0" && r.url.ends_with(&format!("/{NEW}")))
        && version(&[exe_of("v1.1.0", false, NEW), exe_of("v1.0.0", false, OLD)]) == v("1.1.0") && version(&[exe_of("v1.0.0", false, OLD)]) == v("1.0.0"), "launcher: takes ModRack-Launcher.exe, and DCT-Launcher.exe from older releases");
    ok(cfg!(windows) || version(&[exe_of("v2.0.0", false, "ModRack-Launcher.exe"), exe_of("v2.0.0", false, "DCT-Launcher.exe")]).is_none(), "launcher: Linux is never offered an .exe");
    let moved_exe = |tag: &str, name: &str| exe_in(tag, false, name, "ModworksDCT/DCT-Launcher");
    ok(offered(&[moved_exe("v1.0.1", NEW)]).is_some_and(|r| r.url.starts_with("https://github.com/ModworksDCT/DCT-Launcher/releases/download/")) && version(&[moved_exe("v1.0.1", OLD)]) == v("1.0.1")
        && version(&[exe_in("v1.0.1", false, OLD, "eve/DCT-Launcher")]).is_none(), "moved launcher: both exe names under ModworksDCT/DCT-Launcher are taken, other accounts are not");
    let moved_net = FakeNet::new(&[("api.github.com/repos/ModworksDCT/DCT-Launcher/", list(&[moved_exe("v9.0.0", NEW), moved_exe("v9.0.0", OLD)])), (&format!("ModworksDCT/DCT-Launcher/releases/download/v9.0.0/{NEW}"), "new exe".into())]);
    let upd = Releases::new(&at("data8m"), moved_net, None);
    ok(upd.launcher(true).unwrap().is_some_and(|r| r.version == "9.0.0" && read(upd.download(&r).unwrap()) == "new exe"), "moved launcher: found, offered and downloaded from ModworksDCT when MajinBarx/DCT-Launcher is gone");
    let parent = root.join("folders");
    let (old_dir, new_dir) = (parent.join("DCT Launcher"), parent.join("ModRack Launcher"));
    fs::create_dir_all(old_dir.join("Backups")).unwrap();
    ok(Env::renamed(&parent) == new_dir && new_dir.join("Backups").is_dir() && !old_dir.exists(), "folders: DCT Launcher is renamed to ModRack Launcher once, with everything in it");
    fs::create_dir_all(&old_dir).unwrap();
    ok(Env::renamed(&parent) == new_dir && old_dir.is_dir(), "folders: an existing ModRack Launcher folder wins, nothing is merged");
    #[cfg(windows)]
    {
        let locked = root.join("folders2");
        write(locked.join("DCT Launcher/open.txt"), "");
        let _open = in_use(&locked.join("DCT Launcher/open.txt"));
        ok(Env::renamed(&locked) == locked.join("DCT Launcher"), "folders: if renaming fails, the old folder is used");
    }
    let up_net = FakeNet::new(&[("api.github.com/repos/MajinBarx/DCT-Launcher/", list(&[exe_of("v9.0.0", true, NEW)])), (&format!("/v9.0.0/{NEW}"), "new exe".into())]);
    let upd = Releases::new(&at("data8"), up_net.clone(), None);
    let new_exe = upd.download(&upd.launcher(true).unwrap().unwrap()).unwrap();
    ok(name_of(&new_exe).ends_with(releases::EXE_ENDING) && read(&new_exe) == "new exe", "launcher: downloads the new version");
    upd.remove_old_launchers();
    ok(!new_exe.exists() && !all_files(new_exe.parent().unwrap()).is_empty(), "launcher: removes the download afterwards, keeps the rest");
    up_net.with(|s| s.answers[1].1 = "evil exe".into());
    ok(says(upd.download(&upd.launcher(false).unwrap().unwrap())).contains("damaged") && !all_files(new_exe.parent().unwrap()).iter().any(|f| name_of(f).contains(releases::EXE_ENDING)), "launcher: refuses a changed download");

    ok(refused.load(SeqCst) == 0, "the tests don't use GitHub's API");

    #[cfg(not(windows))]
    linux(root, &game, &mods, &zips);

    // Repair and removal
    fs::remove_file(game.modkit().join("Scripts/main.lua")).unwrap();
    fs::remove_file(&loader).unwrap();
    let ini = game.ue4ss().join("UE4SS-settings.ini");
    let mut own = fs::read(&ini).unwrap();
    own.extend(b"; mine");
    write(&ini, &own);
    install().unwrap();
    ok(kit_state() == State::Ok && ue_state() == State::Ok && fs::read(&ini).unwrap() == own, "repair restores both, keeps settings");
    let count = mods.list().unwrap().len();
    write(&foreign, "");
    ok(while_mcp(|| inst.remove(&game)).starts_with("An AI assistant") && kit_state() == State::Ok, "removal: not while an AI assistant uses the ModKit, and nothing is half deleted");
    ok(!inst.remove(&game).unwrap() && kit_state() == State::Missing && ue_state() == State::Ok, "removal keeps UE4SS for other Lua mods");
    fs::remove_dir_all(foreign.parent().unwrap()).unwrap();
    ok(inst.remove(&game).unwrap() && ue_state() == State::Missing && !loader.exists(), "removal takes UE4SS away");
    ok(exe.is_file() && mods.list().unwrap().len() == count, "removal keeps the game and the mods");
    ok(all_files(game.ue4ss()) == [ini], "only the changed settings file stays");
    install().unwrap();
    ok(ue_state() == State::Ok && kit_state() == State::Ok, "can be installed again");
}

/// Proton, and what Linux does differently from Windows.
#[cfg(not(windows))]
fn linux(root: &Path, game: &Game, mods: &ModFolder, zips: &Zips) {
    use launcher::{proton, win};

    // The setting that lets UE4SS load
    const HEAD: &str = "WINE REGISTRY Version 2\n;; All keys relative to REGISTRY\\\\User\\\\S-1-5-21-0-0-0-1000\n\n#arch=win64\n\n[Environment] 1700000000\n\"TEMP\"=\"x\"\n";
    const TITLE: &str = r"[Software\\Wine\\AppDefaults\\AITycoon-Win64-Shipping.exe\\DllOverrides]";
    let added = proton::changed(HEAD, true).unwrap();
    ok(added.starts_with(HEAD) && added.contains(TITLE) && added.ends_with("\n\"dwmapi\"=\"native,builtin\"\n"), "proton: the setting is added, everything else stays");
    ok(proton::changed(&added, true).is_none() && proton::changed(HEAD, false).is_none(), "proton: nothing to change the second time");
    let taken = proton::changed(&added, false).unwrap();
    ok(taken.starts_with(HEAD) && !taken.contains("dwmapi") && proton::changed(&taken, true).unwrap().matches(TITLE).count() == 1, "proton: the setting can go and come back");
    let other = format!("{HEAD}\n{TITLE} 1\n#time=1\n\"dwmapi\"=\"builtin\"\n\"x\"=\"y\"\n\n[Z] 1\n\"dwmapi\"=\"mine\"\n");
    let fixed = proton::changed(&other, true).unwrap();
    ok(fixed == other.replace("\"builtin\"", "\"native,builtin\""), "proton: only the line of the game changes");
    ok(proton::changed("", true).is_none() && proton::changed("something else", true).is_none(), "proton: a file that is no registry stays as it is");
    ok(!proton::set_loader(game, true).unwrap() && !proton::prefix(game).exists(), "proton: nothing happens before the first start of the game");
    let reg = root.join("lib/steamapps/compatdata/5458740/pfx/user.reg");
    write(&reg, HEAD);
    ok(proton::set_loader(game, true).unwrap() && read(&reg).contains("native,builtin"), "proton: the setting goes into the folder of the game");
    ok(proton::set_loader(game, false).unwrap() && !read(&reg).contains("dwmapi"), "proton: and is taken out again");
    let flat = root.join("home/.var/app/com.valvesoftware.Steam");
    let steam = flat.join(".local/share/Steam");
    write(steam.join("steamapps/libraryfolders.vdf"), format!("\"path\" \"{}\"\n\"path\" \"/mnt/games\"", root.join("home/Games").display()));
    ok(game::libraries(&steam) == [steam.clone(), flat.join("Games"), root.join("home/Games"), "/mnt/games".into()], "flatpak: libraries in the home folder of Steam are found");
    let server = root.join("wine/wineserver64");
    write(&server, fs::read("/bin/sleep").unwrap());
    win::make_runnable(&server).unwrap();
    let mut p = std::process::Command::new(&server).arg("1").env("WINEPREFIX", "/seen/by/flatpak/steamapps/compatdata/5458740/pfx/").spawn().unwrap();
    let start = std::time::Instant::now();
    ok(proton::set_loader(game, true).unwrap() && start.elapsed() > Duration::from_millis(500) && read(&reg).contains("native,builtin"), "proton: waits until Wine has written its registry");
    p.wait().unwrap();
    ok(proton::saves(game) == root.join("lib/steamapps/compatdata/5458740/pfx/drive_c/users/steamuser/AppData/Local/AITycoon/Saved/SaveGames"), "proton: saves are inside the folder of the game");

    // Paths
    let evil = zips.make("e-linux.zip", &[("X/mod.json", "{}"), ("X/..\\..\\..\\evil.txt", "x")]);
    ok(says(mods.install(&evil, None)).contains("unsafe"), "linux: refuses to leave the folder with backslashes");
    ok(is_inside(&root.join("a/b/../c"), &root.join("a")) && !is_inside(&root.join("a/../b"), &root.join("a")) && !is_inside(&root.join("A/b"), &root.join("a")), "linux: .. is taken out, upper and lower case differ");
    let slashes = zips.make("slashes.zip", &[("Slashy/mod.json", r#"{"id":"Slashy"}"#), ("Slashy/sub\\a.lua", "x")]);
    mods.install(&slashes, None).unwrap();
    ok(game.mods().join("Slashy/sub/a.lua").is_file(), "linux: backslashes in a ZIP are folders");
    mods.install(&zips.make("case.zip", &[("Casey/mod.json", r#"{"id":"Casey"}"#), ("Casey/Main.lua", ""), ("Casey/Patches/A.JSON", "{}")]), None).unwrap();
    let m = mods.get("Casey").unwrap();
    ok(m.changes_code && m.has_script && !m.approved, "linux: Patches needs a permission like patches, because the game finds both");
    for id in ["Slashy", "Casey"] {
        mods.remove(id).unwrap();
    }

    // Desktop
    let home = Path::new("/home/x");
    let documents = |text: &str| win::documents_in(text, home);
    ok(documents("# c\nXDG_DOCUMENTS_DIR=\"$HOME/Dokumente\"\n") == Some(home.join("Dokumente")) && documents("XDG_DOCUMENTS_DIR=\"/data/d\"") == Some("/data/d".into()) && documents("").is_none(), "linux: the documents folder has its own name");
    let day = chrono::NaiveDate::from_ymd_opt(2026, 3, 5).unwrap();
    ok(win::date("de", "d. MMMM yyyy", day) == "5. März 2026" && win::date("en-GB", "d MMMM yyyy", day) == "5 March 2026" && win::date("ja", "yyyy'年'M'月'd'日'", day) == "2026年3月5日", "linux: dates");
    let only = win::only_one("DCT-Launcher-core-test");
    ok(only.is_some() && win::only_one("DCT-Launcher-core-test").is_none(), "linux: only one launcher");
    drop(only);
    ok(win::only_one("DCT-Launcher-core-test").is_some(), "linux: and the next one after it has closed");
    let event = win::new_event("DCT-Launcher-core-test-event").unwrap();
    ok(!event.wait(30), "linux: an event waits");
    win::open_event("DCT-Launcher-core-test-event").unwrap().set();
    ok(event.wait(30), "linux: and is seen once it is set");
}
