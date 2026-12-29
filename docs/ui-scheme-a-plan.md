# MyShell UI 优化工程规格书（方案 A：沉浸极简内敛侧栏体系）

> **面向执行 Agent（Codex）的阅读说明**  
> 本文档定义了 MyShell 基于「**方案 A（沉浸极简内敛侧栏 + 终端画布优先）**」的 UI 重塑技术规格。  
> 文档包含 **1 套必做共用底层规范（Part 1）** 与 **3 套可选变体布局（Part 2：`方案 A-1`、`方案 A-2`、`方案 A-3`）**。  
> - 若用户未额外指定变体编号，**默认执行 `方案 A-1`（标准贯通等宽状态带版）**。  
> - 严禁改变 SQLite 工作区存档 Schema、键盘快捷键绑定、按需启动（Lazy Session Start）与进程退出清理机制。  
> - 仓库启用了 `dead_code = "deny"` 与严格像素/交互回归测试，修改时**必须同步更新 Part 4 列出的对应测试用例与坐标**，最终通过 `./script/presubmit` 与 `python script/test-windows.py --exe target/release/myshell.exe`。

---

## 设计目标概要

当前（v0.5.3）界面显得「像管理后台/笔记软件而不像原生终端」的五个核心原因：
1. **表面明暗层级倒挂**：默认主题 `Ayu Dark` 等 8 套深色预设中，`side`（侧栏）比 `bg`（终端背景）更亮（如 `#151A23 > #10141C`），侧栏反客为主压住终端画布。
2. **品牌头与割裂框线**：侧栏顶部常驻 `16px` 粗体 `MyShell` 品牌头；右侧有 `42px` 带满宽底部分割线的空顶栏；底部左侧 `SIDE_FOOTER = 48.` 与右侧 `FOOTER = 26.` 分割线相差 `22px` 形成错位断层。
3. **缺失终端身份符号**：标签行左侧留了 `34px` 缩进，空闲时完全空白，未使用已有的 `Shell::icon()`；底栏使用 `14px Segoe UI` 非等宽字体。
4. **画布松散与分屏顶条突兀**：单屏内边距 `20px` 偏宽；多分屏焦点在顶部画了一条 `2px` 满宽刺眼实色横条，而非对非活跃分屏做柔和明度压暗。
5. **窗口圆角与控制三键不够原生**：窗口使用 `DWMWCP_ROUNDSMALL`（4px），右上角最小化/最大化/关闭为 `1.65px` 粗圆头笔画（最大化带圆角）。

---

## Part 1：所有方案 A 变体共用的底层规范（必做）

### 1.1 修正深色主题的表面明度层级（Recessed Chrome）
- **文件**：`src/theme/presets.rs`、`src/theme_tests.rs`
- **规则**：所有 21 套主题（13 深色 + 8 浅色）必须满足 **`luminance(p.side) < luminance(p.bg)`**（外框与侧栏比终端主画布更深沉内敛），且所有深色主题满足 `luminance(p.side) < luminance(p.bg) < luminance(p.panel)`，同时保持 `p.fg` 与 `p.muted` 在 `[p.bg, p.side, p.panel]` 上对比度全部 `>= 4.5`（现行 8 套浅色主题与 5 套深色主题已满足 `side < bg`，只需修正以下 8 套深色预设并可微调其余深色边框）：

