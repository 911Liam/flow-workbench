# Flow Launcher 应用工作台

忘了应用名时，按 **`Ctrl + Shift + 空格`** 打开工作台，从图标网格里找到它。记得名字的一部分，也可以直接输入中文、拼音或英文缩写，再按 `Enter` 启动。

**[下载最新版本的 Windows x64 插件包](https://github.com/911Liam/flow-workbench/releases/latest)**

## 安装

已验证环境为 **Windows x64 + Flow Launcher 2.1.4**。工作台使用 Microsoft Edge WebView2 Runtime 显示界面，页面资源已随插件打包。

1. 下载 Windows x64 插件包，在 Flow 搜索框输入 `pm install `，接着填入 ZIP 文件的完整路径，确认安装。
2. 按 Flow 提示完成安装或重启。用本地 ZIP 安装后，目录为 `%APPDATA%\FlowLauncher\Plugins\FlowAppWorkbench-<版本>`。
3. 按 `Ctrl + Shift + 空格` 打开工作台，再按一次即可收起。也可以在 Flow 搜索框输入 `工作台` 或 `apps`，然后回车。

如果使用手动解压安装，退出 Flow，把包内整个 `FlowAppWorkbench` 文件夹放入 `%APPDATA%\FlowLauncher\Plugins`。如果能通过 `apps` 打开，但热键没有响应，可以在插件设置里查看热键状态。

## 启动热键

在 Flow Launcher 的「设置 → 插件」展开「应用工作台」，点击「录制热键」，直接按下新的组合键。松开主键即保存，按 `Esc` 或移开焦点可取消录制。正常模式下改键立即生效，遇到冲突时保留原组合。点击「恢复默认」可切回 `Ctrl + Shift + 空格`。

开启 Flow Launcher 的游戏模式后，工作台会释放全局热键，退出游戏模式后自动恢复。也可在 Flow 搜索框输入 `apps` 或 `工作台` 打开。

## 搜索与启动

| 想做什么 | 操作 |
| --- | --- |
| 按拼音找微信 | 输入 `weixin` 或 `wx` |
| 按英文缩写找 PowerShell | 输入 `ps`。拼错字母也能匹配，例如 `chorme` 可以找到 Chrome |
| 启动应用 | 搜索结果按匹配得分排列。在搜索框按 `Enter` 打开首项，或单击任一图标启动 |
| 用键盘挑选结果 | 搜索时默认选中首项。按 `↑` 或 `↓` 移动选择，首行按 `↑` 选上一项，末行按 `↓` 选下一项。按 `Enter` 启动选中的应用 |
| 清空搜索或收起工作台 | 搜索框有内容时按 `Esc` 清空，再按一次隐藏工作台。点击窗口外部也可收起 |
| 打开 Flow Launcher 设置 | 在工作台按 `Ctrl + I`。如果将它设为启动热键，则优先用于打开或收起工作台 |

## 整理应用

- **常用与收藏**：常用栏显示最多 7 个从工作台启动次数最多的应用。要固定自己的选择，右键图标选「加入收藏」，再从「收藏」查看。
- **来源与分类**：「全部」将已安装应用和 Windows 自带应用分组展示。办公、开发、设计等用途分类会自动推荐；右键「移动到分类」可以手动调整，选「自动」可恢复推荐。
- **过滤与恢复**：右键选「加到过滤」即可隐藏条目。点右上角「已过滤」，可逐项或全部恢复。

工作台读取 Windows 应用目录中的桌面程序、商店应用和已识别的系统管理工具。网页、文档、文件夹、卸载程序等入口会被过滤。便携软件若没有出现在列表里，可将指向主程序的快捷方式放入开始菜单（`Win + R` 输入 `shell:programs`），然后在工作台点刷新。

## 从源码构建

构建需要 PowerShell 7、Rust 的 Windows x64 MSVC 工具链、Visual Studio C++ 构建工具、.NET 10 或更新的 SDK 和已安装的 Flow Launcher 2.1.4。在仓库根目录运行以下命令。

```powershell
pwsh -File .\package.ps1
```

脚本从 `Cargo.toml` 读取版本，构建 Rust 工作台和 C# 适配器，生成 `plugin.json`，校验压缩包内的 DLL、EXE 和图标，最后输出 `dist\FlowAppWorkbench-<版本>-win-x64.zip`。适配器默认引用 `%LOCALAPPDATA%\FlowLauncher\app-2.1.4` 的宿主组件。自定义安装目录可在命令末尾加上 `-FlowInstallDir 'D:\你的安装目录'`。

## 自动构建与发布

向 `main` 提交 PR、推送到 `main`，或在 GitHub Actions 的 **Build and release** 页面点击 **Run workflow**，都会运行 Rust 单元测试、构建 Windows x64 插件并校验 ZIP。可在该次运行的 **Artifacts → windows-x64-package** 下载构建结果，解开外层压缩包即可得到插件 ZIP。

正式发版时，先提交并推送包含新版 `Cargo.toml` 和 `Cargo.lock` 的代码，再给该提交打上 `v主版本.次版本.修订号` 标签并推送。例如，发布 `0.6.7` 使用 `git tag v0.6.7` 和 `git push origin v0.6.7`。标签必须与 `Cargo.toml` 的版本一致。测试、打包及校验成功后，工作流会创建 GitHub Release 并附上安装包。发布使用仓库自带的 `GITHUB_TOKEN`。

[MIT 许可证](LICENSE)
