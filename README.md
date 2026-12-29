# ModRack Launcher

An app for Windows and Linux that gets DataCenter Tycoon ready for mods and manages them. Unofficial community project. Up to version 0.10 it was called DCT Launcher.

- Finds the game through Steam and installs UE4SS 4.0.0 and the [DCT ModKit](https://github.com/ModworksDCT/DCTModKit)
- Installs and updates mods from [DCT-Mods](https://github.com/ModworksDCT/DCT-Mods) and from approved community projects, or from a ZIP you drop into the window
- Turns mods on and off, changes their order and removes them. Changes wait until you apply them
- Installs the mods a mod needs along with it
- Keeps several profiles of mods with their own settings, for example "Solo" and "Co-op", and shares them as a code
- Shows errors after a game and copies a report for the mod's author
- Goes back to the version of a mod you had before an update
- Removes all mods and tools in one step, and brings them back if you want
- Backs up and restores your saves, also once a day when you play
- Shows the log of the DCT ModKit and your mods

## Thank you, Uta!

The look of the launcher is inspired by the design of **[uta1508](https://github.com/uta1508)**, who also helped with the UI
and translated the launcher into Japanese. Thank you for all the work and ideas!

## Download

This is an early version. Back up your saves before you rely on it.

1. Download `ModRack-Launcher.exe` from the [latest release](https://github.com/ModworksDCT/DCT-Launcher/releases).
2. Start it. No installation is needed, and you can put the file anywhere.
3. Choose **Install mod support**, then pick mods under **Get mods**.

Needs 64-bit Windows 10 or 11 and the Steam version of DataCenter Tycoon. For Linux, see [below](#linux).

The app is not signed, so Windows may show "Windows protected your PC". Compare the checksum on the release page
first, or build the app yourself. Then choose **More info** and **Run anyway**.

## Linux

The launcher runs natively on 64-bit Linux, with X11 or Wayland. The game itself runs in Proton, as Steam sets it up.

1. Start the game once through Steam and close it again, so Proton creates its folder.
2. Download `ModRack-Launcher-linux-x86_64` from the [latest release](https://github.com/ModworksDCT/DCT-Launcher/releases).
3. Make it runnable with `chmod +x ModRack-Launcher-linux-x86_64` and start it.

- Steam is found as a normal package, as Flatpak and as Snap.
- Proton only loads UE4SS after a setting. The launcher makes it when you install mod support, and checks it with every **Play**.
  If you delete the Proton folder or start the game without the launcher, you can also set the launch options in Steam to
  `WINEDLLOVERRIDES="dwmapi=n,b" %command%`.
- With Wayland, a ZIP can't be dropped into the window. Use **Add a ZIP** instead.
- Choosing files needs an XDG desktop portal, which common desktops bring along.

## Updates

From version 0.4.0 on, the launcher tells you when a new version is available. **Update launcher** downloads it from
GitHub, compares the checksum, replaces the old file and starts again. Nothing is updated without your click, and if
something goes wrong, you keep your current version. Older launchers have to be replaced by hand once.

## Community mods

**Get mods** also shows mods from the community projects in [sources.json](https://github.com/ModworksDCT/DCT-Mods/blob/main/sources.json).
They are marked with "Community" and the author's name. A project is reviewed before it is added, but its later
versions are not reviewed one by one. Mods can run their own code on your PC, so only install mods from people you trust.

Want your mods in the launcher? See [how to add your repo](https://github.com/ModworksDCT/DCT-Mods/blob/main/CONTRIBUTING.md).

## Steam Workshop

**Get mods** also lists the mods from the game's Steam Workshop. **Open in Steam** takes you to the page of a mod, where you subscribe.
Steam then installs it and keeps it up to date, and **My mods** shows it. The game loads these mods itself, without the DCT ModKit:
turn them on with **Add mods** in a new game, or **Change mods** in the save list. Profiles don't change them.

If you have the same mod from the launcher and from the Workshop, the launcher tells you. It compares the id and the name, and you decide which one goes.

## ModUplink

**ModUplink** is the page for modders. It lists your own mods on the Steam Workshop and uploads new mods and updates. Windows only for now.

- Steam has to run, signed in with an account that owns the game. Steam shows the game as running while the launcher asks it something.
- Choose one of the packed mods on your PC (`%LOCALAPPDATA%\AITycoon\Saved\Mods`), or any other folder with `mod.json`. It may have up to 2 GB, and a `preview.png` or `preview.jpg` below 1 MB is taken as the picture.
- After the first upload the launcher writes `workshop_id` into `mod.json`, so the next upload updates the same item.
- A new mod is visible only to you until you change that. An update starts with the title, texts and categories from the Workshop.

## Co-op

Authors can say whether their mod works in co-op. **Get mods** and **My mods** show it as **Works in co-op**,
**Co-op is still being tested** or **Doesn't support co-op**. The launcher doesn't check this itself.

| Where | Working | In testing | Not supported |
|---|---|---|---|
| A line of its own in the release text, for **Get mods** | `Co-op: working` | `Co-op: testing` | `Co-op: not supported` |
| `mod.json`, for **My mods** | `"coop": "working"` | `"coop": "testing"` | `"coop": "not_supported"` |

## Language

The launcher speaks English, German and Japanese. It starts in the language of your system, and you can change that under **Settings**.
Mods show their descriptions and settings in your language if their authors added it, otherwise in English.

To add a language, copy [de.json](lang/de.json) to a file named after the language code, such as `fr.json`,
translate the right side, and add the file to `src/lang.rs`. The tests report missing texts.

## Mod settings

Mods can offer settings, such as the language or a key. Choose a mod under **My mods** to see them. Changes are saved at once.
Modders describe them in `mod.json`: see [Settings for players](https://github.com/ModworksDCT/DCTModKit#settings-for-players).

## What it changes

| Where | What |
|---|---|
| `AITycoon\Binaries\Win64` | UE4SS (`dwmapi.dll`, `ue4ss\`) and the DCT ModKit |
| `DCTMods` | Mods, `load_order.txt`, `code_patches.txt`, `profiles.json` |
| `Documents\ModRack Launcher` | Backups, removed and replaced mods, copies from **Remove everything** |
| `%LOCALAPPDATA%\ModRack Launcher` | Downloads and settings |

On Linux, the last two are `ModRack Launcher` in your documents folder and in `~/.local/share`. The launcher also adds one entry for
`dwmapi` to `user.reg` in the Proton folder of the game (`steamapps/compatdata/5458740/pfx`). It goes when you remove mod support.

- Original game files are never changed. Saves are only written when you restore a backup.
- Nothing is changed while the game runs.
- Downloads come from GitHub and are only used if their SHA-256 checksum matches.
- Mods that change game code stay off until you allow them. Your saves are backed up first.
- The only connections are to GitHub. **ModUplink** also uses your Steam client and loads the preview pictures of your mods from Steam.

## Build

The launcher is written in Rust, window included ([egui](https://github.com/emilk/egui)). Needs [Rust](https://rustup.rs), on Windows with the MSVC toolchain, on Linux with a C compiler.

```powershell
cargo build --release
cargo test
```

The exe is `target\release\ModRack-Launcher.exe`, on Linux `target/release/ModRack-Launcher`. A Linux build only runs on systems with
the same or a newer glibc, so build releases on an old distribution, and name the file `ModRack-Launcher-linux-x86_64`: the launcher looks
for that name when it updates itself.

The tests use made-up game folders in your temp directory and real downloads. One of them clicks through the whole window:
set `UI_PICTURES` to a folder to get a picture of every page.
To try the app without touching the real game: `ModRack-Launcher.exe --game <folder> --data <folder>`.
Add `--sources <file>` to use a local `sources.json` instead of the published one.

The fonts Sofia Sans and Sofia Sans Condensed are licensed under the [SIL Open Font License](assets/OFL.txt).

## License

All rights reserved, see [LICENSE](LICENSE). Using the launcher is free, uploading it again needs permission. Versions up to
1.0.3 were published under the MIT License, which still applies to them. Components inside the app: [third-party notices](THIRD-PARTY-NOTICES.md).
