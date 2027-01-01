# Changelog

## 1.4.0

- **ModUplink from the command line:** scripts and AI assistants can list your Workshop mods and upload mods without the window. See the README

## 1.3.0

- **Steam Workshop:** **Get mods** now also lists the mods from the game's Steam Workshop, with author and subscribers. **Open in Steam** takes you to the page where you subscribe
- **My mods** shows the Workshop mods you subscribed to. You turn them on in the game, for each save
- **Installed twice:** the launcher tells you when you have the same mod from the launcher and from the Workshop, and lets you remove one
- **ModUplink:** the new page for modders lists your own Workshop mods and uploads them: new ones and updates, with title, description, categories, preview picture and change note. New mods start visible only to you
- **No Linux version any more:** the launcher is for Windows only again. Version 1.2.0 for Linux keeps working, but gets no updates

## 1.2.0

- **Linux:** the launcher now also runs natively on Linux. It finds Steam and the game, knows where Proton keeps the saves, and makes the setting that lets UE4SS load in Proton. See the README

## 1.1.0

**A huge thank you to [uta1508](https://github.com/uta1508)!** The new window is inspired by Uta's design, and Uta helped with the UI and the Japanese translation.

- **Rewritten in Rust,** with a new window: a slim bar with your pages and profiles at the left, the active profile with **Play** at the top, and details at the right. Your mods, profiles, settings and backups stay as they are
- The Microsoft Edge WebView2 Runtime is no longer needed, and the file is much smaller
- New logo and icon: a mod drops between two rack rails, and together they are an M
- Mod updates have a button in the list, and backups are grouped by day

## 1.0.4

- **Japanese:** the launcher now also speaks Japanese. It starts in Japanese if Windows does, and you can switch under **Settings**. Thanks to **uta1508** for the translation
- **New license:** all rights reserved instead of MIT, see `LICENSE`. Using the launcher stays free. Versions up to 1.0.3 stay under the MIT License.

## 1.0.3

- **Co-op at a glance:** authors can now say whether their mod works in co-op. **Get mods** and **My mods** show **Works in co-op**, **Co-op is still being tested** or **Doesn't support co-op**
- **Even fewer "GitHub doesn't allow more requests right now" messages:** the file with the versions of all mods is now used for up to a day instead of three hours, because GitHub sometimes updates it late

## 1.0.2

- **Fewer "GitHub doesn't allow more requests right now" messages:** the launcher now loads the versions of all mods in one file instead of asking GitHub for every project. New versions can take about half an hour to show up. If the file is missing or too old, the launcher asks GitHub directly, as before

## 1.0.1

- **Changelog** opens a window with what changed in every version of a mod, with the date and an Experimental or Installed mark. Before, the versions were squeezed into the side panel
- The launcher, the DCT ModKit and the mods now live in the GitHub organization **ModworksDCT**. The launcher looks there first, and the links in the app and the README point there

## 1.0.0

- **New name and look:** the launcher is now the **ModRack Launcher**, with a new design where your mods sit in a rack, slot by slot. New icon and the Sofia Sans fonts
- The file is now `ModRack-Launcher.exe`, and the folders in Documents and `%LOCALAPPDATA%` are now called `ModRack Launcher`. The update renames them for you, with everything in them. A shortcut to the old file has to be made again
- **Changes wait until you apply them:** turning mods on or off and changing their order collects in a bar at the top. **Apply changes** does all of it at once, with one backup if needed. **Discard** forgets it
- **Share code** turns a profile into a code with its mods, order and settings. **Add a code** makes a new profile from it and offers to install mods you don't have yet
- Mods that list other mods under `requires` bring them along. You see which ones before anything is installed
- **Get mods** shows how often each mod was downloaded and sorts by downloads, newest or name. If the author writes `Game build: 27393617` in the release text, you see whether the mod was tested with your game build
- **Back up saves every day you play** (on by default) and **Close the launcher when the game starts** (off by default) under Settings
- Backups show which saves they hold
- **Make mods** is gone. Finding game values is now in the game with DCT ModKit 0.6.1 (Ctrl+F6). **Watch the log** is now under Settings

## 0.10.2 (pre-release)

- Mods and the DCT ModKit can also come from the GitHub account **ModworksDCT**. They count as MajinBarx's own mods, not as community mods. Downloads from any other account are still refused, and every download still needs a matching checksum
- If a repo of MajinBarx moves to ModworksDCT, the launcher finds its mod list and releases there

## 0.10.1 (pre-release)

- **Mods with new buildables** (DCT ModKit 0.6.0): before such a mod goes off, is removed or a profile switch turns it off, the launcher warns you and backs up your saves. Without the mod, a save loses the placed buildables and their cables
- An update that brings new code patches keeps a mod with buildables on, like a mod with new parts. Only the patches wait for your permission
- While an AI assistant uses the DCT ModKit (`dctmk_mcp.exe`), **Update ModKit**, **Repair**, **Remove mod support** and **Remove everything** stop with a clear message and change nothing. Before, they failed with "access denied", and removing mod support could leave half a ModKit behind
- **Check this mod** checks `buildables/*.json` with the rules of the ModKit: ids, numbers, the picture and the 3D model with its `.mtl` file

## 0.10.0 (pre-release)

- **Profiles:** keep several sets of mods, for example "Solo" and "Co-op", and switch between them under **My mods**. A profile remembers which mods are on, their order and their settings. Your saves are the same in all profiles
- A new profile starts as a copy of your current mods or with all mods off
- If a switch turns off a mod with new hardware parts, the launcher warns you and backs up your saves first
- Switching never allows code patches. A mod that needs your permission again stays off until you give it
- Helper scripts that a mod brings in its `tools` folder are no longer copied into the game. Nothing in the game uses them

## 0.9.0 (pre-release)

- **How the last game went:** after you close the game, the launcher shows which mods reported errors and whether the game crashed. **Copy report** puts your mod list, the versions and the errors into a text for the mod's author, without your user name
- **What's new:** before you update a mod, you see what its author wrote about the changes
- **Go back:** if an update causes trouble, one click brings back the version you had before, with its settings
- **Remove everything** under Settings takes all mods, the DCT ModKit and UE4SS out of the game in one step. Your saves are backed up, and one click brings everything back
- Mods from MajinBarx's other GitHub projects are no longer shown as community mods
- The **Experimental** badge stays visible next to **Installed**, **New version** and **Community**

## 0.8.1 (pre-release)

- GitHub only answers 60 requests per hour. When they are used up, the launcher now says so and names the time when it works again, instead of blaming your connection
- **Look for new mods** uses fewer requests: a list that was loaded in the last two minutes is not loaded again
- **Look for new mods** no longer says that the list is up to date when GitHub did not answer

## 0.8.0 (pre-release)

- Ready for new hardware parts (DCT ModKit 0.3.0). Without their mod, such parts turn into normal parts in your save. Before you turn off or remove a mod with new parts, the launcher now explains this and backs up your saves
- Updating a mod with new parts keeps it on. If it also changes game code, only the code patches wait for your permission
- **Check this mod** finds mistakes in `parts/*.json`

## 0.7.2 (pre-release)

- A mod that was copied into the folder by hand and whose code patches are not allowed was shown as off, although the rest of it runs in the game. It is now shown as **Runs without code patches**, and you can allow the patches or turn the mod off completely

## 0.7.1 (pre-release)

- Fixed: a comment after a mod id in `code_patches.txt` made the launcher show the mod as not allowed, and updating the mod did not ask for permission again
- Fixed: **Watch the log** hid all but the first line of longer messages from mods

## 0.7.0 (pre-release)

- New, clearer layout: the menu and **Play** are on the left, and mods are shown as a list in load order instead of large cards
- Choose a mod to see its description, settings and load order next to the list. Mod settings are saved as soon as you change them
- Search and filters under **My mods** and **Get mods**, and **Update all** when several mods have an update
- Mods can also be moved down in the load order
- Repairing and removing mod support is now under **Settings**

## 0.6.0 (pre-release)

- Mod descriptions can be shown in the player's language. Modders add a line such as `DE: ...` to the release text and `descriptions` to `mod.json`. Without them, the English text is shown as before
- **Check this mod** finds mistakes in `descriptions`

## 0.5.0 (pre-release)

- New **Settings** tab: language, game folder, backup folder and a button that checks for launcher updates
- The launcher is available in German, including error messages and Windows dialogs. It starts in the language of Windows, and you can choose another one
- Mod settings use the same language, if the mod has texts in it

## 0.4.0 (pre-release)

- The launcher tells you when a new version is available. **Update launcher** downloads it, checks the checksum, replaces the old file and starts again. Nothing is updated without your click

## 0.3.0 (pre-release)

- **Settings:** mods can describe their settings in `mod.json` (type, default, limits, texts in several languages). The launcher shows them under **Settings** on the mod's card
- Only allowed values can be saved. Settings a mod does not describe stay hidden and untouched, and comments in `config.json` are kept
- **Check this mod** finds mistakes in the settings list. New Lua mods start with an example

## 0.2.0 (pre-release)

- **Get mods** also shows community mods from the approved projects in DCT-Mods (`sources.json`). New projects appear without a launcher update
- Every mod shows its author. Before you install a community mod, the launcher tells you who made it
- A download that contains a different mod than the one you chose is refused

## 0.1.1 (pre-release)

- Fixed a possible crash at start, before the window appears
- Fixed "The requested resource is in use" when the app is reopened right after closing it
- `load_order.txt` keeps comments, blank lines and groups where they are
- ModKit pre-releases are no longer installed. Mods use a pre-release only if there is no finished version

## 0.1.0 (pre-release)

- Finds the game, installs, repairs and removes UE4SS and the DCT ModKit
- Installs mods from DCT-Mods or a ZIP, turns them on and off, changes their order
- Asks before a mod may change game code and backs up saves first
- Save backups and restore
- Tools for modders: templates, value search, checks, log, ZIP packing
