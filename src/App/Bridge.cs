using System.Diagnostics;
using System.Text.Json;

namespace DctLauncher;

/// <summary>Runs the commands of the page. Every command gets one answer: a result or an error text.</summary>
sealed class Bridge
{
    readonly Env _env;
    readonly Form _window;
    readonly Action<object> _send;
    readonly Releases _releases;
    readonly Backups _backups;
    readonly SteamNews _steamNews = new();
    readonly PlayHistory _playHistory;
    readonly Installer _installer;
    readonly Resets _resets;
    readonly SemaphoreSlim _one = new(1, 1);
    Game? _game;
    string? _zip; // ZIP the player picked and was asked about
    int _busy;
    readonly string[] _args;
    bool _updated; // This start follows an update. Reported once.

    string HiddenFile => Path.Combine(_env.DataDir, "hidden-report.txt"); // the game whose report the player closed
    string SettingsFile => Path.Combine(_env.DataDir, "game-folder.txt");
    public bool Busy => _busy > 0;

    public Bridge(Env env, string? gamePath, string? sourcesFile, string[] args, Form window, Action<object> send)
    {
        (_env, _window, _send, _args) = (env, window, send, args);
        _updated = args.Contains(Updater.Done);
        _releases = new Releases(env, null, sourcesFile);
        _backups = new Backups(env);
        _playHistory = new PlayHistory(env);
        // The exe that did the update needs a moment to close.
        _ = Task.Run(async () => { await Task.Delay(_updated ? 5000 : 0); await _one.WaitAsync(); try { _releases.RemoveOldLaunchers(); } finally { _one.Release(); } });
        _installer = new Installer(env, _releases, _backups);
        _resets = new Resets(env, _backups);
        var saved = File.Exists(SettingsFile) ? File.ReadAllText(SettingsFile).Trim() : null;
        var path = gamePath ?? (Game.IsGame(saved) ? saved : Game.Find());
        if (Game.IsGame(path)) _game = new Game(Path.GetFullPath(path!));
    }

    public async Task Handle(string json, List<string> files)
    {
        var id = 0;
        try
        {
            using var doc = JsonDocument.Parse(json);
            var m = doc.RootElement.Clone();
            id = m.GetProperty("id").GetInt32();
            var cmd = m.Str("cmd") ?? "";
            string A(string name) => m.Str(name) ?? "";

            // Windows dialogs must run on the window's own thread.
            if (_window is MainForm window)
            {
                switch (cmd)
                {
                    case "windowMinimize": window.Minimize(); return;
                    case "windowMaximize": window.ToggleMaximized(); return;
                    case "windowClose": window.Close(); return;
                }
            }
            if (cmd == "chooseFolder") { ChooseFolder(); _send(new { id, ok = true }); return; }
            if (cmd == "steamNews")
            {
                var news = await _steamNews.Get(Lang.Shown);
                _send(new { id, ok = true, result = news });
                return;
            }
            if (cmd == "openSteamNews")
            {
                Shell(SteamNews.Link(A("article"), Lang.Shown));
                _send(new { id, ok = true });
                return;
            }
            if (cmd == "pickZip")
            {
                using var d = new OpenFileDialog { Title = T("Choose a mod ZIP"), Filter = "Mod ZIP (*.zip)|*.zip" };
                if (d.ShowDialog(_window) != DialogResult.OK) { _send(new { id, ok = true }); return; }
                files = [d.FileName];
                cmd = "dropZip";
            }
            object? result = null;
            await _one.WaitAsync();
            var changes = cmd is not ("running" or "state" or "texts" or "checkLauncher" or "log" or "settings" or "open" or "dropZip" or "copyReport" or "hideReport" or "needs" or "profileCode" or "modVersions");
            if (changes) Interlocked.Increment(ref _busy);
            try { result = await Task.Run(() => Run(cmd, A, m, files)); }
            finally { if (changes) Interlocked.Decrement(ref _busy); _one.Release(); }
            _send(new { id, ok = true, result });
        }
        catch (Exception e)
        {
            _send(new { id, ok = false, error = e switch
            {
                UserError => e.Message,
                UnauthorizedAccessException => T("Windows did not allow a change in this folder. Close programs that use it, or check its permissions."),
                IOException => F($"A file could not be read or changed: {e.Message}"),
                _ => F($"Something unexpected went wrong: {e.Message}"),
            } });
        }
    }

    Game G => _game ?? throw new UserError(T("Choose your game folder first."));
    ModFolder Mods => new(_env, G);
    GameLog Log => new(G);
    Report Report => new(_env, G);
    Profiles Profiles => new(_env, G, Mods, _backups);

