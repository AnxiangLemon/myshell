use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

use windows::Win32::Foundation::{E_INVALIDARG, HWND};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOS_DONTADDTORECENT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog,
    IFileOpenDialog, SIGDN_FILESYSPATH,
};
use windows::core::w;
use windows_sys::Win32::Foundation::{GlobalFree, POINT};
use windows_sys::Win32::System::DataExchange::*;
use windows_sys::Win32::System::Memory::*;
use windows_sys::Win32::UI::Input::Ime::*;
use windows_sys::Win32::UI::Shell::{DragFinish, DragQueryFileW, HDROP, ShellExecuteW};
use windows_sys::Win32::UI::WindowsAndMessaging::{SW_SHOWNORMAL, WM_APP};

use crate::layout::Pt;
use crate::pty::wide;

pub const WM_PICK: u32 = WM_APP + 2;
pub const WM_FOLDER: u32 = WM_APP + 3;
pub const WM_WEB: u32 = WM_APP + 4;
pub const WM_QUIT_CONFIRMED: u32 = WM_APP + 5;
pub const WM_REVEAL_FAILED: u32 = WM_APP + 7;
const UNICODE_TEXT: u32 = 13;

pub fn system_light() -> bool {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    let mut light = 1_u32;
    let mut bytes = size_of_val(&light) as u32;
    // Read only the current user’s app preference. Never alter the Windows theme.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            windows_sys::core::w!(
                "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"
            ),
            windows_sys::core::w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&mut light as *mut u32).cast(),
            &mut bytes,
        )
    };
    status != 0 || light != 0
}

struct Clipboard;

impl Clipboard {
    fn open(hwnd: isize) -> Option<Self> {
        if unsafe { OpenClipboard(hwnd as _) } == 0 {
            return None;
        }
        Some(Self)
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        unsafe {
            CloseClipboard();
        }
    }
}

fn clipboard_text(text: &str) -> Vec<u16> {
    // CF_UNICODETEXT needs CRLF and a final NUL. Encode directly without
    // making two temporary UTF-8 copies of the selection.
    let mut data = Vec::with_capacity(text.len() + 1);
    for unit in text.encode_utf16() {
        if unit == 10 && data.last() != Some(&13) {
            data.push(13);
        }
        data.push(unit);
    }
    data.push(0);
    data
}

pub fn copy(hwnd: isize, text: &str) -> bool {
    if text.is_empty() {
        return false;
    }
    let data = clipboard_text(text);
    let Some(_guard) = Clipboard::open(hwnd) else {
        return false;
    };
    // SAFETY: the clipboard takes ownership of this movable block only on success.
    unsafe {
        let handle = GlobalAlloc(GMEM_MOVEABLE, size_of_val(&*data));
        if handle.is_null() {
            return false;
        }
        let ptr = GlobalLock(handle).cast::<u16>();
        if ptr.is_null() {
            GlobalFree(handle);
            return false;
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), ptr, data.len());
        GlobalUnlock(handle);
        if EmptyClipboard() == 0 || SetClipboardData(UNICODE_TEXT, handle).is_null() {
            GlobalFree(handle);
            return false;
        }
    }
    true
}

pub fn paste(hwnd: isize) -> Option<String> {
    let _guard = Clipboard::open(hwnd)?;
    // SAFETY: bound the read to the allocated size and release the lock before
    // returning. The clipboard retains ownership throughout.
    unsafe {
        let handle = GetClipboardData(UNICODE_TEXT);
        if handle.is_null() {
            return None;
        }
        let len = GlobalSize(handle) / 2;
        if len > 8 * 1024 * 1024 {
            return None;
        }
        let ptr = GlobalLock(handle).cast::<u16>();
        if ptr.is_null() {
            return None;
        }
        let units = std::slice::from_raw_parts(ptr, len);
        let end = units.iter().position(|&v| v == 0).unwrap_or(units.len());
        let value = String::from_utf16_lossy(&units[..end]);
        GlobalUnlock(handle);
        Some(value)
    }
}

