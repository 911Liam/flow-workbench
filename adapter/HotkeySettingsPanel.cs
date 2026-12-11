using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Runtime.Versioning;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Threading;
using Microsoft.Win32;

namespace Flow.Launcher.Plugin.AppWorkbench;

[SupportedOSPlatform("windows")]
internal sealed class HotkeySettingsPanel : UserControl
{
    private sealed record IntChoice(int Value, string Label)
    {
        public override string ToString() => Label;
    }

    private sealed record StringChoice(string Value, string Label)
    {
        public override string ToString() => Label;
    }

    private readonly WorkbenchPlugin _plugin;
    private readonly WorkbenchSettings _settings;
    private readonly DispatcherTimer _refreshTimer;
    private TextBlock _statusText = null!;
    private bool _refreshPending;
    private bool _initializing = true;
    private Action? _onHotkeyStatusChanged;
    private Action? _stopRecording;

    public HotkeySettingsPanel(WorkbenchPlugin plugin)
    {
        _plugin = plugin;
        _settings = WorkbenchSettings.Load(plugin.RulesPath);
        _refreshTimer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(250) };
        _refreshTimer.Tick += (_, _) =>
        {
            _refreshTimer.Stop();
            if (!_refreshPending) return;
            _refreshPending = false;
            bool zh = _plugin.IsZh;
            bool notified = _plugin.NotifyWorkbenchRefresh();
            _statusText.Text = notified
                ? I18n.T(zh, "设置已保存，工作台已开始刷新。", "Settings saved. Refreshing workbench…")
                : I18n.T(zh, "设置已保存（工作台未启动，打开时自动生效）。", "Settings saved (applies when workbench opens).");
        };

        Loaded += (_, _) =>
        {
            _plugin.HotkeyStatusChanged += HandleHotkeyStatusChanged;
            _plugin.LocaleChanged += HandleLocaleChanged;
            _onHotkeyStatusChanged?.Invoke();
        };
        Unloaded += (_, _) =>
        {
            _plugin.HotkeyStatusChanged -= HandleHotkeyStatusChanged;
            _plugin.LocaleChanged -= HandleLocaleChanged;
            _stopRecording?.Invoke();
            _refreshTimer.Stop();
            if (_refreshPending)
            {
                _refreshPending = false;
                _plugin.NotifyWorkbenchRefresh();
            }
        };

