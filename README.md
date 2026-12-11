<p align="center">
  <img src="./workbench.png" width="90" alt="Flow App Workbench Logo" />
</p>

<h1 align="center">Flow App Workbench（应用工作台）</h1>

<p align="center">
  在 <a href="https://github.com/Flow-Launcher/Flow.Launcher">Flow Launcher</a> 里，把已安装和便携软件放进同一个应用网格，按分类浏览，收藏常用应用，并自动过滤重复或杂项入口。
</p>

<p align="center">Browse installed and portable Windows apps in a customizable grid with categories, favorites, and Pinyin search. Type <code>apps</code> in Flow Launcher to open it.</p>

<p align="center">
  <a href="https://github.com/Flow-Launcher/Flow.Launcher"><img src="https://img.shields.io/badge/Flow%20Launcher-2.0.0+-blue" alt="Flow Launcher 2.0.0+" /></a>
  <a href="https://github.com/911Liam/flow-workbench/releases/latest"><img src="https://img.shields.io/github/v/release/911Liam/flow-workbench" alt="Latest Release" /></a>
  <a href="https://github.com/911Liam/flow-workbench/releases"><img src="https://img.shields.io/github/downloads/911Liam/flow-workbench/total" alt="Downloads" /></a>
  <img src="https://img.shields.io/badge/Platform-Windows%20x64-0078D6" alt="Platform Windows x64" />
  <a href="LICENSE"><img src="https://img.shields.io/github/license/911Liam/flow-workbench" alt="License" /></a>
</p>

<p align="center">
  <a href="https://github.com/911Liam/flow-workbench/releases/latest"><strong>下载最新 Windows x64 插件包</strong></a> ·
  <a href="https://github.com/911Liam/flow-workbench/issues">反馈问题</a>
</p>

---

忘记应用全称时，按 **`Ctrl + Shift + 空格`** 呼出应用工作台，在图标网格里直接挑选；记得几个字或拼音首字母，输入即可秒找并按 `Enter` 启动。页面资源已随插件打包，完全本地运行。

## 界面预览

按分类浏览已安装应用，也可以切到常用和收藏。

![应用网格、分类标签与收藏入口](docs/screenshots/app-grid.png)

输入 `vsc` 后，Visual Studio Code 排在首位，匹配的字母会高亮。

![输入 vsc 搜索 Visual Studio Code](docs/screenshots/search-results.png)

## ✨ 核心特性

- **图标网格与全局热键**：默认 <kbd>Ctrl</kbd> + <kbd>Shift</kbd> + <kbd>Space</kbd> 一键打开或收起，支持自定义热键与 Flow 游戏模式自动暂停/恢复；也可在 Flow 搜索框输入 `apps` 或 `工作台` 打开。
- **中文拼音与模糊搜索**：支持中文、拼音全拼、拼音首字母、英文驼峰缩写、子序列及拼写容错，支持字符匹配高亮，并结合启动频次进行对数加权排序。
- **桌面操作**：支持切换浅色和深色主题，保留近期搜索，并在右键菜单中提供复制路径、以管理员身份启动和 Windows 原生菜单入口。
- **多来源索引与智能去重**：按需索引 UWP、开始菜单、注册表（App Paths）、桌面快捷方式、自定义便携目录与排除目录；自动隐藏卸载/维护入口、合并 32/64 位启动器及同目录辅助程序。
- **高效应用整理**：提供常用栏、收藏夹、自动推荐与自定义分类、一键隐藏/恢复抽屉，以及右键直接打开安装位置。
- **原生 Flow Launcher 体验**：内置可视化设置面板，修改后自动通知工作台重新索引；支持简体中文与 English 随 Flow 切换或手动指定；配置与缓存遵循 Flow 标准目录，卸载且不保留配置时自动清理。

## 📋 运行要求与兼容性

