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
    ] {
        for (i, _) in s.char_indices() {
            assert!(find(s, i).is_none(), "{s:?}");
        }
    }
}

#[test]
fn shell_prompts_and_directory_listings_keep_folder_names() {
    for (line, dir) in [
        ("lemon@lemon:/mnt/c/Users/anxia$ ls", "/mnt/c/Users/anxia"),
        ("root@host:~/My Project# ", "~/My Project"),
        (
            "2026/12/11  10:33    <DIR>          项目 foo   ",
            "项目 foo",
        ),
        ("d-----        2026/12/1   18:38                bin", "bin"),
        ("d----  2026/12/1   18:38    Build Files", "Build Files"),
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
