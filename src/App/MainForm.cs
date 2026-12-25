using System.Runtime.InteropServices;
using System.Text.Json;
using Microsoft.Web.WebView2.Core;
using Microsoft.Web.WebView2.WinForms;

namespace DctLauncher;

/// <summary>The window. Shows the embedded page and passes its messages to Bridge.</summary>
sealed class MainForm : Form
{
    const string Origin = "https://launcher.local/";
    const string Csp = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self'; font-src 'self'";
    static readonly JsonSerializerOptions Json = new(JsonSerializerDefaults.Web);

    readonly Env _env;
    readonly Bridge _bridge;
    WebView2 _web = NewWeb();

    public MainForm(Env env, string? gamePath, string? sourcesFile, string[] args)
    {
        _env = env;
        _bridge = new Bridge(env, gamePath, sourcesFile, args, this, Send);
        Text = "ModRack Launcher";
        BackColor = Color.FromArgb(0x24, 0x24, 0x26);
        Icon = new Icon(typeof(MainForm).Assembly.GetManifestResourceStream("app.ico")!);
        AutoScaleMode = AutoScaleMode.Dpi;
        ClientSize = new Size(1280, 860);
        MinimumSize = new Size(480, 560);
        StartPosition = FormStartPosition.CenterScreen;
        Controls.Add(_web);
        SizeChanged += (_, _) => Send(new { ev = "window", maximized = WindowState == FormWindowState.Maximized });
        Load += async (_, _) =>
        {
            try { await Start(); }
            catch (Exception e)
            {
                MessageBox.Show(this, T("The window could not be opened.") + "\n\n" + e.Message, "ModRack Launcher", MessageBoxButtons.OK, MessageBoxIcon.Error);
                Close();
            }
        };
        FormClosing += (_, e) =>
        {
            if (!_bridge.Busy || e.CloseReason != CloseReason.UserClosing) return;
            e.Cancel = true;
            Send(new { ev = "say", text = T("Please wait until this is finished."), bad = false });
        };
    }

    [DllImport("user32.dll")]
    static extern int GetSystemMetricsForDpi(int index, uint dpi);

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    static extern bool IsZoomed(nint window);

    [DllImport("user32.dll")]
    static extern nint SendMessageW(nint window, uint message, nint wParam, nint lParam);

    protected override void WndProc(ref Message message)
    {
        const int calculateClient = 0x0083;
        if (message.Msg == calculateClient && message.WParam != 0 && message.LParam != 0)
        {
            // Keep WS_CAPTION for the system transitions, but skip the default caption
            // calculation. The first RECT in NCCALCSIZE_PARAMS is the proposed client area.
            const int sizeFrameX = 32, sizeFrameY = 33, paddedBorder = 92;
            var dpi = (uint)DeviceDpi;
            var pad = GetSystemMetricsForDpi(paddedBorder, dpi);
            var x = GetSystemMetricsForDpi(sizeFrameX, dpi) + pad;
            var y = GetSystemMetricsForDpi(sizeFrameY, dpi) + pad;
            var rect = Marshal.PtrToStructure<NativeRect>(message.LParam);
            // A maximized window extends beyond its monitor by the invisible sizing border.
            var top = IsZoomed(message.HWnd) ? y : 0;
            rect.Left += x;
            rect.Top += top;
            rect.Right -= x;
            rect.Bottom -= y;
            Marshal.StructureToPtr(rect, message.LParam, false);
            message.Result = 0;
            return;
        }
        base.WndProc(ref message);
    }

    [StructLayout(LayoutKind.Sequential)]
    struct NativeRect { public int Left, Top, Right, Bottom; }

    internal bool IsMaximized => WindowState == FormWindowState.Maximized;

    const uint SystemCommand = 0x0112;
    const int CommandMinimize = 0xF020, CommandMaximize = 0xF030, CommandRestore = 0xF120;

    internal void Minimize() => SendMessageW(Handle, SystemCommand, CommandMinimize, 0);

