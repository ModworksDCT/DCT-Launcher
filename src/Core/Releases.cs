using System.Collections.Concurrent;
using System.Net;
using System.Text.Json;
using System.Text.RegularExpressions;

namespace DctLauncher;

public sealed record Release(string Id, string Version, string Title, string Summary, bool Experimental,
    string Url, string Sha256, long Size, string Page, string Repo = "", string Author = "", bool Community = false,
    IReadOnlyList<News>? News = null)
{
    /// <summary>Downloads of all versions together: download_count of every asset Id-v*.zip in the release list.</summary>
    public long Downloads { get; init; }
    /// <summary>When the offered version was published (UTC), for sorting by newest.</summary>
    public DateTime Published { get; init; }
    /// <summary>Game builds the author tested the offered version with, from a line like "Game build: 27393617".</summary>
    public IReadOnlyList<string> Builds { get; init; } = [];
    /// <summary>What the author says about co-op in the offered version, from a line like "Co-op: working". See <see cref="DctLauncher.Coop"/>.</summary>
    public string Coop { get; init; } = "";
}

/// <summary>Does a mod work in co-op? Only its author can say: in a line of the release text ("Co-op: working") and as "coop" in mod.json.</summary>
public static partial class Coop
{
    public const string Working = "working", Testing = "testing", NotSupported = "not_supported";

    /// <summary>One of the three values, or "" for anything else.</summary>
    public static string Read(string? text) => Regex.Replace((text ?? "").Trim().ToLowerInvariant(), @"[\s_-]+", " ") switch
    {
        "working" or "works" or "supported" => Working,
        "testing" or "test" or "in testing" => Testing,
        "not supported" or "unsupported" or "not working" => NotSupported,
        _ => "",
    };

    // The whole line, so that a sentence such as "Co-op: every player needs this mod" says nothing. Markdown around it is allowed.
    [GeneratedRegex(@"^[-*>_\s]*co-?op[*_]*\s*:[*_]*\s*(?<s>[a-z _-]+?)[*_.\s]*$", RegexOptions.IgnoreCase)] private static partial Regex Line();

    public static string OfLine(string line) => Line().Match(line.Trim()) is { Success: true } m ? Read(m.Groups["s"].Value) : "";

    /// <summary>The first such line of a release text, or "".</summary>
    public static string OfText(string body) => body.ReplaceLineEndings("\n").Split('\n').Select(OfLine).FirstOrDefault(s => s != "") ?? "";
}

/// <summary>What a release text says about its changes. Lines that start with "- " are a list. Published: when the release came out, or default.</summary>
public sealed record News(string Version, List<string> Lines, DateTime Published = default, bool Experimental = false);

/// <summary>A GitHub repo with mods. Mods: the only ids it may offer, or null for our own repos.</summary>
public sealed record Source(string Repo, string Author, IReadOnlyList<string>? Mods = null)
{
    public static readonly Source Own = new("ModworksDCT/DCT-Mods", "MajinBarx");
    public static readonly Source Kit = new("ModworksDCT/DCTModKit", "MajinBarx");
    public static readonly Source Launcher = new("ModworksDCT/DCT-Launcher", "MajinBarx");

    /// <summary>The GitHub accounts of MajinBarx. Repos may move between them with a GitHub transfer.</summary>
    public static readonly string[] OwnAccounts = ["ModworksDCT", "MajinBarx"];

    /// <summary>Decided by the GitHub account, because anyone could write any author into the list.</summary>
    public bool Community => !OwnAccounts.Contains(Repo.Split('/')[0], StringComparer.OrdinalIgnoreCase);

    /// <summary>Where the repo may be: for an own repo the same name under each own account, otherwise only the repo itself.</summary>
    public IEnumerable<string> Homes => Community ? [Repo] : OwnAccounts.Select(a => a + "/" + Repo.Split('/')[1]);

    /// <summary>True if the link points into this repo (or, for an own repo, the same repo under the other own account).</summary>
    public bool Holds(string url, string path = "") =>
        Homes.Any(h => url.StartsWith($"https://github.com/{h}/{path}", StringComparison.OrdinalIgnoreCase));

