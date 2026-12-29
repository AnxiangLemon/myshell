# MyShell

MyShell 是一款面向 Windows 的便携终端。你可以按项目给标签分组，在同一标签里并排使用 PowerShell、CMD、Git Bash 和 WSL。下次打开时，MyShell 会恢复分组、分屏布局和工作目录，只启动当前标签需要的 Shell。

[快速开始](#快速开始) · [管理工作区](#管理工作区) · [查找与跳转](#查找与跳转) · [快捷键](#常用快捷键) · [构建与验证](#构建与验证)

## 快速开始

**使用便携包**时，下载 [Windows x64 便携包](https://github.com/AnxiangLemon/myshell/releases/latest/download/myshell-x64.zip) 或在 [Releases](https://github.com/AnxiangLemon/myshell/releases) 查看版本说明。完整解压 ZIP 后运行 `myshell.exe`。升级前先关闭 MyShell，替换程序和许可文件，保留原有的 `data` 目录。

**查看版本**时，按 `Ctrl+,` 打开设置，选择「关于」。点击「复制版本信息」只会复制程序名、版本号、系统架构和绘制方式，不包含本地路径、标签名或终端内容。页面本身无需联网。左键点击链接会在默认浏览器中打开[公开仓库](https://github.com/AnxiangLemon/myshell)、使用指南、问题反馈或开源许可，右键可以复制地址。

**从源码运行**时，先准备好[构建环境](#构建与验证)，然后在 PowerShell 中执行以下命令。

```powershell
git clone https://github.com/AnxiangLemon/myshell.git
cd myshell
cargo run --locked --release
```

MyShell 会检测本机已安装的 Windows PowerShell 5.1、PowerShell 7、CMD、Git Bash 和 WSL 发行版。恢复工作区时会直接启动当前标签，其他 Shell 在后台检测。首次启动时如果检测较慢，会先列出 Windows PowerShell 和 CMD。检测完成后，重新打开「选择 Shell」即可看到其他选项。

## 管理工作区

1. **建立项目分组。** 按 `Ctrl+Shift+G` 新建分组，拖动标签排序或移到其他分组，双击标签改名。未命名的标签默认显示目录名，在主目录下按组内位置显示「终端 1」「终端 2」等。
2. **选择 Shell 和目录。** 点「新建终端」右侧的箭头选择 Shell。若要在指定目录使用默认 Shell，可右键目标分组，选择「选择 Shell → 在目录中打开…」。按 `Ctrl+,` 可在「终端与工作区」中修改默认 Shell 和新建目录。
3. **并排运行任务。** 按 `Ctrl+Shift+D` 向右分屏，按 `Ctrl+Shift+E` 向下分屏。每个标签最多有 16 个分屏，拖动分隔线可调整比例。右键「切换当前 Shell」会在确认后关闭该分屏的原进程。
4. **定位会话。** 按 `Ctrl+P`，输入分组名、标签名、Shell 名或任一分屏的目录。用方向键选择，按 `Enter` 切换。侧栏收起时，搜索列表会临时展开。

标签左侧的图标表示当前分屏使用的 Shell，右侧的 `2×` 等数字表示分屏数量。右侧绿点表示有任务在运行，红点表示有分屏启动失败或已退出，主题强调色圆点表示有未读输出。多个状态同时出现时，优先显示绿点，其次是红点。将鼠标悬停在标签上，可查看正在运行任务的分屏编号。

## 查找与跳转

### 查找终端输出

按 `Ctrl+F` 查找当前分屏的输出。`Enter` 或 `F3` 跳到下一处，`Shift+Enter` 或 `Shift+F3` 跳到上一处。输入中含有大写字母时区分大小写。查找可以跨越自动折行，也能匹配原样复制的组合字符。预组合字符和分解形式仍按各自的 Unicode 序列匹配。

滚动鼠标滚轮或把指针移到分屏右边缘，会显示可拖动的滚动条。`Shift+Home` 跳到最早保留的输出，`Shift+End` 回到最新输出，`Shift+PageUp` 和 `Shift+PageDown` 按页滚动。

### 打开网址和路径

底栏显示当前分屏的 Shell、工作目录和终端尺寸（列数 × 行数）。单击路径，用资源管理器打开当前目录。右键路径可复制完整目录。WSL 的 `/mnt/c/Users` 会打开 `C:\Users`，Linux 目录（如 `/tmp`）会打开对应发行版的共享路径。复制、保存和重启 WSL 仍使用 Linux 路径。

按住 `Ctrl` 把鼠标移到网址或路径上，目标会出现下划线，底栏显示识别到的地址。松开 `Ctrl` 或移开鼠标就会还原。普通拖动仍可选中文字。

- `Ctrl+左键` 用默认浏览器打开 HTTP、HTTPS 和带端口的本机或 IP 地址。裸监听地址 `0.0.0.0:8090` 会指向本机 `127.0.0.1:8090`。对于 `ws://` 和 `wss://`，单击会复制 WebSocket 地址。
- `Ctrl+左键` 在资源管理器里打开目录，或选中文件。支持带引号的路径、Windows 盘符、WSL 路径、相对路径和常见报错中的 `src/main.rs:12:3`。相对路径以点击时所在分屏的工作目录为准，包括滚动历史中的路径。文件不会被执行。
- `Ctrl+右键` 直接复制目标。没有选区时，右键目标也可以从菜单选择打开或复制。若程序接管了鼠标，例如启用了鼠标模式的 Vim，可加按 `Shift`。
- 终端程序提供 OSC 8 超链接时，底栏显示链接的真实目标。仅 HTTP 和 HTTPS 会交给浏览器，支持的本地文件路径由资源管理器定位。

构建日志里的 `D:\My Build\app.zip (2.8 MiB)` 只会选中 `app.zip`，`src/main.rs:12:3` 和 `src/main.rs(12, 3)` 会定位到源文件。长路径在底栏优先显示文件名。若文件名本身带有类似大小的文字，输出时用引号标出完整路径，例如 `"D:\out\备份 (2 MB)"`。

行尾只剩一格时，Windows 可能在自动换行的汉字前补一个空格。点击路径时会先查找原名，找不到时再尝试去掉这类行尾空格。悬停预览和复制保留屏幕上的原文。

## 滚动历史与内存

按 `Ctrl+,` 打开「终端与工作区」，可以调整历史保留量和界面绘制方式。

| 选项 | 默认值 | 可选范围 |
| --- | --- | --- |
| 每个分屏的滚动历史 | 5000 行 | 500、1000、2500、5000、10000、20000 行 |
| 后台历史总预算 | 关闭 | 关闭、32、64、128、256、512 MiB |
| 界面绘制 | 软件绘制 | 自动、软件绘制 |

新工作区和未设置过绘制方式的旧工作区默认使用「软件绘制」，以减少内存占用。频繁滚动或输出大量日志时，软件绘制可能消耗更多 CPU，可以切换到「自动」让系统选择绘制方式。切换立即生效，不会重启正在运行的任务。启动时如果设置了环境变量 `MYSHELL_SOFTWARE`，本次运行将强制使用软件绘制，保留已保存的选择。

如果经常同时运行多个输出大量日志的任务，可以开启后台历史总预算。已启动且当前不可见的分屏平分这笔预算。MyShell 根据各分屏的列数和单元格大小估算可保留的行数。实际进程内存还包括预留容量、扩展字符、可见区和绘制缓存，子进程内存另计。

**调低行数或开启后台预算会丢弃超出上限的最早输出。** 切回标签会恢复前台行数上限，已丢弃的内容无法恢复。调整这两项不会重启 Shell。

## 主题与终端配色

主题菜单提供 Ayu、GitHub、Catppuccin 和 Tokyo Night 四组预设，每组都有深浅两款。首次使用默认 Ayu Dark，升级时保留已选的旧主题和自定义配色。悬停或按上下键预览，左右键切换深浅分组，单击或按 `Enter` 应用，`Esc` 取消。预览过程中不会重启 Shell 或覆盖已保存的配置。

- **随系统切换**。在「外观」中分别选好浅色和深色预设，最后点「跟随系统」。例如白天用 GitHub Light，晚上用 Catppuccin Mocha。之后跟随 Windows 应用的深浅模式变化。在主题菜单直接选另一种明暗的预设，会切换为固定模式。
- **背景图片**。在「设置 → 外观 → 背景图片」选择本地 PNG、JPEG 或 BMP，预览后可将图片不透明度调至 5%～30%，默认 10%。点「移除」即可恢复纯色背景，原文件保留。
- **自定义**。点击强调色、终端背景、终端前景或 ANSI 色块，选择建议颜色或输入 `#RGB`、`#RRGGBB`。每套主题单独保存。外观页的「恢复预设」只恢复三个基础颜色，「恢复色板」只恢复该主题的 16 个 ANSI 颜色。
- **文字对比度**。默认「智能」以 4.5∶1 为目标，适合 WSL、Git、PowerShell 混用。「增强」以 7∶1 为目标，底色受限时尽量提高可读性。「原色」保留程序指定的配色，适合查看色卡。ANSI 页可直接比较几种常见输出。

在 Windows 挂载盘上，GNU `ls` 可能给目录发出蓝字绿底的 `34;42`。智能模式保留颜色提示，同时降低冲突底色的强度。修正只发生在绘制时，不写入 Shell 配置、`LS_COLORS` 或 `$PSStyle`。更多示例见[配色说明](THEMES.md)。

## 退出与恢复

**想保留整个工作区时，直接关窗口。** 单独关闭的标签或分屏会从工作区移除。再次打开时会恢复窗口位置和大小、侧栏状态、分组、标签顺序、分屏比例、焦点、各分屏的 Shell 与目录，以及主题和字体等设置。

只有当前标签会在启动时创建进程。其他标签第一次点开时才启动，切走后任务仍可在后台运行。关闭窗口时，MyShell 会检查所有已启动的分屏。如果仍有任务，点击确认框中的任务，或用方向键选中后按 `Enter`，即可取消退出并跳到该分屏。按 `Esc` 留在原处，点「仍然退出」关闭应用。

退出会结束本地终端会话。下次打开会创建新进程，不重放命令，也不恢复此前的滚动输出。Shell 自己的命令历史设置照常生效。MyShell 不会修改 Windows 开机启动项或写入 Shell 配置文件。

### 工作区数据

便携版默认使用程序旁的 `data\state\workspace.sqlite3`，保留最近四次快照。首次使用时若程序目录不可写且没有已有工作区，会改用 `%LOCALAPPDATA%\myshell`。可在「设置 → 终端与工作区 → 打开数据目录」确认实际位置。

连续修改会合并到后台保存。数据库被占用时，MyShell 会自动重试并保留最新修改，持续占用时会提示一次。正常退出前会再保存一次，此时如果数据库仍被占用，窗口可能需要等待约 5 秒。

需要把不同项目的配置完全分开时，可为每个实例指定独立的数据目录。同一目录只允许一个写入实例。

```powershell
.\myshell.exe --data-dir "D:\TermData"
.\myshell.exe --version
.\myshell.exe --help
```

### Shell 兼容性

- 目录在 Shell 回到提示符时更新。Windows 目录暂不可用时会先使用主目录，保留原路径供下次启动重试。若主动切换目录则保存新路径。
- 任务检测结合 Shell 提示符、执行标记和进程信息。PowerShell 使用现有的 `PSConsoleHostReadLine`，Git Bash 和 WSL 中的 Bash 使用 `PS0` 和 `PROMPT_COMMAND`，CMD 还会读取 ConPTY 的标题变化。自定义配置覆盖这些钩子、隐藏标题或让进程脱离终端时，任务状态或目录跟踪可能不准确。

## 常用快捷键

| 操作 | 快捷键 |
| --- | --- |
| 新建终端 / 选择 Shell | `Ctrl+T` / `Ctrl+Shift+T` |
| 同一目录新建 / 新建分组 | `Ctrl+Shift+N` / `Ctrl+Shift+G` |
| 搜索会话 / 查找当前分屏的输出 | `Ctrl+P` / `Ctrl+F` |
| 下一个或上一个标签 / 指定标签 | `Ctrl+Tab` 或 `Ctrl+Shift+Tab` / `Ctrl+1…9` |
| 向右 / 向下分屏 | `Ctrl+Shift+D` / `Ctrl+Shift+E` |
| 切换 / 关闭分屏 | `Alt+Shift+方向键` / `Ctrl+Shift+W` |
| 打开网址或定位路径 / 复制目标 | `Ctrl+左键` / `Ctrl+右键` |
| 全选 / 复制 / 粘贴 | `Ctrl+Shift+A` / `Ctrl+Shift+C` / `Ctrl+Shift+V` |
| 切换侧栏 / 重命名 | `Ctrl+B` / `F2` |
| 调整字号 / 还原 | `Ctrl+滚轮` 或 `Ctrl++`、`Ctrl+-` / `Ctrl+0` |
| 设置 / 快捷键 | `Ctrl+,` / `F1` |
| 在设置中切换页面 | `←` / `→` 或 `Ctrl+Shift+Tab` / `Ctrl+Tab` |
| 在「关于」中选择和执行操作 | `Tab` / `Shift+Tab` 或 `↓` / `↑` 选择，`Enter` 或空格确认 |
| 在「关于」中复制信息 | `Ctrl+C` 复制选中的链接，未选中链接时复制版本信息 |

有选区时 `Ctrl+C` 复制，无选区时向 Shell 发送中断。普通终端也支持 `Ctrl+V`。当前程序未启用括号粘贴模式（Bracketed Paste）时，粘贴含换行符的文本会先请求确认。每个分屏的待写输入队列预算为 25 MiB，包含消息开销。队列积压时，如果一次粘贴无法完整入队，MyShell 会拒绝整次粘贴并提示稍后重试。

在 Vim 等使用备用屏幕的程序中，`Ctrl+B`、`Ctrl+F`、`Ctrl+P`、`Ctrl+T`、`Ctrl+V`、`F1` 和 `F2` 交给该程序。按住 `Shift` 可以在接管鼠标的终端应用里选择文本。

## 构建与验证

MyShell 使用 Rust 和 Win32 构建，通过 ConPTY 连接 Shell，由 Alacritty Terminal 解析输出，使用 Direct2D / DirectWrite 绘制界面，并用 SQLite 保存工作区。

工作区快照由 `serde_json` 编解码。为减小便携包，[构建配置](.cargo/config.toml) 关闭了内置 SQLite 中未使用的全文检索、空间索引和可加载扩展等功能。修改存储方式时，请一并核对这些选项。

开发环境需要 Windows、MSVC C++ 构建工具、Windows SDK、Git for Windows 和 [Rust 1.101.0](rust-toolchain.toml)。在仓库根目录用 PowerShell 执行以下命令。

```powershell
# 启动调试版
./script/run.ps1

# 只构建优化版
./script/run.ps1 -Release -BuildOnly

# 生成便携包和第三方许可清单，首次打包需要安装 cargo-about
cargo install cargo-about --version 0.8.4 --locked --root target/native-tools
./script/package.ps1 -Zip
```

也可直接运行 `cargo run --locked` 或 `cargo build --release --locked`。便携包输出到 `dist\myshell`，对应的压缩包为 `dist\myshell-x64.zip` 或 `dist\myshell-arm64.zip`。打包只更新清单中的程序和许可文件，保留已有数据。压缩包不包含个人工作区。

### 运行测试

提交前在 Git Bash 中运行 `./script/format` 和 `./script/presubmit`。后者检查格式、测试文件组织、Clippy 和基础测试。Windows 桌面回归需要 Python 3.11 或更高版本，使用独立临时工作区验证分组、按需启动、主题、历史设置、分屏与目录恢复。

```powershell
# 直接测试源码构建的 Release 程序
cargo build --locked --release
python script/test-windows.py --exe target/release/myshell.exe

# 完整集成测试需要 PowerShell 7、Git Bash、Vim 和使用 Bash 的 WSL
cargo test --locked -- --include-ignored --test-threads=4
cargo test --locked --release -- --include-ignored --test-threads=4

# 打包后可省略 --exe，默认使用 dist\myshell\myshell.exe
python script/test-windows.py --wsl
```

需要验证软件渲染时，在单独的 PowerShell 窗口设置 `$env:MYSHELL_SOFTWARE='1'`，再运行测试。需要分析内存时，用 `./script/measure-memory.ps1 -ProcessId <PID>` 采样指定的 MyShell 主进程，子 Shell 的内存单独计算。

## 许可证与反馈

应用采用 [AGPL-3.0-only](LICENSE-AGPL)。[Cargo.lock](Cargo.lock) 记录依赖版本，便携包中的 `resources\THIRD_PARTY_LICENSES.txt` 列出运行时依赖许可。

在 [GitHub Issues](https://github.com/AnxiangLemon/myshell/issues) 反馈问题时，请提供「关于」页中的版本信息、Windows 版本、Shell 和复现步骤。安全问题请按[私下报告说明](SECURITY.md)处理。
