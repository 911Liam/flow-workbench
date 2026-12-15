using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text.Encodings.Web;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace Flow.Launcher.Plugin.AppWorkbench;

internal sealed class WorkbenchSettings
{
    public static readonly string[] BuiltinCategories =
    [
        "办公", "开发", "设计", "通讯", "娱乐", "系统工具", "未分类"
    ];

    private static readonly JsonSerializerOptions SerializerOptions = new()
    {
        WriteIndented = true,
        Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping,
    };

    public List<string> Categories { get; set; } = [.. BuiltinCategories];
    public string DefaultCategory { get; set; } = "未分类";

    public bool IndexUwp { get; set; } = true;
    public bool IndexStartMenu { get; set; } = true;
    public bool IndexRegistry { get; set; }
    public bool IndexDesktop { get; set; }
    public List<string> CustomDirectories { get; set; } = [];
    public List<string> ExcludedDirectories { get; set; } = [];

    public bool HideUninstallers { get; set; } = true;
    public bool DedupeArchVariants { get; set; } = true;
    public bool DedupeSameExecutable { get; set; } = true;
    public bool CollapseSameDirectory { get; set; } = true;
    public List<string> KeepAllInDirectories { get; set; } = [];
    public string Language { get; set; } = "auto";
    public string Theme { get; set; } = "auto";
    public bool ShowInboxApps { get; set; } = true;
    public bool HideOnLaunch { get; set; } = true;
    public bool HideOnBlur { get; set; } = true;
    public int FrequentLimit { get; set; } = 7;
    public int GridColumns { get; set; } = 7;

    private string? _loadedText;
    public string? LoadError { get; private set; }

    public static WorkbenchSettings Load(string rulesPath)
    {
        var settings = new WorkbenchSettings();

        try
        {
            string text = File.ReadAllText(rulesPath);
            settings._loadedText = text;
            JsonObject root = ParseRoot(text);

            if (TryGetString(root, "defaultCategory") is { } defCat && IsValidCategoryName(defCat))
                settings.DefaultCategory = defCat.Trim();

            if (root["categories"] is JsonArray catArray)
            {
                var loaded = new List<string>();
                foreach (var item in catArray)
                {
                    if (item?.GetValue<string>() is { } name && IsValidCategoryName(name))
                    {
                        string trimmed = name.Trim();
                        if (!loaded.Contains(trimmed, StringComparer.Ordinal))
                            loaded.Add(trimmed);
                    }
                }
                if (loaded.Count > 0)
                {
                    if (!loaded.Contains(settings.DefaultCategory, StringComparer.Ordinal))
                        loaded.Add(settings.DefaultCategory);
                    settings.Categories = loaded;
                }
            }

            if (root["sources"] is JsonObject sources)
            {
                settings.IndexUwp = TryGetBool(sources, "uwp") ?? settings.IndexUwp;
                settings.IndexStartMenu = TryGetBool(sources, "startMenu") ?? settings.IndexStartMenu;
                settings.IndexRegistry = TryGetBool(sources, "registry") ?? settings.IndexRegistry;
                settings.IndexDesktop = TryGetBool(sources, "desktop") ?? settings.IndexDesktop;
                if (sources["customDirectories"] is JsonArray dirs)
                    settings.CustomDirectories = ReadStringList(dirs);
                if (sources["excludedDirectories"] is JsonArray excludedDirs)
                    settings.ExcludedDirectories = ReadStringList(excludedDirs);
            }

            if (root["filter"] is JsonObject filter)
            {
                settings.HideUninstallers = TryGetBool(filter, "hideUninstallers") ?? settings.HideUninstallers;
                settings.DedupeArchVariants = TryGetBool(filter, "dedupeArchVariants") ?? settings.DedupeArchVariants;
                settings.DedupeSameExecutable = TryGetBool(filter, "dedupeSameExecutable") ?? settings.DedupeSameExecutable;
                settings.CollapseSameDirectory = TryGetBool(filter, "collapseSameDirectory") ?? settings.CollapseSameDirectory;
                if (filter["keepAllInDirectories"] is JsonArray keepAllDirs)
                    settings.KeepAllInDirectories = ReadStringList(keepAllDirs);
            }

            if (root["workbench"] is JsonObject workbench)
            {
                if (TryGetString(workbench, "language") is { } lang)
                    settings.Language = I18n.NormalizeLanguageSetting(lang);
                if (TryGetString(workbench, "theme") is { } theme)
                    settings.Theme = NormalizeThemeSetting(theme);
                settings.ShowInboxApps = TryGetBool(workbench, "showInboxApps") ?? settings.ShowInboxApps;
                settings.HideOnLaunch = TryGetBool(workbench, "hideOnLaunch") ?? settings.HideOnLaunch;
                settings.HideOnBlur = TryGetBool(workbench, "hideOnBlur") ?? settings.HideOnBlur;
                if (TryGetInt(workbench, "frequentLimit") is { } freq)
                    settings.FrequentLimit = Math.Clamp(freq, 0, 21);
                if (TryGetInt(workbench, "gridColumns") is { } cols)
                    settings.GridColumns = Math.Clamp(cols, 4, 10);
            }
        }
        catch (Exception error) when (error is FileNotFoundException or DirectoryNotFoundException)
        {
            // A fresh installation has no rules file yet.
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException or JsonException or InvalidOperationException or FormatException or ArgumentException)
        {
            settings.LoadError = $"读取 rules.json 失败：{error.Message}";
        }

        return settings;
    }