    /// <summary>Reads sources.json. Entries that are not valid are left out, so one mistake never hides the others.</summary>
    public static List<Source> ParseList(string json)
    {
        using var doc = JsonDocument.Parse(json, Util.Lax);
        if (doc.RootElement.ValueKind != JsonValueKind.Array) throw new JsonException("sources.json must be a list.");
        var list = new List<Source>();
        foreach (var e in doc.RootElement.EnumerateArray())
        {
            var repo = e.Str("repo") ?? "";
            if (!Regex.IsMatch(repo, @"^[A-Za-z0-9-]+/[A-Za-z0-9._-]+\z") || repo.Split('/')[1].Trim('.') == "") continue;
            if (list.Any(s => s.Repo.Equals(repo, StringComparison.OrdinalIgnoreCase))) continue;
            if (!e.TryGetProperty("mods", out var m) || m.ValueKind != JsonValueKind.Array) continue;
            var mods = m.EnumerateArray().Where(x => x.ValueKind == JsonValueKind.String).Select(x => x.GetString()!).ToList();
            var author = (e.Str("author") ?? "").Trim();
            if (mods.Count == 0) continue;
            var source = new Source(repo, author == "" ? repo.Split('/')[0] : author, mods);
            if (!source.Community) source = source with { Author = "MajinBarx" };
            else if (author.Equals("MajinBarx", StringComparison.OrdinalIgnoreCase)) source = source with { Author = repo.Split('/')[0] };
            list.Add(source);
        }
        return list;
    }
}

/// <summary>All mods on offer. Missing: authors whose mods could not be loaded this time.</summary>
public sealed record Store(List<Release> Mods, List<string> Missing);

/// <summary>Release lists and downloads from GitHub. Nothing is used before its checksum matches.</summary>
public sealed partial class Releases
{
    // Tested with this exact build; later UE4SS builds may behave differently.
    public static readonly Release Ue4ss = new("UE4SS", "4.0.0", "UE4SS", "", false,
        "https://github.com/UE4SS-RE/RE-UE4SS/releases/download/v4.0.0/UE4SS_v4.0.0.zip",
        "251ad0d1381a241750e036f5918cbf2b5d7ec58ebc608cb2dd09d459d0c81e45", 8758673,
        "https://github.com/UE4SS-RE/RE-UE4SS/releases/tag/v4.0.0");
    public const string Ue4ssDllSha = "3843d81a8280096b0de3c750eebf15507e374c250dc551cbf07e7be7acc1e2ba";

    /// <summary>True if the last request failed and an older list is used instead.</summary>
    public bool Failed(Source s) => _failed.ContainsKey(s.Repo);

    /// <summary>Why the lists may be older than they should be, or "". A single community repo that is gone doesn't count.</summary>
    public string Problem
    {
        get
        {
            var limits = _failed.Values.Where(f => f.Until != null).ToList();
            if (limits.Count > 0) return Reason(limits.Max(f => f.Until));
            return Failed(Source.Own) || Failed(Source.Kit) || Failed(Source.Launcher) ? Reason(null) : "";
        }
    }

    // Rounded up to the next full minute. GitHub resets on the full second, so a few seconds for the answer don't count.
    static string Reason(DateTime? until) => until?.AddSeconds(55).ToLocalTime().ToString("HH:mm", System.Globalization.CultureInfo.InvariantCulture) is { } time
        ? F($"GitHub doesn't allow more requests right now. Try again after {time}.")
        : T("GitHub can't be reached right now. Check your connection and try again.");

    // The approved community repos. Adding one there needs no new launcher version.
    // After a move to the other own account the old address may be gone, so the new one is asked then.
    static readonly string[] SourceLists = [.. Source.OwnAccounts.Select(a => $"https://raw.githubusercontent.com/{a}/DCT-Mods/main/sources.json")];
    // The release lists of all projects in one file, written about every 20 minutes by a GitHub Action in DCT-Mods (tools/build_index.py).
    // Files like this don't count towards GitHub's limit of 60 API requests per hour.
    static readonly string[] IndexUrls = [.. Source.OwnAccounts.Select(a => $"https://raw.githubusercontent.com/{a}/DCT-Mods/index/index.json")];
    /// <summary>
    /// GitHub may start the Action hours late. New versions then show up later, which is better than using up the limit,
    /// so only a much older index counts as given up. The projects are asked directly then.
    /// </summary>
    static readonly TimeSpan MaxIndexAge = TimeSpan.FromHours(24);
    const long MaxDownload = 64 * 1024 * 1024, MaxLauncher = 256 * 1024 * 1024;
    const string LauncherId = "DCT-Launcher";
    static readonly TimeSpan Pause = TimeSpan.FromMinutes(5);
    // Every look for new mods asks once per repo, and GitHub allows 60 requests per hour. So a list this new is not asked for again.
    static readonly TimeSpan JustLoaded = TimeSpan.FromMinutes(2), StillNew = TimeSpan.FromMinutes(15);
    readonly string? _sourcesFile;
    /// <param name="Until">When GitHub allows requests again (UTC), or null if something else went wrong.</param>
    sealed record Failure(DateTime At, DateTime? Until);
    readonly ConcurrentDictionary<string, Failure> _failed = new();
    Failure? _limit;
    sealed record ReleaseIndex(DateTime Time, Dictionary<string, string> Repos);
    readonly SemaphoreSlim _indexOne = new(1, 1);
    ReleaseIndex? _index;
    DateTime _indexAsked;
    readonly string _cache;
    readonly HttpClient _http;

