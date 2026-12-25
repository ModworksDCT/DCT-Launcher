using System.IO.Compression;
using System.Text.Json;
using System.Text.RegularExpressions;

namespace DctLauncher;

/// <param name="Partial">On, but its code patches stay off until the player allows them. The ModKit loads the rest of the mod anyway.</param>
/// <param name="HasParts">Adds hardware parts (ModKit 0.3.0). Without the mod, a save turns them into the part they are based on.</param>
/// <param name="HasBuildables">Adds buildables (ModKit 0.6.0). Without the mod, a save loses the placed ones and their cables.</param>
public sealed record Mod(string Id, string Folder, string Name, string Description, string Version, string Author,
    bool On, bool ChangesCode, bool Approved, bool HasScript, string Problem, bool Blocked, bool HasSettings = false, bool Partial = false, bool HasParts = false, bool OnlyPatches = false,
    bool HasBuildables = false)
{
    /// <summary>Mods it needs, with their minimum version ("" for any), from "requires" in its mod.json.</summary>
    public IReadOnlyDictionary<string, string> Requires { get; init; } = new Dictionary<string, string>();
    public string MinModKit { get; init; } = "";
    /// <summary>"any" if its tweaks work for every player in co-op, otherwise "host_only" (the ModKit's default).</summary>
    public string Multiplayer { get; init; } = "host_only";
    /// <summary>What the author says about co-op, from "coop" in its mod.json. See <see cref="DctLauncher.Coop"/>.</summary>
    public string Coop { get; init; } = "";
    /// <summary>Saves keep what the mod adds only while it is on. Turning it off needs a warning and a backup.</summary>
    public bool InSaves => HasParts || HasBuildables;
}

/// <summary>What a ZIP would install. Shown before anything is copied.</summary>
public sealed record ModZip(string Id, string Name, string Version, string Author, bool ChangesCode, bool HasScript, string Replaces, bool HasParts = false,
    bool HasBuildables = false)
{
    public IReadOnlyDictionary<string, string> Requires { get; init; } = new Dictionary<string, string>();
    public bool InSaves => HasParts || HasBuildables;
}

/// <summary>
/// DCTMods/load_order.txt: one id per line, "-Id" is off, "#" starts a comment.
/// Players group this file by hand, so every line we don't change stays where and as it is.
/// </summary>
public sealed class LoadOrder
{
    sealed record Line(string Raw, string? Id = null, bool On = false);

    readonly string _file;
    readonly string _newLine = "\r\n";
    readonly List<Line> _lines = [];

    public LoadOrder(string modsDir) : this(modsDir, Path.Combine(modsDir, "load_order.txt") is var f && File.Exists(f) ? File.ReadAllText(f) : "") { }

    /// <summary>Starts from another text than the one in the file. Save writes it there.</summary>
    public LoadOrder(string modsDir, string text)
    {
        _file = Path.Combine(modsDir, "load_order.txt");
        if (text == "")
        {
            _lines.Add(new("# DCT ModKit load order"));
            _lines.Add(new("# One mod id per line, loaded from top to bottom. \"-ModId\" turns a mod off."));
            return;
        }
        if (text.Contains('\n') && !text.Contains("\r\n")) _newLine = "\n";
        var reader = new StringReader(text);
        while (reader.ReadLine() is { } raw)
        {
            var l = raw.Trim();
            if (l == "" || l[0] == '#') _lines.Add(new(raw));
            else if (l[0] == '-') _lines.Add(new(raw, l[1..].Trim()));
            else _lines.Add(new(raw, l, true));
        }
    }

    static Line Entry(string id, bool on) => new(on ? id : "-" + id, id, on);

    public int IndexOf(string id) => _lines.FindIndex(x => x.Id == id);
    // If an id is listed twice, the ModKit lets "-Id" win.
    public bool IsOn(string id) => _lines.All(x => x.Id != id || x.On);

    public void Set(string id, bool on)
    {
        var i = IndexOf(id);
        if (i < 0) { _lines.Add(Entry(id, on)); return; }
        if (IsOn(id) == on) return;
        _lines[i] = Entry(id, on);
        for (var j = _lines.Count - 1; j > i; j--) if (_lines[j].Id == id) _lines.RemoveAt(j);
    }

    public bool Remove(string id) => _lines.RemoveAll(x => x.Id == id) > 0;

