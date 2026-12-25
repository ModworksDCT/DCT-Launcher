# ModRack Launcher

A Windows app that gets DataCenter Tycoon ready for mods and manages them. Unofficial community project. Up to version 0.10 it was called DCT Launcher.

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

## Download

This is an early version. Back up your saves before you rely on it.

1. Download `ModRack-Launcher.exe` from the [latest release](https://github.com/ModworksDCT/DCT-Launcher/releases).
2. Start it. No installation is needed, and you can put the file anywhere.
3. Choose **Install mod support**, then pick mods under **Get mods**.

Needs 64-bit Windows 10 or 11 and the Steam version of DataCenter Tycoon.

The app is not signed, so Windows may show "Windows protected your PC". Compare the checksum on the release page
first, or build the app yourself. Then choose **More info** and **Run anyway**.

## Updates

From version 0.4.0 on, the launcher tells you when a new version is available. **Update launcher** downloads it from
GitHub, compares the checksum, replaces the old file and starts again. Nothing is updated without your click, and if
something goes wrong, you keep your current version. Older launchers have to be replaced by hand once.

## Community mods

**Get mods** also shows mods from the community projects in [sources.json](https://github.com/ModworksDCT/DCT-Mods/blob/main/sources.json).
They are marked with "Community" and the author's name. A project is reviewed before it is added, but its later
versions are not reviewed one by one. Mods can run their own code on your PC, so only install mods from people you trust.

Want your mods in the launcher? See [how to add your repo](https://github.com/ModworksDCT/DCT-Mods/blob/main/CONTRIBUTING.md).

## Co-op

Authors can say whether their mod works in co-op. **Get mods** and **My mods** show it as **Works in co-op**,
**Co-op is still being tested** or **Doesn't support co-op**. The launcher doesn't check this itself.

| Where | Working | In testing | Not supported |
|---|---|---|---|
| A line of its own in the release text, for **Get mods** | `Co-op: working` | `Co-op: testing` | `Co-op: not supported` |
| `mod.json`, for **My mods** | `"coop": "working"` | `"coop": "testing"` | `"coop": "not_supported"` |

## Language

The launcher speaks English, German and Japanese. It starts in the language of Windows, and you can change that under **Settings**.
Mods show their descriptions and settings in your language if their authors added it, otherwise in English.

To add a language, copy [de.json](src/Core/lang/de.json) to a file named after the language code, such as `fr.json`,
and translate the right side. The tests report missing texts.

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

- Original game files are never changed. Saves are only written when you restore a backup.
- Nothing is changed while the game runs.
- Downloads come from GitHub and are only used if their SHA-256 checksum matches.
- Mods that change game code stay off until you allow them. Your saves are backed up first.
- The launcher connects to GitHub for mods and launcher updates, and to the Steam Store for game news. Microsoft WebView2 draws the window and may make its own connections.

## Build

Needs the .NET 10 SDK.

```powershell
.\build.ps1
dotnet run --project tests
```

The tests use a made-up game folder in your temp directory and real downloads.
To try the app without touching the real game: `ModRack-Launcher.exe --game <folder> --data <folder>`.
Add `--sources <file>` to use a local `sources.json` instead of the published one.

The fonts Sofia Sans and Sofia Sans Condensed are licensed under the [SIL Open Font License](src/App/ui/OFL.txt).

## License

All rights reserved, see [LICENSE](LICENSE). Using the launcher is free, uploading it again needs permission. Versions up to
1.0.3 were published under the MIT License, which still applies to them. Components inside the app: [third-party notices](THIRD-PARTY-NOTICES.md).