    string CurrentProfile()
    {
        if (_game == null) return "1";
        try { return Profiles.ActiveId; }
        catch (UserError) { return "1"; }
    }

    void SavePlayTime()
    {
        if (_game is { } game) _playHistory.Collect(game, CurrentProfile(), _env.IsGameRunning());
    }

    async Task<Release> FindRelease(List<Release> catalog, string mod, string version)
    {
        var offer = catalog.FirstOrDefault(r => r.Id == mod) ?? throw new UserError(T("This mod is no longer available on GitHub."));
        if (version == "" || offer.Version == version) return offer;
        return (await _releases.Versions(offer)).FirstOrDefault(r => r.Version == version)
            ?? throw new UserError(T("This mod version is no longer available."));
    }

    async Task<object?> Run(string cmd, Func<string, string> a, JsonElement m, List<string> files)
    {
        switch (cmd)
        {
            case "running":
            {
                var running = _env.IsGameRunning();
                var profile = CurrentProfile();
                var playSeconds = _game is { } game ? _playHistory.Collect(game, profile, running) : 0;
                return new { running, playSeconds };
            }
            case "state": return await State(m.TryGetProperty("refresh", out var r) && r.ValueKind == JsonValueKind.True);
            case "texts": return Language();
            case "language": Lang.Save(_env, a("to")); return Language();
            case "setup":
                await _installer.Install(G, step => _send(new { ev = "step", step }));
                return null;
            case "removeSupport": return _installer.Remove(G);
            case "reset": return _resets.Create(G);
            case "undoReset": _resets.Restore(G, a("reset")); return null;
            case "copyReport":
                var text = Report.Text(Application.ProductVersion, Mods.List());
                _window.Invoke(() => Clipboard.SetText(text));
                return null;
            case "hideReport": Util.WriteText(HiddenFile, a("run")); return null;
            case "checkLauncher":
            {
                var newest = await _releases.Launcher(true);
                if (_releases.Failed(Source.Launcher)) throw new UserError(_releases.Problem);
                return newest != null && Util.CompareVersions(newest.Version, Application.ProductVersion) > 0 ? newest.Version : "";
            }
            case "updateLauncher":
            {
                var latest = await _releases.Launcher(false) ?? throw new UserError(T("The new version is no longer available on GitHub."));
                Updater.Start(await _releases.Download(latest), _args);
                _window.BeginInvoke(Application.Exit);
                return null;
            }
            case "play":
            {
                var options = Options.Load(_env);
                // The game may be running already, then its saves are in use.
                var running = _env.IsGameRunning();
                var daily = options.DailyBackup && !running && _backups.Daily() != null;
                Shell($"steam://rungameid/{Game.SteamAppId}");
                if (!running && _game is { } game) _playHistory.Start(game, CurrentProfile());
                if (options.CloseOnPlay) _ = Task.Delay(2500).ContinueWith(_ => _window.BeginInvoke(Application.Exit));
                return new { saved = daily, close = options.CloseOnPlay };
            }
            case "options": return Options.Load(_env);
            case "saveOptions":
            {
                var o = Options.Load(_env);
                if (m.TryGetProperty("dailyBackup", out var db) && db.ValueKind is JsonValueKind.True or JsonValueKind.False) o = o with { DailyBackup = db.GetBoolean() };
                if (m.TryGetProperty("closeOnPlay", out var cp) && cp.ValueKind is JsonValueKind.True or JsonValueKind.False) o = o with { CloseOnPlay = cp.GetBoolean() };
                o.Save(_env);
                return o;
            }

            case "needs":
            {
                var store = (await _releases.Mods(false)).Mods;
                var installed = a("profile") == "" ? null : Profiles.ModsIn(a("profile"), Mods.List());
                ModZip need;
                if (a("mod") == "") need = Mods.Inspect(_zip ?? throw new UserError(T("Choose the ZIP again.")));
                else
                {
                    var release = await FindRelease(store, a("mod"), a("version"));
                    need = Mods.Inspect(await _releases.Download(release));
                }
                return await Needs(need, store, installed);
            }
            case "installProfile": return await InstallProfile(a("profile"), a("mod"), m);
            case "install":
            {
                var release = await FindRelease((await _releases.Mods(false)).Mods, a("mod"), a("version"));
                _env.RequireGameClosed();
                var zip = await _releases.Download(release);
                if (a("version") != "" && Mods.List().FirstOrDefault(x => x.Id == release.Id) is { } installed &&
                    Util.CompareVersions(release.Version, installed.Version) < 0)
                    BackupForParts("Before going back to an older version of ", release.Id);
                var deps = await InstallNeeds(m);
                return new { mod = Mods.Install(zip, release.Id), deps };
            }
            case "modVersions":
            {
                var catalog = (await _releases.Mods(false)).Mods;
                var offer = catalog.FirstOrDefault(r => r.Id == a("mod"));
                if (offer == null) return Array.Empty<object>();
                var versions = await _releases.Versions(offer);
                return versions.Select(r => new { r.Id, r.Version, r.Title, r.Experimental, r.Community }).ToList();
            }
            case "apply":
            {
                var on = m.TryGetProperty("on", out var o) && o.ValueKind == JsonValueKind.Object
                    ? o.EnumerateObject().Where(p => p.Value.ValueKind is JsonValueKind.True or JsonValueKind.False).ToDictionary(p => p.Name, p => p.Value.GetBoolean()) : [];
                List<string>? order = m.TryGetProperty("order", out var ord) && ord.ValueKind == JsonValueKind.Array
                    ? [.. ord.EnumerateArray().Select(x => x.GetString() ?? "")] : null;
                _env.RequireGameClosed();
                // Saves lose the new parts and buildables of mods that go off, so they are copied first.
                var off = Mods.GoesOffFromSaves(on);
                var safe = off.Count > 0 && _backups.Create("Before turning off " + string.Join(", ", off.Select(x => x.Id))) != null;
                Mods.Apply(on, order);
                return safe;
            }
            case "approve":
                _env.RequireGameClosed();
                var saved = _backups.Create("Before allowing " + a("mod"));
                Mods.Approve(a("mod"));
                Mods.SetOn(a("mod"), true);
                return saved != null;
            case "back":
            {
                var safe = BackupForParts("Before going back to an older version of ", a("mod"));
                return new { mod = Mods.GoBack(a("mod")), safe };
            }
            case "profileNew": SavePlayTime(); return Profiles.Create(a("name"), m.GetProperty("allOff").GetBoolean());
            case "profileDuplicate": return Profiles.Duplicate(a("profile"), a("name"));
            case "profileUse": SavePlayTime(); return Profiles.Switch(a("profile"));
            case "profileRename": return Profiles.Rename(a("profile"), a("name"));
            case "profileDelete":
            {
                SavePlayTime();
                var change = Profiles.Delete(a("profile"), a("replacement"));
                _playHistory.Forget(G, a("profile"));
                return change;
            }
            case "profileCode":
            {
                var code = Profiles.Code(a("profile"));
                _window.Invoke(() => Clipboard.SetText(code));
                return code;
            }
            case "profileImport": SavePlayTime(); return Profiles.Import(a("code"));
            case "settings": return Mods.Settings(a("mod"), ForMods);
            case "saveSettings": Mods.SaveSettings(a("mod"), m.GetProperty("values"), ForMods); return null;
            case "remove":
            {
                var safe = BackupForParts("Before removing ", a("mod"));
                Mods.Remove(a("mod"));
                return safe;
            }
            case "dropZip":
                if (files.Count != 1 || !files[0].EndsWith(".zip", StringComparison.OrdinalIgnoreCase)) throw new UserError(T("Drop one mod ZIP at a time."));
                var info = Mods.Inspect(files[0]);
                _zip = files[0];
                return info;
            case "installZip":
            {
                var zip = _zip ?? throw new UserError(T("Choose the ZIP again."));
                _env.RequireGameClosed();
                var deps = await InstallNeeds(m);
                _zip = null;
                return new { mod = Mods.Install(zip), deps };
            }

            case "backup": return _backups.Create("Made by you") ?? throw new UserError(T("There are no saves to back up yet."));
            case "restore": _backups.Restore(a("backup")); return null;

            case "log": return Log.Lines(m.GetProperty("onlyMods").GetBoolean());
            case "open": await Open(a("what"), a("mod")); return null;
            default: throw new UserError(T("Unknown command."));
        }
    }