    /// <summary>Lets two listed mods trade places. Everything around them stays.</summary>
    public void Swap(string a, string b)
    {
        var (i, j) = (IndexOf(a), IndexOf(b));
        (_lines[i], _lines[j]) = (_lines[j], _lines[i]);
    }

    /// <summary>Puts the mods in this order. Lines of other mods and comments keep their places.</summary>
    public void Arrange(IList<string> ids)
    {
        // Mods that are not listed are on and load last, so listing them changes nothing.
        foreach (var id in ids) if (IndexOf(id) < 0) _lines.Add(Entry(id, true));
        var slots = ids.Select(IndexOf).Order().ToList();
        for (var k = 0; k < ids.Count; k++)
            if (IndexOf(ids[k]) is var now && now != slots[k]) (_lines[now], _lines[slots[k]]) = (_lines[slots[k]], _lines[now]);
    }

    public string Text => string.Concat(_lines.Select(x => x.Raw + _newLine));
    public void Save() => Util.WriteText(_file, Text);
}

public sealed partial class ModFolder(Env env, Game game)
{
    const long MaxUnpacked = 256 * 1024 * 1024;
    string ApprovalFile => Path.Combine(game.Mods, "code_patches.txt");

    [GeneratedRegex("^[A-Za-z0-9_-]+$")] private static partial Regex IdPattern();
    public static bool IsId(string id) => IdPattern().IsMatch(id);

    // Reading ---------------------------------------------------------------------

    public List<Mod> List()
    {
        if (!Directory.Exists(game.Mods)) return [];
        var order = new LoadOrder(game.Mods);
        var approved = Approved();
        var kit = Installer.ModKitState(game).Version;
        var found = new List<(Mod Mod, List<string> Requires)>();
        foreach (var dir in Directory.EnumerateDirectories(game.Mods))
        {
            var folder = Path.GetFileName(dir);
            var file = Path.Combine(dir, "mod.json");
            if (folder[0] is '_' or '.' || !File.Exists(file)) continue;
            try
            {
                using var doc = JsonDocument.Parse(File.ReadAllText(file), Util.Lax);
                var m = doc.RootElement;
                var id = m.Str("id") ?? folder;
                var patches = HasJson(dir, "patches");
                var problem = !IdPattern().IsMatch(id) ? T("The id in its mod.json is not valid.")
                    : found.Any(x => x.Mod.Id == id) ? T("Another mod uses the same id.")
                    : m.TryGetProperty("enabled", out var en) && en.ValueKind == JsonValueKind.False ? T("Turned off in its mod.json.")
                    : m.Str("min_modkit") is { } min && kit != "" && Util.CompareVersions(kit, min) < 0
                        ? F($"Needs DCT ModKit {min} or newer.") : "";
                var script = File.Exists(Path.Combine(dir, m.Str("main") ?? "main.lua"));
                var allowed = !patches || approved.Contains(id);
                // Without permission only the patches stay off. A mod that has nothing else does nothing, so it counts as off.
                var onlyPatches = patches && !script && !HasJson(dir, "tweaks") && !HasJson(dir, "parts") && !HasJson(dir, "buildables");
                var on = order.IsOn(id) && problem == "" && (allowed || !onlyPatches);
                var needs = RequiresOf(m);
                var requires = needs.Keys.ToList();
                found.Add((new Mod(id, folder, m.Str("name") ?? id, Description(m), m.Str("version") ?? "0.0.0",
                    m.Str("author") ?? "", on,
                    patches, approved.Contains(id), script,
                    problem, problem != "", ModSettings.Parse(m, "en").Count > 0, on && !allowed, HasJson(dir, "parts"), onlyPatches,
                    HasJson(dir, "buildables"))
                {
                    Requires = needs, MinModKit = m.Str("min_modkit") ?? "",
                    Multiplayer = m.Str("multiplayer") == "any" ? "any" : "host_only",
                    Coop = Coop.Read(m.Str("coop")),
                }, requires));
            }
            catch (Exception e) when (e is JsonException or IOException or InvalidOperationException)
            {
                found.Add((new Mod(folder, folder, folder, "", "", "", false, false, false, false, T("Its mod.json can't be read."), true), []));
            }
        }
        var active = found.Where(x => x.Mod.On).Select(x => x.Mod.Id).ToHashSet();
        return [.. found.Select(x => x.Mod.On && x.Requires.FirstOrDefault(r => !active.Contains(r)) is { } r
                ? x.Mod with { Problem = F($"Needs the mod {r}, which is missing or off.") } : x.Mod)
            .OrderBy(m => order.IndexOf(m.Id) is var i && i < 0 ? int.MaxValue : i)
            .ThenBy(m => m.Id.ToLowerInvariant(), StringComparer.Ordinal)];
    }