        BuildUi();
    }

    private void HandleHotkeyStatusChanged() => _onHotkeyStatusChanged?.Invoke();

    private void HandleLocaleChanged()
    {
        if (!Dispatcher.CheckAccess())
        {
            _ = Dispatcher.InvokeAsync(HandleLocaleChanged);
            return;
        }
        BuildUi();
    }

    private void BuildUi()
    {
        _stopRecording?.Invoke();
        _onHotkeyStatusChanged = null;
        _stopRecording = null;
        _initializing = true;

        bool zh = _plugin.IsZh;
        var root = new StackPanel { Margin = new Thickness(24, 10, 16, 14) };
        Content = root;

        _statusText = new TextBlock
        {
            Margin = new Thickness(0, 8, 0, 0),
            TextWrapping = TextWrapping.Wrap,
            Opacity = 0.85,
        };

        BuildLanguageRow(root, zh);
        AddDivider(root);
        BuildHotkeySection(root, zh);
        AddDivider(root);
        BuildSourcesSection(root, zh);
        AddDivider(root);
        BuildOptionsSection(root, zh);
        AddDivider(root);
        BuildCategoriesSection(root, zh);
        AddDivider(root);
        BuildActionsSection(root, zh);
        root.Children.Add(_statusText);

        if (!string.IsNullOrEmpty(_settings.LoadError))
            _statusText.Text = _settings.LoadError;

        _initializing = false;
    }

    private void BuildLanguageRow(StackPanel root, bool zh)
    {
        var row = new WrapPanel { Margin = new Thickness(0, 0, 0, 2), VerticalAlignment = VerticalAlignment.Center };
        root.Children.Add(row);

        row.Children.Add(new TextBlock
        {
            Text = I18n.T(zh, "界面语言：", "Language: "),
            FontWeight = FontWeights.SemiBold,
            VerticalAlignment = VerticalAlignment.Center,
            Margin = new Thickness(0, 0, 8, 0),
        });

        var choices = new[]
        {
            new StringChoice("auto", I18n.T(zh, "跟随 Flow Launcher（自动）", "Follow Flow Launcher (Auto)")),
            new StringChoice("zh", "简体中文"),
            new StringChoice("en", "English"),
        };
        var combo = new ComboBox
        {
            MinWidth = 200,
            Margin = new Thickness(0, 0, 18, 0),
            ItemsSource = choices,
            SelectedItem = choices.FirstOrDefault(c => c.Value == _settings.Language) ?? choices[0],
        };
        combo.SelectionChanged += (_, _) =>
        {
            if (_initializing || combo.SelectedItem is not StringChoice choice) return;
            if (string.Equals(_settings.Language, choice.Value, StringComparison.Ordinal)) return;
            _settings.Language = choice.Value;
            PersistAndRefresh(I18n.T(I18n.IsZh(choice.Value, System.Globalization.CultureInfo.CurrentUICulture), "已切换界面语言", "Language updated"));
            _plugin.SetLanguageSetting(choice.Value);
        };
        row.Children.Add(combo);

        row.Children.Add(new TextBlock
        {
            Text = I18n.T(zh, "外观主题：", "Theme: "),
            FontWeight = FontWeights.SemiBold,
            VerticalAlignment = VerticalAlignment.Center,
            Margin = new Thickness(0, 0, 8, 0),
        });

        var themeChoices = new[]
        {
            new StringChoice("auto", I18n.T(zh, "跟随系统（自动）", "Follow System (Auto)")),
            new StringChoice("light", I18n.T(zh, "浅色", "Light")),
            new StringChoice("dark", I18n.T(zh, "深色", "Dark")),
        };
        var themeCombo = new ComboBox
        {
            MinWidth = 150,
            ItemsSource = themeChoices,
            SelectedItem = themeChoices.FirstOrDefault(c => c.Value == _settings.Theme) ?? themeChoices[0],
        };
        themeCombo.SelectionChanged += (_, _) =>
        {
            if (_initializing || themeCombo.SelectedItem is not StringChoice choice) return;
            if (string.Equals(_settings.Theme, choice.Value, StringComparison.Ordinal)) return;
            _settings.Theme = choice.Value;
            PersistAndRefresh(I18n.T(_plugin.IsZh, "已切换外观主题", "Theme updated"));
        };
        row.Children.Add(themeCombo);
    }

    private void BuildHotkeySection(StackPanel root, bool zh)
    {
        var current = new TextBlock { TextWrapping = TextWrapping.Wrap };
        root.Children.Add(current);

        var row = new WrapPanel { Margin = new Thickness(0, 8, 0, 0) };
        root.Children.Add(row);

        var record = new Button { Content = I18n.T(zh, "录制热键", "Record Hotkey"), Margin = new Thickness(0, 0, 8, 0), Padding = new Thickness(12, 4, 12, 4) };
        var reset = new Button { Content = I18n.T(zh, "恢复默认", "Reset Default"), Padding = new Thickness(12, 4, 12, 4) };
        row.Children.Add(record);
        row.Children.Add(reset);

        var feedback = new TextBlock { Margin = new Thickness(0, 4, 0, 0), TextWrapping = TextWrapping.Wrap };
        root.Children.Add(feedback);

        bool recording = false;
        Hotkey? pending = null;
        void ShowCurrent() => current.Text = _plugin.DescribeHotkey();
        void StopRecording()
        {
            if (!recording) return;
            recording = false;
            pending = null;
            record.Content = I18n.T(zh, "录制热键", "Record Hotkey");
            feedback.Text = "";
            _plugin.SetRecording(false);
        }

        _onHotkeyStatusChanged = ShowCurrent;
        _stopRecording = StopRecording;

        record.Click += (_, _) =>
        {
            if (recording) { StopRecording(); return; }
            record.Focus();
            recording = true;
            _plugin.SetRecording(true);
            record.Content = I18n.T(zh, "取消录制", "Cancel");
            feedback.Text = I18n.T(zh, "请按新的组合键，按 Esc 取消。", "Press a new shortcut, or Esc to cancel.");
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
                feedback.Text = I18n.T(zh, "请使用修饰键加主键，或单独按功能键（F12 除外）。", "Use a modifier + key, or a function key (except F12).");
                return;
            }
            pending = hotkey;
            feedback.Text = hotkey.ToString(zh);
        };
        record.PreviewKeyUp += (_, e) =>
        {
            if (!recording) return;
            e.Handled = true;
            var key = e.Key == Key.System ? e.SystemKey : e.Key;
            if (pending is not { } hotkey || hotkey.Key != key) return;
            StopRecording();
            feedback.Text = _plugin.SaveHotkey(hotkey) ?? I18n.T(zh, "热键已保存。", "Hotkey saved.");
        };
        record.LostKeyboardFocus += (_, _) => StopRecording();
        reset.Click += (_, _) =>
        {
            StopRecording();
            feedback.Text = _plugin.SaveHotkey(Hotkey.Default) ?? I18n.T(zh, "已恢复默认热键。", "Default hotkey restored.");
        };
        ShowCurrent();
    }

    private void BuildSourcesSection(StackPanel root, bool zh)
    {
        root.Children.Add(SectionTitle(I18n.T(zh, "索引程序源", "Index Sources")));

        var checks = new WrapPanel { Margin = new Thickness(0, 6, 0, 0) };
        root.Children.Add(checks);

        checks.Children.Add(MakeCheck(zh, I18n.T(zh, "UWP 应用", "UWP Apps"), _settings.IndexUwp, v => _settings.IndexUwp = v));
        checks.Children.Add(MakeCheck(zh, I18n.T(zh, "开始菜单", "Start Menu"), _settings.IndexStartMenu, v => _settings.IndexStartMenu = v));
        checks.Children.Add(MakeCheck(zh, I18n.T(zh, "注册表 (App Paths)", "Registry (App Paths)"), _settings.IndexRegistry, v => _settings.IndexRegistry = v));
        checks.Children.Add(MakeCheck(zh, I18n.T(zh, "桌面快捷方式", "Desktop Shortcuts"), _settings.IndexDesktop, v => _settings.IndexDesktop = v));

        BuildDirectoryList(
            root,
            zh,
            I18n.T(zh, "自定义扫描目录（扫描根目录及下一级子目录中的 .lnk / .exe）", "Custom scan directories (.lnk / .exe in root and direct subfolders)"),
            I18n.T(zh, "选择要索引的软件目录", "Select folder to index"),
            _settings.CustomDirectories,
            I18n.T(zh, "已添加扫描目录", "Added scan folder"),
            I18n.T(zh, "已移除扫描目录", "Removed scan folder"));

        BuildDirectoryList(
            root,
            zh,
            I18n.T(zh, "排除目录（不索引该目录及其子目录内的程序，对所有来源生效）", "Excluded directories (skip apps inside these folders across all sources)"),
            I18n.T(zh, "选择要排除不索引的目录", "Select folder to exclude"),
            _settings.ExcludedDirectories,
            I18n.T(zh, "已添加排除目录", "Added excluded folder"),
            I18n.T(zh, "已移除排除目录", "Removed excluded folder"));
    }

    private void BuildDirectoryList(
        StackPanel root,
        bool zh,
        string description,
        string dialogTitle,
        List<string> backingList,
        string addedMessage,
        string removedMessage)
    {
        root.Children.Add(new TextBlock
        {
            Text = description,
            Margin = new Thickness(0, 8, 0, 4),
            Opacity = 0.85,
            TextWrapping = TextWrapping.Wrap,
        });

        var dirGrid = new Grid();
        dirGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        dirGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        root.Children.Add(dirGrid);

        var dirList = new ListBox
        {
            Height = 68,
            MinWidth = 220,
        };
        foreach (string dir in backingList)
            dirList.Items.Add(dir);
        Grid.SetColumn(dirList, 0);
        dirGrid.Children.Add(dirList);

        var dirButtons = new StackPanel { Margin = new Thickness(8, 0, 0, 0) };
        Grid.SetColumn(dirButtons, 1);
        dirGrid.Children.Add(dirButtons);

        var addDir = new Button { Content = I18n.T(zh, "添加目录", "Add Folder"), Padding = new Thickness(12, 4, 12, 4), Margin = new Thickness(0, 0, 0, 6) };
        var removeDir = new Button { Content = I18n.T(zh, "移除", "Remove"), Padding = new Thickness(12, 4, 12, 4), IsEnabled = false };
        dirButtons.Children.Add(addDir);
        dirButtons.Children.Add(removeDir);

        dirList.SelectionChanged += (_, _) => removeDir.IsEnabled = dirList.SelectedIndex >= 0;
        addDir.Click += (_, _) =>
        {
            var dialog = new OpenFolderDialog { Title = dialogTitle };
            if (dialog.ShowDialog() != true) return;
            string selected = dialog.FolderName.Trim().TrimEnd('\\', '/');
            if (string.IsNullOrEmpty(selected)) return;
            if (backingList.Contains(selected, StringComparer.OrdinalIgnoreCase))
            {
                _statusText.Text = I18n.T(zh, "该目录已在列表中。", "This folder is already in the list.");
                return;
            }
            backingList.Add(selected);
            dirList.Items.Add(selected);
            PersistAndRefresh(addedMessage);
        };
        removeDir.Click += (_, _) =>
        {
            int idx = dirList.SelectedIndex;
            if (idx < 0 || idx >= backingList.Count) return;
            backingList.RemoveAt(idx);
            dirList.Items.RemoveAt(idx);
            PersistAndRefresh(removedMessage);
        };
    }

    private void BuildOptionsSection(StackPanel root, bool zh)
    {
        root.Children.Add(SectionTitle(I18n.T(zh, "过滤与体验选项", "Filtering & Workbench")));

        var checks = new WrapPanel { Margin = new Thickness(0, 6, 0, 0) };
        root.Children.Add(checks);

        checks.Children.Add(MakeCheck(zh, I18n.T(zh, "隐藏卸载程序与维护入口", "Hide uninstallers & maintenance shortcuts"), _settings.HideUninstallers, v => _settings.HideUninstallers = v));
        checks.Children.Add(MakeCheck(zh, I18n.T(zh, "同程序仅保留主入口", "Keep primary entry per executable"), _settings.DedupeSameExecutable, v => _settings.DedupeSameExecutable = v));
        checks.Children.Add(MakeCheck(zh, I18n.T(zh, "同目录仅保留主程序", "Keep primary app per product folder"), _settings.CollapseSameDirectory, v => _settings.CollapseSameDirectory = v));
        checks.Children.Add(MakeCheck(zh, I18n.T(zh, "合并同目录多架构启动器", "Merge multi-arch launchers (32/64-bit)"), _settings.DedupeArchVariants, v => _settings.DedupeArchVariants = v));
        checks.Children.Add(MakeCheck(zh, I18n.T(zh, "显示 Windows 自带应用", "Show Windows built-in apps"), _settings.ShowInboxApps, v => _settings.ShowInboxApps = v));
        checks.Children.Add(MakeCheck(zh, I18n.T(zh, "启动应用后自动收起", "Hide workbench after launching an app"), _settings.HideOnLaunch, v => _settings.HideOnLaunch = v));
        checks.Children.Add(MakeCheck(zh, I18n.T(zh, "失焦时自动收起", "Hide workbench when losing focus"), _settings.HideOnBlur, v => _settings.HideOnBlur = v));

        var layoutRow = new WrapPanel { Margin = new Thickness(0, 8, 0, 0), VerticalAlignment = VerticalAlignment.Center };
        root.Children.Add(layoutRow);

        layoutRow.Children.Add(new TextBlock { Text = I18n.T(zh, "常用栏数量：", "Frequent bar: "), VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0, 0, 6, 0) });
        var freqChoices = new[]
        {
            new IntChoice(0, I18n.T(zh, "0（隐藏常用栏）", "0 (Hidden)")),
            new IntChoice(5, I18n.T(zh, "5 个", "5 items")),
            new IntChoice(7, I18n.T(zh, "7 个（默认）", "7 items (Default)")),
            new IntChoice(10, I18n.T(zh, "10 个", "10 items")),
            new IntChoice(14, I18n.T(zh, "14 个", "14 items")),
        };
        var freqBox = MakeIntCombo(freqChoices, _settings.FrequentLimit, v => _settings.FrequentLimit = v);
        freqBox.Margin = new Thickness(0, 0, 18, 0);
        layoutRow.Children.Add(freqBox);

        layoutRow.Children.Add(new TextBlock { Text = I18n.T(zh, "每行列数：", "Grid columns: "), VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0, 0, 6, 0) });
        var colChoices = new[]
        {
            new IntChoice(5, I18n.T(zh, "5 列", "5 columns")),
            new IntChoice(6, I18n.T(zh, "6 列", "6 columns")),
            new IntChoice(7, I18n.T(zh, "7 列（默认）", "7 columns (Default)")),
            new IntChoice(8, I18n.T(zh, "8 列", "8 columns")),
            new IntChoice(9, I18n.T(zh, "9 列", "9 columns")),
            new IntChoice(10, I18n.T(zh, "10 列", "10 columns")),
        };
        layoutRow.Children.Add(MakeIntCombo(colChoices, _settings.GridColumns, v => _settings.GridColumns = v));

        BuildDirectoryList(
            root,
            zh,
            I18n.T(zh, "多应用保留目录（同目录不折叠，保留多个独立程序，例如套件目录）", "Multi-app folders (keep all standalone apps in the same suite folder)"),
            I18n.T(zh, "选择需要保留所有独立应用的目录", "Select folder whose apps should not be collapsed"),
            _settings.KeepAllInDirectories,
            I18n.T(zh, "已添加多应用保留目录", "Added multi-app folder"),
            I18n.T(zh, "已移除多应用保留目录", "Removed multi-app folder"));
    }

    private void BuildCategoriesSection(StackPanel root, bool zh)
    {
        root.Children.Add(SectionTitle(I18n.T(zh, "分类管理", "Categories")));

        var grid = new Grid { Margin = new Thickness(0, 6, 0, 0) };
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        root.Children.Add(grid);

        var catList = new ListBox { Height = 96, MinWidth = 220 };
        void ReloadCategoryList(string? selectKey = null)
        {
            catList.Items.Clear();
            foreach (string key in _settings.Categories)
            {
                var choice = new StringChoice(key, I18n.CategoryLabel(key, zh));
                catList.Items.Add(choice);
                if (selectKey is not null && string.Equals(key, selectKey, StringComparison.Ordinal))
                    catList.SelectedItem = choice;
            }
        }
        ReloadCategoryList();
        Grid.SetColumn(catList, 0);
        grid.Children.Add(catList);

        var side = new StackPanel { Margin = new Thickness(8, 0, 0, 0) };
        Grid.SetColumn(side, 1);
        grid.Children.Add(side);

        var moveUp = new Button { Content = I18n.T(zh, "上移", "Move Up"), Padding = new Thickness(12, 3, 12, 3), Margin = new Thickness(0, 0, 0, 4), IsEnabled = false };
        var moveDown = new Button { Content = I18n.T(zh, "下移", "Move Down"), Padding = new Thickness(12, 3, 12, 3), Margin = new Thickness(0, 0, 0, 4), IsEnabled = false };
        var removeCat = new Button { Content = I18n.T(zh, "删除", "Delete"), Padding = new Thickness(12, 3, 12, 3), Margin = new Thickness(0, 0, 0, 4), IsEnabled = false };
        var resetCat = new Button { Content = I18n.T(zh, "恢复默认", "Reset"), Padding = new Thickness(12, 3, 12, 3) };
        side.Children.Add(moveUp);
        side.Children.Add(moveDown);
        side.Children.Add(removeCat);
        side.Children.Add(resetCat);

        void SyncButtons()
        {
            int idx = catList.SelectedIndex;
            moveUp.IsEnabled = idx > 0;
            moveDown.IsEnabled = idx >= 0 && idx < _settings.Categories.Count - 1;
            removeCat.IsEnabled = idx >= 0 && !string.Equals(_settings.Categories[idx], _settings.DefaultCategory, StringComparison.Ordinal);
        }
        catList.SelectionChanged += (_, _) => SyncButtons();

        moveUp.Click += (_, _) =>
        {
            int idx = catList.SelectedIndex;
            if (idx <= 0) return;
            string item = _settings.Categories[idx];
            _settings.Categories.RemoveAt(idx);
            _settings.Categories.Insert(idx - 1, item);
            ReloadCategoryList(item);
            PersistAndRefresh(I18n.T(zh, "已调整分类顺序", "Reordered categories"));
        };
        moveDown.Click += (_, _) =>
        {
            int idx = catList.SelectedIndex;
            if (idx < 0 || idx >= _settings.Categories.Count - 1) return;
            string item = _settings.Categories[idx];
            _settings.Categories.RemoveAt(idx);
            _settings.Categories.Insert(idx + 1, item);
            ReloadCategoryList(item);
            PersistAndRefresh(I18n.T(zh, "已调整分类顺序", "Reordered categories"));
        };
        removeCat.Click += (_, _) =>
        {
            int idx = catList.SelectedIndex;
            if (idx < 0) return;
            if (string.Equals(_settings.Categories[idx], _settings.DefaultCategory, StringComparison.Ordinal))
            {
                string defLabel = I18n.CategoryLabel(_settings.DefaultCategory, zh);
                _statusText.Text = I18n.T(zh, $"兜底分类「{defLabel}」不可删除。", $"Default category \"{defLabel}\" cannot be deleted.");
                return;
            }
            string removed = _settings.Categories[idx];
            _settings.Categories.RemoveAt(idx);
            ReloadCategoryList();
            SyncButtons();
            PersistAndRefresh(I18n.T(zh, "已删除分类", "Deleted category"), removed);
        };
        resetCat.Click += (_, _) =>
        {
            _settings.Categories = [.. WorkbenchSettings.BuiltinCategories];
            if (!_settings.Categories.Contains(_settings.DefaultCategory, StringComparer.Ordinal))
                _settings.Categories.Add(_settings.DefaultCategory);
            ReloadCategoryList();
            SyncButtons();
            PersistAndRefresh(I18n.T(zh, "已恢复默认分类", "Restored default categories"));
        };

        var addRow = new Grid { Margin = new Thickness(0, 6, 0, 0) };
        addRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        addRow.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        root.Children.Add(addRow);

        var input = new TextBox
        {
            Padding = new Thickness(6, 4, 6, 4),
            ToolTip = I18n.T(zh, "输入新分类名称", "Enter new category name"),
        };
        var addCat = new Button { Content = I18n.T(zh, "添加分类", "Add Category"), Padding = new Thickness(12, 4, 12, 4), Margin = new Thickness(8, 0, 0, 0) };
        Grid.SetColumn(input, 0);
        Grid.SetColumn(addCat, 1);
        addRow.Children.Add(input);
        addRow.Children.Add(addCat);

        void CommitAdd()
        {
            string name = input.Text.Trim();
            if (!WorkbenchSettings.IsValidCategoryName(name))
            {
                _statusText.Text = I18n.T(zh, "分类名称不能为空，且不能使用保留名“全部分类”或“auto”。", "Category name cannot be empty or use reserved names.");
                return;
            }
            if (_settings.Categories.Contains(name, StringComparer.Ordinal)
                || _settings.Categories.Any(existing => string.Equals(I18n.CategoryLabel(existing, zh), name, StringComparison.OrdinalIgnoreCase)))
            {
                _statusText.Text = I18n.T(zh, $"分类「{name}」已存在。", $"Category \"{name}\" already exists.");
                return;
            }
            int insertAt = _settings.Categories.IndexOf(_settings.DefaultCategory);
            if (insertAt >= 0) _settings.Categories.Insert(insertAt, name);
            else _settings.Categories.Add(name);
            input.Text = "";
            ReloadCategoryList(name);
            SyncButtons();
            PersistAndRefresh(I18n.T(zh, $"已添加分类「{name}」", $"Added category \"{name}\""));
        }

        addCat.Click += (_, _) => CommitAdd();
        input.KeyDown += (_, e) =>
        {
            if (e.Key == Key.Enter)
            {
                e.Handled = true;
                CommitAdd();
            }
        };
    }

    private void BuildActionsSection(StackPanel root, bool zh)
    {
        var row = new WrapPanel { Margin = new Thickness(0, 2, 0, 0) };
        root.Children.Add(row);

        var reindex = new Button { Content = I18n.T(zh, "立即重新索引", "Reindex Now"), Padding = new Thickness(12, 4, 12, 4), Margin = new Thickness(0, 0, 8, 4) };
        var editRules = new Button { Content = I18n.T(zh, "编辑高级规则 (rules.json)", "Edit Rules (rules.json)"), Padding = new Thickness(12, 4, 12, 4), Margin = new Thickness(0, 0, 8, 4) };
        var openDir = new Button { Content = I18n.T(zh, "打开配置目录", "Open Config Folder"), Padding = new Thickness(12, 4, 12, 4), Margin = new Thickness(0, 0, 0, 4) };
        row.Children.Add(reindex);
        row.Children.Add(editRules);
        row.Children.Add(openDir);

        reindex.Click += (_, _) =>
        {
            _refreshTimer.Stop();
            _refreshPending = false;
            _statusText.Text = _plugin.NotifyWorkbenchRefresh()
                ? I18n.T(zh, "已通知工作台重新扫描应用。", "Notified workbench to rescan apps.")
                : I18n.T(zh, "工作台当前未启动，下次打开时将使用最新配置扫描。", "Workbench is not running; latest settings will apply next time it opens.");
        };
        editRules.Click += (_, _) =>
        {
            try
            {
                _settings.EnsureEditableFile(_plugin.RulesPath);
                _statusText.Text = _plugin.OpenPathInShell(_plugin.RulesPath)
                    ?? I18n.T(zh, "已打开 rules.json，保存后点击「立即重新索引」即可生效。", "Opened rules.json. Click \"Reindex Now\" after saving.");
            }
            catch (Exception error) when (error is IOException or UnauthorizedAccessException)
            {
                _statusText.Text = I18n.T(zh, $"创建 rules.json 失败：{error.Message}", $"Failed to create rules.json: {error.Message}");
            }
        };
        openDir.Click += (_, _) =>
        {
            try
            {
                Directory.CreateDirectory(_plugin.SettingsDirectory);
                _statusText.Text = _plugin.OpenPathInShell(_plugin.SettingsDirectory) ?? "";
            }
            catch (Exception error) when (error is IOException or UnauthorizedAccessException)
            {
                _statusText.Text = I18n.T(zh, $"无法打开配置目录：{error.Message}", $"Unable to open config folder: {error.Message}");
            }
        };
    }

    private CheckBox MakeCheck(bool zh, string label, bool initial, Action<bool> setter)
    {
        var box = new CheckBox
        {
            Content = label,
            IsChecked = initial,
            Margin = new Thickness(0, 4, 16, 4),
            VerticalAlignment = VerticalAlignment.Center,
        };
        box.Checked += (_, _) => { setter(true); PersistAndRefresh(I18n.T(zh, "设置已保存", "Settings saved")); };
        box.Unchecked += (_, _) => { setter(false); PersistAndRefresh(I18n.T(zh, "设置已保存", "Settings saved")); };
        return box;
    }

    private ComboBox MakeIntCombo(IntChoice[] choices, int current, Action<int> setter)
    {
        var combo = new ComboBox
        {
            MinWidth = 110,
            ItemsSource = choices,
        };
        combo.SelectedItem = choices.FirstOrDefault(c => c.Value == current)
            ?? new IntChoice(current, current.ToString());
        if (!choices.Any(c => c.Value == current))
        {
            var merged = choices.Append((IntChoice)combo.SelectedItem).ToArray();
            combo.ItemsSource = merged;
            combo.SelectedItem = merged[^1];
        }
        combo.SelectionChanged += (_, _) =>
        {
            if (combo.SelectedItem is IntChoice choice)
            {
                setter(choice.Value);
                PersistAndRefresh(I18n.T(_plugin.IsZh, "设置已保存", "Settings saved"));
            }
        };
        return combo;
    }

    private void PersistAndRefresh(string message, string? removedCategory = null)
    {
        if (_initializing) return;
        bool zh = _plugin.IsZh;
        try
        {
            _settings.Save(_plugin.RulesPath, removedCategory);
            _refreshPending = true;
            _refreshTimer.Stop();
            _refreshTimer.Start();
            _statusText.Text = I18n.T(zh, $"{message}，即将刷新工作台…", $"{message}, refreshing workbench…");
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            _statusText.Text = I18n.T(zh, $"保存设置失败：{error.Message}", $"Failed to save settings: {error.Message}");
        }
    }

    private static TextBlock SectionTitle(string text) => new()
    {
        Text = text,
        FontWeight = FontWeights.SemiBold,
        Margin = new Thickness(0, 2, 0, 2),
    };

    private static void AddDivider(StackPanel root) => root.Children.Add(new Separator
    {
        Margin = new Thickness(0, 10, 0, 8),
        Opacity = 0.5,
    });
}
