//! Regression tests use a private, hidden HWND and a 32-bit memory bitmap.
//! No desktop focus, screenshots of other windows or clipboard access.
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::core::w;

use super::*;
use crate::theme::Theme;

struct Window(HWND);

impl Window {
    fn hidden() -> Self {
        // SAFETY: STATIC is a system class. The window is owned by this test thread.
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                w!("STATIC"),
                w!(""),
                WS_POPUP,
                0,
                0,
                960,
                620,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        assert!(!hwnd.is_null());
        Window(hwnd)
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        unsafe { DestroyWindow(self.0) };
    }
}

/// Capture the same scene that the user sees without depending on DWM visibility.
fn pixels(app: &App) -> Vec<u32> {
    let (w, h, _) = app.pixels;
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: the top-down DIB owns w*h BGRA pixels until DeleteObject.
    // Wait for all drawing before copying, then restore the original GDI object.
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        assert!(!dc.is_null());
        let mut bits = null_mut();
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        assert!(!bitmap.is_null());
        let old = SelectObject(dc, bitmap);
        let result = app.print_client(dc as usize);
        GdiFlush();
        let data = std::slice::from_raw_parts(bits.cast(), (w * h) as usize).to_vec();
        SelectObject(dc, old);
        DeleteObject(bitmap);
        DeleteDC(dc);
        result.unwrap();
        data
    }
}

#[test]
fn all_themes_draw_after_minimize_and_resize_without_restarting_the_session() {
    let dir = tempfile::tempdir().unwrap();
    let win = Window::hidden();
    let store = Store::open(dir.path().to_owned()).unwrap();
    let mut app = App::new(
        win.0 as isize,
        store,
        Workspace::new(Shell::Cmd),
        vec![Shell::Cmd],
        (960, 620, 96),
    )
    .unwrap();
    let id = app.active();
    let original_size = app.sessions[&id].size;
    for &theme in Theme::ALL {
        app.perform(Action::Theme(theme));
        app.minimize();
        assert_eq!(app.sessions[&id].size, original_size);
        app.resize(960, 620, 96, false);
        app.paint();
        let data = pixels(&app);
        let sample = |x: usize, y: usize| data[y * 960 + x] & 0xffffff;
        let palette = theme.palette();
        let new = app.scene.locate(Action::New(app.group())).unwrap();
        assert_eq!(sample(3, 289), palette.side);
        assert_eq!(sample(910, 510), palette.bg);
        assert_eq!(sample(500, 33), palette.bg);
        assert_eq!(sample(3, 596), palette.border);
        assert_eq!(sample(500, 596), palette.border);
        assert_eq!(sample(500, 618), palette.side);
        assert_eq!(
            sample(new.right() as usize - 5, new.mid().y as usize),
            crate::theme::mix(palette.side, palette.fg, 5)
        );
        assert_eq!(app.active(), id);
        assert_eq!(app.sessions.len(), 1);
        assert_eq!(app.hit(new.mid()), Action::New(app.group()));
    }
    app.perform(Action::Settings);
    app.paint();
    let button = app.scene.locate(Action::Open(List::Themes(true))).unwrap();
    assert_eq!(app.hit(button.mid()), Action::Open(List::Themes(true)));
    app.act(Action::Open(List::Themes(true)));
    app.paint();
    let item = app.scene.locate(Action::Theme(Theme::Latte)).unwrap();
    app.mouse_move(item.mid(), crate::input::Mods::default());
    assert_eq!(app.current_theme(), Theme::Linen);
    assert_eq!(app.display_palette().name, Theme::Latte.palette().name);
    app.dismiss();
    assert_eq!(app.display_palette().name, Theme::Linen.palette().name);
    app.act(Action::Mode(Mode::System));
    app.system_changed(false);
    assert!(app.dark());
    app.system_changed(true);
    assert!(!app.dark());
    assert_eq!(app.active(), id);
    assert_eq!(app.sessions.len(), 1);
}

#[test]
fn wallpaper_preview_replacement_restart_and_removal() {
    use std::time::{Duration, Instant};
    let wait = |app: &mut App| {
        let start = Instant::now();
        while app.loading_wallpaper.is_some() {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(10));
            app.on_timer(WALLPAPER);
        }
        app.paint();
    };
    let sample = |app: &App| pixels(app)[510 * 960 + 910] & 0xffffff;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("红色 背景.bmp");
    // 1x1 24-bit BMP, solid red with one byte of row padding.
    let mut bmp = [0u8; 58];
    bmp[..2].copy_from_slice(b"BM");
    bmp[2] = bmp.len() as u8;
    bmp[10] = 54;
    bmp[14] = 40;
    bmp[18] = 1;
    bmp[22] = 1;
    bmp[26] = 1;
    bmp[28] = 24;
    bmp[56] = 255;
    std::fs::write(&path, bmp).unwrap();
    let win = Window::hidden();
    let open =
        |store, ws| App::new(win.0 as isize, store, ws, vec![Shell::Cmd], (960, 620, 96)).unwrap();
    let mut app = open(
        Store::open(dir.path().into()).unwrap(),
        Workspace::new(Shell::Cmd),
    );
    let paper = app.palette.paper;
    app.act(Action::Settings);
    app.paint();
    let pick = Action::Pick(Pick::Wallpaper);
    assert_eq!(app.hit(app.scene.locate(pick).unwrap().mid()), pick);
    assert!(app.scene.locate(Action::ClearWallpaper).is_none());
    app.picked(Pick::Wallpaper, path.clone());
    wait(&mut app);
    assert!(app.canvas.has_wallpaper());
    assert_eq!(PathBuf::from(&app.ws.settings.background_image), path);
    let plus = app.scene.locate(Action::WallpaperOpacity(5)).unwrap();
    click_output(&mut app, plus.mid(), crate::input::Mods::default());
    assert_eq!(app.ws.settings.background_opacity, 15);
    app.dismiss();
    let tinted = sample(&app);
    assert!(tinted >> 16 > paper >> 16);
    app.act(Action::WallpaperOpacity(-5));
    assert!(sample(&app) >> 16 < tinted >> 16);
    app.act(Action::WallpaperOpacity(5));
    app.picked(Pick::Wallpaper, dir.path().join("missing.jpg"));
    wait(&mut app);
    assert_eq!(sample(&app), tinted);
    assert_eq!(PathBuf::from(&app.ws.settings.background_image), path);
    app.save().unwrap();
    app.shutdown();
    let mut store = Store::open(dir.path().into()).unwrap();
    let (ws, _) = store.restore().unwrap().unwrap();
    let mut app = open(store, ws);
    wait(&mut app);
    assert_eq!(app.ws.settings.background_opacity, 15);
    assert_eq!(sample(&app), tinted);
    app.act(Action::Settings);
    app.paint();
    let remove = app.scene.locate(Action::ClearWallpaper).unwrap();
    app.picked(Pick::Wallpaper, path.clone());
    click_output(&mut app, remove.mid(), crate::input::Mods::default());
    app.on_timer(WALLPAPER);
    app.dismiss();
    assert!(app.loading_wallpaper.is_none() && !app.canvas.has_wallpaper());
    assert!(app.ws.settings.background_image.is_empty());
    assert_eq!(sample(&app), paper);
    assert!(path.is_file());
    app.shutdown();
}

#[test]
fn truecolor_half_blocks_tile_without_seams_at_fractional_dpi() {
    let dir = tempfile::tempdir().unwrap();
    // The marker comes only from the file, never from the echoed command.
    std::fs::write(
        dir.path().join("logo.ans"),
        "\x1b[38;2;36;120;96;48;2;44;148;102m▀▄\r\n▄▀\x1b[0mLOGO_DONE\r\n",
    )
    .unwrap();
    let win = Window::hidden();
    let mut ws = Workspace::new(Shell::Cmd);
    ws.add_tab(
        ws.groups[0].id,
        Shell::Cmd,
        dir.path().to_str().unwrap().into(),
    );
    let mut app = App::new(
        win.0 as isize,
        Store::open(dir.path().to_owned()).unwrap(),
        ws,
        vec![Shell::Cmd],
        (1200, 775, 120),
    )
    .unwrap();
    let id = app.active();
    app.sessions[&id].type_input("@chcp 65001 >nul\r@type logo.ans\r");
    let marker = output_point(&mut app, id, "LOGO_DONE");
    let pane = app.layout.pane(id).unwrap();
    let row = pane.point(marker).1 - 1;
    let x = (pane.grid.x * app.scale()).round() as usize;
    let y = (pane.grid.y * app.scale()).round() as usize + row * pane.size.cell_height as usize;
    let width = pane.size.cell_width as usize;
    let half_height = pane.size.cell_height as usize / 2;
    let data = pixels(&app);
    assert_eq!(pane.size.cell_height as usize, 2 * half_height);
    // Sample every pixel, including shared edges and corners of the cells.
    let (fg, bg) = (0x247860, 0x2c9466);
    let colors = [[fg, bg], [bg, fg], [bg, fg], [fg, bg]];
    for dy in 0..4 * half_height {
        for dx in 0..2 * width {
            let actual = data[(y + dy) * app.pixels.0 as usize + x + dx] & 0xffffff;
            let expected = colors[dy / half_height][dx / width];
            assert_eq!(actual, expected, "pixel ({dx}, {dy})");
        }
    }
    app.shutdown();
}

