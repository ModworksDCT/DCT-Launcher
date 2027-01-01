#![windows_subsystem = "windows"]
use eframe::egui;
use launcher::app::Core;
use launcher::common::{Env, full};
use launcher::lang::{self, t};
use launcher::releases::Web;
use launcher::{ui, updater, uplink, win};
use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if uplink::handle(&args) {
        return;
    }
    // For testing: --game <folder> and --data <folder> keep everything away from the real game and saves.
    // --sources <file> uses a local sources.json instead of the published list.
    let arg = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(PathBuf::from);
    let data = arg("--data").map(|d| full(&d));
    let env = data.as_ref().map_or_else(Env::default_folders, |d: &PathBuf| Env::new(d.join("data"), d.join("documents"), d.join("saves")));

    lang::load(&env);
    if updater::handle(&args) {
        return;
    }
    if args.first().is_some_and(|a| a == uplink::COMMAND) {
        let core = Core::new(env, Web::new(), arg("--game"), arg("--sources"), vec![]);
        match uplink::command(&core, &args[1..]) {
            Ok(answer) => println!("{answer}"),
            Err(e) => {
                eprintln!("{}", e.shown());
                std::process::exit(1);
            }
        }
        return;
    }
    let Some(_only) = win::only_one(if data.is_none() { "DCT-Launcher" } else { "DCT-Launcher-test" }) else {
        win::show_window(ui::NAME);
        return;
    };
    let core = Core::new(env, Web::new(), arg("--game"), arg("--sources"), args.clone());
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).unwrap_or_default();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title(ui::NAME).with_icon(icon).with_decorations(false).with_inner_size([1280.0, 860.0]).with_min_inner_size([760.0, 520.0]),
        centered: true,
        ..Default::default()
    };
    let shown = eframe::run_native(ui::NAME, options, Box::new(|cc| {
        // The update that was installed before this start is no longer needed.
        core.releases.remove_old_launchers();
        Ok(Box::new(ui::App::new(&cc.egui_ctx, core)))
    }));
    if let Err(e) = shown {
        ui::message(&format!("{}\n\n{e}", t("The window could not be opened.")), true);
    }
}
