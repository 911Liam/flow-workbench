using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Runtime.InteropServices;
using System.Runtime.Versioning;
using System.Text;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Interop;
using System.Windows.Threading;
using Flow.Launcher.Plugin;

namespace Flow.Launcher.Plugin.AppWorkbench;

[SupportedOSPlatform("windows")]
public sealed class WorkbenchPlugin : IPlugin, IPluginI18n, ISettingProvider, IDisposable
{
    private const string Icon = "workbench.png";
    private readonly object _gate = new();
    private string? _hotkeyPath;
    private string _settingsDirectory = string.Empty;
    private string _cacheDirectory = string.Empty;
    private PluginInitContext? _context;
    private Process? _workbench;
    private ProcessJob? _workbenchJob;
    private Dispatcher? _dispatcher;
    private DispatcherTimer? _hotkeyTimer;
    private GlobalHotkey? _globalHotkey;
    private Hotkey _hotkey = Hotkey.Default;
    private HotkeyStatus _hotkeyStatus;
    private bool _disposed;
    private bool _recording;
    private string _languageSetting = "auto";
    private CultureInfo _culture = CultureInfo.CurrentUICulture;

    private enum HotkeyStatus { Starting, Active, Unavailable, Paused, Disabled }

    public WorkbenchPlugin() { }

    internal WorkbenchPlugin(string hotkeyPath) => _hotkeyPath = hotkeyPath;

    private static string ResolveDirectory(string? preferred, Environment.SpecialFolder fallbackRoot) =>
        !string.IsNullOrWhiteSpace(preferred)
            ? preferred
            : Path.Combine(Environment.GetFolderPath(fallbackRoot), "FlowAppWorkbench");

    private string ExecutableName => $"FlowAppWorkbench.Web.{_context!.CurrentPluginMetadata.Version}.exe";

    public void Init(PluginInitContext context)
    {
        var dispatcher = Application.Current.Dispatcher;
        lock (_gate)
        {
            _context = context;
            _dispatcher = dispatcher;
            _culture = CultureInfo.CurrentUICulture;
            _settingsDirectory = ResolveDirectory(
                context.CurrentPluginMetadata.PluginSettingsDirectoryPath,
                Environment.SpecialFolder.ApplicationData);
            _cacheDirectory = ResolveDirectory(
                context.CurrentPluginMetadata.PluginCacheDirectoryPath,
                Environment.SpecialFolder.LocalApplicationData);
            _hotkeyPath ??= Path.Combine(_settingsDirectory, "hotkey.txt");
            _languageSetting = WorkbenchSettings.Load(RulesPath).Language;
            try
            {
                _hotkey = Hotkey.Load(_hotkeyPath);
            }
            catch (Exception error) when (error is IOException or UnauthorizedAccessException or FormatException)
            {
                context.API.LogException(nameof(WorkbenchPlugin), "读取启动热键失败，已使用默认热键", error);
            }
            TryStart();
        }
        _ = dispatcher.InvokeAsync(StartHotkeys);
    }

    public Control CreateSettingPanel() => new HotkeySettingsPanel(this);

    public void OnCultureInfoChanged(CultureInfo newCulture)
    {
        lock (_gate)
        {
            _culture = newCulture;
        }
        NotifyWorkbenchLanguage();
        HotkeyStatusChanged?.Invoke();
        LocaleChanged?.Invoke();
    }

    private bool IsZhForCurrentUiCulture()
    {
        var current = CultureInfo.CurrentUICulture;
        lock (_gate)
        {
            _culture = current;
            return I18n.IsZh(_languageSetting, current);
        }
    }

    public string GetTranslatedPluginTitle() => IsZhForCurrentUiCulture() ? "应用工作台" : "App Workbench";

    public string GetTranslatedPluginDescription() => IsZhForCurrentUiCulture()
        ? "浏览 Windows 应用，支持拼音搜索、使用频次排序和自定义启动热键"
        : "Browse Windows apps with pinyin/initials search, usage ranking, and customizable categories.";