    /// <param name="sourcesFile">A local sources.json to use instead of the published one, for testing.</param>
    public Releases(Env env, HttpMessageHandler? handler = null, string? sourcesFile = null)
    {
        _sourcesFile = sourcesFile;
        _cache = Path.Combine(env.DataDir, "cache");
        _http = handler == null ? new HttpClient() : new HttpClient(handler);
        _http.MaxResponseContentBufferSize = 32 * 1024 * 1024;
        _http.Timeout = TimeSpan.FromMinutes(5);
        _http.DefaultRequestHeaders.UserAgent.ParseAdd("ModRack-Launcher");
    }

    /// <summary>The newest finished ModKit, or null. Every mod depends on it, so pre-releases are never offered.</summary>
    public async Task<Release?> ModKit(bool refresh) =>
        Parse(await Fetch(Source.Kit, refresh), Source.Kit, "DCTModKit").FirstOrDefault(r => !r.Experimental);

    /// <summary>The newest launcher, or null. A pre-release is only offered while there is no finished version.</summary>
    public async Task<Release?> Launcher(bool refresh) =>
        ParseLauncher(await Fetch(Source.Launcher, refresh));

    /// <summary>The file is ModRack-Launcher.exe from 1.0.0 on. Releases also carry DCT-Launcher.exe, which older launchers look for.</summary>
    public static Release? ParseLauncher(string json) =>
        new[] { ExeName, OldExeName }.SelectMany(name => Parse(json, Source.Launcher, LauncherId, name))
            .OrderBy(r => r.Experimental).ThenByDescending(r => r.Version, Comparer<string>.Create(Util.CompareVersions)).FirstOrDefault();
    public const string ExeName = "ModRack-Launcher.exe", OldExeName = "DCT-Launcher.exe";

    /// <summary>Deletes launchers that were downloaded for an update.</summary>
    public void RemoveOldLaunchers()
    {
        if (!Directory.Exists(_cache)) return;
        foreach (var f in Directory.GetFiles(_cache, LauncherId + "-*.exe"))
            try { File.Delete(f); } catch (Exception e) when (e is IOException or UnauthorizedAccessException) { }
    }

    /// <summary>Our own mods first, then the approved community repos. An id that is taken can't be offered again.</summary>
    public async Task<Store> Mods(bool refresh)
    {
        var mods = Parse(await Fetch(Source.Own, refresh), Source.Own);
        var missing = new List<string>();
        List<Source> sources = [];
        try { sources = await Sources(refresh); }
        catch (UserError) { missing.Add(T("the community")); }

        var found = await Task.WhenAll(sources.Select(async s =>
        {
            // GitHub allows 60 requests per hour, so a repo that failed is not asked again right away.
            try { return Parse(await Fetch(s, refresh, _failed.TryGetValue(s.Repo, out var f) && DateTime.UtcNow - f.At < Pause), s); }
            catch (UserError) { return null; }
        }));
        var taken = new HashSet<string>(mods.Select(m => m.Id), StringComparer.OrdinalIgnoreCase) { "DCTModKit", "UE4SS" };
        for (var i = 0; i < sources.Count; i++)
            if (found[i] is { } list) mods.AddRange(list.Where(m => taken.Add(m.Id)));
            else missing.Add(sources[i].Author);
        return new Store(mods, missing);
    }

