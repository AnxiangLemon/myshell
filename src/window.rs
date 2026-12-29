//! Single Win32 UI thread. Never hold the App borrow while pumping a modal
//! dialog. Nested messages from SetWindowText/SetCapture may call DefWindowProc.
use std::cell::{Cell, RefCell};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::PathBuf;
use std::ptr::{null, null_mut};

use anyhow::{Context, Result, ensure};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_CONTROL, VK_MENU, VK_SHIFT};
use windows_sys::Win32::UI::Shell::DragAcceptFiles;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

use crate::action::Action;
use crate::app::App;
use crate::input::Mods;
use crate::layout::{Pt, RESIZE_BORDER, pt};
use crate::platform::{self, WM_FOLDER, WM_PICK, WM_QUIT_CONFIRMED, WM_WEB};
use crate::pty::wide;
use crate::shell::Shell;
use crate::storage::Store;
use crate::terminal::{WM_OUTPUT, WM_TASKS};
use crate::workspace::{Window, Workspace};

thread_local! {
    static CLIENT: RefCell<Option<App>> = const { RefCell::new(None) };
    static CLIP_CORNERS: Cell<bool> = const {Cell::new(false)};
}

fn with_app<T>(f: impl FnOnce(&mut App) -> T) -> Option<T> {
    CLIENT.with(|client| client.try_borrow_mut().ok()?.as_mut().map(f))
}

pub fn set_dark_mode(hwnd: isize, dark: bool) {
    let dark = i32::from(dark);
    unsafe {
        DwmSetWindowAttribute(
            hwnd as _,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&dark as *const i32).cast(),
            size_of::<i32>() as u32,
        );
    }
}

fn configure_corners(hwnd: HWND) {
    // Keep the native shadow, snap behavior and square maximized windows.
    // A window region would disable DWM's own anti-aliased rounding.
    let preference = DWMWCP_ROUND;
    let supported = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&preference as *const i32).cast(),
            size_of_val(&preference) as u32,
        ) >= 0
    };
    let previous = CLIP_CORNERS.replace(!supported);
    if supported && previous {
        unsafe {
            SetWindowRgn(hwnd, null_mut(), 1);
        }
    }
    if !supported {
        let (width, height, dpi) = client(hwnd);
        clip_window_region(hwnd, width, height, dpi, unsafe { IsZoomed(hwnd) } != 0);
    }
}

fn clip_window_region(hwnd: HWND, width: u32, height: u32, dpi: u32, maximized: bool) {
    if !CLIP_CORNERS.get() || width == 0 || height == 0 {
        return;
    }
    // Windows 10 fallback. SetWindowRgn takes ownership only on success.
    unsafe {
        if maximized {
            SetWindowRgn(hwnd, null_mut(), 1);
            return;
        }
        let diameter = (16 * dpi / 96) as i32;
        let region = CreateRoundRectRgn(
            0,
            0,
            width as i32 + 1,
            height as i32 + 1,
            diameter,
            diameter,
        );
        if !region.is_null() && SetWindowRgn(hwnd, region, 1) == 0 {
            DeleteObject(region);
        }
    }
}

pub fn show_error(message: &str) {
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(message).as_ptr(),
            w!("MyShell"),
            MB_ICONERROR | MB_OK,
        );
    }
}

fn client(hwnd: HWND) -> (u32, u32, u32) {
    let mut r = RECT::default();
    unsafe {
        GetClientRect(hwnd, &mut r);
        (
            r.right.max(1) as u32,
            r.bottom.max(1) as u32,
            GetDpiForWindow(hwnd).max(96),
        )
    }
}

fn local(hwnd: HWND, lparam: LPARAM, screen: bool, scale: f32) -> Pt {
    let mut pos = POINT {
        x: lparam as i16 as i32,
        y: (lparam >> 16) as i16 as i32,
    };
    if screen {
        unsafe {
            ScreenToClient(hwnd, &mut pos);
        }
    }
    pt(pos.x as f32 / scale, pos.y as f32 / scale)
}

