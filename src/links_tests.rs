use parse::find;

use super::*;

fn assert_hit(text: &str, visible: &str, target: Target) {
    let start = text.find(visible).unwrap();
    let range = start..start + visible.len();
    for (i, _) in visible.char_indices() {
        let result = find(text, start + i).unwrap_or_else(|| panic!("no link at {i} in {text:?}"));
        assert_eq!(result, (range.clone(), target.clone()), "{text:?} at {i}");
    }
}

#[test]
fn conpty_padding_is_only_a_fallback_at_wide_soft_wraps() {
    use alacritty_terminal::{Term, event::VoidListener, term::Config, vte::ansi::Processor};

    let read = |text: &str, cols, col, row| {
        let size = crate::terminal::Size {
            cols,
            rows: 6,
            cell_width: 9,
            cell_height: 20,
        };
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, text.as_bytes());
        Sample::read(term.grid(), col, row).unwrap().find().unwrap()
    };
    // ConPTY emits the same VT bytes for "中文" padded at column 20
    // and for a real space there. Do not alter the displayed target.
    let output = r"created C:\build\中 文\My Tool.zip (2 MB)";
    for (col, row) in [(8, 0), (17, 0), (0, 1), (1, 1), (13, 1)] {
        let link = read(output, 20, col, row);
        assert_eq!(link.target.text(), r"C:\build\中 文\My Tool.zip");
        assert_eq!(
            link.wrapped_path.as_deref(),
            Some(r"C:\build\中文\My Tool.zip")
        );
        assert_eq!(link.cells, 8..34);
    }
    // An unpadded space before a wide glyph, and a wrap before a narrow
    // glyph, must never lead to a second filesystem lookup.
    assert!(read(output, 24, 8, 0).wrapped_path.is_none());
    assert!(read(output, 26, 8, 0).wrapped_path.is_none());
    let original = read(r"created C:\build\中文\My Tool.zip (2 MB)", 20, 8, 0);
    assert_eq!(original.target.text(), r"C:\build\中文\My Tool.zip");
    assert!(original.wrapped_path.is_none());
    let osc = read(
        "\x1b]8;;file:///C:/a%20b\x1b\\created C:\\build\\中 文\x1b]8;;\x1b\\",
        20,
        8,
        0,
    );
    assert_eq!(osc.target.text(), "C:/a b");
    assert!(osc.wrapped_path.is_none());
}

#[test]
fn address_box_with_cjk_and_punctuation() {
    for url in ["http://127.0.0.1:8090/", "http://192.168.3.30:8090/"] {
        for line in [
            format!("│ 访问地址    {url} (本机) │"),
            format!("│ 局域网：{url}（局域网）│"),
        ] {
            assert_hit(&line, url, Target::Web(url.into()));
            assert!(find(&line, line.find(url).unwrap() + url.len()).is_none());
        }
    }
    let ws = "ws://127.0.0.1:8085/ws";
    assert_hit(&format!("上游通道 ({ws})"), ws, Target::Socket(ws.into()));
    assert_hit(
        "监听地址   0.0.0.0:8090   │",
        "0.0.0.0:8090",
        Target::Web("http://127.0.0.1:8090".into()),
    );
}