    public async Task<List<Release>> Versions(Release offered)
    {
        var source = new Source(offered.Repo, offered.Author, [offered.Id]);
        var versions = new List<Release>();
        Parse(await Fetch(source, false), source, versions: versions);
        return [.. versions.DistinctBy(r => r.Version)
            .OrderByDescending(r => r.Version, Comparer<string>.Create(Util.CompareVersions))];
    }

    async Task<List<Source>> Sources(bool refresh)
    {
        if (_sourcesFile == null)
            return Source.ParseList(await Fetch("sources", SourceLists, j => Source.ParseList(j), refresh, false, "[]"));
        try { return Source.ParseList(File.ReadAllText(_sourcesFile)); }
        catch (Exception e) when (e is IOException or JsonException) { throw new UserError(F($"The local sources.json can't be read. {e.Message}")); }
    }

    async Task<string> Fetch(Source s, bool refresh, bool paused = false)
    {
        var file = CacheFile(s.Repo.Replace('/', '~'));
        if (IsNew(file, refresh)) return File.ReadAllText(file);
        if (await Index(refresh) is { } index && s.Homes.Select(h => index.Repos.GetValueOrDefault(h)).FirstOrDefault(j => j != null) is { } json)
        {
            // A list that was asked for directly may be newer than the index. The file gets the time of the index, so this can be compared.
            if (File.Exists(file) && File.GetLastWriteTimeUtc(file) >= index.Time)
            {
                _failed.TryRemove(s.Repo, out _);
                return File.ReadAllText(file);
            }
            try
            {
                Parse(json, s);
                Util.WriteText(file, json);
                // Never in the future: with a wrong clock the file would count as new for too long.
                if (index.Time < DateTime.UtcNow) File.SetLastWriteTimeUtc(file, index.Time);
                _failed.TryRemove(s.Repo, out _);
                return json;
            }
            catch (Exception e) when (e is JsonException or InvalidOperationException or KeyNotFoundException or FormatException) { }
        }
        return await Ask(s, refresh, paused);
    }

    /// <summary>The index, or null if there is none that can be used. Asked for once for all projects, also when that fails.</summary>
    async Task<ReleaseIndex?> Index(bool refresh)
    {
        await _indexOne.WaitAsync();
        try
        {
            if (DateTime.UtcNow - _indexAsked >= (refresh ? JustLoaded : StillNew))
            {
                _index = await LoadIndex();
                _indexAsked = DateTime.UtcNow;
            }
            return _index != null && DateTime.UtcNow - _index.Time < MaxIndexAge ? _index : null;
        }
        finally { _indexOne.Release(); }
    }

    async Task<ReleaseIndex?> LoadIndex()
    {
        try
        {
            using var cts = new CancellationTokenSource(TimeSpan.FromSeconds(20));
            foreach (var url in IndexUrls)
            {
                using var res = await _http.GetAsync(url, cts.Token);
                if (res.StatusCode == HttpStatusCode.NotFound) continue;
                using var doc = JsonDocument.Parse(await res.EnsureSuccessStatusCode().Content.ReadAsStringAsync(cts.Token));
                var repos = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
                foreach (var r in doc.RootElement.GetProperty("repos").EnumerateObject()) repos[r.Name] = r.Value.GetRawText();
                return new ReleaseIndex(doc.RootElement.GetProperty("time").GetDateTime().ToUniversalTime(), repos);
            }
        }
        catch (Exception e) when (e is HttpRequestException or OperationCanceledException or JsonException or InvalidOperationException or KeyNotFoundException or FormatException) { }
        return null;
    }

    string CacheFile(string name) => Path.Combine(_cache, name + ".json");

    static bool IsNew(string file, bool refresh)
    {
        var age = File.Exists(file) ? DateTime.UtcNow - File.GetLastWriteTimeUtc(file) : TimeSpan.MaxValue;
        return refresh ? age >= TimeSpan.Zero && age < JustLoaded : age < StillNew;
    }

    /// <summary>Asks GitHub's API for one project.</summary>
    Task<string> Ask(Source s, bool refresh, bool paused) =>
        Fetch(s.Repo.Replace('/', '~'), [.. s.Homes.OrderBy(h => h.Equals(s.Repo, StringComparison.OrdinalIgnoreCase) ? 0 : 1)
            .Select(h => $"https://api.github.com/repos/{h}/releases?per_page=100")], j => Parse(j, s), refresh, paused);

