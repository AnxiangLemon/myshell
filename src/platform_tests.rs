use super::*;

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
