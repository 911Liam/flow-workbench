using System;
using System.Collections.Generic;
using System.Globalization;

namespace Flow.Launcher.Plugin.AppWorkbench;

internal static class I18n
{
    private static readonly Dictionary<string, string> CategoryEn = new(StringComparer.Ordinal)
    {
        ["办公"] = "Office",
        ["开发"] = "Development",
        ["设计"] = "Design",
        ["通讯"] = "Communication",
        ["娱乐"] = "Entertainment",
        ["系统工具"] = "Utilities",
        ["未分类"] = "Uncategorized",
    };

    public static string NormalizeLanguageSetting(string? raw)
    {
        string lower = (raw ?? string.Empty).Trim().ToLowerInvariant();
        if (lower.StartsWith("zh", StringComparison.Ordinal)) return "zh";
        if (lower.StartsWith("en", StringComparison.Ordinal)) return "en";
        return "auto";
    }

    public static bool IsZh(string? languageSetting, CultureInfo culture)
    {
        return NormalizeLanguageSetting(languageSetting) switch
        {
            "zh" => true,
            "en" => false,
            _ => culture.TwoLetterISOLanguageName.Equals("zh", StringComparison.OrdinalIgnoreCase),
        };
    }

    public static string CategoryLabel(string key, bool zh)
    {
        if (zh) return key;
        return CategoryEn.TryGetValue(key, out string? label) ? label : key;
    }

    public static string T(bool zh, string zhText, string enText) => zh ? zhText : enText;
}
