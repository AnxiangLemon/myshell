#![windows_subsystem = "windows"]

mod about;
mod action;
mod app;
mod canvas;
mod cell_colors;
mod grid_view;
mod icons;
mod input;
mod layout;
mod links;
mod mark;
mod platform;
mod pty;
mod shell;
mod storage;
mod terminal;
mod theme;
mod window;
mod workspace;

fn start() -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let mut data = None;
    while let Some(arg) = args.next() {
        if arg == "--data-dir" {
            data = Some(
                args.next()
                    .ok_or_else(|| anyhow::anyhow!("--data-dir 需要目录"))?
                    .into(),
            );
        } else if arg == "--version" || arg == "--help" {
            unsafe {
                windows_sys::Win32::System::Console::AttachConsole(
                    windows_sys::Win32::System::Console::ATTACH_PARENT_PROCESS,
                );
            }
            println!("myshell {}", env!("CARGO_PKG_VERSION"));
            if arg == "--help" {
                println!("myshell.exe [--data-dir <directory>]");
            }
            return Ok(());
        } else {
            anyhow::bail!("未知参数 {}", arg.to_string_lossy());
        }
    }
    window::run(storage::data_root(data)?)
}

fn main() {
    if let Err(error) = start() {
        window::show_error(&format!("{error:#}"));
    }
}
