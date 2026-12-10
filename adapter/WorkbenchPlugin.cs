using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Runtime.Versioning;
using System.Text;
using System.Threading.Tasks;
using Flow.Launcher.Plugin;

namespace Flow.Launcher.Plugin.AppWorkbench;

[SupportedOSPlatform("windows")]
public sealed class WorkbenchPlugin : IPlugin, IDisposable
{
    private const string Icon = "workbench.png";
    private readonly object _gate = new();
    private PluginInitContext? _context;
    private Process? _workbench;
    private Task<string?>? _startupStatus;
    private bool _disposed;

    public void Init(PluginInitContext context)
    {
        _context = context;
        lock (_gate)
        {
            TryStart();
        }
    }

    public List<Result> Query(Query query)
    {
        string subtitle = "浏览应用图标 · Ctrl + Shift + Space";
        lock (_gate)
        {
            if (_workbench is null || _workbench.HasExited)
            {
                subtitle = "工作台尚未启动，回车重试";
            }
            else if (_startupStatus is { IsCompletedSuccessfully: true, Result: "hotkey_in_use" })
            {
                subtitle = "Ctrl + Shift + Space 已被占用，仍可回车打开";
            }
        }

        return new List<Result>
        {
            new Result { Title = "打开应用工作台", SubTitle = subtitle, IcoPath = Icon, Score = 100, Action = _ => Open() }
        };
    }

    private bool Open()
    {
        lock (_gate)
        {
            if (TryStart() && _workbench is { } process)
            {
                try
                {
                    AllowSetForegroundWindow(process.Id);
                    process.StandardInput.WriteLine("show");
                    process.StandardInput.Flush();
                    return true;
                }
                catch (Exception error) when (error is IOException or InvalidOperationException)
                {
                    _context?.API.LogException(nameof(WorkbenchPlugin), "发送打开工作台指令失败", error);
                }
            }
        }
        _context?.API.ShowMsg("应用工作台启动失败", "请检查插件目录中的 FlowAppWorkbench.Web.0.6.2.exe。", Icon);
        return false;
    }

    private bool TryStart()
    {
        if (_disposed || _context is null)
            return false;
        if (_workbench is { HasExited: false })
            return true;

        _workbench?.Dispose();
        _workbench = null;
        string directory = _context.CurrentPluginMetadata.PluginDirectory;
        try
        {
            var start = new ProcessStartInfo(Path.Combine(directory, "FlowAppWorkbench.Web.0.6.2.exe"))
            {
                WorkingDirectory = directory,
                UseShellExecute = false,
                CreateNoWindow = true,
                RedirectStandardInput = true,
                RedirectStandardOutput = true,
                StandardInputEncoding = new UTF8Encoding(encoderShouldEmitUTF8Identifier: false),
                StandardOutputEncoding = Encoding.UTF8,
            };
            _workbench = Process.Start(start);
            if (_workbench is null)
                return false;

            _startupStatus = ReadStartupStatus(_workbench);
            return true;
        }
        catch (Exception error) when (error is Win32Exception or IOException or InvalidOperationException)
        {
            _context.API.LogException(nameof(WorkbenchPlugin), "启动应用工作台失败", error);
            return false;
        }
    }

    private async Task<string?> ReadStartupStatus(Process process)
    {
        try
        {
            string? status = await process.StandardOutput.ReadLineAsync().ConfigureAwait(false);
            if (status is null || status.StartsWith("error:", StringComparison.Ordinal))
                _context?.API.LogError(nameof(WorkbenchPlugin), status ?? "工作台在注册快捷键前退出");
            else if (status == "hotkey_in_use")
                _context?.API.LogWarn(nameof(WorkbenchPlugin), "Ctrl + Shift + Space 已被占用");
            return status;
        }
        catch (Exception error) when (error is IOException or InvalidOperationException)
        {
            return null;
        }
    }

    public void Dispose()
    {
        lock (_gate)
        {
            _disposed = true;
            if (_workbench is not { } process)
                return;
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

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool AllowSetForegroundWindow(int processId);
}