    public void Save(string rulesPath, string? removedCategory = null)
    {
        if (LoadError is not null) throw new IOException(LoadError);
        JsonObject root = _loadedText is null ? new JsonObject
        {
            ["version"] = 1,
            ["mode"] = "merge",
        } : ParseRoot(_loadedText);

        var categories = new JsonArray();
        foreach (string cat in Categories)
        {
            if (IsValidCategoryName(cat))
                categories.Add(cat.Trim());
        }
        if (categories.Count == 0)
            categories.Add(DefaultCategory);
        root["categories"] = categories;

        if (!string.IsNullOrWhiteSpace(removedCategory) && root["categoryRules"] is JsonArray categoryRules)
        {
            for (int i = categoryRules.Count - 1; i >= 0; i--)
            {
                if (categoryRules[i] is JsonObject rule
                    && TryGetString(rule, "category") is { } ruleCategory
                    && string.Equals(ruleCategory.Trim(), removedCategory.Trim(), StringComparison.Ordinal))
                {
                    categoryRules.RemoveAt(i);
                }
            }
        }

        if (!root.ContainsKey("defaultCategory"))
            root["defaultCategory"] = DefaultCategory;

        var sources = root["sources"] as JsonObject ?? new JsonObject();
        sources["uwp"] = IndexUwp;
        sources["startMenu"] = IndexStartMenu;
        sources["registry"] = IndexRegistry;
        sources["desktop"] = IndexDesktop;
        sources["customDirectories"] = ToJsonStringArray(CustomDirectories);
        sources["excludedDirectories"] = ToJsonStringArray(ExcludedDirectories);
        root["sources"] = sources;

        var filter = root["filter"] as JsonObject ?? new JsonObject();
        filter["hideUninstallers"] = HideUninstallers;
        filter["dedupeArchVariants"] = DedupeArchVariants;
        filter["dedupeSameExecutable"] = DedupeSameExecutable;
        filter["collapseSameDirectory"] = CollapseSameDirectory;
        filter["keepAllInDirectories"] = ToJsonStringArray(KeepAllInDirectories);
        root["filter"] = filter;

        var workbench = root["workbench"] as JsonObject ?? new JsonObject();
        workbench["language"] = I18n.NormalizeLanguageSetting(Language);
        workbench["theme"] = NormalizeThemeSetting(Theme);
        workbench["showInboxApps"] = ShowInboxApps;
        workbench["hideOnLaunch"] = HideOnLaunch;
        workbench["hideOnBlur"] = HideOnBlur;
        workbench["frequentLimit"] = Math.Clamp(FrequentLimit, 0, 21);
        workbench["gridColumns"] = Math.Clamp(GridColumns, 4, 10);
        root["workbench"] = workbench;

        WriteJsonAtomically(rulesPath, root);
        LoadError = null;
    }