| 预设枚举 (`Theme`) | 字段 `[bg, side, panel, fg, muted, border, accent]` 建议修正值 | 说明 |
| :--- | :--- | :--- |
| `Ayu` (默认) | `[0x10141c, 0x0b0e14, 0x171c26, 0xc7c9c8, 0x96a1af, 0x1f2633, 0xffb454]` | `side` 从 `0x151a23` 压暗至 `0x0b0e14` |
| `GitHub` | `[0x0d1117, 0x080b0f, 0x161b22, 0xe6edf3, 0x939eac, 0x21262d, 0x58a6ff]` | 对齐 GitHub Dark `--bgColor-inset` |
| `Pine` (松石) | `[0x111918, 0x0b1110, 0x1b2826, 0xdbeae6, 0x90aaa3, 0x243531, 0x6bd9b4]` | `side < bg < panel`，保持 `muted >= 4.5` |
| `Night` (深海) | `[0x0d1826, 0x08101a, 0x152336, 0xd9e8f6, 0x93a9c0, 0x1f3145, 0x61c8f5]` | `side < bg < panel`，保持 `muted >= 4.5` |
| `Iris` (鸢尾) | `[0x1b1926, 0x13111c, 0x252234, 0xe6e3fa, 0xaaa4bf, 0x312d42, 0xb8a1ff]` | 对齐 Rosé Pine 内敛侧栏色阶 |
| `Rose` (蔷薇) | `[0x21181e, 0x171115, 0x2d222a, 0xefdfe6, 0xbba1ad, 0x3b2b34, 0xff98ac]` | `side` 压暗下沉 |
| `Amber` (琥珀) | `[0x211d17, 0x171410, 0x2c271e, 0xe9dec6, 0xbbad91, 0x393327, 0xf6bd6a]` | `side` 压暗下沉 |
| `Carbon` (石墨) | `[0x141517, 0x0e0f11, 0x1e2023, 0xe5e6e8, 0x9da1aa, 0x27292e, 0xd0d5e1]` | 纯正碳黑层级 |

- **测试约束**：在 `src/theme_tests.rs` 的 `text_and_shell_labels_stay_legible_across_themes` 中新增断言：
  ```rust
  assert!(luminance(p.side) < luminance(p.bg), "{theme:?} sidebar must be recessed below terminal bg");
  ```

### 1.2 窗口原生 8px 圆角与 Windows 11 锐利 1px 标题栏三键
- **文件**：`src/window.rs`、`src/icons.rs`、`src/layout.rs`、`src/app/view/mod.rs`
- **圆角升级**：在 `src/window.rs` 的 `configure_corners` 中，将 `DWMWCP_ROUNDSMALL` 改为 `DWMWCP_ROUND`（引入 `windows_sys::Win32::Graphics::Dwm::DWMWCP_ROUND`，即值 `2`）。
- **窗口控制三键（Minimize / Maximize / Restore / Close）**：
  - `WINDOW_BUTTONS` 设为 `3. * 46.`（单键宽 `46.`，高 `HEADER`）。
  - 关闭按钮悬停色改为 Windows 11 标准色 `0xc42b1c`（悬停图标色 `0xffffff`），普通态图标颜色使用 `p.muted`（悬停 `p.fg`），弱化右上角视觉干扰。
  - 在 `src/icons.rs` 中将 `Icon::Minus`、`Icon::Maximize`、`Icon::Restore`、`Icon::Close`（当用于窗口控制或通用绘制时）改为无圆角、无圆端点凸起的 **锐利 `1px`（`(1.0 * k).max(self.pixel)`）直角几何图形**（`10×10` 视觉框比例：最小化水平单线、最大化直角方框 `radius = 0.`、还原双层直角框、关闭对角交叉线）。

### 1.3 侧栏去品牌化、紧凑宽度与彩色 Shell 身份图标
- **文件**：`src/workspace.rs`、`src/layout.rs`、`src/app/pointer.rs`、`src/app/view/sidebar.rs`
- **侧栏尺寸**：
  - `Settings::default().sidebar_width` 由 `248.` 调整为 `216.`；`validate()` 与拖拽 `clamp` 下限同步放宽至 `180.0..=420.0`（`layout.rs:124` 同步 `min((width - 390.).max(180.))`）。
  - `HEADER` 由 `42.` 降至 `34.`。
  - `GROUP_HEIGHT` 由 `30.` 降至 `26.`；`TAB_HEIGHT` 由 `34.` 降至 `30.`。
