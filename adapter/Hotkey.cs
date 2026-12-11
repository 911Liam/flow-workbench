using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Windows.Input;

namespace Flow.Launcher.Plugin.AppWorkbench;

internal readonly record struct Hotkey(ModifierKeys Modifiers, Key Key)
{
    public static readonly Hotkey Default = new(ModifierKeys.Control | ModifierKeys.Shift, Key.Space);
    private const ModifierKeys AllModifiers = ModifierKeys.Control | ModifierKeys.Shift | ModifierKeys.Alt | ModifierKeys.Windows;
    private static readonly (ModifierKeys Modifier, string Label)[] ModifierOptions =
    [
        (ModifierKeys.Control, "Ctrl"), (ModifierKeys.Shift, "Shift"),
        (ModifierKeys.Alt, "Alt"), (ModifierKeys.Windows, "Win"),
    ];

    private static readonly Key[] OtherKeys =
    [
        Key.Tab, Key.Enter, Key.Back, Key.Escape, Key.Insert, Key.Delete,
        Key.Home, Key.End, Key.PageUp, Key.PageDown, Key.Left, Key.Up, Key.Right, Key.Down,
        Key.Oem3, Key.OemMinus, Key.OemPlus, Key.Oem4, Key.Oem6, Key.Oem5, Key.Oem1,
        Key.Oem7, Key.OemComma, Key.OemPeriod, Key.OemQuestion,
    ];

    private static bool IsFunctionKey(Key key) => key is >= Key.F1 and <= Key.F24 and not Key.F12;

    public bool IsValid => (Modifiers & ~AllModifiers) == 0 &&
        (IsFunctionKey(Key) || (Modifiers != ModifierKeys.None &&
            (Key is Key.Space or >= Key.A and <= Key.Z or >= Key.D0 and <= Key.D9 or >= Key.NumPad0 and <= Key.NumPad9
                || Array.IndexOf(OtherKeys, Key) >= 0)));

    private static string DisplayName(Key key, bool zh) => key switch
    {
        Key.Space => zh ? "空格" : "Space",
        Key.Back => "Backspace",
        >= Key.D0 and <= Key.D9 => ((int)(key - Key.D0)).ToString(CultureInfo.InvariantCulture),
        Key.Oem3 => "`",
        Key.OemMinus => "-",
        Key.OemPlus => "=",
        Key.Oem4 => "[",
        Key.Oem6 => "]",
        Key.Oem5 => "\\",
        Key.Oem1 => ";",
        Key.Oem7 => "'",
        Key.OemComma => ",",
        Key.OemPeriod => ".",
        Key.OemQuestion => "/",
        _ => key.ToString(),
    };

    public override string ToString() => ToString(zh: true);

    public string ToString(bool zh)
    {
        var parts = new List<string>();
        foreach (var (modifier, label) in ModifierOptions)
        {
            if ((Modifiers & modifier) != 0) parts.Add(label);
        }
        parts.Add(DisplayName(Key, zh));
        return string.Join(" + ", parts);
    }

    public static Hotkey Load(string path)
    {
        string text;
        try
        {
            text = File.ReadAllText(path);
        }
        catch (IOException error) when (error is FileNotFoundException or DirectoryNotFoundException)
        {
            return Default;
        }

        string[] parts = text.Split(' ');
        if (parts.Length == 2 && int.TryParse(parts[0], out int modifiers) && int.TryParse(parts[1], out int key))
        {
            var hotkey = new Hotkey((ModifierKeys)modifiers, (Key)key);
            if (hotkey.IsValid) return hotkey;
        }
        throw new FormatException("热键设置无效。");
    }

    public void Save(string path)
    {
        Directory.CreateDirectory(Path.GetDirectoryName(path)!);
        string temporary = $"{path}.{Guid.NewGuid():N}.tmp";
        try
        {
            File.WriteAllText(temporary, FormattableString.Invariant($"{(int)Modifiers} {(int)Key}"));
            File.Move(temporary, path, overwrite: true);
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            try { File.Delete(temporary); }
            catch (Exception cleanupError) when (cleanupError is IOException or UnauthorizedAccessException) { }
            throw;
        }
    }
}