#[test]
fn compact_palette_picker_previews_cancel_and_ansi_edits() {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_DOWN, VK_END, VK_RETURN, VK_RIGHT};

    use crate::input::Mods;
    use crate::theme::Role;
    let dir = tempfile::tempdir().unwrap();
    let win = Window::hidden();
    let mut app = App::new(
        win.0 as isize,
        Store::open(dir.path().to_owned()).unwrap(),
        Workspace::new(Shell::Cmd),
        vec![Shell::Cmd],
        (680, 516, 96),
    )
    .unwrap();
    let mods = Mods::default();
    let id = app.active();
    let start = app.ws.settings.appearance.clone();
    app.paint();
    let trigger = app.scene.locate(Action::Open(List::Themes(false))).unwrap();
    click_output(&mut app, trigger.mid(), mods);
    let menu = app.scene.locate(Action::Block).unwrap();
    assert!(menu.y >= 8. && menu.bottom() <= app.sidebar_list().bottom() - 8.);
    assert_eq!(app.hit(trigger.mid()), Action::CloseMenu);
    app.dismiss();
    app.paint();
    app.act(Action::Open(List::Shells(Choice::New(app.group()))));
    let shortcut = app.menu.as_ref().unwrap().items.last().unwrap().action;
    app.act(shortcut);
    assert!(app.settings);
    assert_eq!(app.page, Page::Terminal);
    app.paint();
    let mut bottom = 0.;
    for action in [
        Action::Open(List::Shells(Choice::Default)),
        Action::Pick(Pick::DefaultFolder),
        Action::Open(List::History),
        Action::Open(List::Background),
        Action::OpenData,
        Action::Help,
    ] {
        let item = app.scene.locate(action).unwrap();
        assert!(item.y >= bottom);
        assert_eq!(app.hit(item.mid()), action);
        bottom = item.bottom();
    }
    app.dismiss();
    app.act(Action::Settings);
    app.paint();
    app.act(Action::Open(List::Themes(false)));
    app.paint();
    let first = app.scene.locate(Action::Theme(Theme::Ayu)).unwrap().mid();
    app.mouse_move(first, mods);
    app.wheel(first, -120, mods);
    app.paint();
    assert_eq!(app.menu.as_ref().unwrap().items.len(), 4);
    assert_eq!(app.hit(first), Action::Theme(Theme::Ayu));
    app.key(VK_DOWN, mods);
    assert_eq!(app.display_palette().name, Theme::GitHub.palette().name);
    app.key(VK_DOWN, mods);
    assert_eq!(app.display_palette().name, Theme::Catppuccin.palette().name);
    app.key(VK_RIGHT, mods);
    app.paint();
    app.key(VK_END, mods);
    assert_eq!(app.display_palette().name, Theme::TokyoDay.palette().name);
    assert_eq!(app.ws.settings.appearance, start);
    app.key(VK_RETURN, mods);
    assert_eq!(app.current_theme(), Theme::TokyoDay);
    app.act(Action::Page(Page::Ansi));
    app.paint();
    for i in 0..16 {
        let edit = Action::Edit(Field::Color(Role::Ansi(i)));
        let field = app.scene.locate(edit).unwrap();
        assert_eq!(app.hit(field.mid()), edit);
    }
    let blue = Action::Edit(Field::Color(Role::Ansi(4)));
    app.act(blue);
    app.act(Action::Swatch(0x125799));
    assert_eq!(app.display_palette().ansi[4], 0x125799);
    app.dismiss();
    assert_eq!(
        app.display_palette().ansi[4],
        Theme::TokyoDay.palette().ansi[4]
    );
    app.act(blue);
    app.editor.as_mut().unwrap().text.replace("bad-hex");
    app.act(Action::Submit);
    assert!(app.editor.is_some());
    app.act(Action::Swatch(0x125799));
    app.act(Action::Submit);
    assert_eq!(app.palette.ansi[4], 0x125799);
    app.act(Action::ResetAnsi);
    assert_eq!(app.palette.ansi, Theme::TokyoDay.palette().ansi);
    assert_eq!(app.active(), id);
    assert_eq!(app.sessions.len(), 1);
}

#[test]
fn about_page_opens_project_links_without_touching_the_workspace() {
    use crate::about::ProjectLink;
    use crate::input::Mods;

    let dir = tempfile::tempdir().unwrap();
    let win = Window::hidden();
    let mut app = App::new(
        win.0 as isize,
        Store::open(dir.path().into()).unwrap(),
        Workspace::new(Shell::Cmd),
        vec![Shell::Cmd],
        (680, 516, 96),
    )
    .unwrap();
    app.save().unwrap();
    let original = app.ws.clone();
    let plain = Mods::default();
    for (w, h, dpi) in [(680, 516, 96), (1440, 930, 144)] {
        app.resize(w, h, dpi, false);
        app.act(Action::Settings);
        app.paint();
        let tab = app.scene.locate(Action::Page(Page::About)).unwrap();
        assert_eq!(app.hit(tab.mid()), Action::Page(Page::About));
        click_output(&mut app, tab.mid(), plain);
        assert_eq!(app.page, Page::About);
        assert!(app.web_target.is_none());

        let screen = app.layout.screen();
        let copy = app.scene.locate(Action::CopyVersion).unwrap();
        assert_eq!(copy.intersect(screen), copy);
        assert_eq!(app.hit(copy.mid()), Action::CopyVersion);
        for (link, suffix) in [
            (ProjectLink::Repository, ""),
            (ProjectLink::Guide, "/blob/main/README.md"),
            (ProjectLink::Issues, "/issues"),
            (ProjectLink::License, "/blob/main/LICENSE-AGPL"),
        ] {
            let action = Action::Project(link);
            let row = app.scene.locate(action).unwrap();
            assert_eq!(row.intersect(screen), row);
            assert_eq!(app.hit(row.mid()), action);
            click_output(&mut app, row.mid(), plain);
            // The hidden STATIC window never dispatches the queued browser request.
            let url = app.web_target.take().unwrap();
            assert_eq!(url, format!("{}{suffix}", env!("CARGO_PKG_REPOSITORY")));
            assert!(crate::links::is_web(&url));
            assert!(app.settings && app.page == Page::About);
        }
        app.dismiss();
    }
    assert_eq!(app.ws, original);
    assert_eq!(app.store.poll_after_ms(), None);
    app.shutdown();
}

#[test]
fn about_keyboard_navigation_stays_in_the_topmost_layer() {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        VK_ESCAPE, VK_F1, VK_RETURN, VK_SPACE, VK_TAB, VK_UP,
    };

    use crate::about::ProjectLink;
    use crate::input::Mods;

    let dir = tempfile::tempdir().unwrap();
    let win = Window::hidden();
    let mut ws = Workspace::new(Shell::Cmd);
    ws.add_tab(ws.groups[0].id, Shell::Cmd, String::new());
    let mut app = App::new(
        win.0 as isize,
        Store::open(dir.path().into()).unwrap(),
        ws,
        vec![Shell::Cmd],
        (960, 620, 96),
    )
    .unwrap();
    let active = app.ws.active;
    let id = app.active();
    // Leave a command half typed. Losing the shell or leaking Enter into it
    // prevents the final echo from producing the expected expanded line.
    app.sessions[&id].type_input("@set MYSHELL_ABOUT=alive\r@echo %MYSHELL_ABOUT%");
    output_point(&mut app, id, "%MYSHELL_ABOUT%");
    let plain = Mods::default();
    let ctrl = Mods {
        ctrl: true,
        ..plain
    };
    let reverse = Mods {
        shift: true,
        ..ctrl
    };
    app.act(Action::Settings);
    assert!(app.key(VK_TAB, reverse));
    assert_eq!(app.page, Page::About);
    assert!(app.key(VK_TAB, plain));
    assert_eq!(app.about_focus, Some(Action::CopyVersion));
    assert!(app.key(VK_TAB, plain));
    assert_eq!(
        app.about_focus,
        Some(Action::Project(ProjectLink::Repository))
    );
    for key in [VK_RETURN, VK_SPACE] {
        assert!(app.key_down(key, plain, false));
        assert_eq!(
            app.web_target.take().as_deref(),
            Some(env!("CARGO_PKG_REPOSITORY"))
        );
        assert!(app.key_down(key, plain, true));
        assert!(app.web_target.is_none());
    }

    assert!(app.key(VK_F1, plain));
    assert!(app.key(VK_TAB, ctrl));
    assert!(app.help && app.page == Page::About);
    assert!(app.key_down(VK_ESCAPE, plain, false));
    assert!(app.key_down(VK_ESCAPE, plain, true));
    assert!(app.settings && !app.help);
    assert!(app.key(VK_TAB, ctrl));
    assert_eq!(app.page, Page::Appearance);
    assert_eq!(app.about_focus, None);
    assert!(app.key(VK_TAB, reverse));
    assert!(app.key(VK_UP, plain));
    assert_eq!(app.about_focus, Some(Action::Dismiss));
    assert!(app.key_down(VK_RETURN, plain, false));
    assert!(app.key_down(VK_RETURN, plain, true));
    assert!(!app.settings);
    assert_eq!(app.ws.active, active);
    assert_eq!(app.sessions.len(), 1);
    // A new physical press and regular terminal auto-repeat still work.
    assert!(!app.key_down(VK_SPACE, plain, false));
    assert!(!app.key_down(VK_SPACE, plain, true));
    app.sessions[&id].type_input(" echo OK");
    assert!(app.key_down(VK_RETURN, plain, false));
    output_point(&mut app, id, "alive echo OK");
    app.shutdown();
}

#[test]
fn tab_shortcuts_wrap_across_empty_and_collapsed_groups_after_settings() {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_TAB;

    use crate::input::Mods;

    let dir = tempfile::tempdir().unwrap();
    let win = Window::hidden();
    let mut ws = Workspace::new(Shell::Cmd);
    let first = ws.active;
    let second = ws.add_tab(ws.groups[0].id, Shell::Cmd, String::new());
    ws.add_group("空组".into());
    let last_group = ws.add_group("其他".into());
    let last = ws.add_tab(last_group, Shell::Cmd, String::new());
    ws.groups[0].collapsed = true;
    let mut app = App::new(
        win.0 as isize,
        Store::open(dir.path().into()).unwrap(),
        ws,
        vec![Shell::Cmd],
        (960, 620, 96),
    )
    .unwrap();
    let ctrl = Mods {
        ctrl: true,
        ..Mods::default()
    };
    app.act(Action::Page(Page::About));
    assert!(app.key_down(VK_TAB, ctrl, false));
    assert_eq!(app.ws.active, last);
    app.dismiss();
    for (shift, expected) in [
        (false, first),
        (true, last),
        (true, second),
        (true, first),
        (false, second),
        (false, last),
    ] {
        assert!(app.key_down(VK_TAB, Mods { shift, ..ctrl }, false));
        assert_eq!(app.ws.active, expected);
    }
    assert!(!app.ws.groups[0].collapsed);
    app.shutdown();
}

