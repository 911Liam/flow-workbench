using System;
using System.Runtime.InteropServices;
using System.Windows.Input;
using System.Windows.Interop;

namespace Flow.Launcher.Plugin.AppWorkbench;

// The Flow UI dispatcher owns this message-only window and its registration.
internal sealed class GlobalHotkey : IDisposable
{
    private const int WM_HOTKEY = 0x0312;
    private const uint MOD_NOREPEAT = 0x4000;
    private readonly HwndSource _window;
    private readonly HwndSourceHook _hook;
    private readonly Action _open;
    private Hotkey? _active;
    private int _id;

    public GlobalHotkey(Action open)
    {
        _open = open;
        _window = new HwndSource(new HwndSourceParameters("FlowAppWorkbenchHotkey")
        {
            ParentWindow = new IntPtr(-3), // HWND_MESSAGE
        });
        _hook = OnMessage;
        _window.AddHook(_hook);
    }

    public bool TrySet(Hotkey hotkey, Action? save = null)
    {
        if (_active == hotkey)
        {
            save?.Invoke();
            return true;
        }

        // Keep the original registration until the new key is registered and saved.
        int id = _id == 1 ? 2 : 1;
        if (!RegisterHotKey(_window.Handle, id, (uint)hotkey.Modifiers | MOD_NOREPEAT,
            (uint)KeyInterop.VirtualKeyFromKey(hotkey.Key))) return false;
        try
        {
            save?.Invoke();
        }
        catch
        {
            UnregisterHotKey(_window.Handle, id);
            throw;
        }

        Release();
        _id = id;
        _active = hotkey;
        return true;
    }

    public void Release()
    {
        if (_active is null) return;
        UnregisterHotKey(_window.Handle, _id);
        _active = null;
    }

    private IntPtr OnMessage(IntPtr hwnd, int message, IntPtr wParam, IntPtr lParam, ref bool handled)
    {
        if (message == WM_HOTKEY)
        {
            handled = true;
            if (_active is not null && wParam.ToInt64() == _id) _open();
        }
        return IntPtr.Zero;
    }

    public void Dispose()
    {
        Release();
        _window.Dispose();
    }

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool RegisterHotKey(IntPtr hwnd, int id, uint modifiers, uint virtualKey);

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool UnregisterHotKey(IntPtr hwnd, int id);
}