    /// <summary>"requires": { "OtherMod": "1.2.0" }, where "" means any version. Ids that are not valid are left out.</summary>
    public static Dictionary<string, string> RequiresOf(JsonElement m) =>
        m.TryGetProperty("requires", out var rq) && rq.ValueKind == JsonValueKind.Object
            ? rq.EnumerateObject().Where(p => IdPattern().IsMatch(p.Name)).DistinctBy(p => p.Name)
                .ToDictionary(p => p.Name, p => p.Value.ValueKind == JsonValueKind.String ? p.Value.GetString()!.Trim() : "") : [];

    /// <summary>"descriptions": { "de": "..." } may hold the description in more languages.</summary>
    static string Description(JsonElement m) =>
        (m.TryGetProperty("descriptions", out var d) && d.Str(ForMods) is { } own && own.Trim() != "" ? own : m.Str("description")) ?? "";

    static bool HasJson(string dir, string sub) => Directory.Exists(Path.Combine(dir, sub))
        && Directory.EnumerateFiles(Path.Combine(dir, sub), "*.json").Any();

    /// <summary>The mod id in a line of code_patches.txt, read like the ModKit does: "#" starts a comment anywhere.</summary>
    static string ApprovedId(string line) => line.Split('#')[0].Trim();

    HashSet<string> Approved() => !File.Exists(ApprovalFile) ? [] :
        [.. File.ReadAllLines(ApprovalFile).Select(ApprovedId).Where(id => id != "")];

    public Mod Get(string id) => List().FirstOrDefault(m => m.Id == id) ?? throw new UserError(T("This mod is no longer installed."));
    public string DirOf(Mod m) => Path.Combine(game.Mods, m.Folder);

    // Changing --------------------------------------------------------------------

    /// <summary>Turns a mod on or off. Mods that change game code need Approve first.</summary>
    public void SetOn(string id, bool on)
    {
        env.RequireGameClosed();
        var m = Get(id);
        if (on && m.Blocked) throw new UserError(F($"{m.Name} can't be turned on. {m.Problem}"));
        if (on && m.ChangesCode && !m.Approved) throw new UserError(F($"{m.Name} needs your permission first."));
        var order = new LoadOrder(game.Mods);
        order.Set(id, on);
        order.Save();
    }

    /// <summary>
    /// The changes the player collected and applied in one go: mods on or off, and the load order (all usable ids).
    /// Everything is checked before load_order.txt is written once. Saves must be backed up before, see GoesOffFromSaves.
    /// </summary>
    public void Apply(IReadOnlyDictionary<string, bool> on, IReadOnlyList<string>? order)
    {
        env.RequireGameClosed();
        var list = List();
        foreach (var (id, want) in on)
        {
            var m = list.FirstOrDefault(x => x.Id == id) ?? throw new UserError(T("This mod is no longer installed."));
            if (!want || m.On) continue;
            if (m.Blocked) throw new UserError(F($"{m.Name} can't be turned on. {m.Problem}"));
            if (m.ChangesCode && !m.Approved) throw new UserError(F($"{m.Name} needs your permission first."));
        }
        var ids = list.Where(m => IsId(m.Id)).Select(m => m.Id).Distinct().ToList();
        if (order != null && (order.Count != ids.Count || order.Distinct().Count() != ids.Count || !order.All(ids.Contains)))
            throw new UserError(T("The mods changed in the meantime. Nothing was changed, look at your changes again."));
        var file = new LoadOrder(game.Mods);
        foreach (var (id, want) in on) if (list.First(x => x.Id == id).On != want) file.Set(id, want);
        if (order != null && !order.SequenceEqual(ids)) file.Arrange([.. order]);
        file.Save();
    }