- **侧栏顶部精简（去除大号 MyShell 品牌横幅）**：
  - 移除 `sidebar.rs` 顶部的 `22×22` Logo 方块与 `16px` `"MyShell"` 粗体文本（注：`crate::mark` 与 `Icon::Logo` 仍在 `build.rs` 和 `src/app/view/settings/about.rs` 中使用，不会触发 `dead_code`）。
  - 将侧栏顶部整合为单行紧凑操作头（位于 `0..HEADER` 或 `HEADER` 内紧凑工具条，确保顶部空白及拖拽区仍保留 `A::Caption`，同时注意**不要新增常态可见的 `Action::Edit(Field::Search)` 按钮**以保持与 `Ctrl+P` 搜索抽屉交互一致）：
    - 保留紧凑版 `[+ 新建终端 | ▾]` 组合按钮（`A::New(group)` + `A::Open(List::Shells(Choice::New(group)))`）、`[新建分组]` 按钮（`A::Edit(Field::NewGroup)`）与 `[收起侧栏]` 按钮（`A::Sidebar` / `A::Dismiss`）；当 `Field::Search` 激活时原地切换为搜索输入框（高度 `26~28px`）。
    - 同步更新 `LIST_TOP`（例如若操作栏与顶栏紧凑排布在 `0..66.`，则 `LIST_TOP = 68.`）。
- **标签行（`tab_row`）终端符号化改造**：
  - **常态显示彩色 Shell 图标**：读取该标签当前焦点分屏 `let shell = &t.current().shell;`，在 `r.at(8., 0., 18., r.h)` 绘制 `15px` 的 `shell.icon()`，按 Shell 类型赋予语义色彩（经 `legible(tint, surface, 3.5)` 保证可读性）：
    - `Shell::Pwsh | Shell::PowerShell51` -> `p.ui[4]`（蓝）
    - `Shell::Wsl(_)` -> `p.ui[2]`（绿）
    - `Shell::GitBash` -> `p.ui[3]`（黄/琥珀）
    - `Shell::Cmd` -> `p.muted`
  - **选中态左侧强调竖条**：当 `selected == true` 时，除绘制 `c.rounded(r, 5., surface)` 外，在 `r.at(1.5, 6., 2.5, r.h - 12.)` 绘制圆角强调竖条 `p.accent_on(surface)`。
  - **标签文字层级**：字号由 `14` 调整为 `13`；选中标签使用 `c.strong(..., 13, p.fg)`，非选中标签使用 `c.text(..., 13, mix(p.fg, p.muted, 22))`。
  - **右侧状态徽章（非悬停关闭态时）**：
    - 若标签包含多分屏（`parts.len() > 1`），在右侧状态点左侧绘制紧凑等宽角标（如 `format!("{}×", parts.len())`，`11px` `c.monospace`，`p.muted`）。
    - 状态圆点整合到右侧 `r.right() - 13.`（优先级：运行中任务绿点 `legible(p.ui[2], surface, 3.)` > 异常/已退出红点 `legible(p.ui[1], surface, 3.)` > 未读强调色点 `p.accent_on(surface)`）；悬停且非拖拽时显示关闭按钮 `A::CloseTab(t.id)`。

### 1.4 终端画布紧凑边距、无界顶栏与非活跃分屏暗化
- **文件**：`src/layout.rs`、`src/app/view/mod.rs`、`src/grid_view.rs`
- **紧凑终端内边距（`Layout::divide`）**：
  - 单屏（`!split`）：水平内边距由 `20.` 收紧至 `12.`，垂直内边距由 `15.` 收紧至 `8.`。
  - 多分屏（`split`）：水平内边距由 `12.` 收紧至 `9.`，垂直内边距由 `9.` 收紧至 `6.`。
- **右侧无界沉浸顶栏（`View::header`）**：
  - 填充 `p.paper`（或 `p.bg`），**移除 `c.horizontal(side, HEADER - c.pixel, area.w, ...)` 底部分割实线**（仅在 `方案 A-3` 且处于多分屏模式时才绘制顶部分割线），让终端画布向上无缝延伸。
  - 顶栏标题改用 `12px` 等宽字体 `c.monospace`（或克制的左/中对齐淡灰字 `mix(p.bg, p.muted, 78)`），侧栏收起时左侧保留 `30×28` 的展开侧栏按钮 `A::Sidebar`。