fn hit_test(hwnd: HWND, app: &App, lparam: LPARAM) -> LRESULT {
    let scale = app.scale();
    let p = local(hwnd, lparam, true, scale);
    let (w, h, _) = client(hwnd);
    if unsafe { IsZoomed(hwnd) } == 0 {
        let left = p.x < RESIZE_BORDER;
        let right = p.x > w as f32 / scale - RESIZE_BORDER;
        if p.y < RESIZE_BORDER {
            return (if left {
                HTTOPLEFT
            } else if right {
                HTTOPRIGHT
            } else {
                HTTOP
            }) as isize;
        }
        if p.y > h as f32 / scale - RESIZE_BORDER {
            return (if left {
                HTBOTTOMLEFT
            } else if right {
                HTBOTTOMRIGHT
            } else {
                HTBOTTOM
            }) as isize;
        }
        if left {
            return HTLEFT as isize;
        }
        if right {
            return HTRIGHT as isize;
        }
    }
    match app.hit(p) {
        Action::Caption => HTCAPTION as isize,
        _ => HTCLIENT as isize,
    }
}

fn pick(hwnd: HWND) {
    if let Some(Some(kind)) = with_app(|a| a.picker.take()) {
        let result = platform::choose(hwnd as isize, kind);
        with_app(|app| match result {
            Ok(Some(path)) => app.picked(kind, path),
            Ok(None) => {}
            Err(e) if kind == platform::Pick::Wallpaper => {
                app.toast(format!("无法选择背景图片 · {e}"))
            }
            Err(e) => app.toast(format!("无法打开选择器 · {e}")),
        });
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: Windows guarantees the message-specific pointer types below for
    // the duration of this callback. No references outlive their message.
    unsafe {
        match msg {
            WM_NCCALCSIZE => {
                // CreateWindowEx also sends the simple RECT form (wParam=0).
                // Handling only the extended form shrinks the client on each launch.
                if wp != 0 && IsZoomed(hwnd) != 0 {
                    let target = &mut (*(lp as *mut NCCALCSIZE_PARAMS)).rgrc[0];
                    let monitor = MonitorFromRect(target, MONITOR_DEFAULTTONEAREST);
                    let mut info = MONITORINFO {
                        cbSize: size_of::<MONITORINFO>() as u32,
                        ..Default::default()
                    };
                    if GetMonitorInfoW(monitor, &mut info) != 0 {
                        *target = info.rcWork;
                    }
                }
                return 0;
            }
            WM_GETMINMAXINFO => {
                let dpi = GetDpiForWindow(hwnd).max(96) as i32;
                let mm = &mut *(lp as *mut MINMAXINFO);
                mm.ptMinTrackSize = POINT {
                    x: 680 * dpi / 96,
                    y: 516 * dpi / 96,
                };
                return 0;
            }
            WM_ERASEBKGND => return 1,
            WM_DPICHANGED => {
                let r = &*(lp as *const RECT);
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                );
                let (w, h, dpi) = client(hwnd);
                with_app(|a| a.resize(w, h, dpi, IsZoomed(hwnd) != 0));
                return 0;
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                BeginPaint(hwnd, &mut ps);
                with_app(App::paint);
                EndPaint(hwnd, &ps);
                return 0;
            }
            WM_PICK => {
                pick(hwnd);
                return 0;
            }
            WM_WEB => {
                if let Some(url) = with_app(|app| app.web_target.take()).flatten()
                    && !platform::open_web(hwnd as isize, &url)
                {
                    with_app(|app| app.toast("无法打开浏览器，可右键复制链接"));
                }
                return 0;
            }
            WM_FOLDER => {
                with_app(|app| match app.take_folder() {
                    Some(Some(path)) => app.reveal_folder(path),
                    Some(None) => app.toast("路径不存在或无法访问，可右键复制路径"),
                    None => {}
                });
                return 0;
            }
            platform::WM_REVEAL_FAILED => {
                with_app(|app| app.toast("资源管理器无法定位此路径"));
                return 0;
            }
            WM_CLOSE if with_app(App::confirm_quit) == Some(true) => {
                // A close from the taskbar can arrive while the window is hidden.
                if IsIconic(hwnd) != 0 {
                    ShowWindow(hwnd, SW_RESTORE);
                }
                return 0;
            }
            WM_CLOSE | WM_QUIT_CONFIRMED | WM_QUERYENDSESSION => {
                let result = with_app(|app| {
                    app.remember_window();
                    app.save()
                });
                if msg == WM_QUERYENDSESSION {
                    return 1;
                }
                if let Some(Err(error)) = result {
                    let message = wide(format!("无法保存工作区。{error:#}\n仍然要退出吗？"));
                    if MessageBoxW(
                        hwnd,
                        message.as_ptr(),
                        w!("MyShell"),
                        MB_YESNO | MB_ICONERROR | MB_DEFBUTTON2,
                    ) != IDYES
                    {
                        return 0;
                    }
                }
                DestroyWindow(hwnd);
                return 0;
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                return 0;
            }
            _ => {}
        }
        let handled = with_app(|app| -> Option<isize> {
            match msg {
                WM_SETTINGCHANGE | WM_THEMECHANGED => {
                    app.system_changed(platform::system_light());
                    return None;
                }
                WM_SIZE if wp as u32 == SIZE_MINIMIZED => app.minimize(),
                WM_PRINT | WM_PRINTCLIENT if wp != 0 => {
                    let _ = app.print_client(wp);
                }
                WM_DISPLAYCHANGE | WM_DWMCOMPOSITIONCHANGED if IsIconic(hwnd) == 0 => {
                    configure_corners(hwnd);
                    let (w, h, dpi) = client(hwnd);
                    app.resize(w, h, dpi, IsZoomed(hwnd) != 0);
                }
                WM_SIZE => {
                    let (w, h, dpi) = client(hwnd);
                    clip_window_region(hwnd, w, h, dpi, wp as u32 == SIZE_MAXIMIZED);
                    app.resize(w, h, dpi, wp as u32 == SIZE_MAXIMIZED);
                    app.remember_window();
                }
                WM_ENTERSIZEMOVE => app.set_sizing(true),
                WM_EXITSIZEMOVE => {
                    app.set_sizing(false);
                    app.remember_window();
                }
                WM_NCHITTEST => return Some(hit_test(hwnd, app, lp)),
                WM_SETCURSOR if lp as u16 == HTCLIENT as u16 => {
                    app.cursor();
                    return Some(1);
                }
                WM_SETFOCUS | WM_KILLFOCUS => app.focus(msg == WM_SETFOCUS),
                WM_TIMER => app.on_timer(wp),
                WM_OUTPUT => app.output(wp as u32),
                WM_TASKS => app.invalidate(),
                WM_CHAR | WM_SYSCHAR => app.character(wp as u16, msg == WM_SYSCHAR),
                WM_UNICHAR => {
                    if wp == 0xffff {
                        return Some(1);
                    }
                    if let Some(ch) = char::from_u32(wp as u32) {
                        for &unit in ch.encode_utf16(&mut [0; 2]).iter() {
                            app.character(unit, false);
                        }
                    }
                }
                WM_DROPFILES => app.drop_files(platform::dropped_paths(wp as _)),
                WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP
                    if matches!(wp as u16, VK_SHIFT | VK_CONTROL | VK_MENU) =>
                {
                    app.modifiers(Mods::current());
                    return None;
                }
                WM_MOUSEMOVE => {
                    app.mouse_move(local(hwnd, lp, false, app.scale()), Mods::mouse(wp))
                }
                WM_MOUSELEAVE => app.leave(),
                WM_CAPTURECHANGED | WM_CANCELMODE => app.cancel_drag(),
                WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
                    let button = match msg {
                        WM_RBUTTONDOWN => 2,
                        WM_MBUTTONDOWN => 1,
                        _ => 0,
                    };
                    app.mouse_down(
                        local(hwnd, lp, false, app.scale()),
                        button,
                        msg == WM_LBUTTONDBLCLK,
                        Mods::mouse(wp),
                    );
                }
                WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => {
                    let button = match msg {
                        WM_RBUTTONUP => 2,
                        WM_MBUTTONUP => 1,
                        _ => 0,
                    };
                    app.mouse_up(local(hwnd, lp, false, app.scale()), button, Mods::mouse(wp));
                }
                WM_MOUSEWHEEL => app.wheel(
                    local(hwnd, lp, true, app.scale()),
                    (wp >> 16) as i16 as i32,
                    Mods::mouse(wp),
                ),
                _ => return None,
            }
            Some(0)
        })
        .flatten();
        handled.unwrap_or_else(|| DefWindowProcW(hwnd, msg, wp, lp))
    }
}