    internal string SettingsDirectory => string.IsNullOrWhiteSpace(_settingsDirectory)
        ? ResolveDirectory(null, Environment.SpecialFolder.ApplicationData)
        : _settingsDirectory;

    internal string RulesPath => Path.Combine(SettingsDirectory, "rules.json");

    internal bool IsZh
    {
        get
        {
            lock (_gate)
            {
                return I18n.IsZh(_languageSetting, _culture);
            }
        }
    }

    internal event Action? HotkeyStatusChanged;
    internal event Action? LocaleChanged;

    internal void SetLanguageSetting(string language)
    {
        string normalized = I18n.NormalizeLanguageSetting(language);
        lock (_gate)
        {
            if (string.Equals(_languageSetting, normalized, StringComparison.Ordinal)) return;
            _languageSetting = normalized;
        }
        HotkeyStatusChanged?.Invoke();
        LocaleChanged?.Invoke();
    }

    private void NotifyWorkbenchLanguage()
    {
        lock (_gate)
        {
            if (_disposed || _workbench is not { HasExited: false } process) return;
            string code = _culture.TwoLetterISOLanguageName.Equals("zh", StringComparison.OrdinalIgnoreCase)
                ? "zh"
                : "en";
            try
            {
                process.StandardInput.WriteLine($"lang:{code}");
                process.StandardInput.Flush();
            }
            catch (Exception error) when (error is IOException or InvalidOperationException)
            {
                _context?.API.LogException(nameof(WorkbenchPlugin), "Failed to sync workbench language", error);
            }
        }
    }

    internal bool NotifyWorkbenchRefresh()
    {
        lock (_gate)
        {
            if (_disposed || _workbench is not { HasExited: false } process) return false;
            try
            {
                process.StandardInput.WriteLine("refresh");
                process.StandardInput.Flush();
                return true;
            }
            catch (Exception error) when (error is IOException or InvalidOperationException)
            {
                _context?.API.LogException(nameof(WorkbenchPlugin), "通知工作台刷新失败", error);
                return false;
            }
        }
    }

    internal string? OpenPathInShell(string path)
    {
        bool zh = IsZh;
        try
        {
            Process.Start(new ProcessStartInfo(path) { UseShellExecute = true });
            return null;
        }
        catch (Exception error) when (error is Win32Exception or IOException or InvalidOperationException)
        {
            return I18n.T(zh, $"无法打开路径：{error.Message}", $"Unable to open path: {error.Message}");
        }
    }

    internal void SetRecording(bool recording)
    {
        lock (_gate)
        {
            _recording = recording;
            if (recording) _globalHotkey?.Release();
        }
        if (!recording) SyncHotkey();
    }

    internal string DescribeHotkey()
    {
        lock (_gate)
        {
            bool zh = I18n.IsZh(_languageSetting, _culture);
            string keyText = _hotkey.ToString(zh);
            return _hotkeyStatus switch
            {
                HotkeyStatus.Active => I18n.T(zh, $"启动热键 · {keyText}", $"Launch hotkey · {keyText}"),
                HotkeyStatus.Paused => I18n.T(zh, $"游戏模式已暂停热键 · {keyText}", $"Paused in Game Mode · {keyText}"),
                HotkeyStatus.Disabled => I18n.T(zh, $"启用插件后注册热键 · {keyText}", $"Enable plugin to register · {keyText}"),
                HotkeyStatus.Unavailable when _globalHotkey is not null => I18n.T(
                    zh,
                    $"热键 {keyText} 已被占用或由系统保留",
                    $"Hotkey {keyText} is already in use or reserved by Windows"),
                HotkeyStatus.Unavailable => I18n.T(zh, "启动热键暂不可用", "Launch hotkey is unavailable"),
                _ => I18n.T(zh, "正在准备启动热键", "Preparing launch hotkey"),
            };
        }
    }