- **非活跃分屏暗化（替代 2px 顶边粗彩条）**：
  - 在 `src/app/view/mod.rs` 的 `terminals()` 中，**删除** `if multiple && active { c.fill(area.at(0., 0., area.w, 2.), p.accent_on(p.paper)); }`。
  - 改为：当 `multiple && !active` 时，在该分屏 `grid_view::draw` 之后（错误提示框之前）叠加一层极轻的半透明暗化遮罩：
    ```rust
    if multiple && !active {
        c.translucent(area, 0., if p.light { 0x000000 } else { p.side }, if p.light { 0.045 } else { 0.22 });
    }
    ```
    这样既无需破坏 `PaneImage` 位图缓存或逻辑 OSC 颜色，又能呈现类似 Ghostty `unfocused-split-opacity` 的原生焦点层次。

### 1.5 关于字体抗锯齿的工程注意事项（重要陷阱提示）
- `src/canvas_tests.rs` 中的 `batched_monospace_matches_individual_cells` 会严格校验 `DrawGlyphRun`（`src/canvas/ascii.rs` 快速路径）与逐格 `DrawTextLayout`（`Canvas::glyph`）在 5 种 DPI 和 `10..=32` 字号下的 **RGB 像素零误差一致**。
- 若尝试将 `src/canvas.rs:235` 的 `D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE` 改为 `D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE`，水平亚像素滤波半径会超出 `ascii.rs:85` 的 `0.5 * c.pixel` 侧边距阈值导致该测试报 1~2 RGB 误差。
- **处理建议**：若启用 `CLEARTYPE`，必须同步将 `src/canvas/ascii.rs:85` 的阈值调宽至 `1.5 * c.pixel` 并运行 `cargo test --locked canvas::tests::batched_monospace_matches_individual_cells` 验证零误差；若特定字号下 DirectWrite `DrawGlyphRun` 与 `DrawTextLayout` 的 ClearType 子像素取整仍有差异，则保留 `D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE` 并在 `workspace.rs` 的 `FONTS` 中扩展常见优质编程等宽字体探测（注意只向列表追加本机实际存在或保持默认索引 `0 = "Cascadia Mono"`, `1 = "Consolas"` 向后兼容）。

---

## Part 2：三套可选变体规格（择一实现，默认 `方案 A-1`）

### 变体 `方案 A-1`（默认推荐）：标准贯通 24px 等宽终端状态带
对标 **Tabby / VS Code 极简终端栏**，彻底消除左 `48px` vs 右 `26px` 的底栏断层：
1. **常量统一（`src/layout.rs`）**：
   - `pub const FOOTER: f32 = 24.;`
   - `pub const SIDE_FOOTER: f32 = 24.;`
2. **左侧底栏段（`0..w`, `y = l.height - 24.`, `h = 24.`，`src/app/view/sidebar.rs`）**：
   - 背景 `p.side`，顶边 `1px` `p.border`（与右侧底栏顶边完全共线！）。
   - 左侧放置紧凑 `[⚙ 设置]` 按钮（`A::Settings`，`12px` 文本，`14px` 图标）；右侧放置紧凑 `[● 主题短名 ▾]` 按钮（`A::Open(List::Themes(app.palette.light))`，圆点半径 `4.`，`12px` 文本）。