pub fn position_ime(hwnd: isize, caret: Pt, scale: f32, line_height: f32) {
    let hwnd = hwnd as _;
    unsafe {
        let ctx = ImmGetContext(hwnd);
        if ctx.is_null() {
            return;
        }
        let pos = POINT {
            x: (caret.x * scale).round() as i32,
            y: (caret.y * scale).round() as i32,
        };
        let mut top = pos;
        top.y -= (line_height * scale) as i32;
        ImmSetCompositionWindow(
            ctx,
            &COMPOSITIONFORM {
                dwStyle: CFS_POINT,
                ptCurrentPos: top,
                ..Default::default()
            },
        );
        ImmSetCandidateWindow(
            ctx,
            &CANDIDATEFORM {
                dwStyle: CFS_CANDIDATEPOS,
                ptCurrentPos: pos,
                ..Default::default()
            },
        );
        ImmReleaseContext(hwnd, ctx);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    DefaultFolder,
    TabFolder(crate::workspace::Id),
    Wallpaper,
}

fn wallpaper_extension(path: &Path) -> bool {
    path.extension().is_some_and(|ext| {
        ["png", "jpg", "jpeg", "bmp"]
            .iter()
            .any(|suffix| ext.eq_ignore_ascii_case(suffix))
    })
}

pub fn choose(hwnd: isize, kind: Pick) -> windows::core::Result<Option<PathBuf>> {
    // The message pump calls this outside of any App borrow. File dialogs run a
    // nested Win32 event loop, which must keep draining running terminals.
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        let options = dialog.GetOptions()? | FOS_DONTADDTORECENT | FOS_FORCEFILESYSTEM;
        if kind == Pick::Wallpaper {
            dialog.SetOptions(options | FOS_FILEMUSTEXIST)?;
            dialog.SetFileTypes(&[COMDLG_FILTERSPEC {
                pszName: w!("图片文件（PNG、JPEG、BMP）"),
                pszSpec: w!("*.png;*.jpg;*.jpeg;*.bmp"),
            }])?;
        } else {
            dialog.SetOptions(options | FOS_PICKFOLDERS)?;
        }
        dialog.SetTitle(match kind {
            Pick::DefaultFolder => w!("新建终端的默认目录"),
            Pick::TabFolder(_) => w!("在目录中打开终端"),
            Pick::Wallpaper => w!("选择终端背景图片"),
        })?;
        if let Err(error) = dialog.Show(Some(HWND(hwnd as _))) {
            if error.code().0 as u32 == 0x800704c7 {
                return Ok(None);
            }
            return Err(error);
        }
        let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let result = OsString::from_wide(path.as_wide());
        CoTaskMemFree(Some(path.as_ptr().cast()));
        let result = PathBuf::from(result);
        // A typed filename can bypass the file dialog's display filter.
        if kind == Pick::Wallpaper && !wallpaper_extension(&result) {
            return Err(windows::core::Error::new(
                E_INVALIDARG,
                "请选择 PNG、JPEG 或 BMP 图片",
            ));
        }
        Ok(Some(result))
    }
}

/// Only HTTP(S) is delegated to the default browser. Never interpret an
/// arbitrary protocol, file association or command from terminal output.
pub fn open_web(hwnd: isize, url: &str) -> bool {
    if !crate::links::is_web(url) {
        return false;
    }
    unsafe {
        ShellExecuteW(
            hwnd as _,
            windows_sys::core::w!("open"),
            wide(url).as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        ) as usize
            > 32
    }
}

/// A file from a diagnostic is selected, never executed. Using an item ID
/// avoids Explorer command line parsing for spaces, commas and quotes.
pub fn reveal(hwnd: isize, path: &std::path::Path) -> bool {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
    // Metadata, PIDL parsing and Explorer can all block on disconnected
    // shares. Run them together on a dedicated STA, outside the UI thread.
    unsafe {
        if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_err() {
            return false;
        }
        let result = reveal_sta(hwnd, path);
        CoUninitialize();
        result
    }
}

fn reveal_sta(hwnd: isize, path: &std::path::Path) -> bool {
    use windows::Win32::UI::Shell::{SHOpenFolderAndSelectItems, SHParseDisplayName};
    use windows::core::PCWSTR;
    if !path.is_absolute() {
        return false;
    }
    let Ok(metadata) = path.metadata() else {
        return false;
    };
    if metadata.is_dir() {
        return open_folder(hwnd, path);
    }
    if !metadata.is_file() {
        return false;
    }
    // SAFETY: the COM apartment lives on this worker. The PIDL returned
    // by the Shell is freed once, after the synchronous call consumes it.
    unsafe {
        let mut id = null_mut();
        if SHParseDisplayName(PCWSTR(wide(path).as_ptr()), None, &mut id, 0, None).is_err()
            || id.is_null()
        {
            return false;
        }
        let result = SHOpenFolderAndSelectItems(id, None, 0);
        CoTaskMemFree(Some(id.cast()));
        result.is_ok()
    }
}

fn open_folder(hwnd: isize, path: &std::path::Path) -> bool {
    unsafe {
        ShellExecuteW(
            hwnd as _,
            windows_sys::core::w!("open"),
            wide(path).as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        ) as usize
            > 32
    }
}

/// The WM_DROPFILES message transfers ownership of the HDROP to this function.
pub unsafe fn dropped_paths(handle: HDROP) -> Vec<String> {
    let mut paths = Vec::new();
    unsafe {
        let count = DragQueryFileW(handle, u32::MAX, null_mut(), 0);
        for index in 0..count.min(256) {
            let length = DragQueryFileW(handle, index, null_mut(), 0);
            let mut buf = vec![0u16; length as usize + 1];
            let n = DragQueryFileW(handle, index, buf.as_mut_ptr(), length + 1);
            if n != 0 {
                paths.push(String::from_utf16_lossy(&buf[..n as usize]));
            }
        }
        DragFinish(handle);
    }
    paths
}

#[cfg(test)]
#[path = "platform_tests.rs"]
mod tests;