    /// <summary>Mods with parts or buildables that are on now and would go off.</summary>
    public List<Mod> GoesOffFromSaves(IReadOnlyDictionary<string, bool> on) =>
        [.. List().Where(m => m.On && m.InSaves && on.TryGetValue(m.Id, out var want) && !want)];

    public void Approve(string id)
    {
        env.RequireGameClosed();
        Get(id);
        var lines = File.Exists(ApprovalFile) ? File.ReadAllLines(ApprovalFile).ToList()
            : ["# Mods that may change game code in memory. One mod id per line."];
        if (!lines.Any(l => ApprovedId(l) == id)) Util.WriteText(ApprovalFile, string.Join("\r\n", lines.Append(id)) + "\r\n");
    }

    // Settings ----------------------------------------------------------------------

    string ConfigFile(Mod m) => Path.Combine(DirOf(m), "config.json");

    List<Setting> Described(Mod m, string lang)
    {
        using var doc = JsonDocument.Parse(File.ReadAllText(Path.Combine(DirOf(m), "mod.json")), Util.Lax);
        return ModSettings.Parse(doc.RootElement, lang);
    }

    /// <summary>The settings of a mod as a config.json text would set them. Null means the default values.</summary>
    public List<Setting> SettingsFrom(string id, string? configText, string lang)
    {
        var m = Get(id);
        if (configText == null) return Described(m, lang);
        var tmp = Path.Combine(env.DataDir, "config-" + Guid.NewGuid().ToString("N") + ".json");
        try
        {
            Util.WriteText(tmp, configText);
            return ModSettings.WithCurrent(Described(m, lang), tmp);
        }
        catch (UserError) { return Described(m, lang); } // a broken config.json counts as default values
        finally { File.Delete(tmp); }
    }

    /// <summary>The text config.json would have after setting these values, starting from configText. Values the mod does not allow are left out.</summary>
    public string? ConfigWith(string id, string? configText, IReadOnlyDictionary<string, JsonElement> values)
    {
        var m = Get(id);
        var described = Described(m, "en");
        var wanted = new Dictionary<string, object>();
        foreach (var s in described)
            wanted[s.Key] = values.TryGetValue(s.Key, out var v) && s.Accept(v) is { } ok ? ok : s.Default;
        var tmp = Path.Combine(env.DataDir, "config-" + Guid.NewGuid().ToString("N") + ".json");
        try
        {
            if (configText != null) Util.WriteText(tmp, configText);
            using var doc = JsonDocument.Parse(JsonSerializer.Serialize(wanted));
            try { ModSettings.Save(described, doc.RootElement, tmp); }
            catch (UserError) { File.Delete(tmp); ModSettings.Save(described, doc.RootElement, tmp); } // broken config.json: start new
            return File.Exists(tmp) ? File.ReadAllText(tmp) : configText;
        }
        finally { File.Delete(tmp); }
    }

    public List<Setting> Settings(string id, string lang) => Get(id) is var m ? ModSettings.WithCurrent(Described(m, lang), ConfigFile(m)) : [];

    public void SaveSettings(string id, JsonElement values, string lang)
    {
        env.RequireGameClosed();
        var m = Get(id);
        ModSettings.Save(Described(m, lang), values, ConfigFile(m));
    }

    void Revoke(string id)
    {
        if (!File.Exists(ApprovalFile)) return;
        var lines = File.ReadAllLines(ApprovalFile);
        var kept = lines.Where(l => ApprovedId(l) != id).ToArray();
        if (kept.Length != lines.Length) Util.WriteText(ApprovalFile, string.Join("\r\n", kept) + "\r\n");
    }

    public void MoveUp(string id)
    {
        env.RequireGameClosed();
        var ids = List().Select(m => m.Id).Distinct().ToList();
        var i = ids.IndexOf(id);
        if (i <= 0) return;
        var order = new LoadOrder(game.Mods);
        // Mods that are not listed load last, by name. List those up to this one to keep the order.
        foreach (var x in ids.Take(i + 1).Where(x => order.IndexOf(x) < 0)) order.Set(x, true);
        order.Swap(ids[i - 1], id);
        order.Save();
    }