3. **右侧底栏段（`left..l.width`, `y = l.height - 24.`, `h = 24.`，`src/app/view/mod.rs`）**：
   - 背景改为 `p.side`（与外框一体下沉，不再用 `p.bg`），顶边 `1px` `p.border`。
   - **全部采用 `12px` 等宽字体（`c.monospace`）**：
     - 当 `app.navigation.hover` 存在时：调用改造为 `12px` 等宽字体的 `link_status` 原位展示链接/路径目标与 `Ctrl+左键... · Ctrl+右键复制` 提示。
     - 常态时：
       - **左端**：绘制当前焦点分屏的短 Shell 标识（如 `pwsh`、`powershell`、`cmd`、`bash`、`wsl:<distro>`，颜色 `p.accent_on(p.side)`）+ 分隔点 `·` + 可点击的当前路径 `cwd`（绑定 `A::OpenDirectory`，右键仍为 `A::CopyDirectory`，路径使用等宽宽度计算 `tail` 截断，常态 `p.muted`，悬停高亮 `p.fg` 并带微圆角悬停底色）。
       - **右端**：在 `r.right() - 12.` 向左对齐绘制当前焦点分屏的网格行列数 `format!("{}×{}", active_pane.size.cols, active_pane.size.rows)`（若有多个分屏可前置 `format!("{idx}/{total} · ")`），颜色 `mix(p.side, p.muted, 78)`，并确保左侧路径最大宽度预留出右侧行列数区域不发生重叠。

---

### 变体 `方案 A-2`：Ghostty 纯净零底栏 + 原位悬浮胶囊
对标 **Ghostty**，将右侧终端画布纯粹度推到极致：
1. **常量设置（`src/layout.rs`）**：
   - `pub const FOOTER: f32 = 0.;`（右侧终端网格直铺至窗口底边 `height - HEADER`，注意底部保留 `RESIZE_BORDER` 窗口缩放命中优先级 `window.rs:hit_test` 已天然在 `WM_NCHITTEST` 层优先处理！）。
   - `pub const SIDE_FOOTER: f32 = 34.;`（仅在左侧栏内部 `0..w` 绘制 `34px` 紧凑设置+主题底条，不向右延伸）。
2. **工作目录入口迁移至无界顶栏左侧（`View::header`）**：
   - 在 `34px` 右侧无界顶栏的左半区（侧栏收起时紧跟 `A::Sidebar` 按钮右侧），以 `12px` 等宽字体紧凑展示 `[Shell 短名] · [tail 截断的 cwd]`，并将该矩形注册为 `A::OpenDirectory`（左键打开目录、右键复制目录行为 100% 保留，且顶栏其余空白区域仍为 `A::Caption` 可拖拽窗口）。
3. **链接悬停原位悬浮胶囊（Floating Link HUD）**：
   - 当 `app.navigation.hover` 为 `Some(location)` 时，在目标分屏 `pane.bounds` 的左下角（`x = area.x + 10., y = area.bottom() - 32., h = 24.`；若悬停链接本身位于该分屏最后 2 行则自动移至左上角 `y = area.y + 8.` 避免遮挡）调用 `self.panel(pill, 6.)` 绘制悬浮圆角胶囊，内部用 `12px` `c.monospace` 显示图标 + 链接目标 + `Ctrl+左键` 提示。

---

### 变体 `方案 A-3`：Wave / iTerm2 多分屏独立微型状态头 + 贯通底栏
在 **全面包含 `方案 A-1`（24px 贯通等宽底栏）** 的基础上，针对多分屏工作流强化各分屏独立上下文：
1. **自适应分屏微型头高度（`src/layout.rs`）**：
   - 新增常量 `pub const PANE_HEADER: f32 = 24.;`。
   - 在 `Layout::divide` 的 `Node::Leaf(pane)` 分支中：
     - 当 `split == false`（单屏模式）时：**不占用任何分屏头高度**（与 `方案 A-1` 完全一致，保持极致简洁）。
     - 当 `split == true`（多分屏模式）时：终端字符网格区域从 `area.at(0., PANE_HEADER, area.w, (area.h - PANE_HEADER).max(0.))` 开始计算 `padded` 与 `rows`，将顶部 `24px` 留给该分屏的独立微型状态头。
