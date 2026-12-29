//! Walks through the window like a player, in a made-up game folder. Mod support and one mod are really downloaded.
//! With UI_PICTURES=<folder> it also saves a picture of every place it visits.
use eframe::egui::{Key, accesskit::Role};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use launcher::app::Core;
use launcher::common::{Env, Res};
use launcher::game::Game;
use launcher::lang;
use launcher::mods::ModFolder;
use launcher::releases::{Answer, Net, Web};
use launcher::ui::App;
use launcher::uplink::{self, Done, Item, Reply, Request, Visibility};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Release lists come from a file. GitHub's API is never asked.
struct NoApi(Web);
impl Net for NoApi {
    fn get(&self, url: &str, timeout: Duration) -> io::Result<Answer> {
        let text = match url.rsplit('/').next() {
            Some("index.json") => include_str!("index.json").replace("%TIME%", &chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()),
            Some("sources.json") => "[]".into(),
            _ if url.starts_with("https://api.github.com/") => return Err(io::Error::other("no API")),
            _ => return self.0.get(url, timeout),
        };
        Ok(Answer { status: 200, headers: vec![], body: Box::new(io::Cursor::new(text)) })
    }
}

#[derive(Debug)]
struct Dropped(PathBuf);
impl eframe::egui::DroppedFile for Dropped {
    fn path(&self) -> &Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        fs::read(&self.0).map_err(|e| e.to_string())
    }
}