    /// <summary>Moves the mod out of the game into "Removed mods", so nothing is lost.</summary>
    public string Remove(string id)
    {
        env.RequireGameClosed();
        var m = Get(id);
        var target = Util.UniqueDir(env.RemovedDir, $"{m.Folder}-{Util.Stamp()}");
        Util.CopyDir(DirOf(m), target);
        Directory.Delete(DirOf(m), true);
        Revoke(id);
        var order = new LoadOrder(game.Mods);
        if (order.Remove(id)) order.Save();
        return target;
    }

    // Installing from a ZIP -------------------------------------------------------

    public ModZip Inspect(string zipFile)
    {
        try
        {
            using var zip = ZipFile.OpenRead(zipFile);
            var (prefix, manifest) = FindMod(zip);
            using var s = manifest.Open();
            using var doc = JsonDocument.Parse(s, Util.Lax);
            var m = doc.RootElement;
            var folder = prefix == "" ? "" : prefix.TrimEnd('/').Split('/')[^1];
            var id = m.Str("id") ?? folder;
            if (!IdPattern().IsMatch(id)) throw new UserError(T("This mod has no valid id in its mod.json."));
            var files = zip.Entries.Where(e => e.Name != "" && e.FullName.StartsWith(prefix, StringComparison.Ordinal))
                .Select(e => e.FullName[prefix.Length..]).ToList();
            var old = List().FirstOrDefault(x => x.Id.Equals(id, StringComparison.OrdinalIgnoreCase));
            return new ModZip(id, m.Str("name") ?? id, m.Str("version") ?? "0.0.0", m.Str("author") ?? "",
                files.Any(f => f.StartsWith("patches/", StringComparison.OrdinalIgnoreCase)),
                files.Any(f => f.EndsWith(".lua", StringComparison.OrdinalIgnoreCase)), old == null ? "" : old.Version == "" ? T("unknown") : old.Version,
                Json(files, "parts"), Json(files, "buildables")) { Requires = RequiresOf(m) };
        }
        catch (Exception e) when (e is InvalidDataException or JsonException or IOException)
        {
            throw new UserError(T("This file is not a readable mod ZIP."));
        }
    }

    static bool Json(List<string> files, string folder) =>
        files.Any(f => f.StartsWith(folder + "/", StringComparison.OrdinalIgnoreCase) && f.EndsWith(".json", StringComparison.OrdinalIgnoreCase));

    /// <summary>Helper scripts for the mod's author or reviewers. Nothing in the game uses them, so they are not installed.</summary>
    static bool IsTool(string path) => path.Replace('\\', '/').StartsWith("tools/", StringComparison.OrdinalIgnoreCase);

    static (string Prefix, ZipArchiveEntry Manifest) FindMod(ZipArchive zip)
    {
        var found = zip.Entries.Where(e => e.Name == "mod.json" && e.FullName.Count(c => c == '/') <= 2).ToList();
        if (found.Count == 0) throw new UserError(T("This ZIP has no mod.json, so it is not a DCT ModKit mod."));
        if (found.Count > 1) throw new UserError(T("This ZIP contains several mods. Install them one at a time."));
        return (found[0].FullName[..^"mod.json".Length], found[0]);
    }

    /// <summary>Installs or updates a mod. config.json, the mod's place in the order and on/off are kept.</summary>
    /// <param name="expectedId">The id the player chose. A ZIP with another mod inside is refused.</param>
    public Mod Install(string zipFile, string? expectedId = null, bool enableNew = true)
    {
        env.RequireGameClosed();
        var info = Inspect(zipFile);
        if (expectedId != null && info.Id != expectedId)
            throw new UserError(F($"This download contains the mod {info.Id} instead of {expectedId}. Nothing was installed."));
        var old = List().FirstOrDefault(m => m.Id.Equals(info.Id, StringComparison.OrdinalIgnoreCase));
        var target = Path.Combine(game.Mods, old?.Folder ?? info.Id);
        if (old == null && Directory.Exists(target))
            throw new UserError(F($"The folder DCTMods\\{info.Id} already exists but holds something else. Nothing was changed."));
        Directory.CreateDirectory(game.Mods);
        var staging = Util.UniqueDir(game.Mods, "_new-" + info.Id);
        try
        {
            using (var zip = ZipFile.OpenRead(zipFile))
            {
                var (prefix, _) = FindMod(zip);
                long total = 0;
                foreach (var e in zip.Entries.Where(e => e.Name != "" && e.FullName.StartsWith(prefix, StringComparison.Ordinal)
                    && !IsTool(e.FullName[prefix.Length..])))
                {
                    if ((total += e.Length) > MaxUnpacked) throw new UserError(T("This mod is unusually large and was not installed."));
                    var file = Installer.SafePath(staging, e.FullName[prefix.Length..]);
                    Directory.CreateDirectory(Path.GetDirectoryName(file)!);
                    e.ExtractToFile(file);
                }
            }
            if (old != null)
            {
                var config = Path.Combine(target, "config.json");
                if (File.Exists(config)) File.Copy(config, Path.Combine(staging, "config.json"), true);
                Util.CopyDir(target, Util.UniqueDir(env.RemovedDir, $"{old.Folder}-{Util.Stamp()}"));
            }
            return Put(staging, target, old, info.Id, info.ChangesCode, info.InSaves, enableNew);
        }
        catch (InvalidDataException) { throw new UserError(T("This ZIP is damaged. Nothing was installed.")); }
        finally { if (Directory.Exists(staging)) Directory.Delete(staging, true); }
    }