#[test]
fn minimal_header_preserves_shortcuts_and_collapsed_sidebar() {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        VK_B, VK_D, VK_E, VK_ESCAPE, VK_F, VK_P, VK_RETURN,
    };

    use crate::input::Mods;

    let dir = tempfile::tempdir().unwrap();
    let win = Window::hidden();
    let mut ws = Workspace::new(Shell::Cmd);
    let original = ws.active;
    let other = ws.add_tab(ws.groups[0].id, Shell::Cmd, String::new());
    ws.current_mut().name = "另一个项目".into();
    ws.activate(original);
    let mut app = App::new(
        win.0 as isize,
        Store::open(dir.path().to_owned()).unwrap(),
        ws,
        vec![Shell::Cmd],
        (960, 620, 96),
    )
    .unwrap();
    let none = Mods::default();
    let ctrl = Mods { ctrl: true, ..none };
    let both = Mods {
        shift: true,
        ..ctrl
    };
    app.paint();
    assert_eq!(app.hit(pt(719., 17.)), Action::Caption);
    assert_eq!(app.hit(pt(168., 17.)), Action::Caption);
    assert_eq!(app.hit(pt(55., 53.)), Action::ToggleGroup(app.group()));
    assert!(app.scene.locate(Action::OpenDirectory).is_some());
    assert!(app.scene.locate(Action::Edit(Field::NewGroup)).is_some());
    for hidden in [
        Action::Edit(Field::Search),
        Action::Edit(Field::Find),
        Action::Open(List::Terminal),
        Action::Split(Axis::Right),
        Action::Split(Axis::Down),
        Action::Text,
    ] {
        assert!(app.scene.locate(hidden).is_none(), "{hidden:?}");
    }
    assert!(app.key(VK_P, ctrl));
    app.paint();
    assert_eq!(app.hit(pt(55., 17.)), Action::Text);
    assert!(app.key(VK_ESCAPE, none));
    assert!(app.key(VK_F, ctrl));
    app.paint();
    assert!(app.scene.locate(Action::NextMatch(true)).is_some());
    assert!(app.key(VK_ESCAPE, none));
    assert!(app.key(VK_B, ctrl));
    let size = app.session().unwrap().size;
    assert_eq!(app.layout.side, 0.);
    for key in [VK_ESCAPE, VK_RETURN] {
        assert!(app.key(VK_P, ctrl));
        for ch in "另一个".encode_utf16() {
            app.character(ch, false);
        }
        app.paint();
        assert_eq!(app.hit(pt(55., 17.)), Action::Text);
        let directory = app.scene.locate(Action::OpenDirectory).unwrap();
        assert!(directory.x >= app.sidebar_list().w);
        assert_eq!(app.hit(directory.mid()), Action::OpenDirectory);
        assert!(app.scene.locate(Action::Activate(other)).is_some());
        assert!(app.scene.locate(Action::Activate(original)).is_none());
        assert_eq!(app.session().unwrap().size, size);
        assert_eq!(app.sessions.len(), 1);
        assert!(app.key(key, none));
        app.paint();
        assert!(!app.ws.settings.sidebar);
        assert_eq!(app.layout.side, 0.);
        assert!(app.scene.locate(Action::Text).is_none());
    }
    assert_eq!(app.ws.active, other);
    assert_eq!(app.sessions.len(), 2);
    assert!(app.key(VK_D, both));
    assert!(app.key(VK_E, both));
    assert_eq!(app.layout.panes.len(), 3);
    assert_eq!(app.sessions.len(), 4);
}

#[test]
#[ignore = "requires WSL with Bash and the Windows Shell"]
fn wsl_directory_click_resolves_real_prompt_in_windows_shell() {
    use std::time::{Duration, Instant};

    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
    use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName};
    use windows::core::PCWSTR;

    use crate::input::Mods;
    let distro = Shell::installed()
        .into_iter()
        .find(|s| matches!(s, Shell::Wsl(_)))
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let win = Window::hidden();
    let folder = dir.path().join("目录 & [test]");
    std::fs::create_dir(&folder).unwrap();
    let windows = folder.to_str().unwrap();
    let mounted = format!(
        "/mnt/{}{}",
        windows[..1].to_ascii_lowercase(),
        windows[2..].replace('\\', "/")
    );
    let mut ws = Workspace::new(Shell::Cmd);
    ws.add_tab(ws.groups[0].id, distro.clone(), windows.into());
    let mut app = App::new(
        win.0 as isize,
        Store::open(dir.path().to_owned()).unwrap(),
        ws,
        vec![distro],
        (960, 620, 96),
    )
    .unwrap();
    for cwd in [mounted.as_str(), "/tmp"] {
        if cwd == "/tmp" {
            app.session().unwrap().type_input(" cd /tmp\r");
        }
        let start = Instant::now();
        while app.dir() != cwd {
            app.consume_output(app.active());
            assert!(
                start.elapsed() < Duration::from_secs(15),
                "expected {cwd:?} got {:?}",
                app.dir()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        app.paint();
        let at = app.scene.locate(Action::OpenDirectory).unwrap().mid();
        app.mouse_down(at, 0, false, Mods::default());
        app.mouse_up(at, 0, Mods::default());
        let started = Instant::now();
        let target = loop {
            if let Some(result) = app.take_folder() {
                break result.unwrap();
            }
            assert!(started.elapsed() < Duration::from_secs(8));
            std::thread::sleep(Duration::from_millis(10));
        };
        assert!(target.is_dir());
        if cwd == mounted {
            assert_eq!(target, folder);
        } else {
            assert!(target.ends_with("tmp"));
        }
        assert_eq!(app.ws.current().current().cwd, cwd);
        // Ask the actual Windows Shell to parse the target without showing an Explorer
        // window. The owned COM pointer is released before the matching uninitialize.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
            let item: windows::core::Result<IShellItem> =
                SHCreateItemFromParsingName(PCWSTR(wide(&target).as_ptr()), None);
            drop(item.unwrap());
            CoUninitialize();
        }
    }
    let id = app.active();
    app.session().unwrap().type_input(" echo /etc/hosts\r");
    let at = output_point(&mut app, id, "/etc/hosts");
    click_output(&mut app, at, Mods::mouse(8));
    let target = resolved_click(&mut app);
    assert!(target.is_file() && target.ends_with(r"etc\hosts"));
    assert_eq!(app.dir(), "/tmp");
    app.session().unwrap().type_input(" exit\r");
}

#[test]
fn delayed_directory_resolution_cannot_open_the_wrong_folder() {
    let dir = tempfile::tempdir().unwrap();
    let win = Window::hidden();
    let mut app = App::new(
        win.0 as isize,
        Store::open(dir.path().to_owned()).unwrap(),
        Workspace::new(Shell::Cmd),
        vec![Shell::Cmd],
        (960, 620, 96),
    )
    .unwrap();
    let (old, rx) = mpsc::channel();
    app.folder = Some(rx);
    app.on_timer(FOLDER_TIMEOUT);
    assert!(app.toast.as_ref().unwrap().contains("超时"));
    let (current, rx) = mpsc::channel();
    app.folder = Some(rx);
    assert!(old.send(Some(dir.path().join("old"))).is_err());
    assert_eq!(app.take_folder(), None);
    current.send(Some(dir.path().to_owned())).unwrap();
    assert_eq!(app.take_folder(), Some(Some(dir.path().to_owned())));
    assert_eq!(app.take_folder(), None);
}

#[test]
fn directory_picker_keeps_the_group_that_opened_its_menu() {
    let dir = tempfile::tempdir().unwrap();
    let win = Window::hidden();
    let mut ws = Workspace::new(Shell::Cmd);
    let other = ws.add_group("second".into());
    let mut app = App::new(
        win.0 as isize,
        Store::open(dir.path().into()).unwrap(),
        ws,
        vec![Shell::Cmd],
        (960, 620, 96),
    )
    .unwrap();
    app.menu_at(List::Group(other), pt(60., 120.));
    let action = app
        .menu
        .as_ref()
        .unwrap()
        .items
        .iter()
        .find(|e| matches!(e.action, Action::Open(List::Shells(_))))
        .unwrap()
        .action;
    app.act(action);
    let picker = app
        .menu
        .as_ref()
        .unwrap()
        .items
        .iter()
        .find_map(|e| match e.action {
            Action::Pick(p) => Some(p),
            _ => None,
        })
        .unwrap();
    assert_ne!(app.group(), other);
    app.picked(picker, dir.path().to_owned());
    assert_eq!(app.group(), other);
    assert_eq!(app.ws.groups[0].tabs.len(), 1);
    assert_eq!(app.ws.groups[1].tabs.len(), 1);
    assert_eq!(app.dir(), dir.path().to_string_lossy());
    app.shutdown();
}

#[test]
fn find_coalesces_keystrokes_and_enter_never_uses_an_old_selection() {
    let dir = tempfile::tempdir().unwrap();
    let win = Window::hidden();
    let mut app = App::new(
        win.0 as isize,
        Store::open(dir.path().into()).unwrap(),
        Workspace::new(Shell::Cmd),
        vec![Shell::Cmd],
        (960, 620, 96),
    )
    .unwrap();
    let id = app.active();
    app.sessions[&id].type_input("@echo LOOK-ONE LOOK-TWO\r");
    output_point(&mut app, id, "LOOK-ONE");
    app.edit(Field::Find);
    for ch in "LOOK".encode_utf16() {
        app.character(ch, false);
    }
    assert!(app.editor.as_ref().unwrap().find_pending);
    assert!(!app.sessions[&id].has_selection());
    app.on_timer(FIND);
    assert_eq!(app.sessions[&id].selected().as_deref(), Some("LOOK"));
    for ch in "-TWO".encode_utf16() {
        app.character(ch, false);
    }
    app.act(Action::NextMatch(true));
    assert_eq!(app.sessions[&id].selected().as_deref(), Some("LOOK-TWO"));
    assert!(!app.editor.as_ref().unwrap().find_pending);
    app.on_timer(FIND);
    assert_eq!(app.sessions[&id].selected().as_deref(), Some("LOOK-TWO"));
    app.dismiss();
    app.on_timer(FIND);
    app.shutdown();
}

#[test]
fn history_settings_survive_restart_without_starting_hidden_tabs() {
    let dir = tempfile::tempdir().unwrap();
    let win = Window::hidden();
    let mut ws = Workspace::new(Shell::Cmd);
    ws.add_tab(ws.groups[0].id, Shell::Cmd, String::new());
    let mut app = App::new(
        win.0 as isize,
        Store::open(dir.path().into()).unwrap(),
        ws,
        vec![Shell::Cmd],
        (680, 516, 96),
    )
    .unwrap();
    let id = app.active();
    app.sessions[&id].type_input("set MYSHELL_TEST=render\rrem READY");
    output_point(&mut app, id, "rem READY");
    app.act(Action::Page(Page::Terminal));
    for (list, choice) in [
        (List::History, Action::History(1000)),
        (List::Background, Action::Background(32)),
    ] {
        app.paint();
        let r = app.scene.locate(Action::Open(list)).unwrap();
        click_output(&mut app, r.mid(), crate::input::Mods::default());
        let r = app.scene.locate(choice).unwrap();
        click_output(&mut app, r.mid(), crate::input::Mods::default());
    }
    assert!(app.ws.settings.software_rendering);
    if Canvas::software_forced() {
        assert!(app.scene.locate(Action::SoftwareRendering(false)).is_none());
    } else {
        for software in [false, true, false] {
            let r = app
                .scene
                .locate(Action::SoftwareRendering(software))
                .unwrap();
            click_output(&mut app, r.mid(), crate::input::Mods::default());
            assert_eq!(app.ws.settings.software_rendering, software);
        }
    }
    app.sessions[&id].type_input("\r@echo ALIVE-%MYSHELL_TEST%\r");
    output_point(&mut app, id, "ALIVE-render");
    assert_eq!(app.sessions.len(), 1);
    app.save().unwrap();
    app.shutdown();
    let mut store = Store::open(dir.path().into()).unwrap();
    let (ws, _) = store.restore().unwrap().unwrap();
    assert_eq!(ws.settings.history_lines, 1000);
    assert_eq!(ws.settings.background_mib, 32);
    assert_eq!(ws.settings.software_rendering, Canvas::software_forced());
}