    static object Language() => new
    {
        shown = Shown, chosen = Chosen, texts = Texts, names = All.Select(l => new { id = l.Key, name = l.Value }),
        windows = All.GetValueOrDefault(Lang.Windows, All["en"]),
    };

    async Task<object> State(bool refresh)
    {
        var backups = _backups.List().Select(b => new { b.Id, time = b.Time, reason = Backups.ReasonText(b.Reason), b.Files, b.Bytes,
            saves = b.Saves.Select(x => new { name = x.Name, bytes = x.Bytes }) }).ToList();
        var version = Application.ProductVersion;
        var store = new Store([], []);
        var kitLatest = "";
        var offline = "";
        var launcher = "";
        try
        {
            store = await _releases.Mods(refresh);
            kitLatest = (await _releases.ModKit(refresh))?.Version ?? "";
        }
        catch (UserError e) { offline = e.Message; }
        if (offline == "" && Updater.Possible)
            try { launcher = (await _releases.Launcher(refresh))?.Version ?? ""; }
            catch (UserError) { } // Mods matter more than this hint.
        if (offline == "") offline = _releases.Problem; // Older lists are shown then.

        var catalogue = store.Mods.Select(s => new { s.Id, s.Version, s.Title, s.Summary, s.Experimental, s.Author, s.Repo, s.Community, s.News, s.Downloads, s.Published, s.Builds, s.Coop });
        var launcherUpdate = Util.CompareVersions(launcher, version) > 0 ? launcher : "";
        if (_game is not { } g || !Game.IsGame(g.Root))
            return new { version, launcherUpdate, game = (string?)null, backups, running = false, store = catalogue, store.Missing, offline, mods = Array.Empty<Mod>() };

        var updated = _updated;
        _updated = false;
        var kit = Installer.ModKitState(g);
        var mods = Mods.List();
        object? profiles = null;
        try { if (Profiles.List(mods) is { } p) profiles = new { active = p.Active, all = p.All }; }
        catch (UserError e) { profiles = new { problem = e.Message }; } // The mods still work.
        var running = _env.IsGameRunning();
        var playSeconds = _playHistory.Collect(g, CurrentProfile(), running);
        var run = running ? null : Report.Last(mods);
        return new
        {
            version,
            launcherUpdate,
            updated,
            game = g.Root,
            running,
            playSeconds,
            run,
            runHidden = run == null || (File.Exists(HiddenFile) && File.ReadAllText(HiddenFile) == run.Id),
            reset = _resets.List(g).FirstOrDefault(),
            ue4ss = Installer.Ue4ssState(g),
            modkit = kit,
            modkitUpdate = kit.State == "ok" && Util.CompareVersions(kitLatest, kit.Version) > 0 ? kitLatest : "",
            mods,
            profiles,
            older = Mods.Older(mods).ToDictionary(o => o.Key, o => o.Value.Version),
            store = catalogue,
            gameBuild = g.Build,
            options = Options.Load(_env),
            missing = store.Missing,
            offline,
            backups,
            documents = _env.DocumentsDir,
        };
    }

