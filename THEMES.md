# myshell 的主题与终端颜色

## 选一套日常配色

| 深色 | 浅色 | 配色特点 |
| --- | --- | --- |
| Ayu Dark（默认） | Ayu Light | 琥珀色强调，天蓝色目录与青绿色提示 |
| GitHub Dark | GitHub Light | 中性底色，红绿差异和蓝色链接清晰 |
| Catppuccin Mocha | Catppuccin Latte | 薰衣草紫界面，粉色与薄荷色点缀 |
| Tokyo Night | Tokyo Day | 靛蓝夜色与蓝灰纸面，搭配暖黄和青蓝 |

左下角主题菜单用于快速切换。在「设置 → 外观」分别指定深浅两套主题，再开启「跟随系统」，即可随 Windows 应用模式切换，例如白天用 GitHub Light，晚上用 Ayu Dark。

升级后，正在使用的旧预设仍会出现在相应分组的末尾。改选新预设后，旧预设会从这个分组隐藏，原有自定义颜色仍保存在工作区中。

## 选择背景图片

在「设置 → 外观 → 背景图片」点「选择图片」，可使用本地 PNG、JPEG 或 BMP。右上方的终端示例会预览效果。用旁边的减号和加号调整图片不透明度，每次变化 5 个百分点，范围 5%～30%，默认 10%。图片细节影响文字辨认时，可以降低不透明度，或点「移除」恢复纯色。

图片在各分屏下方居中铺满终端区域，按比例裁剪。JPEG 照片会按 EXIF 方向显示。程序指定的单元格底色、通过 OSC 11 设置的背景和备用屏幕会遮住图片。对比度计算以主题底色为准，不会逐像素分析背景图片。

工作区只记录本地文件路径和不透明度。图片移走或重命名后，重新打开工作区会使用纯色背景，可在外观页重新选择。更换图片失败会保留当前背景。文件上限为 32 MiB，宽高各不超过 16,384 像素，总像素不超过 6,400 万。加载时会把长边缩至最多 2,048 像素，原文件不变。

## 为什么有些目录自带底色

[GNU dircolors 默认表](https://github.com/coreutils/coreutils/blob/master/src/dircolors.hin)为不同的文件类型和权限组合指定了颜色。挂载的 Windows 目录有时会被 WSL 识别为其他用户也能写入的目录。下表列出几种常见组合，具体输出会随发行版和用户配置变化。

| 输出 | 常见 SGR | 含义 |
| --- | --- | --- |
| GNU ls 可由其他用户写入的目录 | `34;42` | 蓝字，绿色背景 |
| 同时带 sticky bit 的可写目录 | `30;42` | 黑字，绿色背景 |
| 只带 sticky bit 的目录 | `37;44` | 白字，蓝色背景 |
| GNU ls 可执行文件 | `01;32` | 加粗绿色文字 |
| PowerShell 7 目录示例 | `44;1` | 蓝色背景，加粗文字 |
| Git 增删行示例 | `32`、`31` | 绿色或红色前景 |

[PowerShell 的 `$PSStyle.FileInfo`](https://learn.microsoft.com/en-us/powershell/module/microsoft.powershell.core/about/about_ansi_terminals)可以改变文件与目录的样式。在「设置 → ANSI 色板」点蓝色色块，会同时改变普通蓝色前景 `34` 和背景 `44` 的基础值。第一颗圆点是该主题的默认值，右上方有小点的色块表示已自定义。

### 对比度怎么选

- **智能**会尝试让一般文字达到 4.5∶1。普通屏幕里，如果基础 ANSI 色之间冲突，会先减淡彩色底纹，再按需调整文字亮度。比如 GitHub Dark 的 `34;42` 显示为 `#58A6FF` 和 `#1A341E`，对比度约为 5.35∶1。
- **增强**的目标是 7∶1。中灰色背景等情况下，黑色和白色文字都可能达不到该值，程序选择对比度更高的一端。
- **原色**保留程序及当前色板指定的文字和背景，适合检查精确配色。文本选区、光标和应用控件仍独立处理。

程序自定义的 RGB 背景、动态覆盖的色块和 Vim 等应用的备用屏幕保留原背景。字符画、方块、盲文和 Powerline 分隔符跳过文字校正。刻意设置相同前景和背景的色块保持原样。颜色修正发生在绘制时，复制内容、Shell 配置和终端数据不变。到达终端解析器的 OSC 4、10、11、12 颜色查询会使用会话当前的逻辑色值，鼠标悬停预览不会更改查询结果。

### 本地验证

在 Bash 中可用一行输出比较目录、加粗、反色、256 色和真彩色。这条命令只打印示例。

```bash
printf '\033[34;42mbuild/\033[0m  \033[44;1mModules\033[0m  \033[32m+ added\033[0m  \033[31m- removed\033[0m  \033[7minverse\033[0m  \033[38;5;39m256\033[0m  \033[38;2;102;175;233mRGB\033[0m\n'
```

PowerShell 7 中可以查看当前目录颜色的转义序列。

```powershell
$PSStyle.FileInfo.Directory.Replace([string][char]27, 'ESC')
```

## 设计参考

- [Starship 的提示符预设](https://github.com/starship/starship/blob/main/docs/presets/README.md)展示了目录、分支和状态的颜色组合。[Linear 的界面更新](https://linear.app/now/behind-the-latest-design-refresh)是弱化侧栏、减少工具栏干扰的参考。
- 文字校正参考 [VS Code 终端外观](https://code.visualstudio.com/docs/terminal/appearance)、[Ghostty minimum-contrast](https://ghostty.org/docs/config/reference#minimum-contrast) 和 [Windows Terminal 配置](https://learn.microsoft.com/en-us/windows/terminal/customize-settings/profile-appearance)。这里对低对比度 ANSI 底纹的处理是 myshell 自己的实现。
- 常用预设参考 [Ayu](https://github.com/ayu-theme/ayu-colors/tree/master/themes)、[GitHub Primer](https://github.com/primer/primitives)、[Catppuccin for Windows Terminal](https://github.com/catppuccin/windows-terminal) 和 [Tokyo Night](https://github.com/folke/tokyonight.nvim/tree/main/extras/windows_terminal)。为适配浅色背景、注释和块图形，调整了部分彩色文字、亮黑与白色槽位。具体值见 [presets.rs](src/theme/presets.rs)。
- 兼容预设还参考了 [Everforest](https://github.com/sainnhe/everforest)、[Gruvbox](https://github.com/morhetz/gruvbox) 和 [Dracula](https://github.com/dracula/terminal-app)。