#[test]
fn returning_from_background_restores_history_allowance_before_narrowing() {
    let tmp = tempfile::tempdir().unwrap();
    let win = Window::hidden();
    let mut ws = Workspace::new(Shell::Cmd);
    ws.settings.background_mib = 32;
    let tab = ws.active;
    let mut app = App::new(
        win.0 as isize,
        Store::open(tmp.path().into()).unwrap(),
        ws,
        vec![Shell::Cmd],
        (1560, 620, 96),
    )
    .unwrap();
    let id = app.active();
    app.sessions[&id].type_input(format!(
        "for /l %i in (1,1,180) do @echo {}-%i\rrem LOGGED",
        "x".repeat(95)
    ));
    output_point(&mut app, id, "LOGGED");
    app.act(Action::New(app.group()));
    // Simulate a small share without having to launch dozens of panes.
    app.sessions[&id].set_history_limit(100);
    assert_eq!(app.sessions[&id].frame().history, 100);
    app.resize(720, 620, 96, false);
    app.act(Action::Activate(tab));
    assert!(app.sessions[&id].frame().history > 150);
    app.shutdown();
}

#[test]
fn late_profile_discovery_updates_choices_without_replacing_the_workspace() {
    let tmp = tempfile::tempdir().unwrap();
    let win = Window::hidden();
    let mut app = App::new(
        win.0 as isize,
        Store::open(tmp.path().into()).unwrap(),
        Workspace::new(Shell::Cmd),
        vec![Shell::Cmd],
        (960, 620, 96),
    )
    .unwrap();
    let (tx, rx) = mpsc::channel();
    app.pending_profiles = Some(rx);
    let id = app.active();
    app.menu_at(List::Shells(Choice::Default), pt(30., 60.));
    assert!(app.pending_profiles.is_some());
    tx.send(vec![Shell::Pwsh, Shell::Cmd]).unwrap();
    app.menu_at(List::Shells(Choice::Default), pt(30., 60.));
    assert_eq!(app.profiles, [Shell::Pwsh, Shell::Cmd]);
    assert!(app.pending_profiles.is_none());
    assert_eq!(app.ws.settings.shell, Shell::Cmd);
    assert_eq!(app.active(), id);
    assert_eq!(app.sessions.len(), 1);
    app.shutdown();
}

#[test]
fn queued_cmd_builtin_cannot_skip_the_window_exit_confirmation() {
    let tmp = tempfile::tempdir().unwrap();
    let win = Window::hidden();
    let mut app = App::new(
        win.0 as isize,
        Store::open(tmp.path().into()).unwrap(),
        Workspace::new(Shell::Cmd),
        vec![Shell::Cmd],
        (960, 620, 96),
    )
    .unwrap();
    let id = app.active();
    output_point(&mut app, id, "> ");
    app.sessions[&id].paste("@echo done\nset /p check=WAIT-\nREADY");
    output_point(&mut app, id, "WAIT-READY");
    assert!(app.confirm_quit());
    app.dismiss();
    app.sessions[&id].type_input("\r@echo CONFIRMED-%check%\rrem COMPLETE");
    output_point(&mut app, id, "CONFIRMED-READY");
    output_point(&mut app, id, "rem COMPLETE");
    assert!(!app.confirm_quit());
    app.shutdown();
}