| 依赖项 | 要求 | 说明 |
| --- | --- | --- |
| 操作系统 | Windows 10 / Windows 11 (x64) | 仅支持 64 位 Windows |
| Flow Launcher | **`v2.0.0` 及以上** | 发布流程使用 `v2.0.0` 的 `.NET 9` 宿主程序集构建 |
| 运行时 | Microsoft Edge WebView2 Runtime | Windows 11 及新版 Windows 10 通常已预装 |

## 🚀 安装方式

### 方式一：通过 Flow Launcher 命令安装本地包（推荐）

1. 前往 [Releases](https://github.com/911Liam/flow-workbench/releases/latest) 下载最新的 `FlowAppWorkbench-<版本>-win-x64.zip`。
2. 呼出 Flow Launcher，输入 `pm install <ZIP 文件完整路径>` 并回车确认。
3. 按 Flow 提示完成安装或重启（安装目录为 `%APPDATA%\FlowLauncher\Plugins\FlowAppWorkbench-<版本>`）。

### 方式二：手动解压安装

1. 完全退出 Flow Launcher。
2. 解压下载的 ZIP，将包内整个 `FlowAppWorkbench` 文件夹放入 `%APPDATA%\FlowLauncher\Plugins\`（便携版为 `UserData\Plugins\`）。
3. 重新启动 Flow Launcher。

> 若能通过 `apps` 打开工作台，但全局热键没有响应，可在 Flow Launcher 的插件设置中查看当前热键占用状态并重新录制。

## 🎯 使用指南

### 呼出与快捷操作

- 按 <kbd>Ctrl</kbd> + <kbd>Shift</kbd> + <kbd>Space</kbd> 打开或收起工作台。
- 在 Flow Launcher 搜索框输入 `apps` 或 `工作台`，回车打开工作台。

| 想做什么 | 操作 |
| --- | --- |
| 按拼音找微信 | 输入 `weixin` 或 `wx` |
| 按英文缩写 / 容错搜索 | 输入 `ps` 找到 PowerShell；输入 `chorme` 也能匹配 Chrome |
| 启动应用 | 搜索结果按匹配得分排列；按 <kbd>Enter</kbd> 启动首项，或单击任意图标 |
| 用键盘挑选结果 | 搜索时默认选中首项；按 <kbd>↑</kbd> / <kbd>↓</kbd> 移动选择，按 <kbd>Enter</kbd> 启动 |
| 清空搜索或收起工作台 | 有输入时按 <kbd>Esc</kbd> 清空，再按一次 <kbd>Esc</kbd> 或点击窗口外部收起 |
| 打开 Flow Launcher 设置 | 在工作台按 <kbd>Ctrl</kbd> + <kbd>I</kbd>（若将该组合设为启动热键，则优先切换工作台） |

### 整理与筛选应用

- **常用与收藏**：常用栏默认展示最多 7 个高频启动应用；右键图标选「加入收藏」可固定到「收藏」视图。
- **来源与分类**：「全部」视图将已安装应用与 Windows 自带应用分组展示；用途分类会自动推荐，右键「移动到分类」可手动调整或切回「自动」。
- **过滤与恢复**：右键选择「加到过滤」即可隐藏条目；点击右上角「已过滤」可打开抽屉逐项或全部恢复。
- **便携软件补充**：若便携软件未自动收录，可在插件设置中添加自定义扫描目录，或将主程序快捷方式放入开始菜单（<kbd>Win</kbd> + <kbd>R</kbd> 运行 `shell:programs`）后刷新。

## ⚙️ 设置与自定义规则

在 Flow Launcher 的 **「设置 → 插件 → 应用工作台」** 中可直接配置：

- **界面语言与主题**：语言可跟随 Flow Launcher，或手动选择简体中文、English。主题可跟随系统，或手动选择浅色、深色。
- **启动热键**：点击「录制热键」按下新组合键，松开主键即保存，按 <kbd>Esc</kbd> 或移开焦点取消；支持一键恢复默认。
- **索引程序源**：开关 `UWP 应用`、`开始菜单`、`注册表 (App Paths)`、`桌面快捷方式`，添加/移除自定义扫描目录与排除目录。
- **过滤与体验选项**：隐藏卸载程序与维护入口、同程序主入口去重、同目录主程序折叠、多架构启动器合并、显示 Windows 自带应用、启动/失焦自动收起、多应用保留目录，以及常用栏数量（0–14）与每行列数（5–10）。
- **分类管理**：在面板中添加、删除、调整分类顺序或恢复默认分类。

### 配置与缓存目录

- **配置文件**（`settings.json`、`hotkey.txt`、`rules.json`）：保存在 Flow Launcher 插件设置目录（通常为 `%APPDATA%\FlowLauncher\Settings\Plugins\FlowAppWorkbench\`，便携版为 `UserData\Settings\Plugins\FlowAppWorkbench\`）。
- **WebView2 缓存**：保存在 Flow Launcher 插件缓存目录中。
- **卸载清理**：通过 Flow Launcher 卸载插件且不保留配置时，上述设置与缓存目录会由宿主自动清理。

### 高级规则（`rules.json`）

内置默认规则保存在 [`rules.default.json`](rules.default.json)。如需精细定制自动归类或关键字过滤，可在插件设置面板点击 **「编辑高级规则 (rules.json)」** 打开编辑，保存后点击 **「立即重新索引」** 或工作台右上角刷新即可生效。默认为 `"mode": "merge"` 追加合并，设为 `"mode": "replace"` 可完全替换内置分类规则：

```json
{
  "mode": "merge",
  "categoryRules": [
    {
      "category": "AI",
      "names": ["Cursor", "Ollama"],
      "keywords": ["copilot"],
      "paths": ["\\ollama\\"]
    }
  ],
  "filter": {
    "hiddenNameKeywords": ["updater"]
  }
}
```

## 🛠️ 从源码构建与发布

<details>
<summary>展开查看本地构建环境要求与 CI 发布流程</summary>

### 本地构建

构建环境需准备 **PowerShell 7**、**Rust Windows x64 MSVC 工具链**、**Visual Studio C++ 构建工具**、**.NET 10+ SDK** 以及 **Flow Launcher 2.0.0+**（默认从 `%LOCALAPPDATA%\FlowLauncher\app-2.1.4` 引用宿主程序集）。在仓库根目录执行：

```powershell
pwsh -File .\package.ps1
```

若 Flow Launcher 安装在自定义路径，可通过 `-FlowInstallDir` 指定包含 `Flow.Launcher.Plugin.dll` 的目录：

```powershell
pwsh -File .\package.ps1 -FlowInstallDir 'D:\Tools\FlowLauncher\app-2.1.4'
```

脚本会读取 `Cargo.toml` 版本号，编译 Rust 工作台（`x86_64-pc-windows-msvc`）与 C# 适配器，生成 `plugin.json`，并校验打包产物后输出 `dist\FlowAppWorkbench-<版本>-win-x64.zip`。

> 若修改了 `Cargo.toml` 中的版本号，构建或提交前需先运行 `cargo update --workspace --offline` 同步 `Cargo.lock`，否则 `--locked` 校验会报错中断。

### 自动构建与发布

- 向 `main` 提交 PR、推送到 `main` 或手动触发 GitHub Actions 的 **Build and release** 工作流，会自动运行 `cargo test --locked`、拉取 Flow Launcher 2.0.0 宿主程序集构建并校验 ZIP，产物上传至 **Artifacts → windows-x64-package**。
- 正式发版时，提交并推送同步后的 `Cargo.toml` 与 `Cargo.lock`，再推送与版本号一致的标签（如 `git tag v0.6.18 && git push origin v0.6.18`），校验通过后会自动创建 GitHub Release 并附带安装包。

</details>

## 📄 开源协议

本项目基于 [MIT License](LICENSE) 开源。