#[test]
fn links_preserve_queries_and_balanced_parentheses() {
    for url in [
        "https://example.org/a_(b)?x=1&y=2#test",
        "HTTPS://example.org/中文/文件",
        "http://[::1]:3000/x?a=8",
        "https://example.org/page?redirect=https://example.com/a",
    ] {
        for line in [
            format!("点击：({url})."),
            format!("url={url}，完成"),
            format!("[文档]({url})"),
            format!("│{url}│"),
        ] {
            assert_hit(&line, url, Target::Web(url.into()));
        }
    }
    for (token, web) in [
        (
            "localhost:3000/page?q=42",
            "http://localhost:3000/page?q=42",
        ),
        ("127.0.0.1:8081", "http://127.0.0.1:8081"),
        ("[::1]:5000", "http://[::1]:5000"),
        ("www.example.org", "https://www.example.org"),
    ] {
        assert_hit(&format!("Ready at {token}"), token, Target::Web(web.into()));
        assert_hit(&format!(r#""{token}""#), token, Target::Web(web.into()));
    }
}

#[test]
fn windows_linux_and_relative_paths() {
    for (line, path) in [
        (
            r"D:\My\lq-FileServer > go run .\cmd\lq-fileserver\",
            r"D:\My\lq-FileServer",
        ),
        (
            r"D:\My\lq-FileServer > go run .\cmd\lq-fileserver\",
            r".\cmd\lq-fileserver\",
        ),
        (r"PS D:\My\sample project> ls", r"D:\My\sample project"),
        (
            r"│ 缓存路径   data/1084666420/catalog.json  │",
            "data/1084666420/catalog.json",
        ),
        ("（建议在 config.toml 修改）", "config.toml"),
        (
            "'C:\\My Files\\子目录\\config.toml'",
            r"C:\My Files\子目录\config.toml",
        ),
        ("/mnt/d/项目/app.go:10:3: error", "/mnt/d/项目/app.go"),
        ("at (./src/index.ts:9:4)", "./src/index.ts"),
        ("~/projects/", "~/projects/"),
        (r"..\src\main.rs:4:22", r"..\src\main.rs"),
        ("配置文件：.env", ".env"),
        ("open /tmp", "/tmp"),
        ("build failed at src/main.c(18,2)", "src/main.c"),
    ] {
        assert_hit(line, path, Target::Path(path.into()));
    }
    assert_hit(
        "file:///C:/My%20Files/%E9%A1%B9%E7%9B%AE",
        "file:///C:/My%20Files/%E9%A1%B9%E7%9B%AE",
        Target::Path("C:/My Files/项目".into()),
    );
}

#[test]
fn build_output_does_not_link_sizes_or_diagnostic_text() {
    for (line, path) in [
        (
            r"2026-12-27 12:34:56 1234 C:\dir\file.exe:18:12",
            r"C:\dir\file.exe",
        ),
        (
            r"2026-12-27  12:34:56  1234  ./dist/app.zip (3 MB)",
            "./dist/app.zip",
        ),
        (r"生成 D:\out\app.exe (2.8 MB)", r"D:\out\app.exe"),
        (
            r"D:\My Build\my.app copy.zip (3 MB)",
            r"D:\My Build\my.app copy.zip",
        ),
        (
            r"D:\work\archive.tar (1).gz (4 MB)",
            r"D:\work\archive.tar (1).gz",
        ),
        (
            r"D:\work\app.v1 copy.cs(12, 2): error",
            r"D:\work\app.v1 copy.cs",
        ),
        (
            r"输出路径:D:\Build files\file.exe (2.8 MB)",
            r"D:\Build files\file.exe",
        ),
        (
            r"File D:\Build Files\app.exe was not found.",
            r"D:\Build Files\app.exe",
        ),
        (r"D:\out\app.exe (x64, 2.8 MB)", r"D:\out\app.exe"),
        (r"完成 dist\My Tool.zip (3.6 MB)", r"dist\My Tool.zip"),
        (
            r"target/release/My Project/bin/output.exe [48 KB]",
            r"target/release/My Project/bin/output.exe",
        ),
        (
            r"dist/my app.exe (123,456 bytes, compressed)",
            r"dist/my app.exe",
        ),
        (r"D:\out\app.exe (2.1 MiB).", r"D:\out\app.exe"),
        (r"D:\out\app.exe (File size: 2.1 MiB)", r"D:\out\app.exe"),
        (
            r"C:\Users\OneDrive - 公司\My app.zip (2 MB)",
            r"C:\Users\OneDrive - 公司\My app.zip",
        ),
        (r"D:\My output\app.exe — 2.1 MiB", r"D:\My output\app.exe"),
        (r"The file ./src/main.rs was not found.", "./src/main.rs"),
        (r"at /tmp/tool.sh could not run)", "/tmp/tool.sh"),
        (r"D:\My Build\新文件.zip 123 KiB", r"D:\My Build\新文件.zip"),
        (r"产物：D:\My Build\bin [1,024 bytes]", r"D:\My Build\bin"),
        (r"D:\输出目录, 文件大小: 321 字节", r"D:\输出目录"),
        (r"C:\release\app.exe(2MB)", r"C:\release\app.exe"),
        (
            r"C:\release\app.exe (大小 2.3 MB, x64)",
            r"C:\release\app.exe",
        ),
        (r"C:\release\app.exe - 2.3MB", r"C:\release\app.exe"),
        (r"C:\release\app.exe size=272 B", r"C:\release\app.exe"),
        (r"C:\release\app.exe 文件大小：12 MB", r"C:\release\app.exe"),
        (
            r"E:\My Project\中文.exe (大小：2.3 MB)",
            r"E:\My Project\中文.exe",
        ),
        (r"D:\out\foo.exe · 2.3 MB", r"D:\out\foo.exe"),
        (r"D:\out\foo.exe => done", r"D:\out\foo.exe"),
        (r"C:\release\app.exe, done", r"C:\release\app.exe"),
        (
            r"输出: D:\build folder\log.txt:12:3: error",
            r"D:\build folder\log.txt",
        ),
        (
            r"at (D:\My Files\src\lib.rs:10:21)",
            r"D:\My Files\src\lib.rs",
        ),
        (
            r"C:\Program Files (x86)\src\x.cpp(12, 3): error C1234",
            r"C:\Program Files (x86)\src\x.cpp",
        ),
        (r"~\My Projects > ls", r"~\My Projects"),
        (r".\dist\My Tool.exe (5.0 MiB)", r".\dist\My Tool.exe"),
        ("./dist/app.exe(2MB)", "./dist/app.exe"),
        (
            "/mnt/c/build dir/app.exe:18:9: warning",
            "/mnt/c/build dir/app.exe",
        ),
        ("build/app.exe[512KB]", "build/app.exe"),
        ("src/lib.rs(12, 7): error", "src/lib.rs"),
        ("src/main.rs:42.", "src/main.rs"),
        ("src/main.rs:42. retry", "src/main.rs"),
        ("src/main.rs:42!", "src/main.rs"),
    ] {
        assert_hit(line, path, Target::Path(path.into()));
        let end = line.find(path).unwrap() + path.len();
        for (i, _) in line[end..].char_indices() {
            assert!(find(line, end + i).is_none(), "suffix in {line:?} at {i}");
        }
    }
}

#[test]
fn paths_preserve_literal_names_and_separate_neighbors() {
    for (line, path) in [
        (
            r#"copy "D:\My Files\Demo (2 MB)" done"#,
            r"D:\My Files\Demo (2 MB)",
        ),
        (r"PS D:\Work Files (1)> ls", r"D:\Work Files (1)"),
        (r"PS D:\My.App backup> ls", r"D:\My.App backup"),
        (r"D:\private\My.App backup", r"D:\private\My.App backup"),
        (r"git diff src/tools src/main.rs:12:3", r"src/tools"),
        (r"git diff src/tools src/main.rs:12:3", r"src/main.rs"),
        (r"copy dist/tools dist/backup (2 MB)", r"dist/tools"),
        (r"copy dist/tools dist/backup (2 MB)", r"dist/backup"),
        (r"git diff src/tools tests/main.rs:12:3", r"src/tools"),
        (r"git diff src/tools tests/main.rs:12:3", r"tests/main.rs"),
        (r"copy dist/tools build/backup (2 MB)", r"dist/tools"),
        (r"copy dist/tools build/backup (2 MB)", r"build/backup"),
        (
            r"Output: target/My Build/bin/main.exe (3 MB)",
            r"target/My Build/bin/main.exe",
        ),
        (r"D:\out\file.v1 copy.txt", r"D:\out\file.v1 copy.txt"),
        (r"D:\work\backup v1.2 copy", r"D:\work\backup v1.2 copy"),
        (r"D:\work\.config backup", r"D:\work\.config backup"),
        (r"build src/a.rs src/b.rs:40:2", r"src/a.rs"),
        (r"build src/a.rs src/b.rs:40:2", r"src/b.rs"),
        (
            r#""D:\目录（备份）\文件 [12KB].zip" (12KB)"#,
            r"D:\目录（备份）\文件 [12KB].zip",
        ),
        (
            r#""D:\O'Brien\文件，测试.zip""#,
            r"D:\O'Brien\文件，测试.zip",
        ),
        (
            r"D:\work\OneDrive - Company\notes.txt",
            r"D:\work\OneDrive - Company\notes.txt",
        ),
        (
            r"D:\Work Files (x86)\v1.2\text (1).txt",
            r"D:\Work Files (x86)\v1.2\text (1).txt",
        ),
        (r"D:\bin\app.exe 1.2 MiB  D:\bin\src", r"D:\bin\src"),
        (r"D:\bin\app.exe D:\other\out.txt", r"D:\bin\app.exe"),
        (r"D:\bin\app.exe D:\other\out.txt", r"D:\other\out.txt"),
        (
            r"D:\My Project\bin (2 MB)  https://example.com",
            r"D:\My Project\bin",
        ),
        (r"PS D:\build\releases 2026> ls", r"D:\build\releases 2026"),
        (r"PS D:\项目 (2 MB)\release> ls", r"D:\项目 (2 MB)\release"),
        (r"D:\out\app.exe(2MB).bak", r"D:\out\app.exe(2MB).bak"),
        (r"C:\Folder, Inc\test.txt", r"C:\Folder, Inc\test.txt"),
        ("gcc -I./include src/main.cpp:73:11: error", "src/main.cpp"),
        ("cp ./a ./b (1 KB)", "./a"),
        ("cp ./a ./b (1 KB)", "./b"),
        ("cp /tmp/a /tmp/b 12 KB", "/tmp/b"),
        (
            "git diff src/foo.rs src/bar.rs > output.patch",
            "src/foo.rs",
        ),
        (
            "git diff src/foo.rs src/bar.rs > output.patch",
            "src/bar.rs",
        ),
        (r"cd .\project && cargo run --bin foo", r".\project"),
    ] {
        assert_hit(line, path, Target::Path(path.into()));
    }
}

#[test]
fn never_treat_commands_or_remote_file_schemes_as_links() {
    for s in [
        "go",
        "v0.1.0",
        "127.0.0.1",
        "javascript:alert(1)",
        "shell:AppsFolder",
        "ftp://example.com/path",
        "file://server/share/file",
        "http:///foo",
        "https://example.test:65536/",
        r"\\server\share\x",
        r"\\?\C:\test",
        "https://example.test/\u{202e}hidden",
        "file:///C:/foo%00bad",
        "C:foo.txt",
        r"D:\doc.txt:12:$DATA",
        r"D:\doc.txt:12:3bad",
    ] {
        for (i, _) in s.char_indices() {
            assert!(find(s, i).is_none(), "{s:?}");
        }
    }
}

#[test]
fn shell_prompts_and_directory_listings_keep_folder_names() {
    for (line, dir) in [
        ("dev@host:/mnt/c/Users/demo$ ls", "/mnt/c/Users/demo"),
        ("root@host:~/My Project# ", "~/My Project"),
        (
            "2026/12/11  10:33    <DIR>          项目 foo   ",
            "项目 foo",
        ),
        ("d-----        2026/12/1   18:38                bin", "bin"),
        ("d----  2026/12/1   18:38    Build Files", "Build Files"),
        ("<DIR>    Project Files", "Project Files"),
        ("d----- 2026/12/27  11:23      AM Test", "AM Test"),
        (
            "2026/12/26  16:43    <DIR>          文件“1.txt”文件夹",
            "文件“1.txt”文件夹",
        ),
        (
            "-a---   2026/12/27  18:38       45321   My Build.zip",
            "My Build.zip",
        ),
        (
            "2026/12/27  10:33    1,245,678   中文 应用.zip",
            "中文 应用.zip",
        ),
        ("12/27/2026  11:23 AM     142   Read Me", "Read Me"),
        (
            "-a----   12/27/2026 11:23 PM   0 My  blank file",
            "My  blank file",
        ),
        ("PS D:\\My> cd tools", "tools"),
        ("cd “My Project”", "My Project"),
        ("cd 'New Folder'", "New Folder"),
    ] {
        assert_hit(line, dir, Target::Path(dir.into()));
    }
    for line in [
        "status “Ready”",
        "download completed",
        "cd -",
        "cmd /?",
        "error: failed",
    ] {
        for i in 0..=line.len() {
            assert!(find(line, i).is_none(), "{line:?} at {i}");
        }
    }
}