/// Wait for real ConPTY cells without consuming any UI notifications.
fn wait_for_fragment(session: &Session, needle: &str) -> (usize, usize) {
    use std::time::{Duration, Instant};
    let since = Instant::now();
    assert!(needle.is_ascii());
    loop {
        let frame = session.frame();
        if let Some(i) = frame
            .cells
            .windows(needle.len())
            .rposition(|slice| slice.iter().map(|c| c.c).eq(needle.chars()))
        {
            return (i, frame.cols);
        }
        assert!(
            since.elapsed() < Duration::from_secs(12),
            "missing {needle}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Wide characters before the fragment occupy two cells, as in hit testing.
fn fragment_point(app: &App, id: Id, needle: &str) -> Pt {
    let (i, cols) = wait_for_fragment(&app.sessions[&id], needle);
    let area = app.layout.pane(id).unwrap();
    let i = i + 1;
    pt(
        area.grid.x + area.cell.x * ((i % cols) as f32 + 0.4),
        area.grid.y + area.cell.y * ((i / cols) as f32 + 0.5),
    )
}

fn output_point(app: &mut App, id: Id, needle: &str) -> Pt {
    let at = fragment_point(app, id, needle);
    app.consume_output(id);
    app.paint();
    at
}

fn click_output(app: &mut App, at: Pt, mods: crate::input::Mods) {
    app.mouse_move(at, mods);
    app.mouse_down(at, 0, false, mods);
    app.mouse_up(at, 0, mods);
    app.paint();
}

fn resolved_click(app: &mut App) -> PathBuf {
    use std::time::{Duration, Instant};
    let since = Instant::now();
    loop {
        if let Some(result) = app.take_folder() {
            return result.expect("unresolved path");
        }
        assert!(since.elapsed() < Duration::from_secs(8));
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn ctrl_click_uses_real_urls_and_keeps_selection_drag_cancel_and_copy_menu() {
    use crate::input::Mods;
    let temp = tempfile::tempdir().unwrap();
    let win = Window::hidden();
    let mut app = App::new(
        win.0 as isize,
        Store::open(temp.path().to_owned()).unwrap(),
        Workspace::new(Shell::Cmd),
        vec![Shell::Cmd],
        (1440, 930, 144),
    )
    .unwrap();
    let id = app.active();
    let ctrl = Mods::mouse(8);
    let plain = Mods::default();
    let first = "http://127.0.0.1:8090/";
    let second = "http://192.168.3.30:8090/";
    // A STATIC test window receives the deferred request, but never launches
    // a browser or attempts any connection to the printed sample addresses.
    app.session().unwrap().type_input(format!(
        "@echo 访问地址  {first} （本机）\r@echo 局域网 {second} （局域网）\r"
    ));
    let right = output_point(&mut app, id, second);
    let at = output_point(&mut app, id, first);
    app.mouse_move(at, plain);
    assert!(app.navigation.hover.is_none());
    let normal = pixels(&app);
    app.modifiers(ctrl);
    app.paint();
    assert_eq!(
        app.navigation.hover.as_ref().unwrap().link.target.text(),
        first
    );
    let highlighted = pixels(&app);
    assert_ne!(normal, highlighted);
    assert!(app.scene.locate(Action::OpenDirectory).is_none());
    app.modifiers(plain);
    app.paint();
    assert!(app.navigation.hover.is_none());
    assert!(app.scene.locate(Action::OpenDirectory).is_some());
    click_output(&mut app, at, plain);
    assert!(app.web_target.is_none());
    for (pos, url) in [(at, first), (right, second)] {
        click_output(&mut app, pos, ctrl);
        assert_eq!(app.web_target.take().as_deref(), Some(url));
        assert!(!app.session().unwrap().has_selection());
    }
    app.mouse_down(at, 0, false, ctrl);
    app.modifiers(plain);
    app.mouse_up(at, 0, plain);
    assert!(app.web_target.is_none());
    app.mouse_down(at, 0, false, ctrl);
    app.mouse_up(right, 0, ctrl);
    assert!(app.web_target.is_none());
    let end = pt(at.x + app.layout.pane(id).unwrap().cell.x * 6., at.y);
    app.mouse_down(at, 0, false, ctrl);
    app.mouse_move(end, ctrl);
    app.mouse_up(end, 0, ctrl);
    assert!(app.web_target.is_none());
    assert!(app.session().unwrap().has_selection());
    app.session().unwrap().deselect();
    app.mouse_down(at, 2, false, plain);
    let menu = &app.menu.as_ref().unwrap().items;
    assert_eq!(menu[0].action, Action::OpenLink);
    assert_eq!(menu[1].action, Action::CopyLink);
    app.act(Action::OpenLink);
    assert_eq!(app.web_target.take().as_deref(), Some(first));
    let blank = pt(app.layout.pane(id).unwrap().grid.x - 2., at.y);
    click_output(&mut app, blank, ctrl);
    assert!(app.web_target.is_none());
    assert!(app.navigation.hover.is_none());
    app.shutdown();
}

#[test]
fn ctrl_click_relative_paths_in_a_background_split_use_its_own_directory() {
    use crate::input::Mods;
    let temp = tempfile::tempdir().unwrap();
    let left = temp.path().join("左侧 project");
    let right = temp.path().join("另一目录");
    let folder = left.join(r"cmd\lq-fileserver");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::create_dir_all(&right).unwrap();
    let config = left.join("config.toml");
    std::fs::write(&config, "# test").unwrap();
    let win = Window::hidden();
    let mut ws = Workspace::new(Shell::Cmd);
    ws.add_tab(ws.groups[0].id, Shell::Cmd, left.to_str().unwrap().into());
    let original = ws.current().focus;
    assert!(ws.split(Axis::Right, None));
    let active = ws.current().focus;
    if let Some(Node::Leaf(p)) = ws.current_mut().root.node_mut(active) {
        p.cwd = right.to_str().unwrap().into();
    }
    let mut app = App::new(
        win.0 as isize,
        Store::open(temp.path().to_owned()).unwrap(),
        ws,
        vec![Shell::Cmd],
        (1320, 720, 96),
    )
    .unwrap();
    let ctrl = Mods::mouse(8);
    app.sessions[&original].type_input("@echo config.toml\r@echo .\\cmd\\lq-fileserver\\\r");
    let folder_at = output_point(&mut app, original, ".\\cmd\\lq-fileserver\\");
    let file_at = output_point(&mut app, original, "config.toml");
    assert_eq!(app.active(), active);
    click_output(&mut app, file_at, ctrl);
    assert_eq!(app.active(), original);
    assert_eq!(resolved_click(&mut app), config);
    click_output(&mut app, folder_at, ctrl);
    assert_eq!(resolved_click(&mut app), folder);
    assert_eq!(app.ws.current().current().cwd, left.to_str().unwrap());
    assert!(app.web_target.is_none());
    app.shutdown();
}

#[test]
fn ctrl_click_build_output_resolves_exact_files_and_excludes_annotations() {
    use crate::input::Mods;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("中文 build artifacts");
    std::fs::create_dir(&dir).unwrap();
    let file = dir.join("My Tool.zip");
    std::fs::write(&file, b"test").unwrap();
    let win = Window::hidden();
    let mut ws = Workspace::new(Shell::Cmd);
    ws.add_tab(
        ws.groups[0].id,
        Shell::Cmd,
        temp.path().to_str().unwrap().into(),
    );
    let mut app = App::new(
        win.0 as isize,
        Store::open(temp.path().into()).unwrap(),
        ws,
        vec![Shell::Cmd],
        (820, 690, 96),
    )
    .unwrap();
    let id = app.active();
    let ctrl = Mods::mouse(8);
    let relative = r".\中文 build artifacts\My Tool.zip";
    // The path spans multiple terminal rows. Wait for the final command to
    // avoid sampling a partly echoed line and keep Explorer out of the test.
    app.sessions[&id].type_input(format!(
        "@echo created {} (2.8 MiB)\r@echo folder {} 512 KB\r@echo {relative}:12:7: warning\rrem LINKS_READY",
        file.display(), dir.display()
    ));
    output_point(&mut app, id, "LINKS_READY");
    for (needle, expected, path) in [
        ("Tool.zip (", file.to_str().unwrap(), &file),
        ("artifacts 512", dir.to_str().unwrap(), &dir),
        ("Tool.zip:12", relative, &file),
    ] {
        let at = output_point(&mut app, id, needle);
        app.mouse_move(at, ctrl);
        let link = &app.navigation.hover.as_ref().unwrap().link;
        assert!(
            link.target.text() == expected || link.wrapped_path.as_deref() == Some(expected),
            "unexpected candidates for {expected:?}: {link:?}"
        );
        click_output(&mut app, at, ctrl);
        assert_eq!(&resolved_click(&mut app), path);
    }
    for extra in ["2.8 MiB", "512 KB", "12:7: warning"] {
        let at = output_point(&mut app, id, extra);
        app.mouse_move(at, ctrl);
        assert!(app.navigation.hover.is_none(), "{extra}");
    }
    // With no UI pump since "cd", a click must see the new prompt and
    // the complete name in CMD's final column (not just "Tool.zip").
    app.sessions[&id]
        .type_input("\rcd \"中文 build artifacts\"\rdir /-c \"My Tool.zip\"\rrem DIR_READY");
    wait_for_fragment(&app.sessions[&id], "DIR_READY");
    let at = fragment_point(&app, id, "Tool.zip");
    click_output(&mut app, at, ctrl);
    assert_eq!(resolved_click(&mut app), file);
    app.shutdown();
}

#[test]
fn ctrl_click_prefers_a_real_space_over_a_possible_wide_character_wrap() {
    use crate::input::Mods;

    let temp = tempfile::tempdir().unwrap();
    let compact = temp.path().join("中文 build.zip");
    let spaced = temp.path().join("中 文 build.zip");
    std::fs::write(&compact, b"compact").unwrap();
    let win = Window::hidden();
    let mut ws = Workspace::new(Shell::Cmd);
    ws.add_tab(
        ws.groups[0].id,
        Shell::Cmd,
        temp.path().to_str().unwrap().into(),
    );
    let mut app = App::new(
        win.0 as isize,
        Store::open(temp.path().into()).unwrap(),
        ws,
        vec![Shell::Cmd],
        (820, 690, 96),
    )
    .unwrap();
    let id = app.active();
    let ctrl = Mods::mouse(8);
    // Leave exactly one column after ".\中". ConPTY can emit the same
    // wrapped text for both filenames, independent of the temp path length.
    let cols = app.layout.pane(id).unwrap().size.cols as usize;
    let prefix = "x".repeat(cols - 6);
    for (i, name, expected) in [(0, "中文", &compact), (1, "中 文", &spaced)] {
        if i == 1 {
            std::fs::write(&spaced, b"spaced").unwrap();
        }
        let ready = format!("WRAP_READY_{i}");
        app.sessions[&id].type_input(format!(
            "\r@echo {prefix} .\\{name} build.zip (2 MB)\rrem {ready}"
        ));
        output_point(&mut app, id, &ready);
        let at = output_point(&mut app, id, "build.zip (");
        app.mouse_move(at, ctrl);
        let link = &app.navigation.hover.as_ref().unwrap().link;
        if i == 1 {
            assert_eq!(link.target.text(), r".\中 文 build.zip");
        }
        click_output(&mut app, at, ctrl);
        assert_eq!(&resolved_click(&mut app), expected);
    }
    app.shutdown();
}

#[test]
fn leaving_during_selection_rearms_tracking_and_preserves_half_cell_edges() {
    use crate::input::Mods;
    let dir = tempfile::tempdir().unwrap();
    let win = Window::hidden();
    let mut app = App::new(
        win.0 as isize,
        Store::open(dir.path().into()).unwrap(),
        Workspace::new(Shell::Cmd),
        vec![Shell::Cmd],
        (960, 620, 96),
    )
    .unwrap();
    let id = app.active();
    app.sessions[&id].type_input("@echo abc.txt\rrem DRAG_READY");
    output_point(&mut app, id, "DRAG_READY");
    let b = output_point(&mut app, id, "abc.txt");
    let area = app.layout.pane(id).unwrap();
    let a = pt(b.x - area.cell.x, b.y);
    let ctrl = Mods::mouse(8);
    let plain = Mods::default();
    app.mouse_move(a, ctrl);
    assert!(app.navigation.hover.is_some());
    app.mouse_move(pt(area.grid.x - 1., a.y), ctrl);
    assert!(app.navigation.hover.is_none());
    app.mouse_move(a, ctrl);
    assert!(app.navigation.hover.is_some());
    app.mouse_down(a, 0, false, plain);
    app.leave();
    assert!(!app.tracking_leave);
    app.mouse_move(b, plain);
    assert!(app.tracking_leave);
    assert_eq!(app.sessions[&id].selected().as_deref(), Some("a"));
    let right = pt(b.x + area.cell.x * 0.4, b.y);
    app.mouse_move(right, plain);
    assert_eq!(app.sessions[&id].selected().as_deref(), Some("ab"));
    app.mouse_up(right, 0, plain);
    app.shutdown();
}

#[test]
fn exit_before_the_next_paint_allows_close_or_enter_to_restart() {
    use std::time::{Duration, Instant};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_RETURN;
    let dir = tempfile::tempdir().unwrap();
    let win = Window::hidden();
    let mut app = App::new(
        win.0 as isize,
        Store::open(dir.path().into()).unwrap(),
        Workspace::new(Shell::Cmd),
        vec![Shell::Cmd],
        (960, 620, 96),
    )
    .unwrap();
    let id = app.active();
    let tab = app.ws.active;
    output_point(&mut app, id, "> ");
    app.act(Action::New(app.group()));
    app.sessions[&id].type_input("exit\r");
    let since = Instant::now();
    while !app.workers[0].is_finished() {
        assert!(since.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(10));
    }
    app.output(id);
    assert!(!app.sessions[&id].status.ended());
    assert!(app.confirm_close(Action::CloseTab(tab)).is_none());
    app.act(Action::Activate(tab));
    assert!(app.key(VK_RETURN, crate::input::Mods::default()));
    assert!(app.confirm.is_none());
    app.sessions[&id].type_input("@echo RESTARTED\r");
    output_point(&mut app, id, "RESTARTED");
    app.shutdown();
}

#[test]
fn duplicating_a_background_tab_uses_the_last_prompt_before_repaint() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("new folder");
    std::fs::create_dir(&target).unwrap();
    let win = Window::hidden();
    let mut ws = Workspace::new(Shell::Cmd);
    let other = ws.active;
    let source = ws.add_tab(
        ws.groups[0].id,
        Shell::Cmd,
        dir.path().to_str().unwrap().into(),
    );
    let id = ws.current().focus;
    let mut app = App::new(
        win.0 as isize,
        Store::open(dir.path().into()).unwrap(),
        ws,
        vec![Shell::Cmd],
        (960, 620, 96),
    )
    .unwrap();
    output_point(&mut app, id, "> ");
    app.act(Action::Activate(other));
    app.sessions[&id].type_input("cd new folder\rrem CWD_READY");
    // Wait for the new prompt without pumping the pending WM_OUTPUT.
    wait_for_fragment(&app.sessions[&id], "CWD_READY");
    app.output(id);
    assert!(!app.fast_repaint);
    assert_ne!(
        app.ws.tab(source).unwrap().current().cwd,
        target.to_str().unwrap()
    );
    app.act(Action::Duplicate(source));
    assert_eq!(app.dir(), target.to_str().unwrap());
    assert!(app.sessions[&id].unread);
    app.sessions.get_mut(&id).unwrap().unread = false;
    app.on_timer(REPAINT);
    assert!(!app.sessions[&id].unread, "an empty batch cannot be unread");
    app.shutdown();
}

#[test]
fn first_foreground_echo_after_idle_consumes_the_prompt_without_a_timer() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("sub");
    std::fs::create_dir(&target).unwrap();
    let mut ws = Workspace::new(Shell::Cmd);
    ws.add_tab(
        ws.groups[0].id,
        Shell::Cmd,
        dir.path().to_str().unwrap().into(),
    );
    let win = Window::hidden();
    let mut app = App::new(
        win.0 as isize,
        Store::open(dir.path().into()).unwrap(),
        ws,
        vec![Shell::Cmd],
        (960, 620, 96),
    )
    .unwrap();
    let id = app.active();
    output_point(&mut app, id, "> ");
    app.sessions[&id].type_input("cd sub\rrem FIRST-ECHO");
    wait_for_fragment(&app.sessions[&id], "FIRST-ECHO");
    app.next_echo = None;
    app.output(id);
    assert_eq!(app.dir(), target.to_str().unwrap());
    assert!(app.next_echo.unwrap() <= Instant::now());
    assert!(app.pending_output.is_empty());
    assert!(!app.fast_repaint);
    // Consuming a stray notification without new PTY data does not claim
    // the next immediate echo, even if another key was just submitted.
    app.next_echo = None;
    app.output(id);
    assert!(app.next_echo.is_none());
    app.shutdown();
}

#[test]
fn background_output_yields_to_visible_panes_and_to_restore() {
    let dir = tempfile::tempdir().unwrap();
    let win = Window::hidden();
    let mut ws = Workspace::new(Shell::Cmd);
    let first = ws.active;
    let old = ws.current().focus;
    let second = ws.add_tab(ws.groups[0].id, Shell::Cmd, String::new());
    let new = ws.current().focus;
    ws.active = first;
    let mut app = App::new(
        win.0 as isize,
        Store::open(dir.path().into()).unwrap(),
        ws,
        vec![Shell::Cmd],
        (960, 620, 96),
    )
    .unwrap();
    app.act(Action::Activate(second));
    app.output(Id::MAX);
    assert!(app.pending_output.is_empty());
    app.output(old);
    assert!(!app.fast_repaint);
    // Model a burst within one frame and an early consume (e.g. Ctrl-click).
    app.next_echo = Some(Instant::now() + std::time::Duration::from_secs(1));
    app.output(new);
    assert!(app.fast_repaint);
    app.consume_output(new);
    app.output(new);
    assert_eq!(app.pending_output, [old, new]);
    app.on_timer(REPAINT);
    assert!(!app.fast_repaint);
    app.output(old);
    app.act(Action::Activate(first));
    assert!(app.fast_repaint);
    app.on_timer(REPAINT);
    app.minimize();
    app.output(old);
    assert!(!app.fast_repaint);
    app.scene.caret = Some((pt(10., 20.), 18.));
    app.resize(1440, 930, 144, false);
    assert!(app.fast_repaint);
    assert!(app.scene.caret.is_none());
    app.on_timer(REPAINT);
    assert!(app.pending_output.is_empty());
    app.shutdown();
}

#[test]
fn shrinking_a_pane_shows_a_grabbable_scrollbar_without_hover() {
    use crate::input::Mods;
    use crate::layout::RESIZE_BORDER;

    let temp = tempfile::tempdir().unwrap();
    let win = Window::hidden();
    let mut app = App::new(
        win.0 as isize,
        Store::open(temp.path().to_owned()).unwrap(),
        Workspace::new(Shell::Cmd),
        vec![Shell::Cmd],
        (960, 940, 96),
    )
    .unwrap();
    let id = app.active();
    app.sessions[&id].type_input("for /l %i in (101,1,130) do @echo LINE-%i\r");
    output_point(&mut app, id, "LINE-130");
    app.resize(960, 516, 96, false);
    app.paint();
    let pane = app.layout.pane(id).unwrap();
    let bar = app.scene.bars[&id];
    assert_eq!(app.sessions[&id].frame().offset, 0);
    assert_eq!(app.hover, Action::None);
    assert!(bar.track.x >= pane.grid.right());
    assert!(bar.track.right() <= pane.bounds.right() - RESIZE_BORDER);
    let data = pixels(&app);
    let sample = |p: Pt| data[p.y as usize * 960 + p.x as usize] & 0xffffff;
    assert_ne!(sample(bar.thumb.mid()), app.palette.paper);
    assert_ne!(
        sample(bar.thumb.mid()),
        sample(pt(bar.track.mid().x, bar.track.y + 4.))
    );

    let mods = Mods::default();
    let grab = pt(bar.track.x + 1., bar.thumb.y + 8.);
    let thumb_pixel = bar.thumb.mid().y as usize * 960 + bar.thumb.mid().x as usize;
    app.on_timer(HIDE_SCROLLBAR);
    app.paint();
    assert_eq!(pixels(&app)[thumb_pixel] & 0xffffff, app.palette.paper);
    assert_eq!(app.hit(grab), Action::Scroll(id));
    app.mouse_move(grab, mods);
    app.paint();
    assert_ne!(pixels(&app)[thumb_pixel] & 0xffffff, app.palette.paper);
    // Windows can post another WM_MOUSEMOVE without a change in position.
    // A stationary pointer over the track should not keep the thumb visible.
    app.on_timer(HIDE_SCROLLBAR);
    app.mouse_move(grab, mods);
    app.paint();
    assert_eq!(pixels(&app)[thumb_pixel] & 0xffffff, app.palette.paper);
    let grab = pt(grab.x, grab.y + 1.);
    app.mouse_move(grab, mods);
    app.paint();
    assert_ne!(pixels(&app)[thumb_pixel] & 0xffffff, app.palette.paper);
    app.mouse_down(grab, 0, false, mods);
    app.mouse_move(pt(pane.grid.mid().x, grab.y), mods);
    assert_eq!(app.hover, Action::Focus(id));
    app.on_timer(HIDE_SCROLLBAR);
    app.paint();
    assert_ne!(pixels(&app)[thumb_pixel] & 0xffffff, app.palette.paper);
    assert_eq!(app.sessions[&id].frame().offset, 0);
    let top = pt(grab.x, bar.track.y);
    app.mouse_move(top, mods);
    app.mouse_up(top, 0, mods);
    app.paint();
    let frame = app.sessions[&id].frame();
    assert_eq!(frame.offset, frame.history);
    assert!(
        frame
            .cells
            .iter()
            .map(|c| c.c)
            .collect::<String>()
            .contains("LINE-101")
    );
    app.on_timer(HIDE_SCROLLBAR);
    app.paint();
    let idle = pixels(&app);
    let x = bar.thumb.mid().x as usize;
    assert!((50..480).all(|y| idle[y * 960 + x] & 0xffffff == app.palette.paper));
    app.wheel(pane.grid.mid(), -120, mods);
    app.paint();
    assert_ne!(pixels(&app)[thumb_pixel] & 0xffffff, app.palette.paper);
    assert_eq!(app.sessions[&id].frame().offset, frame.history - 3);
    app.resize(960, 940, 96, false);
    app.sessions[&id].type_input("rem RESTORED");
    output_point(&mut app, id, "RESTORED");
    let restored = app.sessions[&id].frame();
    assert_eq!((restored.history, restored.offset), (0, 0));
    assert!(!app.scene.bars.contains_key(&id));
    assert_ne!(app.hover, Action::Scroll(id));
    let text = restored.cells.iter().map(|c| c.c).collect::<String>();
    assert!(text.contains("LINE-101") && text.contains("LINE-130"));
    app.shutdown();
}

#[test]
fn a_resize_drag_reflows_the_terminal_on_pause_and_release() {
    let tmp = tempfile::tempdir().unwrap();
    let win = Window::hidden();
    let mut app = App::new(
        win.0 as isize,
        Store::open(tmp.path().to_owned()).unwrap(),
        Workspace::new(Shell::Cmd),
        vec![Shell::Cmd],
        (1360, 920, 96),
    )
    .unwrap();
    let id = app.active();
    // Wait for the prompt after the numbered lines, then submit commands
    // immediately after each size change while ConPTY is repainting.
    app.sessions[&id].type_input("for /l %i in (101,1,140) do @echo CHECK-%i\rrem IDLE");
    output_point(&mut app, id, "IDLE");
    let original = app.sessions[&id].size;
    app.set_sizing(true);
    for i in (0..20).rev() {
        app.resize(720 + 32 * i, 520 + 20 * i, 96, false);
        app.paint();
        assert_eq!(app.sessions[&id].size, original);
    }
    app.on_timer(RESIZE);
    let small = app.layout.pane(id).unwrap().size;
    assert_eq!(app.sessions[&id].size, small);
    assert!(small.rows < original.rows);
    app.sessions[&id].type_input("\rfor %i in (SMALL) do @echo SIZE-%i\r");
    output_point(&mut app, id, "SIZE-SMALL");
    for i in 1..=20 {
        app.resize(720 + 32 * i, 520 + 20 * i, 96, false);
        assert_eq!(app.sessions[&id].size, small);
    }
    app.set_sizing(false);
    std::thread::sleep(std::time::Duration::from_millis(RESIZE_RELEASE_MS.into()));
    app.on_timer(RESIZE);
    assert_eq!(app.sessions[&id].size, original);
    app.sessions[&id].type_input("for %i in (LARGE) do @echo SIZE-%i\r");
    output_point(&mut app, id, "SIZE-LARGE");
    app.sessions[&id].select_all();
    let all = app.sessions[&id].selected().unwrap();
    let rows: Vec<_> = all.lines().filter(|s| s.starts_with("CHECK-")).collect();
    let expected: Vec<_> = (101..=140).map(|i| format!("CHECK-{i}")).collect();
    assert_eq!(rows, expected);
    app.shutdown();
}

#[test]
fn scrollbar_and_scroll_limits_follow_real_cmd_history() {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_HOME;

    use crate::input::Mods;
    let tmp = tempfile::tempdir().unwrap();
    let win = Window::hidden();
    let mut app = App::new(
        win.0 as isize,
        Store::open(tmp.path().to_owned()).unwrap(),
        Workspace::new(Shell::Cmd),
        vec![Shell::Cmd],
        (960, 620, 96),
    )
    .unwrap();
    let id = app.active();
    let plain = Mods::default();
    let shift = Mods {
        shift: true,
        ..plain
    };
    output_point(&mut app, id, "> ");
    let mid = app.layout.pane(id).unwrap().grid.mid();
    let fresh = app.sessions[&id].frame();
    assert_eq!(fresh.history, 0);
    assert!(!app.scene.bars.contains_key(&id));
    assert!(app.scene.locate(Action::Scroll(id)).is_none());
    app.wheel(mid, 120, plain);
    assert_eq!(app.sessions[&id].frame().offset, 0);
    assert!(app.key(VK_HOME, shift));
    assert_eq!(app.sessions[&id].frame().offset, 0);

    app.sessions[&id].type_input("for /l %i in (101,1,150) do @echo ROW-%i\rrem ROWS_DONE");
    output_point(&mut app, id, "ROWS_DONE");
    let track = app.scene.bars[&id].track.mid();
    assert_eq!(app.hit(track), Action::Scroll(id));
    assert!(app.key(VK_HOME, shift));
    app.paint();
    let top = app.sessions[&id].frame();
    assert_eq!(top.offset, top.history);
    // The banner must start at the top, with no synthetic blank row above it.
    let banner = &fresh.cells[..fresh.cols];
    assert!(banner.iter().any(|c| !c.c.is_whitespace()));
    assert_eq!(&top.cells[..top.cols], banner);

    app.mouse_down(mid, 2, false, plain);
    app.paint();
    let clear = app.scene.locate(Action::ClearHistory).unwrap().mid();
    click_output(&mut app, clear, plain);
    let cleared = app.sessions[&id].frame();
    assert_eq!((cleared.history, cleared.offset), (0, 0));
    assert!(!app.scene.bars.contains_key(&id));
    assert_eq!(app.hit(track), Action::Focus(id));
    app.shutdown();
}

#[test]
fn wrapping_in_an_unfilled_cmd_window_does_not_copy_the_banner_into_history() {
    let tmp = tempfile::tempdir().unwrap();
    let win = Window::hidden();
    let mut app = App::new(
        win.0 as isize,
        Store::open(tmp.path().to_owned()).unwrap(),
        Workspace::new(Shell::Cmd),
        vec![Shell::Cmd],
        (1360, 920, 96),
    )
    .unwrap();
    let id = app.active();
    app.sessions[&id].type_input("echo ABCDEFGHIJKLMNOPQRSTUVWXYZ-abcdefghijklmnopqrstuvwxyz-1234567890-1234567890\rrem IDLE");
    output_point(&mut app, id, "IDLE");
    for (w, marker) in [(720, "A"), (690, "AB"), (1360, "ABC")] {
        app.resize(w, 920, 96, false);
        app.sessions[&id].type_input(&marker[marker.len() - 1..]);
        output_point(&mut app, id, &format!("IDLE{marker}"));
        let f = app.sessions[&id].frame();
        assert_eq!((f.history, f.offset), (0, 0));
        assert!(!app.scene.bars.contains_key(&id));
        let text: String = f.cells.iter().map(|cell| cell.c).collect();
        assert_eq!(text.matches("Microsoft Windows").count(), 1);
        assert_eq!(text.matches("ABCDEFGHIJKLMNOPQRSTUVWXYZ-").count(), 2);
    }
    app.shutdown();
}

#[test]
fn restoring_a_wide_cmd_viewport_reveals_the_entire_wrapped_log() {
    let tmp = tempfile::tempdir().unwrap();
    let mut log = String::from("START-OF-LOG\r\n");
    for row in 101..=130 {
        log.push_str(&format!(
            "ROW-{row} 15:19:47.201 INFO 服务启动 多账号终端日志  mode=hybrid address=http://127.0.0.1:8080 route=/server/api/{row}\r\n"
        ));
    }
    log.push_str("END-OF-LOG\r\n");
    std::fs::write(tmp.path().join("log.txt"), &log).unwrap();
    let win = Window::hidden();
    let mut ws = Workspace::new(Shell::Cmd);
    ws.add_tab(
        ws.groups[0].id,
        Shell::Cmd,
        tmp.path().to_str().unwrap().into(),
    );
    let mut app = App::new(
        win.0 as isize,
        Store::open(tmp.path().to_owned()).unwrap(),
        ws,
        vec![Shell::Cmd],
        (1920, 1080, 96),
    )
    .unwrap();
    let id = app.active();
    app.sessions[&id]
        .type_input("@chcp 65001 >nul\r@prompt LOG-PROMPT$G$S\r@type log.txt\rrem LOG-IDLE");
    let mut marker = String::from("LOG-IDLE");
    output_point(&mut app, id, &marker);
    // Compare only visible cells, ignoring padding and wide character spacers.
    log.retain(|c| !c.is_whitespace());
    for (w, h) in [(900, 1080), (900, 850), (720, 516)] {
        // Include widening while simultaneously reducing the height.
        for (width, height) in [(w, h), (1920, 850), (1920, 1080)] {
            app.resize(width, height, 96, width == 1920 && height == 1080);
            // A new character on the pending command confirms ConPTY repainted.
            marker.push('x');
            app.sessions[&id].type_input("x");
            output_point(&mut app, id, &marker);
            let frame = app.sessions[&id].frame();
            if width == w {
                assert!(frame.history > 0);
                assert!(app.scene.bars.contains_key(&id));
                continue;
            }
            assert_eq!((frame.history, frame.offset), (0, 0), "after {w}x{h}");
            assert!(!app.scene.bars.contains_key(&id));
            assert!(app.scene.locate(Action::Scroll(id)).is_none());
            let mut text: String = frame.cells.iter().map(|cell| cell.c).collect();
            assert!(text.contains("LOG-PROMPT> @type log.txt"));
            text.retain(|c| !c.is_whitespace());
            assert!(text.contains(&log), "incomplete log after {w}x{h}");
            assert_eq!(text.matches("ROW-").count(), 30);
        }
    }
    app.shutdown();
}

#[test]
fn quit_checks_background_splits_and_escape_keeps_the_command_running() {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;

    let tmp = tempfile::tempdir().unwrap();
    let win = Window::hidden();
    let mut ws = Workspace::new(Shell::Cmd);
    let tab = ws.active;
    let id = ws.current().focus;
    assert!(ws.split(Axis::Down, None));
    let idle = ws.current().focus;
    let mut app = App::new(
        win.0 as isize,
        Store::open(tmp.path().to_owned()).unwrap(),
        ws,
        vec![Shell::Cmd],
        (960, 620, 96),
    )
    .unwrap();
    output_point(&mut app, id, "> ");
    assert!(!app.confirm_quit());

    let other = app.ws.add_group("另一个分组".into());
    app.perform(Action::New(other));
    app.perform(Action::ToggleGroup(app.ws.group_of(tab)));
    assert!(app.ws.groups[0].collapsed);
    assert_ne!(app.ws.active, tab);
    // Only the built-in's prompt and its pending input form this full marker.
    // The exit list also needs the new directory before the background timer.
    app.sessions[&id].type_input(format!(
        "cd /d \"{}\"\rset /p MYSHELL_WAIT=WAIT-\rREADY",
        tmp.path().display()
    ));
    wait_for_fragment(&app.sessions[&id], "WAIT-READY");
    app.output(id);
    assert!(app.confirm_quit());
    let confirm = app.confirm.as_ref().unwrap();
    assert_eq!(
        confirm.tasks.as_ref().unwrap().rows[0].directory,
        tmp.path().to_string_lossy()
    );
    assert_eq!(confirm.action, Action::Quit);
    assert_eq!(confirm.button, "仍然退出");
    assert!(app.key(VK_ESCAPE, crate::input::Mods::default()));
    assert!(app.confirm.is_none());

    assert!(app.confirm_quit());
    app.paint();
    let row = app.scene.locate(Action::JumpToTask(id)).unwrap();
    for pane in [idle, app.active()] {
        assert!(app.scene.locate(Action::JumpToTask(pane)).is_none());
    }
    click_output(&mut app, row.mid(), crate::input::Mods::default());
    assert!(app.confirm.is_none());
    assert_eq!(app.ws.active, tab);
    assert_eq!(app.active(), id);
    assert!(!app.ws.groups[0].collapsed);
    app.session()
        .unwrap()
        .type_input("\r@echo GOT-%MYSHELL_WAIT%\rrem IDLE");
    output_point(&mut app, id, "GOT-READY");
    output_point(&mut app, id, "rem IDLE");
    assert!(!app.confirm_quit());
    app.shutdown();
}

#[test]
fn quit_list_scrolls_in_sidebar_order_and_enter_jumps_to_the_selected_task() {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        VK_END, VK_HOME, VK_RETURN, VK_TAB, VK_UP,
    };
    let tmp = tempfile::tempdir().unwrap();
    let win = Window::hidden();
    let mut app = App::new(
        win.0 as isize,
        Store::open(tmp.path().to_owned()).unwrap(),
        Workspace::new(Shell::Cmd),
        vec![Shell::Cmd],
        (680, 516, 96),
    )
    .unwrap();
    let mut ids = Vec::new();
    for i in 0..7 {
        if i > 0 {
            app.perform(Action::New(app.group()));
        }
        app.ws.current_mut().name = format!("构建任务 {}", i + 1);
        let id = app.active();
        ids.push(id);
        output_point(&mut app, id, "> ");
        app.sessions[&id].type_input("set /p WAIT=RUN-\rBUSY");
        output_point(&mut app, id, "RUN-BUSY");
    }
    assert!(app.confirm_quit());
    let tasks = app.confirm.as_ref().unwrap().tasks.as_ref().unwrap();
    assert!(
        tasks
            .rows
            .iter()
            .map(|row| row.pane)
            .eq(ids.iter().copied())
    );
    let jump = |i| Action::JumpToTask(ids[i]);
    let mods = crate::input::Mods::default();
    app.paint();
    assert!(app.scene.locate(jump(0)).is_some());
    assert!(app.scene.locate(jump(6)).is_none());
    let down = app.scene.locate(Action::TaskPage(true)).unwrap();
    click_output(&mut app, down.mid(), mods);
    assert!(app.scene.locate(jump(6)).is_some());
    assert!(app.scene.locate(jump(0)).is_none());
    app.wheel(down.mid(), 120, mods);
    app.paint();
    assert!(app.scene.locate(jump(1)).is_some());
    assert!(app.scene.locate(jump(6)).is_none());
    for key in [VK_HOME, VK_END, VK_UP, VK_RETURN] {
        assert!(app.key(key, mods));
    }
    assert_eq!(app.active(), ids[5]);
    assert!(app.confirm.is_none());
    assert!(app.confirm_quit());
    assert!(app.key(VK_TAB, mods));
    assert!(app.key(VK_RETURN, mods));
    assert!(app.confirm.is_none());
    assert_eq!(app.active(), ids[5]);
    app.shutdown();
}

#[test]
fn split_shading_and_footer_follow_focus_in_both_theme_modes() {
    let tmp = tempfile::tempdir().unwrap();
    let win = Window::hidden();
    let mut ws = Workspace::new(Shell::Cmd);
    assert!(ws.split(Axis::Right, None));
    let mut app = App::new(
        win.0 as isize,
        Store::open(tmp.path().into()).unwrap(),
        ws,
        vec![Shell::Cmd],
        (960, 620, 96),
    )
    .unwrap();
    let panes = [app.layout.panes[0], app.layout.panes[1]];
    for theme in [Theme::Ayu, Theme::Linen] {
        app.act(Action::Theme(theme));
        let p = theme.palette();
        let mut previous = None;
        for pane in panes {
            app.act(Action::Focus(pane.id));
            app.paint();
            let data = pixels(&app);
            for other in panes {
                // Sample the top and bottom padding, outside the character grid.
                let x = other.bounds.mid().x as usize;
                let top = data[other.bounds.y as usize * 960 + x] & 0xffffff;
                let bottom = data[(other.bounds.bottom() as usize - 2) * 960 + x] & 0xffffff;
                assert_eq!(top, bottom);
                if other.id == pane.id {
                    assert_eq!(top, p.paper);
                } else {
                    assert!(top < p.paper);
                }
            }
            // Both grids have the same dimensions. Only the pane index changes.
            let top = (app.layout.height - crate::layout::FOOTER) as usize + 1;
            let status: Vec<_> = data.as_chunks::<960>().0[top..]
                .iter()
                .flat_map(|row| row[840..].iter().copied())
                .collect();
            assert!(previous.as_ref() != Some(&status));
            previous = Some(status);
        }
    }
    app.shutdown();
}

#[test]
fn directory_moves_with_the_footer_and_keeps_the_full_click_target() {
    use crate::layout::{FOOTER, HEADER, RESIZE_BORDER};

    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("很长的项目目录".repeat(5));
    std::fs::create_dir(&folder).unwrap();
    let win = Window::hidden();
    let mut ws = Workspace::new(Shell::Cmd);
    ws.add_tab(ws.groups[0].id, Shell::Cmd, folder.to_str().unwrap().into());
    let mut app = App::new(
        win.0 as isize,
        Store::open(tmp.path().to_owned()).unwrap(),
        ws,
        vec![Shell::Cmd],
        (680, 516, 96),
    )
    .unwrap();
    let replace = Action::Open(List::Shells(Choice::Replace));
    for sidebar in [true, false] {
        if app.ws.settings.sidebar != sidebar {
            app.act(Action::Sidebar);
        }
        for (w, h, dpi) in [(680, 516, 96), (1440, 930, 144)] {
            app.resize(w, h, dpi, false);
            app.paint();
            let l = &app.layout;
            let path = app.scene.locate(Action::OpenDirectory).unwrap();
            assert!(path.y >= l.height - FOOTER && path.bottom() <= l.height - RESIZE_BORDER);
            let size = l.panes[0].size;
            let grid = format!("{}×{}", size.cols, size.rows);
            let status_x = l.width - 12. - app.canvas.measure_mono(&grid, 12).ceil();
            assert!(path.x > l.side && path.right() < status_x);
            assert_eq!(app.hit(path.mid()), Action::OpenDirectory);
            // Even the long CJK path must leave the grid dimensions visible.
            let data = pixels(&app);
            let left = (status_x * app.scale()).floor() as usize;
            let top = ((l.height - FOOTER + 3.) * app.scale()) as usize;
            let stride = w as usize;
            assert!((top..h as usize - 3).any(|y| {
                data[y * stride + left..(y + 1) * stride - 8]
                    .iter()
                    .any(|&pixel| pixel & 0xffffff != app.palette.side)
            }));
            assert!(app.scene.locate(replace).is_none());
            for action in [
                Action::Sidebar,
                Action::Minimize,
                Action::Maximize,
                Action::Quit,
            ] {
                let button = app.scene.locate(action).unwrap();
                assert!(button.bottom() <= HEADER);
                if action != Action::Sidebar {
                    assert_eq!((button.w, button.h), (46., HEADER));
                }
                assert_eq!(app.hit(button.mid()), action);
            }
            let caption = app.scene.locate(Action::Minimize).unwrap().x - 30.;
            assert_eq!(app.hit(pt(caption, HEADER / 2.)), Action::Caption);
            // The private test HWND returns the resolved path without opening Explorer.
            click_output(&mut app, path.mid(), crate::input::Mods::default());
            assert_eq!(resolved_click(&mut app), folder);
        }
    }
    app.leave();
    app.paint();
    let data = pixels(&app);
    let w = app.pixels.0 as usize;
    // The collapsed header leaves the space beside the sidebar button blank.
    let toggle = app.scene.locate(Action::Sidebar).unwrap();
    let x = (toggle.right() * app.scale()).ceil() as usize;
    for y in 4..(HEADER * app.scale()) as usize - 4 {
        let strip = &data[y * w + x..y * w + x + (115. * app.scale()) as usize];
        assert!(
            strip
                .iter()
                .all(|&pixel| pixel & 0xffffff == app.palette.bg)
        );
    }
    click_output(&mut app, toggle.mid(), crate::input::Mods::default());
    assert!(app.layout.side > 0.);
    let mid = app.layout.pane(app.active()).unwrap().grid.mid();
    app.mouse_down(mid, 2, false, crate::input::Mods::default());
    app.paint();
    let switch_shell = app.scene.locate(replace).unwrap();
    assert_eq!(app.hit(switch_shell.mid()), replace);
    app.shutdown();
}

#[test]
fn compact_tabs_distinguish_shell_icons_and_preserve_titles_drag_and_rename() {
    let tmp = tempfile::tempdir().unwrap();
    let win = Window::hidden();
    let mut ws = Workspace::new(Shell::Cmd);
    let current = ws.active;
    let group = ws.groups[0].id;
    let first = ws.add_tab(group, Shell::Pwsh, String::new());
    ws.current_mut().name = "示例项目".into();
    let second = ws.add_tab(group, Shell::Wsl("Ubuntu-24.04".into()), String::new());
    ws.current_mut().name = "示例项目".into();
    ws.activate(current);
    let mut app = App::new(
        win.0 as isize,
        Store::open(tmp.path().to_owned()).unwrap(),
        ws,
        vec![Shell::Cmd],
        (960, 620, 96),
    )
    .unwrap();
    app.paint();
    let a = app.scene.locate(Action::Activate(first)).unwrap();
    let b = app.scene.locate(Action::Activate(second)).unwrap();
    assert_eq!(b.y - a.y, 30.);
    assert!(a.bottom() <= b.y);
    assert_eq!(app.hit(a.mid()), Action::Activate(first));
    assert_eq!(app.hit(b.mid()), Action::Activate(second));
    let data = pixels(&app);
    let active = app.scene.locate(Action::Activate(current)).unwrap();
    let edge = active.mid().y as usize * 960 + active.x as usize;
    assert_eq!(
        data[edge + 2] & 0xffffff,
        app.palette.accent_on(app.palette.active())
    );
    assert_eq!(data[edge + 6] & 0xffffff, app.palette.active());
    // Shell identity belongs to the icon. Equal inactive titles stay identical.
    let label = |r: crate::layout::Rect| {
        (r.y as usize..r.bottom() as usize)
            .flat_map(|y| &data[y * 960 + r.x as usize..y * 960 + r.right() as usize])
            .map(|pixel| pixel & 0xffffff)
            .collect::<Vec<_>>()
    };
    let icon = |r: crate::layout::Rect| label(r.at(8., 0., 18., r.h));
    let title = |r: crate::layout::Rect| label(r.at(32., 0., r.w - 32., r.h));
    for r in [a, b] {
        assert!(icon(r).iter().any(|&color| color != app.palette.side));
    }
    assert!(icon(a) != icon(b));
    assert!(title(a).iter().any(|&color| color != app.palette.side));
    assert!(title(a) == title(b));
    let mods = crate::input::Mods::default();
    app.mouse_down(b.mid(), 0, false, mods);
    app.mouse_move(a.mid(), mods);
    app.mouse_up(a.mid(), 0, mods);
    app.paint();
    assert_eq!(app.hit(a.mid()), Action::Activate(second));
    app.mouse_down(a.mid(), 0, true, mods);
    assert_eq!(app.editor.as_ref().unwrap().field, Field::RenameTab(second));
    assert_eq!(app.sessions.len(), 1);
    app.shutdown();
}

#[test]
fn split_task_dot_takes_priority_over_unread_and_returns_after_hover() {
    use std::time::{Duration, Instant};

    let tmp = tempfile::tempdir().unwrap();
    let win = Window::hidden();
    let mut ws = Workspace::new(Shell::Cmd);
    let tab = ws.active;
    let id = ws.current().focus;
    assert!(ws.split(Axis::Down, None));
    let mut app = App::new(
        win.0 as isize,
        Store::open(tmp.path().to_owned()).unwrap(),
        ws,
        vec![Shell::Cmd],
        (960, 620, 96),
    )
    .unwrap();
    output_point(&mut app, id, "> ");
    let row = app.scene.locate(Action::Activate(tab)).unwrap();
    let offset = row.mid().y as usize * 960 + (row.right() - 13.) as usize;
    let dot = |app: &App| pixels(app)[offset] & 0xffffff;
    let p = app.palette;
    let green = |surface| crate::theme::legible(p.ui[2], surface, 3.);
    assert_eq!(dot(&app), p.active());
    let data = pixels(&app);
    let badge_x = (row.right() - 44.) as usize;
    assert!((row.y as usize..row.bottom() as usize).any(|y| {
        data[y * 960 + badge_x..y * 960 + badge_x + 22]
            .iter()
            .any(|&pixel| pixel & 0xffffff != p.active())
    }));
    app.sessions[&id].type_input("set /p VALUE=WAIT-\rBUSY");
    output_point(&mut app, id, "WAIT-BUSY");
    assert_eq!(dot(&app), green(p.active()));

    app.perform(Action::New(app.group()));
    // Wait for actual background output before consuming its notification.
    let consume = |app: &mut App, marker: &str| {
        let start = Instant::now();
        loop {
            let frame = app.sessions[&id].frame();
            let text: String = frame.cells.iter().map(|cell| cell.c).collect();
            if text.contains(marker) {
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(12),
                "missing {marker}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(app.consume_output(id));
        app.paint();
    };
    app.sessions[&id].type_input("x");
    consume(&mut app, "WAIT-BUSYx");
    assert!(app.sessions[&id].unread);
    assert_eq!(dot(&app), green(p.side));
    app.mouse_move(row.mid(), crate::input::Mods::default());
    app.paint();
    assert_ne!(dot(&app), green(p.hover()));
    let close = app.scene.locate(Action::CloseTab(tab)).unwrap();
    assert_eq!(app.hit(close.mid()), Action::CloseTab(tab));
    app.leave();
    app.paint();
    assert_eq!(dot(&app), green(p.side));

    app.sessions[&id].type_input("\rrem IDLE");
    consume(&mut app, "rem IDLE");
    assert_eq!(dot(&app), p.accent_on(p.side));
    app.shutdown();
}

#[test]
fn sidebar_refreshes_after_a_background_child_exits_without_output() {
    use crate::terminal::{WM_OUTPUT, WM_TASKS};
    use std::time::{Duration, Instant};

    let tmp = tempfile::tempdir().unwrap();
    let win = Window::hidden();
    let mut ws = Workspace::new(Shell::Cmd);
    let tab = ws.active;
    ws.current_mut().name = "API Server".into();
    let mut app = App::new(
        win.0 as isize,
        Store::open(tmp.path().to_owned()).unwrap(),
        ws,
        vec![Shell::Cmd],
        (960, 620, 96),
    )
    .unwrap();
    let id = app.active();
    output_point(&mut app, id, "> ");
    let row = app.scene.locate(Action::Activate(tab)).unwrap();
    let offset = row.mid().y as usize * 960 + (row.right() - 13.) as usize;
    let p = app.palette;
    app.session().unwrap().type_input(
        "start \"\" /b powershell.exe -NoProfile -NonInteractive -Command \"Start-Sleep -Seconds 2\"\r",
    );
    let deadline = Instant::now() + Duration::from_secs(12);
    for expected in [crate::theme::legible(p.ui[2], p.active(), 3.), p.active()] {
        loop {
            assert!(Instant::now() < deadline, "missing task status change");
            // Pump only this test window's messages. A silent exit must cause
            // a redraw without a keypress, a tab switch or a new prompt.
            let mut msg = MSG::default();
            if unsafe { PeekMessageW(&mut msg, win.0, 0, 0, PM_REMOVE) } == 0 {
                std::thread::sleep(Duration::from_millis(10));
                continue;
            }
            match msg.message {
                WM_OUTPUT => app.output(msg.wParam as u32),
                WM_TIMER => app.on_timer(msg.wParam),
                WM_PAINT => {
                    unsafe {
                        ValidateRect(win.0, null_mut());
                    }
                    app.paint();
                }
                WM_TASKS => {
                    assert_eq!(pixels(&app)[offset] & 0xffffff, expected);
                    assert!(!app.session().unwrap().unread);
                    break;
                }
                _ => {}
            }
        }
    }
    app.shutdown();
}