    /// <param name="urls">Asked in turn while the answer is "not found". The first one is the usual address.</param>
    async Task<string> Fetch(string name, string[] urls, Action<string> check, bool refresh, bool paused, string? ifMissing = null)
    {
        var url = urls[0];
        var file = CacheFile(name);
        if (IsNew(file, refresh)) return File.ReadAllText(file);
        if (paused && !refresh) return File.Exists(file) ? File.ReadAllText(file) : throw new UserError(T("Not asked again yet."));
        var api = url.StartsWith("https://api.github.com/", StringComparison.Ordinal);
        DateTime? until = null;
        try
        {
            if (api && _limit is { } l && l.Until > DateTime.UtcNow)
            {
                until = l.Until;
                throw new HttpRequestException("GitHub's limit is used up.");
            }
            using var cts = new CancellationTokenSource(TimeSpan.FromSeconds(20));
            var res = await _http.GetAsync(url, cts.Token);
            foreach (var other in urls.Skip(1))
            {
                if (res.StatusCode != HttpStatusCode.NotFound) break;
                res.Dispose();
                res = await _http.GetAsync(other, cts.Token);
            }
            using var answer = res;
            if (api && (until = LimitedUntil(res)) != null) _limit = new Failure(DateTime.UtcNow, until);
            string json;
            if (ifMissing != null && res.StatusCode == HttpStatusCode.NotFound) json = ifMissing;
            else json = await res.EnsureSuccessStatusCode().Content.ReadAsStringAsync(cts.Token);
            check(json);
            Util.WriteText(file, json);
            _failed.TryRemove(name.Replace('~', '/'), out _);
            return json;
        }
        catch (Exception e) when (e is HttpRequestException or OperationCanceledException or JsonException)
        {
            _failed[name.Replace('~', '/')] = new Failure(DateTime.UtcNow, until);
            if (File.Exists(file)) return File.ReadAllText(file);
            throw new UserError(Reason(until));
        }
    }

    /// <summary>When GitHub answers again (UTC) if it refused because of too many requests, otherwise null.</summary>
    static DateTime? LimitedUntil(HttpResponseMessage res)
    {
        if (res.StatusCode is not (HttpStatusCode.Forbidden or HttpStatusCode.TooManyRequests)) return null;
        string? Header(string name) => res.Headers.TryGetValues(name, out var v) ? v.FirstOrDefault() : null;
        TimeSpan wait;
        if (res.Headers.RetryAfter?.Delta is { } d) wait = d;
        // Measured with GitHub's own clock, because the one of this PC may be wrong.
        else if (Header("x-ratelimit-remaining") == "0" && long.TryParse(Header("x-ratelimit-reset"), out var reset))
            wait = TimeSpan.FromSeconds(reset - (res.Headers.Date ?? DateTimeOffset.UtcNow).ToUnixTimeSeconds());
        else if (res.StatusCode == HttpStatusCode.TooManyRequests) wait = TimeSpan.FromMinutes(1);
        else return null;
        return DateTime.UtcNow + TimeSpan.FromSeconds(Math.Clamp(wait.TotalSeconds, 1, 3600));
    }

