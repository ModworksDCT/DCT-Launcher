using System.Collections.Concurrent;
using System.Net;
using System.Text.Json;
using System.Text.RegularExpressions;

namespace DctLauncher;

sealed class SteamNews
{
    internal sealed record Entry(string Id, string Title, string Body, DateTimeOffset Published);

    static readonly HttpClient Http = new() { Timeout = TimeSpan.FromSeconds(12), MaxResponseContentBufferSize = 4 * 1024 * 1024 };
    readonly ConcurrentDictionary<string, (DateTimeOffset Checked, List<Entry> Articles)> _cache = new();
    const string Hub = "https://store.steampowered.com/news/app/" + Game.SteamAppId;

    static string Language(string language) => language switch { "ja" => "japanese", "de" => "german", _ => "english" };
    static int LanguageId(string language) => language switch { "ja" => 10, "de" => 1, _ => 0 };

    public static string Link(string id, string language) =>
        (id.Length is > 0 and <= 20 && id.All(char.IsAsciiDigit) ? Hub + "/view/" + id : Hub) + "?l=" + Language(language);

    public async Task<List<Entry>> Get(string language)
    {
        if (_cache.TryGetValue(language, out var cached) && DateTimeOffset.UtcNow - cached.Checked < TimeSpan.FromMinutes(5))
            return cached.Articles;
        try
        {
            var lang = LanguageId(language);
            var list = lang == 0 ? "0" : $"{lang},0";
            var url = $"https://store.steampowered.com/events/ajaxgetpartnereventspageable/?appid={Game.SteamAppId}&start=0&count=12&lang_list={list}&l={Language(language)}";
            using var response = await Http.GetAsync(url);
            response.EnsureSuccessStatusCode();
            using var doc = JsonDocument.Parse(await response.Content.ReadAsStringAsync());
            var articles = Read(doc.RootElement, lang);
            _cache[language] = (DateTimeOffset.UtcNow, articles);
            return articles;
        }
        catch (Exception e) when (e is HttpRequestException or OperationCanceledException or JsonException or InvalidOperationException)
        {
            throw new UserError(T("Steam news could not be loaded."));
        }
    }

    static List<Entry> Read(JsonElement root, int language)
    {
        if (!root.TryGetProperty("events", out var events) || events.ValueKind != JsonValueKind.Array)
            throw new JsonException("Steam events are missing.");
        var articles = new List<Entry>();
        foreach (var item in events.EnumerateArray())
        {
            if (item.ValueKind != JsonValueKind.Object || !item.TryGetProperty("announcement_body", out var announcement) || announcement.ValueKind != JsonValueKind.Object ||
                item.Str("gid") is not { } id || id.Length is 0 or > 20 || !id.All(char.IsAsciiDigit) ||
                !announcement.TryGetProperty("posttime", out var time) || time.ValueKind != JsonValueKind.Number ||
                !time.TryGetInt64(out var unix) || unix is <= 0 or > 253402300799) continue;
            var title = announcement.Str("headline") ?? item.Str("event_name") ?? "";
            var body = announcement.Str("body") ?? "";
            if (language != 0 && item.Str("jsondata") is { } raw)
            {
                try
                {
                    using var local = JsonDocument.Parse(raw);
                    title = Localized(local.RootElement, "localized_title", language) ?? title;
                    body = Localized(local.RootElement, "localized_description", language) ?? body;
                }
                catch (JsonException) { }
            }
            if (title != "") articles.Add(new Entry(id, WebUtility.HtmlDecode(title), PlainText(body), DateTimeOffset.FromUnixTimeSeconds(unix)));
        }
        return [.. articles.OrderByDescending(a => a.Published).Take(6)];
    }

    static string? Localized(JsonElement root, string key, int language) =>
        root.ValueKind == JsonValueKind.Object && root.TryGetProperty(key, out var names) && names.ValueKind == JsonValueKind.Array && names.GetArrayLength() > language &&
        names[language].ValueKind == JsonValueKind.String && names[language].GetString() is { Length: > 0 } name ? name : null;

    static string PlainText(string text)
    {
        text = Regex.Replace(text, @"\[(img|previewyoutube|video|youtube)(?:=[^\]]*)?\][\s\S]*?\[/\1\]", "", RegexOptions.IgnoreCase);
        text = text.Replace("[*]", "• ").Replace("[/*]", "\n");
        text = Regex.Replace(text, @"\[/?(?:h[1-6]|b|i|u|s|url|list|olist|quote|hr|p|table|tr|td|th)(?:=[^\]]*)?\]", "", RegexOptions.IgnoreCase);
        return WebUtility.HtmlDecode(text).Trim();
    }
}