2. **分屏微型头绘制与交互（`src/app/view/mod.rs`）**：
   - 当 `multiple == true` 时，在每个 `pane.bounds` 顶部 `bar = area.at(0., 0., area.w, PANE_HEADER)` 绘制微型头：
     - 背景：焦点分屏为 `mix(p.paper, p.panel, 65)`，非焦点分屏为 `p.side`；底边画 `1px` `p.border`。
     - 左侧：`13px` 彩色 `pane_shell.icon()` + `12px` 等宽字体 `short_shell_name` + ` · ` + 该分屏自身的 `cwd`（从 `app.sessions.get(&pane.id)` 的 `temporary_directory` 或 `ws` 中的 `Pane::directory()` 获取，支持点击激活该分屏或打开目录）。
     - 右侧：若该分屏 `session.has_task()` 则绘制 `3px` 绿点；鼠标悬停在该分屏时最右侧显示 `20×20` 关闭分屏小按钮（点击焦点分屏触发 `A::ClosePane`，或先聚焦再关闭）。

---

## Part 3：必须严格保持的交互与架构不变量

1. **窗口拖拽与缩放**：`window.rs` 的 `RESIZE_BORDER = 5.` 四周缩放命中不可被遮挡；顶栏除按钮外必须返回 `Action::Caption`；侧栏收起（`Ctrl+B`）后按 `Ctrl+P` 搜索仍可临时滑出浮动侧栏列表（`App::sidebar_list()`）。
2. **菜单锚点定位**：左下角主题选择器 `View::theme_menu`（`src/app/view/settings.rs:556-565`）计算 `y = menu.anchor.y - height - 43.` 并做 `clamp(8., ...)`，减小 `SIDE_FOOTER` 后需确认从左下角点开主题菜单时弹窗恰好浮在底栏上方且不遮挡底栏按钮。
3. **零死代码与零新增依赖**：`Cargo.toml` 设有 `dead_code = "deny"` 和 `unused_crate_dependencies = "deny"`，删除或替换任何辅助函数/常量后务必确认无残留未引用项。

---

## Part 4：受影响测试与桌面回归脚本同步清单（必查！）

现有测试套件中有多处针对旧版 UI 尺寸（`HEADER=42`、`FOOTER=26`、`SIDE_FOOTER=48`、`sidebar_width=248`、`pad=20`）及旧设计决策的硬编码断言，**修改 UI 后必须同步更新以下测试**：

1. **`src/theme_tests.rs`**：
   - `text_and_shell_labels_stay_legible_across_themes`：确保新色板全部通过 `>= 4.5` 对比度断言，并新增 `luminance(p.side) < luminance(p.bg)` 断言。
2. **`src/layout_tests.rs`**：
   - `compact_grid_keeps_half_blocks_aligned_at_150_percent`（第 38~46 行）：由于 `HEADER`、`FOOTER` 和单屏 `pad` 收紧，可用网格列数与行数 `(size.cols, size.rows)` 会比原先的 `(115, 69)` 更大，按新常量计算出的精确像素对齐行列数更新断言值（`(size.cell_width, size.cell_height)` 保持偶数对齐不变量）。
   - 若实施 `方案 A-3`，`high_dpi_grid_hit_testing_and_visible_split_layout` 中 `pane.bounds` 面积总和仍等于 `(l.width - l.side) * (l.height - HEADER - FOOTER)`（因为 `PANE_HEADER` 在 `pane.bounds` 内部扣减 `pane.grid`），保持该不变量成立。