    /// <summary>Newest release per id; a pre-release only counts if there is no finished one. Tags are "Id-v1.2.3", or "v1.2.3" when the repo holds one thing (soleId).</summary>
    public static List<Release> Parse(string json, Source source, string? soleId = null, string? asset = null, List<Release>? versions = null)
    {
        var best = new Dictionary<string, Release>(StringComparer.OrdinalIgnoreCase);
        var news = new Dictionary<string, List<News>>(StringComparer.OrdinalIgnoreCase);
        var downloads = new Dictionary<string, long>(StringComparer.OrdinalIgnoreCase);
        using var doc = JsonDocument.Parse(json);
        foreach (var r in doc.RootElement.EnumerateArray())
        {
            var m = Regex.Match(r.Str("tag_name") ?? "", @"^(?:(?<id>[\w-]+)-)?v(?<v>\d+(\.\d+)*)$");
            var id = soleId ?? m.Groups["id"].Value;
            if (!m.Success || id == "" || (r.TryGetProperty("draft", out var d) && d.ValueKind == JsonValueKind.True)) continue;
            if (source.Mods != null && !source.Mods.Contains(id, StringComparer.OrdinalIgnoreCase)) continue;
            var version = m.Groups["v"].Value;
            // Every version counts, also those whose asset is not offered any more.
            foreach (var a in r.GetProperty("assets").EnumerateArray())
                if (Regex.IsMatch(a.Str("name") ?? "", $@"^{Regex.Escape(id)}-v\d+(\.\d+)*\.zip\z", RegexOptions.IgnoreCase)
                    && a.TryGetProperty("download_count", out var c) && c.TryGetInt64(out var n) && n > 0)
                    downloads[id] = downloads.GetValueOrDefault(id) + n;
            foreach (var a in r.GetProperty("assets").EnumerateArray())
            {
                var digest = a.Str("digest") ?? "";
                var url = a.Str("browser_download_url") ?? "";
                if (a.Str("name") != (asset ?? $"{id}-v{version}.zip") || !Regex.IsMatch(digest, @"^sha256:[0-9a-fA-F]{64}\z") ||
                    !source.Holds(url, "releases/download/")) continue;
                if (!news.TryGetValue(id, out var all)) news[id] = all = [];
                var pre = r.TryGetProperty("prerelease", out var p) && p.ValueKind == JsonValueKind.True;
                var published = r.TryGetProperty("published_at", out var at) && at.ValueKind == JsonValueKind.String && at.TryGetDateTime(out var t) ? t.ToUniversalTime() : default;
                all.Add(new News(version, Changes(r.Str("body") ?? ""), published, pre));
                var newest = !best.TryGetValue(id, out var old) ||
                    (old.Experimental == pre ? Util.CompareVersions(old.Version, version) < 0 : !pre);
                if (!newest && versions == null) continue;
                var title = Regex.Replace(r.Str("name") ?? id, @"\s*[-–]?\s*v?\d+\.\d+(\.\d+)?.*$", "").Trim();
                var entry = new Release(id, version, Short(title == "" ? id : title, 60), Short(Summary(r.Str("body") ?? ""), 240),
                    pre, url, digest[7..].ToLowerInvariant(), a.GetProperty("size").GetInt64(), r.Str("html_url") ?? "",
                    source.Repo, source.Author, source.Community)
                {
                    Published = published,
                    Builds = Builds(r.Str("body") ?? ""),
                    Coop = Coop.OfText(r.Str("body") ?? ""),
                };
                versions?.Add(entry);
                if (newest) best[id] = entry;
            }
        }
        return [.. best.Values.Select(r => r with { Downloads = downloads.GetValueOrDefault(r.Id), News = [.. news[r.Id].Where(n => Util.CompareVersions(n.Version, r.Version) <= 0)
            .OrderByDescending(n => n.Version, Comparer<string>.Create(Util.CompareVersions))] })];
    }

    // "Game build: 27393617", also "Game builds: 1, 2" or "Tested with game build 27393617". Markdown around it is allowed.
    [GeneratedRegex(@"^[-*>_\s]*(tested with\s+)?game\s+builds?[*_]*\s*:?[*_]*\s*(?<b>\d{4,12}(\s*(,|/|and|&)\s*\d{4,12})*)[*_.\s]*$", RegexOptions.IgnoreCase)] private static partial Regex BuildLine();

    /// <summary>Lines the launcher shows in their own place, so they are not part of the text.</summary>
    static bool IsFact(string line) => BuildLine().IsMatch(line) || Coop.OfLine(line) != "";

    /// <summary>The game builds a release text names in a line of its own. Empty if it names none.</summary>
    public static List<string> Builds(string body) =>
        [.. body.ReplaceLineEndings("\n").Split('\n').Select(l => BuildLine().Match(l.Trim())).Where(m => m.Success)
            .SelectMany(m => Regex.Matches(m.Groups["b"].Value, @"\d+").Select(x => x.Value)).Distinct().Take(20)];

    [GeneratedRegex(@"^(new\b|what'?s new|neu\b|was ist neu|updates?\b|changes?\b|changelog|fixe[sd]\b|added\b|improved\b)([^.!?]|\.\d){0,30}$", RegexOptions.IgnoreCase)] private static partial Regex ChangesTitle();