struct Window(Harness<'static, App>, usize);
impl Window {
    fn wait(&mut self) {
        let end = Instant::now() + Duration::from_secs(90);
        self.0.run_steps(3);
        while !self.0.state().idle() {
            assert!(Instant::now() < end, "still working");
            std::thread::sleep(Duration::from_millis(20));
            self.0.step();
        }
        self.0.run_steps(4);
    }
    fn click(&mut self, name: &str) {
        self.0.get_all_by_label(name).find(|n| n.accesskit_node().role() != Role::Label).unwrap_or_else(|| panic!("nothing to click: {name}")).click();
        self.wait();
    }
    fn drop_files(&mut self, files: &[&Path]) {
        for f in files {
            self.0.input_mut().dropped_files.push(Arc::new(Dropped(f.to_path_buf())));
        }
        self.0.step();
        self.wait();
    }
    fn sees(&self, text: &str) -> bool {
        self.0.query_all_by_label_contains(text).next().is_some()
    }
    fn picture(&mut self, name: &str) {
        self.1 += 1;
        let Ok(dir) = std::env::var("UI_PICTURES") else { return };
        // Without the message at the bottom, and with every animation at its end.
        self.0.run_steps(12);
        self.0.render().unwrap().save(Path::new(&dir).join(format!("{:02}-{name}.png", self.1))).unwrap();
    }
}

fn write(file: PathBuf, text: &str) {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
}

#[test]
fn a_player_can_do_everything() -> Res<()> {
    let root = std::env::temp_dir().join(format!("dct-launcher-ui-{}", std::process::id()));
    let game = Game::new(root.join("steamapps/common/DataCenter Tycoon"));
    write(game.workshop().join("3860441728/mod.json"), r#"{"id":"DerpTheCat","name":"Office Cat","version":"0.3.0","author":"EvilGnome93"}"#);
    write(game.win64().join("AITycoon-Win64-Shipping.exe"), "fake");
    write(root.join("saves/My company.sav"), "one");
    for (id, json) in [
        ("SolarRoof", r#""name":"Solar Roof","description":"Solar panels for the roof.","version":"1.2.0","author":"Alex","coop":"working","settings":[
            {"key":"power","type":"number","label":"Power per panel","help":"How much one panel makes.","default":2.5,"min":0.5,"max":10,"step":0.5,"unit":"kW"},
            {"key":"night","type":"bool","label":"Works at night","default":false},
            {"key":"color","type":"choice","label":"Color","default":"blue","options":[{"value":"blue","label":"Blue"},{"value":"black","label":"Black"}]}]"#),
        ("CoffeeCorner", r#""name":"Coffee Corner","description":"A coffee machine for the office.","version":"0.3.0","author":"Kim","coop":"testing","requires":["SolarRoof"]"#),
        ("NightShift", r#""name":"Night Shift","description":"Staff works at night.","version":"2.0.1","author":"Alex""#),
    ] {
        write(game.root.join(format!("DCTMods/{id}/mod.json")), &format!(r#"{{"id":"{id}",{json}}}"#));
        write(game.root.join(format!("DCTMods/{id}/main.lua")), "");
    }
    write(game.root.join("DCTMods/SolarRoof/buildables/panel.json"), "{}");
    lang::choose("en");
    let mut env = Env::new(root.join("data"), root.join("docs"), root.join("saves"));
    env.is_game_running = Box::new(|| false);
    env.packed_mods = root.join("packed");
    write(root.join("packed/Rack/mod.json"), r#"{"name":"Rack","workshop_id":"12"}"#);
    write(root.join("packed/Lamp/mod.json"), r#"{"name":"Lamp"}"#);
    env.steam = Box::new(|_, r| Ok(match r {
        Request::Mine => Reply::Mine([("Hyperscale Campus", 11, Visibility::Public), ("Test Rack", 12, Visibility::Private)].map(|(title, id, visibility)| Item {
            id, title: title.into(), text: "My text".into(), picture: String::new(), visibility, tags: vec!["Machines".into()],
        }).to_vec()),
        Request::Upload(..) => Reply::Done(Done { id: 12, agreed: true, saved: true }),
    }));
    let folder = ModFolder { env: Arc::new(Env::new(root.join("data"), root.join("docs"), root.join("saves"))), game: game.clone() };
    let is_on = |id: &str| folder.list().map(|all| all.iter().any(|m| m.id == id && m.on));
    let core = Core::new(env, NoApi(Web::new()), Some(game.root.clone()), None, vec![]);
    let mut w = Window(Harness::builder().allow_missing_glyphs().with_size([1280.0, 860.0]).build_eframe(|cc| App::new(&cc.egui_ctx, core)), 0);

    w.wait();
    assert!(w.sees("Get your game ready for mods"));
    w.picture("setup");
    w.click("Install mod support");
    assert!(w.sees("Solar Roof") && w.sees("My mods"), "the setup ends with the mods");
    w.picture("mods");

    assert!(w.sees("From the Steam Workshop: 1") && w.sees("Office Cat, EvilGnome93, 0.3.0"));

    // Settings are saved at once.
    w.click("Solar Roof, Alex, 1.2.0");
    assert!(w.sees("Power per panel"));
    w.picture("mod");
    w.click("Works at night");
    assert!(folder.settings("SolarRoof", "en")?.iter().any(|s| s.key == "night" && s.current == launcher::settings::Val::Bool(true)));

    // Turning a mod off waits, and asks first because saves change.
    w.click("Use Solar Roof");
    assert!(w.sees("1 change waiting") && is_on("SolarRoof")?);
    w.picture("queue");
    w.click("Apply changes");
    assert!(w.sees("Turn off Solar Roof?") && is_on("SolarRoof")?);
    w.picture("question");
    w.0.key_press(Key::Enter);
    w.wait();
    assert!(!w.sees("Turn off Solar Roof?") && is_on("SolarRoof")?, "Enter on a new question changes nothing");
    w.click("Apply changes");
    w.click("Back up saves and apply");
    assert!(!is_on("SolarRoof")? && !w.sees("change waiting"));
    w.click("Close details");

    w.click("Get mods");
    assert!(w.sees("Longer Cables") && w.sees("Installed") == false);
    w.picture("get");
    assert!(w.sees("Workshop 4") && !w.sees("Community 0") && w.sees("Open Magic Shelf in Steam") && w.sees("Subscribed") && !w.sees("Open Office Cat in Steam"));
    w.click("Workshop 4");
    assert!(!w.sees("Longer Cables"));
    let shelf = w.0.get_all_by_label_contains("Magic Shelf, ").next().unwrap().accesskit_node().label().unwrap();
    w.click(&shelf);
    assert!(w.sees("Subscribe on the Steam page"));
    w.picture("workshop");
    w.click("All 10");
    w.click("Install Longer Cables");
    assert!(is_on("LongerCables")? && w.sees("Installed"));
    let name = w.0.get_all_by_label_contains("Longer Cables, ").next().unwrap().accesskit_node().label().unwrap();
    w.click(&name);
    w.picture("release");
    w.click("Show changelog");
    w.picture("changelog");
    w.0.key_press(Key::Escape);
    w.wait();
    assert!(!w.sees("Changelog of"));

    w.click("New profile");
    w.0.get_by_role_and_label(Role::TextInput, "Name").type_text("Co-op");
    w.wait();
    w.picture("profile");
    w.click("All mods off");
    w.click("Create profile");
    assert!(w.sees("Profile Co-op is active.") && !is_on("LongerCables")?);
    w.picture("profiles");
    w.click("My mods");
    w.click("Share code");
    assert!(w.sees("Share Co-op"));
    w.0.key_press(Key::Escape);
    w.wait();

    // Dropping a mod ZIP asks before it installs. Anything else says what is wrong.
    let (zip, text) = (root.join("Desk Lamp.ZIP"), root.join("notes.txt"));
    let mut z = zip::ZipWriter::new(fs::File::create(&zip)?);
    for (name, body) in [("DeskLamp/mod.json", r#"{"id":"DeskLamp","name":"Desk Lamp","version":"1.0.0","author":"Kim"}"#), ("DeskLamp/main.lua", "")] {
        z.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        io::Write::write_all(&mut z, body.as_bytes())?;
    }
    z.finish().unwrap();
    for files in [vec![zip.as_path()], vec![&zip, &zip]] {
        w.drop_files(&files);
        assert!(w.sees("Install Desk Lamp?"));
        w.0.key_press(Key::Escape);
        w.wait();
    }
    w.drop_files(&[&text]);
    assert!(w.sees("notes.txt is not a ZIP file."));
    w.drop_files(&[&zip, &text]);
    assert!(w.sees("Drop one mod ZIP at a time."));

    w.click("Saves");
    assert!(w.sees("Today"));
    w.picture("saves");

    // The same mod from the Workshop, under another id.
    assert!(!w.sees("is installed twice"));
    write(game.workshop().join("3860051704/mod.json"), r#"{"id":"CablesPlus","name":"Longer Cables","version":"2.0.0"}"#);
    w.0.key_press(Key::F5);
    w.wait();
    assert!(w.sees("Longer Cables is installed twice"));
    w.click("My mods");
    w.picture("twice");
    w.click("Remove Longer Cables from the launcher");
    w.click("Remove mod");
    assert!(!w.sees("is installed twice") && !folder.list()?.iter().any(|m| m.id == "LongerCables"));
    if uplink::POSSIBLE {
        w.click("ModUplink");
        assert!(w.sees("Hyperscale Campus, Machines, 11") && !w.sees("Upload to Steam"));
        w.picture("uplink");
        w.click("Update Test Rack");
        assert!(w.sees("Choose the mod folder") && w.sees("Upload to Steam"));
        w.picture("upload");
        w.click("Cancel");
        // A mod from the list brings its folder and its item along, so nothing goes up twice.
        w.click("Upload a mod");
        w.click("Choose a mod");
        w.picture("choose");
        w.click("Rack");
        assert!(w.sees("Update Test Rack") && !w.sees("Upload a new mod"));
        w.click("Choose a mod");
        w.click("Lamp");
        assert!(w.sees("Upload a new mod") && !w.sees("Update Test Rack"), "nothing stays of the mod chosen before");
        w.click("Cancel");
        w.click("Update Test Rack");
        w.click("Upload to Steam");
        assert!(w.sees("Test Rack is on the Workshop") && !w.sees("Upload to Steam"));
        w.click("Update Hyperscale Campus");
        w.click("Upload to Steam");
        assert!(w.sees("Upload to Steam"), "nothing goes up without a folder");
        w.click("Cancel");
        assert!(!w.sees("Upload to Steam"));
    }
    w.click("Settings");
    w.picture("settings");
    w.click("Watch the log");
    w.picture("log");
    w.0.key_press(Key::Escape);
    w.wait();

    for code in ["de", "ja"] {
        lang::choose(code);
        launcher::ui::look::fonts(&w.0.ctx);
        for (size, kind) in [([1280.0, 860.0], ""), ([760.0, 520.0], "-small")] {
            w.0.set_size(size.into());
            w.wait();
            for (tab, name) in [("My mods", "mods"), ("Get mods", "get"), ("Saves", "saves"), ("Settings", "settings")] {
                w.click(&lang::t(tab));
                w.picture(&format!("{name}-{code}{kind}"));
            }
            if uplink::POSSIBLE {
                w.click("ModUplink");
                w.picture(&format!("uplink-{code}{kind}"));
                w.click(&lang::t("Upload a mod"));
                w.picture(&format!("upload-{code}{kind}"));
                w.0.get_by_label(&lang::t("Cancel")).scroll_to_me();
                w.wait();
                w.click(&lang::t("Cancel"));
            }
        }
    }
    drop(w);
    fs::remove_dir_all(&root)?;
    Ok(())
}