fn position(saved: Option<Window>) -> (i32, i32, i32, i32) {
    // Prefer the saved monitor if it still exists. Clamp entirely to its work
    // area when a dock, monitor or display scaling changed between launches.
    unsafe {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let handle = if let Some(w) = saved {
            let r = RECT {
                left: w.left,
                top: w.top,
                right: w.left.saturating_add(w.width),
                bottom: w.top.saturating_add(w.height),
            };
            MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST)
        } else {
            MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY)
        };
        GetMonitorInfoW(handle, &mut info);
        let area = info.rcWork;
        let (aw, ah) = (
            (area.right - area.left).max(680),
            (area.bottom - area.top).max(516),
        );
        let dpi = GetDpiForSystem().max(96) as i32;
        let w = saved
            .map_or((1160 * dpi / 96).min(aw * 9 / 10), |r| r.width)
            .clamp(680, aw);
        let h = saved
            .map_or((750 * dpi / 96).min(ah * 9 / 10), |r| r.height)
            .clamp(516, ah);
        let x = saved
            .map_or(area.left + (aw - w) / 2, |r| r.left)
            .clamp(area.left, area.left + aw - w);
        let y = saved
            .map_or(area.top + (ah - h) / 2, |r| r.top)
            .clamp(area.top, area.top + ah - h);
        (x, y, w, h)
    }
}