    /// <summary>The part of a release text under a title like "New in 1.2.0". Empty if there is none.</summary>
    public static List<string> Changes(string body)
    {
        var lines = new List<string>();
        bool inside = false, open = false;
        foreach (var raw in body.ReplaceLineEndings("\n").Split('\n'))
        {
            var line = raw.Trim();
            if (line == "") { open = false; continue; }
            if (IsFact(line)) continue;
            // "## Title", "**Title**" or a short line such as "Update;" of its own.
            var title = Regex.Match(line, @"^(#+\s+(?<t>.+?)|\*\*(?<t>[^*]+)\*\*.*|(?<t>[^-*>|].{0,40}))$").Groups["t"].Value.Trim(' ', '*', '#', ':', ';');
            if (ChangesTitle().IsMatch(title)) { inside = true; open = false; continue; }
            if (!inside) continue;
            if (Regex.IsMatch(line, @"^(#|\*\*|>|\||```|---)")) { inside = false; continue; }
            var item = Regex.Match(line, @"^[-*+]\s+(?<t>.+)$");
            // Text after a list belongs to the description again.
            if (!item.Success && !open && lines.Count > 0 && lines[^1].StartsWith("- ")) { inside = false; continue; }
            var text = Plain(item.Success ? item.Groups["t"].Value : line);
            if (text == "" || Regex.IsMatch(text, "[0-9a-fA-F]{64}")) continue;
            if (open && !item.Success) lines[^1] += " " + text;
            else lines.Add((item.Success ? "- " : "") + text);
            open = true;
            if (lines.Count == 30) break;
        }
        return [.. lines.Select(l => Short(l, 400))];
    }

    static string Plain(string text) => Regex.Replace(Regex.Replace(text, @"!?\[([^\]]*)\]\([^)]*\)", "$1"), @"\*\*|`|<[^>]{1,20}>", "").Trim();

    /// <summary>
    /// The first line of a release text that starts with a letter. A line like "DE: ..." anywhere in the text
    /// is used instead if the launcher runs in that language.
    /// </summary>
    static string Summary(string body)
    {
        var first = "";
        foreach (var line in body.Split('\n').Select(l => l.Trim()))
        {
            if (IsFact(line)) continue;
            // Also "**DE:** ..." and "- DE: ...".
            var m = Regex.Match(line, @"^[-*>_\s]*(?<code>[A-Z]{2})[*_]*:[*_]*\s+(?<text>\S.*)$");
            var code = m.Groups["code"].Value.ToLowerInvariant();
            if (m.Success && code == ForMods) return m.Groups["text"].Value;
            if (m.Success && All.ContainsKey(code)) { if (code == "en") first = m.Groups["text"].Value; }
            else if (first == "" && line.Length > 0 && char.IsLetter(line[0])) first = line;
        }
        return first;
    }

    static string Short(string s, int max) => s.Length <= max ? s : s[..(max - 1)].TrimEnd() + "…";

    public async Task<string> Download(Release r)
    {
        Directory.CreateDirectory(_cache);
        var file = Path.Combine(_cache, $"{r.Id}-{r.Sha256[..12]}{(r.Id == LauncherId ? ".exe" : ".zip")}");
        if (File.Exists(file) && Util.Sha256(file) == r.Sha256) return file;
        var tmp = file + ".part";
        try
        {
            using var res = await _http.GetAsync(r.Url, HttpCompletionOption.ResponseHeadersRead);
            res.EnsureSuccessStatusCode();
            await using (var src = await res.Content.ReadAsStreamAsync())
            await using (var dst = File.Create(tmp))
            {
                var buf = new byte[81920];
                long total = 0;
                int n;
                while ((n = await src.ReadAsync(buf)) > 0)
                {
                    if ((total += n) > (r.Id == LauncherId ? MaxLauncher : MaxDownload)) throw new UserError(F($"The download of {r.Title} is larger than expected and was stopped."));
                    await dst.WriteAsync(buf.AsMemory(0, n));
                }
            }
            if (Util.Sha256(tmp) != r.Sha256)
                throw new UserError(F($"The download of {r.Title} is damaged or was changed. Nothing was installed. Try again."));
            File.Move(tmp, file, true);
            return file;
        }
        catch (Exception e) when (e is HttpRequestException or OperationCanceledException or IOException)
        {
            throw new UserError(F($"{r.Title} could not be downloaded. Check your connection and try again."));
        }
        finally { if (File.Exists(tmp)) File.Delete(tmp); }
    }
}
