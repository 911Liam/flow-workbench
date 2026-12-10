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
using System.Windows.Threading;
using Flow.Launcher.Plugin;

namespace Flow.Launcher.Plugin.AppWorkbench;

[SupportedOSPlatform("windows")]
public sealed class WorkbenchPlugin : IPlugin, IPluginI18n, ISettingProvider, IDisposable
{
    private const string Icon = "workbench.png";
    private readonly object _gate = new();
    private readonly string _hotkeyPath;
    private PluginInitContext? _context;
    private Process? _workbench;
    private Dispatcher? _dispatcher;
    private DispatcherTimer? _hotkeyTimer;
    private GlobalHotkey? _globalHotkey;
    private Hotkey _hotkey = Hotkey.Default;
    private HotkeyStatus _hotkeyStatus;
    private bool _disposed;
    private bool _recording;
    private CultureInfo _culture = CultureInfo.CurrentUICulture;

    private enum HotkeyStatus { Starting, Active, Unavailable, Paused, Disabled }

    public WorkbenchPlugin() : this(Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "FlowAppWorkbench", "hotkey.txt")) { }

    internal WorkbenchPlugin(string hotkeyPath) => _hotkeyPath = hotkeyPath;

    private string ExecutableName => $"FlowAppWorkbench.Web.{_context!.CurrentPluginMetadata.Version}.exe";

    public void Init(PluginInitContext context)
    {
        var dispatcher = Application.Current.Dispatcher;
        lock (_gate)
        {
            _context = context;
            _dispatcher = dispatcher;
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

    public void OnCultureInfoChanged(CultureInfo newCulture) => _culture = newCulture;

    public string GetTranslatedPluginTitle() => _culture.TwoLetterISOLanguageName == "zh" ? "应用工作台" : "Flow App Workbench";

    public string GetTranslatedPluginDescription() => _culture.TwoLetterISOLanguageName == "zh"
        ? "浏览 Windows 应用，支持拼音搜索、使用频次排序和自定义启动热键"
        : "Browse Windows apps with pinyin search, usage ranking and a configurable hotkey.";

    internal event Action? HotkeyStatusChanged;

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
            return _hotkeyStatus switch
            {
                HotkeyStatus.Active => $"启动热键 · {_hotkey}",
                HotkeyStatus.Paused => $"游戏模式已暂停热键 · {_hotkey}",
                HotkeyStatus.Disabled => $"启用插件后注册热键 · {_hotkey}",
                HotkeyStatus.Unavailable when _globalHotkey is not null => $"热键 {_hotkey} 已被占用或由系统保留",
                HotkeyStatus.Unavailable => "启动热键暂不可用",
                _ => "正在准备启动热键",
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
        if (!hotkey.IsValid) return "请选择组合键，或单独使用功能键。";
        lock (_gate)
        {
            if (_disposed || _globalHotkey is not { } registration) return "启动热键暂不可用。";
            try
            {
                if (PauseReason() is { } reason)
                {
                    registration.Release();
                    hotkey.Save(_hotkeyPath);
                    _hotkeyStatus = reason;
                }
                else
                {
                    if (!registration.TrySet(hotkey, () => hotkey.Save(_hotkeyPath)))
                        return $"无法注册 {hotkey}。这组按键可能已被占用或由系统保留。";
                    _hotkeyStatus = HotkeyStatus.Active;
                }
                _hotkey = hotkey;
            }
            catch (Exception error) when (error is IOException or UnauthorizedAccessException)
            {
                _context?.API.LogException(nameof(WorkbenchPlugin), "保存启动热键失败", error);
                return $"无法保存到 {_hotkeyPath}。";
            }
        }
        HotkeyStatusChanged?.Invoke();
        return null;
    }

    public List<Result> Query(Query query)
    {
        string subtitle;
        lock (_gate)
        {
            subtitle = _workbench is null || _workbench.HasExited
                ? "工作台尚未启动，回车打开"
                : $"{DescribeHotkey()} · 回车打开";
        }

        return new List<Result>
        {
            new Result { Title = "打开应用工作台", SubTitle = subtitle, IcoPath = Icon, Score = 100, Action = _ => SendWindowCommand("show") }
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
        _context?.API.ShowMsg("应用工作台启动失败", $"请检查插件目录中的 {ExecutableName}。", Icon);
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
            _workbench = Process.Start(start);
            if (_workbench is null)
                return false;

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
                        api?.OpenSettingDialog();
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
        lock (_gate)
        {
            _disposed = true;
            if (_workbench is { } process)
            {
                try
                {
                    process.StandardInput.Close();
                }
                catch (IOException)
                {
                    // The workbench already closed its pipe.
                }
                finally
                {
                    process.Dispose();
                    _workbench = null;
                }
            }
        }
        if (_dispatcher is not { HasShutdownStarted: false } dispatcher) return;
        if (dispatcher.CheckAccess()) StopHotkeys();
        else _ = dispatcher.InvokeAsync(StopHotkeys);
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

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool AllowSetForegroundWindow(int processId);
}