    public void EnsureEditableFile(string rulesPath)
    {
        if (File.Exists(rulesPath)) return;
        Save(rulesPath);
        var root = ParseRoot(_loadedText!);
        if (!root.ContainsKey("categoryRules"))
        {
            root["categoryRules"] = new JsonArray();
            WriteJsonAtomically(rulesPath, root);
        }
    }

    public static bool IsValidCategoryName(string? value)
    {
        string trimmed = value?.Trim() ?? string.Empty;
        return !string.IsNullOrEmpty(trimmed) && trimmed != "auto" && trimmed != "全部分类";
    }

    public static string NormalizeThemeSetting(string? raw) =>
        (raw ?? string.Empty).Trim().ToLowerInvariant() switch
        {
            "light" => "light",
            "dark" => "dark",
            _ => "auto",
        };

    private static JsonObject ParseRoot(string text)
    {
        if (JsonNode.Parse(text) is not JsonObject root)
            throw new IOException("rules.json 根节点必须是 JSON 对象。");
        foreach (var field in new[] { "sources", "filter", "workbench" })
            if (root[field] is not (null or JsonObject))
                throw new IOException($"rules.json 中的 {field} 必须是对象。");
        foreach (var field in new[] { "categories", "categoryRules" })
            if (root[field] is not (null or JsonArray))
                throw new IOException($"rules.json 中的 {field} 必须是数组。");
        return root;
    }

    private void WriteJsonAtomically(string rulesPath, JsonObject root)
    {
        string dir = Path.GetDirectoryName(rulesPath)!;
        Directory.CreateDirectory(dir);
        string temporary = $"{rulesPath}.{Guid.NewGuid():N}.tmp";
        try
        {
            string next = root.ToJsonString(SerializerOptions);
            File.WriteAllText(temporary, next);
            // Reject a stale settings panel, including files replaced by the advanced editor.
            if (_loadedText is not null && File.ReadAllText(rulesPath) != _loadedText)
                throw new IOException("rules.json 已在外部修改，请重新打开设置面板。");
            if (_loadedText is null)
                File.Move(temporary, rulesPath, overwrite: false);
            else
                File.Replace(temporary, rulesPath, rulesPath + ".bak");
            _loadedText = next;
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            try { File.Delete(temporary); }
            catch (Exception cleanupError) when (cleanupError is IOException or UnauthorizedAccessException) { }
            throw;
        }
    }

    private static List<string> ReadStringList(JsonArray array) =>
        array.Select(node => node?.GetValue<string>()?.Trim())
            .Where(path => !string.IsNullOrEmpty(path))
            .Select(path => path!)
            .Distinct(StringComparer.OrdinalIgnoreCase)
            .ToList();

    private static JsonArray ToJsonStringArray(IEnumerable<string> items)
    {
        var array = new JsonArray();
        foreach (string item in items.Distinct(StringComparer.OrdinalIgnoreCase))
        {
            if (!string.IsNullOrWhiteSpace(item))
                array.Add(item.Trim());
        }
        return array;
    }

    private static string? TryGetString(JsonObject obj, string key)
    {
        if (obj[key] is JsonValue value && value.TryGetValue<string>(out var result))
            return result;
        return null;
    }

    private static bool? TryGetBool(JsonObject obj, string key)
    {
        if (obj[key] is JsonValue value && value.TryGetValue<bool>(out var result))
            return result;
        return null;
    }

    private static int? TryGetInt(JsonObject obj, string key)
    {
        if (obj[key] is JsonValue value && value.TryGetValue<int>(out var result))
            return result;
        return null;
    }
}
