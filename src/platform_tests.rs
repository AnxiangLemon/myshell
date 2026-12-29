use super::*;

#[test]
fn wallpaper_picker_checks_typed_extensions_case_insensitively() {
    for name in [
        r"C:\中文 目录\背景.PNG",
        "wall.jpg",
        "wall.JpEg",
        "wall.2.bmp",
    ] {
        assert!(wallpaper_extension(Path::new(name)), "{name}");
    }
    for name in ["wall", "wall.png.txt", "wall.gif", r"C:\wall.jpg\readme"] {
        assert!(!wallpaper_extension(Path::new(name)), "{name}");
    }
}

#[test]
fn clipboard_text_preserves_unicode_and_normalizes_line_breaks_once() {
    for (text, expected) in [
        ("", ""),
        ("MyShell · 软件绘制", "MyShell · 软件绘制"),
        ("📁\n路径\r\n\nend\r", "📁\r\n路径\r\n\r\nend\r"),
        ("\r\r\n\n", "\r\r\n\r\n"),
    ] {
        assert_eq!(clipboard_text(text), wide(expected));
    }
}