    void ChooseFolder()
    {
        using var d = new FolderBrowserDialog { Description = T("Choose the DataCenter Tycoon folder"), UseDescriptionForTitle = true, InitialDirectory = _game?.Root ?? "" };
        if (d.ShowDialog(_window) != DialogResult.OK) return;
        if (!Game.IsGame(d.SelectedPath))
            throw new UserError(T("DataCenter Tycoon is not in this folder. In Steam, right-click the game and choose Manage, then Browse local files."));
        _game = new Game(d.SelectedPath);
        Util.WriteText(SettingsFile, d.SelectedPath);
    }

    /// <summary>
    /// What a mod needs from "requires" that is not installed in a fitting version: mods from the list that come with it,
    /// mods that are nowhere to be found, and installed mods that are off. Looks into the needed mods too.
    /// </summary>
    async Task<object> Needs(ModZip info, List<Release> store, List<Mod>? installed = null)
    {
        installed ??= Mods.List();
        var add = new List<Release>();
        var lost = new List<object>();
        var off = new List<string>();
        var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase) { info.Id };
        var todo = new Queue<IReadOnlyDictionary<string, string>>([info.Requires]);
        while (todo.Count > 0 && seen.Count < 50)
            foreach (var (id, min) in todo.Dequeue())
            {
                if (!seen.Add(id)) continue;
                var have = installed.FirstOrDefault(x => x.Id.Equals(id, StringComparison.OrdinalIgnoreCase));
                if (have != null && (min == "" || Util.CompareVersions(have.Version, min) >= 0))
                {
                    if (!have.On) off.Add(have.Id);
                    continue;
                }
                var r = store.FirstOrDefault(x => x.Id.Equals(id, StringComparison.OrdinalIgnoreCase));
                if (r == null || (min != "" && Util.CompareVersions(r.Version, min) < 0)) { lost.Add(new { id, version = min }); continue; }
                add.Add(r);
                todo.Enqueue(Mods.Inspect(await _releases.Download(r)).Requires);
            }
        return new
        {
            install = add.Select(r => new { r.Id, r.Title, r.Version, r.Author, r.Community, update = installed.Any(x => x.Id.Equals(r.Id, StringComparison.OrdinalIgnoreCase)) }),
            missing = lost,
            off,
        };
    }

    static IEnumerable<string> RequestedIds(JsonElement m, string name) =>
        m.TryGetProperty(name, out var e) && e.ValueKind == JsonValueKind.Array
            ? e.EnumerateArray().Select(x => x.GetString() ?? "").Where(ModFolder.IsId) : [];

    async Task<object> InstallProfile(string profile, string id, JsonElement request)
    {
        _env.RequireGameClosed();
        var installed = Profiles.ModsIn(profile, Mods.List());
        var store = (await _releases.Mods(false)).Mods;
        var releases = RequestedIds(request, "deps").Reverse().Append(id).Distinct()
            .Select(mod => store.FirstOrDefault(r => r.Id == mod) ?? throw new UserError(T("This mod is no longer available on GitHub.")))
            .Where(r => !installed.Any(m => m.Id == r.Id && Util.CompareVersions(m.Version, r.Version) >= 0)).ToList();
        var downloads = new List<(Release Release, string Path)>();
        foreach (var release in releases)
        {
            var path = await _releases.Download(release);
            if (Mods.Inspect(path).Id != release.Id)
                throw new UserError(T("The download does not contain the selected mod."));
            downloads.Add((release, path));
        }
        _env.RequireGameClosed();
        foreach (var (release, path) in downloads)
            Mods.Install(path, release.Id, enableNew: false);
        var enable = downloads.Select(x => x.Release.Id).Concat(RequestedIds(request, "deps"))
            .Concat(RequestedIds(request, "turnOn")).Append(id);
        var ask = Profiles.EnableInstalled(profile, enable);
        return new { ask };
    }

    /// <summary>Installs the needed mods the player agreed to ("deps", ids from the list) and turns on needed mods that are off ("turnOn").</summary>
    async Task<object> InstallNeeds(JsonElement m)
    {
        var store = (await _releases.Mods(false)).Mods;
        var done = new List<string>();
        var ask = new List<string>();
        // The deepest needs come last in the list, and are installed first.
        foreach (var id in RequestedIds(m, "deps").Reverse())
        {
            var r = store.FirstOrDefault(x => x.Id == id) ?? throw new UserError(T("This mod is no longer available on GitHub."));
            var mod = Mods.Install(await _releases.Download(r), r.Id);
            done.Add(mod.Name);
            if (!mod.On && mod.ChangesCode) ask.Add(mod.Name);
        }
        foreach (var id in RequestedIds(m, "turnOn"))
        {
            var mod = Mods.List().FirstOrDefault(x => x.Id == id);
            if (mod == null || mod.On || mod.Blocked) continue;
            if (mod.ChangesCode && !mod.Approved) { ask.Add(mod.Name); continue; }
            Mods.SetOn(id, true);
            done.Add(mod.Name);
        }
        return new { done, ask };
    }

    /// <summary>Saves lose the new parts and buildables of a mod that is off or gone, so they are copied first. False if there was nothing to do.</summary>
    bool BackupForParts(string reason, string id)
    {
        _env.RequireGameClosed();
        return Mods.Get(id).InSaves && _backups.Create(reason + id) != null;
    }

    async Task Open(string what, string mod)
    {
        switch (what)
        {
            case "mods": Directory.CreateDirectory(G.Mods); Shell(G.Mods); break;
            case "mod": Shell(Mods.DirOf(Mods.Get(mod))); break;
            case "documents": Directory.CreateDirectory(_env.DocumentsDir); Shell(_env.DocumentsDir); break;
            case "backups": Directory.CreateDirectory(_env.BackupsDir); Shell(_env.BackupsDir); break;
            case "removed": Directory.CreateDirectory(_env.RemovedDir); Shell(_env.RemovedDir); break;
            case "launcherPage": Shell("https://github.com/ModworksDCT/DCT-Launcher/releases"); break;
            case "addMods": Shell("https://github.com/ModworksDCT/DCT-Mods/blob/main/CONTRIBUTING.md"); break;
            case "page":
                var r = (await _releases.Mods(false)).Mods.FirstOrDefault(r => r.Id == mod);
                if (r != null && new Source(r.Repo, r.Author).Holds(r.Page)) Shell(r.Page);
                break;
        }
    }

    static void Shell(string target) => Process.Start(new ProcessStartInfo(target) { UseShellExecute = true })?.Dispose();
}
