# Flow Launcher 应用工作台

适用于 Windows x64 上的 Flow Launcher 2.1.4。Flow 启动时加载 C# 适配器，由适配器启动 Rust 工作台。界面由本地 WebView2 加载随插件打包的 HTML、CSS 和 JavaScript。应用扫描、搜索排序、启动及热键由 Rust 实现。

## 安装和使用

1. 从 [GitHub Releases](https://github.com/911Liam/flow-workbench/releases/latest) 下载 Windows x64 插件包并解压，把其中的 `FlowAppWorkbench` 文件夹放进 `%APPDATA%\FlowLauncher\Plugins`。`plugin.json` 应位于 `Plugins\FlowAppWorkbench\plugin.json`。
2. 如果已安装旧版，覆盖原目录中的文件。通过系统托盘退出 Flow Launcher，再重新打开。
3. 按 `Ctrl + Shift + Space` 直接打开工作台，也可以在 Flow 搜索框输入 `工作台` 或 `apps` 后回车。

工作台从 Windows 应用文件夹读取桌面应用和商店应用。打开即可输入搜索；单击卡片或按 Enter 启动。右键可打开安装位置、收藏、分配分类，或把应用加入过滤列表。「常用」按从工作台成功启动的次数排序。

扫描时按目标保留实际存在的桌面可执行文件、商店应用和已识别的 Windows 管理控制台。网页、文档、文件夹、独立脚本和卸载入口会被排除。Cheat Engine 优先保留主入口，缺少主入口时保留一个版本。OpenVPN GUI 正常显示。

「全部」在未输入搜索词时先显示已安装应用，再显示 Windows 自带应用，例如相机、计算器和设置。工作台根据 Windows 自带的应用包、系统组件目录和管理工具路径识别自带应用。Visual Studio 开发者终端等借用 Windows 程序启动的快捷方式会留在已安装组。无法确认来源的条目也保留在已安装组。搜索仍会查找两个分组。

扫描时根据应用名、包标识和所属软件目录推荐用途分类。右键「移动到分类」可手动覆盖，也可点击「自动」恢复推荐。无法识别用途的应用保留为「未分类」。

搜索框支持中文、拼音全拼（如 `weixin`）、声母首字母（如 `wx`）、英文驼峰缩写（如 `ps` 搜索 `PowerShell`）和容错（如 `chorme` 搜索 `Chrome`）。结果按匹配程度排序，使用频次会给相近结果加权。按 `Enter` 打开首项或当前选中项，按 `↓` 进入图标网格后用方向键移动，按 `Esc` 收起窗口。输入框尾部可清空搜索。

应用名称最多显示两行。选中后可用底部按钮加入或取消收藏，右键菜单显示完整名称、来源、分类和路径。

默认视图顶部单行最多展示 7 个常用应用，两组应用可折叠，底栏支持跳转。「已过滤」侧栏可单个或全部恢复手动隐藏的条目。点击窗口外会收起工作台，按全局快捷键可再次呼出。

如果 Flow 搜索结果提示快捷键已被占用，先调整占用程序的快捷键，再重启 Flow Launcher。Win11 Launchpad 默认也使用这个组合键。

## 构建

安装 Rust、.NET 10 SDK 和 Flow Launcher 2.1.4 后，从插件目录执行：

```powershell
cargo build --release --locked --manifest-path Cargo.toml
dotnet build adapter/Flow.Launcher.Plugin.AppWorkbench.csproj -c Release
```

如果 Flow Launcher 安装在其他位置，构建适配器时用 `-p:FlowInstallDir=完整路径` 指定安装目录。适配器按该目录中的 Flow 插件接口和 .NET 9 组件编译。

把 `plugin.json`、`workbench.png` 和 `adapter\bin\Release\net10.0\FlowAppWorkbench.WebAdapter.0.6.2.dll` 放在同一个插件目录。将 `target\release\flow-app-workbench.exe` 一并拷入并命名为 `FlowAppWorkbench.Web.0.6.2.exe`。
