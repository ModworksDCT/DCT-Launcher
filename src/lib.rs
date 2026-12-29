//! The launcher: `core` runs the commands, `ui` shows them. Tests use the same modules with a made-up game folder.
pub mod app;
pub mod backups;
pub mod common;
pub mod game;
pub mod game_log;
pub mod installer;
pub mod json;
pub mod lang;
pub mod mods;
pub mod options;
pub mod profiles;
#[cfg(not(windows))]
pub mod proton;
pub mod releases;
pub mod report;
pub mod resets;
pub mod settings;
pub mod ui;
pub mod updater;
pub mod uplink;
#[cfg_attr(not(windows), path = "linux.rs")]
pub mod win;