    internal void ToggleMaximized() => SendMessageW(Handle, SystemCommand, IsMaximized ? CommandRestore : CommandMaximize, 0);

    static WebView2 NewWeb() => new() { Dock = DockStyle.Fill, DefaultBackgroundColor = Color.FromArgb(0x24, 0x24, 0x26) };

    /// <summary>
    /// After a quick close and reopen, the old browser process may still hold its folder for a moment.
    /// Windows then reports "in use" (or "invalid state"), so try again for a while.
    /// </summary>
    async Task<CoreWebView2Environment> OpenBrowser()
    {
        for (var left = 20; ; left--)
        {
            try
            {
                var browser = await CoreWebView2Environment.CreateAsync(null, Path.Combine(_env.DataDir, "webview"));
                await _web.EnsureCoreWebView2Async(browser);
                return browser;
            }
            catch (COMException e) when (left > 0 && (uint)e.HResult is 0x800700AA or 0x8007139F)
            {
                await Task.Delay(500);
                if (IsDisposed) throw;
                // A control that failed once can't be used again.
                Controls.Remove(_web);
                _web.Dispose();
                Controls.Add(_web = NewWeb());
            }
        }
    }

    async Task Start()
    {
        var browser = await OpenBrowser();
        var core = _web.CoreWebView2;
        core.Settings.AreDefaultContextMenusEnabled = false;
        core.Settings.AreBrowserAcceleratorKeysEnabled = false;
        core.Settings.AreDevToolsEnabled = false;
        core.Settings.IsStatusBarEnabled = false;
        core.Settings.IsGeneralAutofillEnabled = false;
        core.Settings.IsPasswordAutosaveEnabled = false;
        core.Settings.IsNonClientRegionSupportEnabled = true;

        // The page only ever comes from inside the exe.
        core.AddWebResourceRequestedFilter("*", CoreWebView2WebResourceContext.All);
        core.WebResourceRequested += (_, e) => e.Response = Serve(browser, e.Request.Uri);
        core.NavigationStarting += (_, e) => e.Cancel = !e.Uri.StartsWith(Origin, StringComparison.Ordinal);
        core.NewWindowRequested += (_, e) => e.Handled = true;
        core.PermissionRequested += (_, e) => e.State = CoreWebView2PermissionState.Deny;
        core.WebMessageReceived += (_, e) =>
        {
            if (!e.Source.StartsWith(Origin, StringComparison.Ordinal)) return;
            var files = e.AdditionalObjects?.OfType<CoreWebView2File>().Select(f => f.Path).ToList() ?? [];
            _ = _bridge.Handle(e.WebMessageAsJson, files);
        };
        core.NavigationCompleted += (_, _) => Send(new { ev = "window", maximized = IsMaximized });
        core.Navigate(Origin + "index.html");
    }

    static CoreWebView2WebResourceResponse Serve(CoreWebView2Environment browser, string uri)
    {
        var name = uri.StartsWith(Origin, StringComparison.Ordinal) ? uri[Origin.Length..].Split('?', '#')[0] : "";
        var data = typeof(MainForm).Assembly.GetManifestResourceStream("ui/" + name);
        if (data == null) return browser.CreateWebResourceResponse(null, 404, "Not found", "");
        var type = Path.GetExtension(name) switch
        {
            ".html" => "text/html; charset=utf-8", ".css" => "text/css; charset=utf-8", ".js" => "text/javascript; charset=utf-8",
            ".svg" => "image/svg+xml", ".webp" => "image/webp", ".woff2" => "font/woff2", _ => "application/octet-stream",
        };
        return browser.CreateWebResourceResponse(data, 200, "OK", $"Content-Type: {type}\r\nContent-Security-Policy: {Csp}");
    }

    void Send(object message)
    {
        if (IsDisposed) return;
        if (InvokeRequired) { BeginInvoke(() => Send(message)); return; }
        _web.CoreWebView2?.PostWebMessageAsJson(JsonSerializer.Serialize(message, Json));
    }
}
