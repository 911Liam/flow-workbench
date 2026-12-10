using System.Runtime.Versioning;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;

namespace Flow.Launcher.Plugin.AppWorkbench;

[SupportedOSPlatform("windows")]
internal sealed class HotkeySettingsPanel : UserControl
{
    public HotkeySettingsPanel(WorkbenchPlugin plugin)
    {
        var content = new StackPanel { Margin = new Thickness(24, 8, 16, 8) };
        Content = content;
        var current = new TextBlock { TextWrapping = TextWrapping.Wrap };
        content.Children.Add(current);
        var row = new WrapPanel { Margin = new Thickness(0, 8, 0, 0) };
        content.Children.Add(row);
        var record = new Button { Content = "录制热键", Margin = new Thickness(0, 0, 8, 0) };
        var reset = new Button { Content = "恢复默认" };
        row.Children.Add(record);
        row.Children.Add(reset);
        var feedback = new TextBlock { TextWrapping = TextWrapping.Wrap };
        content.Children.Add(feedback);

        bool recording = false;
        Hotkey? pending = null;
        void ShowCurrent() => current.Text = plugin.DescribeHotkey();
        void StopRecording()
        {
            if (!recording) return;
            recording = false;
            pending = null;
            record.Content = "录制热键";
            feedback.Text = "";
            plugin.SetRecording(false);
        }

        record.Click += (_, _) =>
        {
            if (recording) { StopRecording(); return; }
            record.Focus();
            recording = true;
            plugin.SetRecording(true);
            record.Content = "取消录制";
            feedback.Text = "请按新的组合键，按 Esc 取消。";
        };
        record.PreviewKeyDown += (_, e) =>
        {
            if (!recording) return;
            e.Handled = true;
            if (e.IsRepeat || pending.HasValue) return;
            var key = e.Key == Key.System ? e.SystemKey : e.Key;
            var modifiers = e.KeyboardDevice.Modifiers;
            if (key == Key.Escape && modifiers == ModifierKeys.None) { StopRecording(); return; }
            if (key is Key.LeftCtrl or Key.RightCtrl or Key.LeftAlt or Key.RightAlt or Key.LeftShift or Key.RightShift or Key.LWin or Key.RWin) return;
            var hotkey = new Hotkey(modifiers, key);
            if (!hotkey.IsValid)
            {
                feedback.Text = "请使用修饰键加主键，或单独按功能键（F12 除外）。";
                return;
            }
            pending = hotkey;
            feedback.Text = hotkey.ToString();
        };
        record.PreviewKeyUp += (_, e) =>
        {
            if (!recording) return;
            e.Handled = true;
            var key = e.Key == Key.System ? e.SystemKey : e.Key;
            if (pending is not { } hotkey || hotkey.Key != key) return;
            StopRecording();
            feedback.Text = plugin.SaveHotkey(hotkey) ?? "热键已保存。";
        };
        record.LostKeyboardFocus += (_, _) => StopRecording();
        reset.Click += (_, _) =>
        {
            StopRecording();
            feedback.Text = plugin.SaveHotkey(Hotkey.Default) ?? "已恢复默认热键。";
        };
        Loaded += (_, _) => { plugin.HotkeyStatusChanged += ShowCurrent; ShowCurrent(); };
        Unloaded += (_, _) => { plugin.HotkeyStatusChanged -= ShowCurrent; StopRecording(); };
        ShowCurrent();
    }
}