struct Com;
impl Drop for Com {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}

pub fn run(root: PathBuf) -> Result<()> {
    // SAFETY: initialization and the complete window lifetime stay on this thread.
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let mut hasher = DefaultHasher::new();
        root.to_string_lossy().to_lowercase().hash(&mut hasher);
        let class = wide(format!("myshell_{:016x}", hasher.finish()));
        let other = FindWindowW(class.as_ptr(), null());
        if !other.is_null() {
            if IsIconic(other) != 0 {
                ShowWindow(other, SW_RESTORE);
            }
            SetForegroundWindow(other);
            return Ok(());
        }
        // PATH may include a disconnected share. Discover profiles alongside
        // COM and SQLite setup. Activating an existing window needs none of it.
        let (tx, rx) = std::sync::mpsc::channel();
        let _ = std::thread::Builder::new()
            .name("shell-profiles".into())
            .spawn(move || {
                let _ = tx.send(Shell::installed());
            });
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let _com = Com;
        let mut store = Store::open(root.clone())
            .with_context(|| format!("无法打开目录 {}", root.display()))?;
        let saved = store.restore()?;
        // Saved panes already name their shells. Only first-run tab creation
        // needs the scan; a late result is picked up when opening the menu.
        let wait = if saved.is_some() {
            std::time::Duration::ZERO
        } else {
            std::time::Duration::from_millis(150)
        };
        let (profiles, pending) = match rx.recv_timeout(wait) {
            Ok(profiles) => (profiles, None),
            Err(_) => (vec![Shell::PowerShell51, Shell::Cmd], Some(rx)),
        };
        let (ws, notice) = saved.unwrap_or_else(|| (Workspace::from_profiles(&profiles), None));
        let (x, y, width, height) = position(ws.window);
        let maximized = ws.window.is_some_and(|w| w.maximized);
        let module = GetModuleHandleW(null());
        let icon = |metric| {
            let size = GetSystemMetricsForDpi(metric, GetDpiForSystem());
            LoadImageW(
                module,
                std::ptr::without_provenance(1),
                IMAGE_ICON,
                size,
                size,
                LR_SHARED,
            )
        };
        let descriptor = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(procedure),
            hInstance: module,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hIcon: icon(SM_CXICON),
            hIconSm: icon(SM_CXSMICON),
            lpszClassName: class.as_ptr(),
            ..Default::default()
        };
        ensure!(
            RegisterClassExW(&descriptor) != 0,
            "RegisterClassExW: {}",
            io::Error::last_os_error()
        );
        let title = wide(ws.window_title());
        let hwnd = CreateWindowExW(
            WS_EX_APPWINDOW,
            class.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            x,
            y,
            width,
            height,
            null_mut(),
            null_mut(),
            module,
            null(),
        );
        ensure!(
            !hwnd.is_null(),
            "CreateWindowExW: {}",
            io::Error::last_os_error()
        );
        DragAcceptFiles(hwnd, 1);
        let mut app = App::new(hwnd as isize, store, ws, profiles, client(hwnd))?;
        app.pending_profiles = pending;
        set_dark_mode(hwnd as isize, app.dark());
        configure_corners(hwnd);
        if let Some(text) = notice {
            app.toast(text);
        }
        CLIENT.with(|client| client.replace(Some(app)));
        ShowWindow(
            hwnd,
            if maximized {
                SW_SHOWMAXIMIZED
            } else {
                SW_SHOWNORMAL
            },
        );
        UpdateWindow(hwnd);
        let mut msg = MSG::default();
        loop {
            let status = GetMessageW(&mut msg, null_mut(), 0, 0);
            if status <= 0 {
                break;
            }
            if msg.hwnd == hwnd
                && matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN)
                && with_app(|app| {
                    let repeat = msg.lParam & (1 << 30) != 0;
                    app.key_down(msg.wParam as u16, Mods::current(), repeat)
                })
                .unwrap_or(false)
            {
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if let Some(app) = CLIENT.with(|client| client.take()) {
            app.shutdown();
        }
        Ok(())
    }
}
