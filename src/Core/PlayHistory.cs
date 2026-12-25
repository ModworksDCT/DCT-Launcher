using System.Text.Json;

namespace DctLauncher;

/// <summary>Local playtime for sessions started through the launcher.</summary>
public sealed class PlayHistory(Env env)
{
    sealed record Session(string Key, DateTimeOffset Requested, DateTimeOffset? Started = null, DateTimeOffset? LastSeen = null);
    sealed record History(Dictionary<string, long> Seconds, Session? Pending = null);

    readonly object _gate = new();
    History? _history;
    string FileName => Path.Combine(env.DataDir, "playtime.json");
    static string Key(Game game, string profile) => game.Root.ToUpperInvariant() + "|" + profile;

    History Read()
    {
        if (_history != null) return _history;
        try
        {
            if (File.Exists(FileName) && JsonSerializer.Deserialize<History>(File.ReadAllText(FileName)) is { Seconds: not null } saved)
                return _history = saved;
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException or JsonException) { }
        return _history = new History([]);
    }

    void Save(History history)
    {
        _history = history;
        try { Util.WriteText(FileName, JsonSerializer.Serialize(history)); }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException) { }
    }

    public void Start(Game game, string profile)
    {
        lock (_gate)
        {
            Collect(game, profile, false);
            Save(Read() with { Pending = new Session(Key(game, profile), DateTimeOffset.UtcNow) });
        }
    }

    public void Forget(Game game, string profile)
    {
        lock (_gate)
        {
            var history = Read();
            if (history.Seconds.Remove(Key(game, profile))) Save(history);
        }
    }

    public long Collect(Game game, string profile, bool running)
    {
        lock (_gate)
        {
            var history = Read();
            var key = Key(game, profile);
            var total = history.Seconds.GetValueOrDefault(key);
            if (history.Pending is not { } session || session.Key != key) return total;
            var now = DateTimeOffset.UtcNow;
            if (running && (session.Started != null || now - session.Requested < TimeSpan.FromMinutes(3)))
            {
                var start = session.Started ?? session.Requested;
                if (session.LastSeen is not { } seen || now - seen >= TimeSpan.FromSeconds(10))
                    Save(history with { Pending = session with { Started = start, LastSeen = now } });
                return total + Duration(start, now);
            }
            DateTimeOffset log;
            try { log = File.GetLastWriteTimeUtc(game.Log); }
            catch (Exception e) when (e is IOException or UnauthorizedAccessException) { log = DateTimeOffset.MinValue; }
            if (log > now) log = DateTimeOffset.MinValue;
            if (session.Started != null || log >= session.Requested)
            {
                var ended = session.LastSeen is { } last && now - last < TimeSpan.FromSeconds(15)
                    ? now : new[] { session.LastSeen ?? session.Requested, log }.Max();
                total += Duration(session.Started ?? session.Requested, ended);
                history.Seconds[key] = total;
                Save(history with { Pending = null });
            }
            else if (now - session.Requested >= TimeSpan.FromMinutes(3))
                Save(history with { Pending = null });
            return total;
        }
    }

    static long Duration(DateTimeOffset start, DateTimeOffset end) => Math.Max(0, (long)(end - start).TotalSeconds);
}