    private void StartHotkeys()
    {
        lock (_gate)
        {
            if (_disposed || _globalHotkey is not null) return;
            try
            {
                _globalHotkey = new GlobalHotkey(OnLaunchHotkey);
                // Flow exposes the mode state without a change event.
                _hotkeyTimer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(200) };
                _hotkeyTimer.Tick += (_, _) => SyncHotkey();
                _hotkeyTimer.Start();
            }
            catch (Exception error) when (error is Win32Exception or InvalidOperationException)
            {
                StopHotkeys();
                _hotkeyStatus = HotkeyStatus.Unavailable;
                _context?.API.LogException(nameof(WorkbenchPlugin), "初始化启动热键失败", error);
            }
        }
        if (_globalHotkey is null) HotkeyStatusChanged?.Invoke();
        else SyncHotkey();
    }

    private HotkeyStatus? PauseReason()
    {
        if (_context!.CurrentPluginMetadata.Disabled) return HotkeyStatus.Disabled;
        return _context.API.IsGameModeOn() ? HotkeyStatus.Paused : null;
    }

    private void SyncHotkey()
    {
        lock (_gate)
        {
            if (_disposed || _recording || _globalHotkey is not { } registration) return;
            HotkeyStatus next;
            if (PauseReason() is { } reason)
            {
                registration.Release();
                next = reason;
            }
            else
            {
                next = registration.TrySet(_hotkey) ? HotkeyStatus.Active : HotkeyStatus.Unavailable;
            }
            if (next == _hotkeyStatus) return;
            _hotkeyStatus = next;
        }
        HotkeyStatusChanged?.Invoke();
    }

    internal string? SaveHotkey(Hotkey hotkey)
    {
        bool zh = IsZh;
        if (!hotkey.IsValid)
            return I18n.T(zh, "请选择组合键，或单独使用功能键。", "Please use a modifier + key, or a standalone function key.");
        string hotkeyPath = _hotkeyPath ?? Path.Combine(
            ResolveDirectory(_settingsDirectory, Environment.SpecialFolder.ApplicationData),
            "hotkey.txt");
        string keyText = hotkey.ToString(zh);
        lock (_gate)
        {
            if (_disposed || _globalHotkey is not { } registration)
                return I18n.T(zh, "启动热键暂不可用。", "Launch hotkey is unavailable.");
            try
            {
                if (PauseReason() is { } reason)
                {
                    registration.Release();
                    hotkey.Save(hotkeyPath);
                    _hotkeyStatus = reason;
                }
                else
                {
                    if (!registration.TrySet(hotkey, () => hotkey.Save(hotkeyPath)))
                        return I18n.T(
                            zh,
                            $"无法注册 {keyText}。这组按键可能已被占用或由系统保留。",
                            $"Unable to register {keyText}. It may already be in use or reserved by Windows.");
                    _hotkeyStatus = HotkeyStatus.Active;
                }
                _hotkey = hotkey;
            }
            catch (Exception error) when (error is IOException or UnauthorizedAccessException)
            {
                _context?.API.LogException(nameof(WorkbenchPlugin), "保存启动热键失败", error);
                return I18n.T(zh, $"无法保存到 {hotkeyPath}。", $"Unable to save to {hotkeyPath}.");
            }
        }
        HotkeyStatusChanged?.Invoke();
        return null;
    }

    public List<Result> Query(Query query)
    {
        bool zh = IsZh;
        string subtitle;
        lock (_gate)
        {
            subtitle = _workbench is null || _workbench.HasExited
                ? I18n.T(zh, "工作台尚未启动，回车打开", "Workbench is not running yet, press Enter to open")
                : I18n.T(zh, $"{DescribeHotkey()} · 回车打开", $"{DescribeHotkey()} · Press Enter to open");
        }

        return new List<Result>
        {
            new Result
            {
                Title = I18n.T(zh, "打开应用工作台", "Open App Workbench"),
                SubTitle = subtitle,
                IcoPath = Icon,
                Score = 100,
                Action = _ => SendWindowCommand("show"),
            }
        };
    }

    private void OnLaunchHotkey()
    {
        if (_disposed || _recording || PauseReason() is not null) return;
        SendWindowCommand("toggle");
    }

    private bool SendWindowCommand(string command)
    {
        lock (_gate)
        {
            if (TryStart() && _workbench is { } process)
            {
                try
                {
                    AllowSetForegroundWindow(process.Id);
                    process.StandardInput.WriteLine(command);
                    process.StandardInput.Flush();
                    return true;
                }
                catch (Exception error) when (error is IOException or InvalidOperationException)
                {
                    _context?.API.LogException(nameof(WorkbenchPlugin), "发送打开工作台指令失败", error);
                }
            }
        }
        bool zh = IsZh;
        _context?.API.ShowMsg(
            I18n.T(zh, "应用工作台启动失败", "Failed to start App Workbench"),
            I18n.T(zh, $"请检查插件目录中的 {ExecutableName}。", $"Please check {ExecutableName} in the plugin folder."),
            Icon);
        return false;
    }

    private bool TryStart()
    {
        if (_disposed || _context is null || _context.CurrentPluginMetadata.Disabled)
            return false;
        if (_workbench is { HasExited: false })
            return true;

        _workbench?.Dispose();
        _workbench = null;
        _workbenchJob?.Dispose();
        _workbenchJob = null;
        string directory = _context.CurrentPluginMetadata.PluginDirectory;
        try
        {
            var start = new ProcessStartInfo(Path.Combine(directory, ExecutableName))
            {
                WorkingDirectory = directory,
                UseShellExecute = false,
                CreateNoWindow = true,
                RedirectStandardInput = true,
                RedirectStandardOutput = true,
                StandardInputEncoding = new UTF8Encoding(encoderShouldEmitUTF8Identifier: false),
                StandardOutputEncoding = Encoding.UTF8,
            };
            start.Environment["FLOW_WORKBENCH_HOST_PID"] = Environment.ProcessId.ToString(System.Globalization.CultureInfo.InvariantCulture);
            start.Environment["FLOW_WORKBENCH_LANG"] = _culture.TwoLetterISOLanguageName.Equals("zh", StringComparison.OrdinalIgnoreCase)
                ? "zh"
                : "en";
            if (!string.IsNullOrWhiteSpace(_settingsDirectory))
                start.Environment["FLOW_WORKBENCH_SETTINGS_DIR"] = _settingsDirectory;
            if (!string.IsNullOrWhiteSpace(_cacheDirectory))
                start.Environment["FLOW_WORKBENCH_CACHE_DIR"] = _cacheDirectory;
            string dataDir = _context.API.GetDataDirectory();
            if (!string.IsNullOrWhiteSpace(dataDir))
                start.Environment["FLOW_WORKBENCH_FLOW_SETTINGS"] = Path.Combine(dataDir, "Settings", "Settings.json");
            _workbench = Process.Start(start);
            if (_workbench is null)
                return false;

            var job = ProcessJob.TryCreate();
            if (job is not null && job.TryAssign(_workbench))
                _workbenchJob = job;
            else
                job?.Dispose();

            _ = ReadWorkbenchMessages(_workbench);
            return true;
        }
        catch (Exception error) when (error is Win32Exception or IOException or InvalidOperationException)
        {
            _context.API.LogException(nameof(WorkbenchPlugin), "启动应用工作台失败", error);
            return false;
        }
    }

    private async Task ReadWorkbenchMessages(Process process)
    {
        try
        {
            var output = process.StandardOutput;
            while (await output.ReadLineAsync().ConfigureAwait(false) is { } message)
            {
                if (message == "openSettings" && _dispatcher is { HasShutdownStarted: false } dispatcher)
                {
                    _ = dispatcher.InvokeAsync(() =>
                    {
                        IPublicAPI? api;
                        lock (_gate) api = !_disposed && process == _workbench ? _context?.API : null;
                        if (api is null) return;
                        api.OpenSettingDialog();
                        FocusSettingWindow();
                        _ = dispatcher.InvokeAsync(FocusSettingWindow, DispatcherPriority.ApplicationIdle);
                    });
                }
                else if (message == "toggleGameMode" && _dispatcher is { HasShutdownStarted: false } gameDispatcher)
                {
                    _ = gameDispatcher.InvokeAsync(() =>
                    {
                        IPublicAPI? api;
                        lock (_gate) api = !_disposed && process == _workbench ? _context?.API : null;
                        if (api is null) return;
                        api.ToggleGameMode();
                        SyncHotkey();
                    });
                }
                else if (message.StartsWith("error:", StringComparison.Ordinal))
                {
                    _context?.API.LogError(nameof(WorkbenchPlugin), message);
                }
            }
        }
        catch (Exception error) when (error is IOException or InvalidOperationException)
        {
            // The workbench may have closed its pipe during shutdown.
        }
    }

    public void Dispose()
    {
        Process? process;
        ProcessJob? job;
        lock (_gate)
        {
            _disposed = true;
            process = _workbench;
            _workbench = null;
            job = _workbenchJob;
            _workbenchJob = null;
        }
        ShutdownWorkbench(process, job);
        if (_dispatcher is not { HasShutdownStarted: false } dispatcher) return;
        if (dispatcher.CheckAccess()) StopHotkeys();
        else _ = dispatcher.InvokeAsync(StopHotkeys);
    }

    private static void ShutdownWorkbench(Process? process, ProcessJob? job)
    {
        if (process is not null)
        {
            try
            {
                process.StandardInput.Close();
            }
            catch (Exception error) when (error is IOException or ObjectDisposedException or InvalidOperationException)
            {
                // The workbench already closed its pipe.
            }

            try
            {
                if (!process.WaitForExit(1200) && !process.HasExited)
                {
                    process.Kill(entireProcessTree: true);
                    _ = process.WaitForExit(1000);
                }
            }
            catch (Exception error) when (error is InvalidOperationException or Win32Exception or NotSupportedException)
            {
                // The process has already exited.
            }
            finally
            {
                process.Dispose();
            }
        }

        if (job is not null)
        {
            job.WaitForEmptyOrTerminate(gracefulTimeoutMs: 300, terminateTimeoutMs: 1500);
            job.Dispose();
        }
    }

    private void StopHotkeys()
    {
        lock (_gate)
        {
            _hotkeyTimer?.Stop();
            _hotkeyTimer = null;
            _globalHotkey?.Dispose();
            _globalHotkey = null;
        }
    }

    private static void FocusSettingWindow()
    {
        var app = Application.Current;
        if (app is null) return;

        Window? settingWindow = null;
        foreach (Window win in app.Windows)
        {
            if (string.Equals(win.GetType().Name, "SettingWindow", StringComparison.Ordinal))
            {
                settingWindow = win;
                break;
            }
            if (settingWindow is null
                && win != app.MainWindow
                && win.GetType().Name.Contains("Setting", StringComparison.OrdinalIgnoreCase))
            {
                settingWindow = win;
            }
        }
        if (settingWindow is null) return;

        if (settingWindow.WindowState == WindowState.Minimized)
            settingWindow.WindowState = WindowState.Normal;

        IntPtr hwnd = new WindowInteropHelper(settingWindow).Handle;
        if (hwnd != IntPtr.Zero)
        {
            if (IsIconic(hwnd))
                _ = ShowWindow(hwnd, SwRestore);
            _ = BringWindowToTop(hwnd);
            _ = SetForegroundWindow(hwnd);
        }

        _ = settingWindow.Activate();
        _ = settingWindow.Focus();
    }

    private const int SwRestore = 9;

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool AllowSetForegroundWindow(int processId);

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool SetForegroundWindow(IntPtr hWnd);

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool BringWindowToTop(IntPtr hWnd);

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool IsIconic(IntPtr hWnd);
}