    Mod Put(string staging, string target, Mod? old, string id, bool changesCode, bool inSaves, bool enableNew = true)
    {
        Util.SwapDir(staging, target);
        // Windows can give a new folder the time of the old one. The report compares it with the last game.
        Directory.SetCreationTimeUtc(target, DateTime.UtcNow);
        // New game code needs a new permission.
        if (changesCode) Revoke(id);
        if (old == null || changesCode)
        {
            var order = new LoadOrder(game.Mods);
            // Turning a mod with parts or buildables off would take them out of the save, so it stays on without its patches.
            order.Set(id, old == null ? enableNew && !changesCode : old.On && old.InSaves && inSaves);
            order.Save();
        }
        return Get(id);
    }

    // Going back to an older version ----------------------------------------------

    /// <summary>The newest older version of each installed mod that an update or removal left in "Removed mods".</summary>
    public Dictionary<string, (string Version, string Dir)> Older(List<Mod> mods)
    {
        var found = new Dictionary<string, (string Version, string Dir, string Stamp)>();
        if (!Directory.Exists(env.RemovedDir)) return [];
        foreach (var dir in Directory.EnumerateDirectories(env.RemovedDir))
        {
            if (Regex.Match(dir, @"-(\d{8}-\d{6}(-\d+)?)$") is not { Success: true } stamp) continue;
            try
            {
                using var doc = JsonDocument.Parse(File.ReadAllText(Path.Combine(dir, "mod.json")), Util.Lax);
                var name = Path.GetFileName(dir)[..^stamp.Length];
                var (id, version) = (doc.RootElement.Str("id") ?? name, doc.RootElement.Str("version") ?? "0.0.0");
                var mod = mods.FirstOrDefault(m => m.Id == id);
                if (mod == null || Util.CompareVersions(version, mod.Version) >= 0) continue;
                if (found.TryGetValue(id, out var other) && string.CompareOrdinal(other.Stamp, stamp.Groups[1].Value) > 0) continue;
                found[id] = (version, dir, stamp.Groups[1].Value);
            }
            catch (Exception e) when (e is JsonException or IOException or InvalidOperationException) { } // not a usable copy
        }
        return found.ToDictionary(f => f.Key, f => (f.Value.Version, f.Value.Dir));
    }

    /// <summary>Puts the older version back with the settings it had. The current one goes to "Removed mods".</summary>
    public Mod GoBack(string id)
    {
        env.RequireGameClosed();
        var mods = List();
        var now = mods.FirstOrDefault(m => m.Id == id) ?? throw new UserError(T("This mod is no longer installed."));
        if (!Older(mods).TryGetValue(id, out var old)) throw new UserError(T("There is no older version of this mod."));
        var staging = Util.UniqueDir(game.Mods, "_new-" + id);
        try
        {
            Util.CopyDir(old.Dir, staging);
            Util.CopyDir(DirOf(now), Util.UniqueDir(env.RemovedDir, $"{now.Folder}-{Util.Stamp()}"));
            return Put(staging, DirOf(now), now, id, HasJson(staging, "patches"), HasJson(staging, "parts") || HasJson(staging, "buildables"));
        }
        finally { if (Directory.Exists(staging)) Directory.Delete(staging, true); }
    }
}