3. **`src/app/tests.rs`**：
   - `all_themes_draw_after_minimize_and_resize_without_restarting_the_session`（第 98~112 行）：更新侧栏/新建终端按钮的采样坐标或改为通过 `app.scene.locate(Action::New(app.group())).unwrap().mid()` 动态获取按钮中心点。
   - `minimal_header_preserves_shortcuts_and_collapsed_sidebar`（第 483~516 行）：
     - 更新顶栏 `Caption`、首个分组 `ToggleGroup`、搜索框 `Action::Text` 的命中点坐标（原 `y = 66.` 和 `y = 109.` 基于 `HEADER = 42.` 计算）。
     - 若采用 `方案 A-2`（`FOOTER = 0.`），`Action::OpenDirectory` 位于顶栏左侧，注意检查 `directory.x >= app.sidebar_list().w` 在浮动搜索侧栏展开时依然成立（或浮动遮罩覆盖顶栏左区时相应调整断言）。
   - `directory_moves_with_the_footer_and_keeps_the_full_click_target`（第 1774~1861 行）：
     - 原第 1835~1838 行断言底栏右侧「没有任何 `cols × rows` 像素（全为纯色）」；在 `方案 A-1 / A-3` 引入右侧等宽行列数指示后，应改为验证右侧状态文本区域存在非背景色字形像素且不与 `OpenDirectory` 命中框重叠；若为 `方案 A-2`，则验证顶栏中的 `OpenDirectory` 命中与点击行为。
     - 原第 1841~1849 行断言收起侧栏后顶栏按钮右侧 `115px` 全为纯背景色；若顶栏左侧展示了紧凑等宽上下文文本，同步更新该区域断言。
   - `compact_tab_labels_hide_shell_names_and_support_drag_and_rename`（第 1864~1918 行）：
     - **重点**：该旧测试原先专门断言「选中标签左侧没有强调色竖条」（第 1891~1897 行）以及「不同 Shell（Pwsh vs WSL）的同名非活跃标签像素完全相同」（第 1906~1910 行 `"shell metadata leaked into tab text"`）。
     - 在方案 A 引入**选中态左侧强调竖条**与**常态彩色 Shell 图标**后，应将该测试更新为：**验证选中标签左缘存在强调色竖条像素，且不同 Shell（`Pwsh` vs `Wsl`）的同名标签因左侧 Shell 图标不同而呈现区分像素，同时标题文本与拖拽/双击重命名行为正常**！
   - `split_task_dot_survives_unread_and_hover_then_clears_at_the_next_prompt`（第 1921~1960 行）：
     - 原先在 `row.x + 19.` 采样左侧绿点、`row.right() - 16.` 采样右侧未读点；更新为新 `tab_row` 中运行态绿点与未读点的实际绘制坐标。
4. **`script/test-windows.py`（Windows 真实进程桌面回归脚本）**：
   - 第 214 行 `check_frame()`：`DWMWCP_ROUNDSMALL` (`3`) 升级为 `DWMWCP_ROUND` (`2`) 后，将 `assert hr == 0 and value.value == 3` 更新为 `assert hr == 0 and value.value == 2`。
   - 核对 `960×620` 窗口下的硬编码鼠标点击坐标（按新的 `HEADER`、`LIST_TOP`、`GROUP_HEIGHT`、`TAB_HEIGHT`、`sidebar_width`、`SIDE_FOOTER` 同步更新）：
     - 第 204、259、265 行：首组标题点击/拖拽坐标 `(55, 109)` -> 更新至新首个 `group_row` 中心 `y`；
     - 第 260 行：新建分组按钮点击 `(218, 66)` -> 更新至新侧栏顶部 `Field::NewGroup` 按钮中心 `(x, y)`；
     - 第 323 行：左下角「设置」按钮点击 `(49, 593)` -> 当 `SIDE_FOOTER = 24.` 时，`620` 高度窗口下底栏中心为 `y = 608`（`方案 A-2` `SIDE_FOOTER = 34.` 时为 `y = 603`）；
     - 第 381 行：第二个标签点击 `(102, 202)` -> 更新至第二个 `tab_row` 中心坐标。

---

## 验证命令清单

完成代码与测试同步后，依次执行以下命令确保全部绿灯：

```powershell
# 1. 静态检查、格式检查、Clippy 与全部单元测试
bash ./script/presubmit

# 2. 构建 Release 并运行隔离环境的 Windows 窗口回归测试
cargo build --locked --release
python script/test-windows.py --exe target/release/myshell.exe
```
