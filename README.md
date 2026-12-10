# Flow Launcher 应用工作台

忘了应用名时，按 **`Ctrl + Shift + 空格`** 打开工作台，从图标网格里找到它。记得名字的一部分，也可以直接输入中文、拼音或英文缩写，再按 `Enter` 启动。

**[下载 Windows x64 插件包](https://github.com/911Liam/flow-workbench/releases/download/v0.6.2/FlowAppWorkbench-0.6.2-win-x64.zip)** · [查看最新版本](https://github.com/911Liam/flow-workbench/releases/latest)

## 安装

已验证环境为 **Windows x64 + Flow Launcher 2.1.4**。工作台使用 Microsoft Edge WebView2 Runtime 显示界面，页面资源已随插件打包。

1. 下载并解压插件包。如果正在升级，先从系统托盘退出 Flow Launcher。
2. 在资源管理器地址栏输入 `%APPDATA%\FlowLauncher\Plugins`，把解压得到的整个 `FlowAppWorkbench` 文件夹放进去。升级时覆盖同名文件。
3. 重新打开 Flow Launcher，按 `Ctrl + Shift + 空格`。也可以在 Flow 搜索框输入 `工作台` 或 `apps`，然后回车。

如果找不到插件，检查清单文件的完整路径是否为 `%APPDATA%\FlowLauncher\Plugins\FlowAppWorkbench\plugin.json`。如果能通过 `apps` 打开，但快捷键没有响应，检查其他程序是否占用了这组按键。

## 搜索与启动

| 想做什么 | 操作 |
| --- | --- |
| 按拼音找微信 | 输入 `weixin` 或 `wx` |
| 按英文缩写找 PowerShell | 输入 `ps`。拼错字母也能匹配，例如 `chorme` 可以找到 Chrome |
| 启动应用 | 单击图标，或在搜索框按 `Enter` 打开首项 |
| 用键盘挑选结果 | 在搜索框按 `↓` 进入网格，用方向键选中应用，再按 `Enter` |
| 收起工作台 | 按 `Esc`，或点击窗口外部 |

## 整理应用

- **常用与收藏**：常用栏显示最多 7 个从工作台启动次数最多的应用。要固定自己的选择，右键图标选「加入收藏」，再从「收藏」查看。
- **来源与分类**：「全部」将已安装应用和 Windows 自带应用分组展示。办公、开发、设计等用途分类会自动推荐；右键「移动到分类」可以手动调整，选「自动」可恢复推荐。
- **过滤与恢复**：右键选「加到过滤」即可隐藏条目。点右上角「已过滤」，可逐项或全部恢复。

工作台读取 Windows 应用目录中的桌面程序、商店应用和已识别的系统管理工具。网页、文档、文件夹、卸载程序等入口会被过滤。便携软件若没有出现在列表里，可将指向主程序的快捷方式放入开始菜单（`Win + R` 输入 `shell:programs`），然后在工作台点刷新。

## 从源码构建

构建需要 Rust 的 Windows MSVC 工具链、Visual Studio C++ 构建工具、.NET 10 SDK 和已安装的 Flow Launcher 2.1.4。在仓库根目录运行：

```powershell
cargo build --release --locked
dotnet build .\adapter\Flow.Launcher.Plugin.AppWorkbench.csproj -c Release
```

Rust 负责应用扫描、搜索、启动和全局热键，C# 适配器对接 Flow Launcher。适配器默认从 `%LOCALAPPDATA%\FlowLauncher\app-2.1.4` 引用宿主组件；自定义安装目录可在 `dotnet build` 命令末尾加上 `"-p:FlowInstallDir=D:\你的安装目录"`。

打包 v0.6.2 时，将以下文件放入同一个 `FlowAppWorkbench` 文件夹：

| 构建或源码文件 | 插件目录中的文件名 |
| --- | --- |
| `target\release\flow-app-workbench.exe` | `FlowAppWorkbench.Web.0.6.2.exe` |
| `adapter\bin\Release\net10.0\FlowAppWorkbench.WebAdapter.0.6.2.dll` | `FlowAppWorkbench.WebAdapter.0.6.2.dll` |
| `plugin.json`、`workbench.png` | 使用原文件名 |

[MIT 许可证](LICENSE)
