# myshell 的主题与终端颜色

## 选一套日常配色

| 场景 | 可以从这些主题开始 |
| --- | --- |
| 暖色深底 | Ayu Dark、Gruvbox Dark、琥珀 |
| 冷色深底 | Tokyo Night、GitHub Dark、深海、石墨 |
| 柔和深底 | Catppuccin Mocha、Everforest Dark、Dracula、松石、鸢尾、蔷薇 |
| 浅色纸面 | 亚麻、Everforest Light、Gruvbox Light、Ayu Light |
| 冷白或中性浅底 | GitHub Light、Catppuccin Latte、Tokyo Day、晴空 |

左下角主题菜单用于快速切换。进「设置 → 外观」可以分别指定深浅两套主题，再开启「跟随系统」。例如先选浅色的亚麻，再选深色的 Ayu Dark，最后点「跟随系统」。切换跟随模式只读取 Windows 应用的明暗设置。侧栏图标、选中行和提示文字有自己的可读性处理，终端的颜色可以单独调整。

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

- **智能**会尝试让一般文字达到 4.5∶1。普通屏幕里，如果基础 ANSI 色之间冲突，会先减淡彩色底纹，再按需调整文字亮度。比如亚麻主题的 `34;42` 显示为 `#235FA0` 和 `#D5E0D8`，对比度约为 4.81∶1。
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
- [Ayu](https://github.com/ayu-theme/ayu-colors)、[Catppuccin](https://github.com/catppuccin/windows-terminal)、[GitHub Primer](https://github.com/primer/primitives)、[Tokyo Night](https://github.com/folke/tokyonight.nvim)、[Everforest](https://github.com/sainnhe/everforest)、[Gruvbox](https://github.com/morhetz/gruvbox) 和 [Dracula](https://github.com/dracula/terminal-app) 提供色彩参考。预设针对本应用的深浅界面和 ANSI 输出单独调整，具体值见 [presets.rs](src/theme/presets.rs)。
