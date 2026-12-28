use std::net::{IpAddr, Ipv6Addr};
use std::ops::Range;

use super::Target;

// These characters can disguise where a link ends or reverse its visible host.
fn unsafe_char(c: char) -> bool {
    c.is_control()
        || matches!(c,'\u{200b}'..='\u{200f}'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'|'\u{feff}')
}

fn authority_is_valid(authority: &str) -> bool {
    if authority.is_empty() || authority.contains(['@', '\\', '"', '<', '>', '|']) {
        return false;
    }
    let (name, port) = if let Some(addr) = authority.strip_prefix('[') {
        let Some((ip, tail)) = addr.split_once(']') else {
            return false;
        };
        if ip.parse::<Ipv6Addr>().is_err() {
            return false;
        }
        return tail.is_empty() || tail.strip_prefix(':').is_some_and(valid_port);
    } else if let Some((name, port)) = authority.rsplit_once(':') {
        (name, Some(port))
    } else {
        (authority, None)
    };
    !name.trim_matches('.').is_empty()
        && !name.contains([':', '[', ']', '%'])
        && port.is_none_or(valid_port)
}

fn valid_port(s: &str) -> bool {
    s.bytes().all(|c| c.is_ascii_digit()) && s.parse::<u16>().is_ok_and(|p| p > 0)
}

/// Only browser addresses are ever passed to a protocol handler. WebSocket
/// endpoints can be copied; a file URI must resolve through our path handling.
pub(super) fn uri(value: &str) -> Option<Target> {
    if value.len() > 32768 || value.chars().any(|c| unsafe_char(c) || c.is_whitespace()) {
        return None;
    }
    let (scheme, rest) = value.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    if scheme.eq_ignore_ascii_case("file") {
        if !authority.is_empty() && !authority.eq_ignore_ascii_case("localhost") {
            return None;
        }
        let raw = rest[authority.len()..].split(['?', '#']).next()?;
        let decoded = percent_decode(raw)?;
        let path = if decoded.starts_with('/') && drive(&decoded[1..]) {
            &decoded[1..]
        } else {
            &decoded
        };
        return ((drive(path) || path.starts_with('/')) && valid_path(path))
            .then(|| Target::Path(path.into()));
    }
    if !authority_is_valid(authority) || rest.contains(['\\', '"', '<', '>']) {
        return None;
    }
    match scheme.to_ascii_lowercase().as_str() {
        "http" | "https" => Some(Target::Web(value.into())),
        "ws" | "wss" => Some(Target::Socket(value.into())),
        _ => None,
    }
}

fn percent_decode(value: &str) -> Option<String> {
    let mut bytes = value.bytes();
    let mut result = Vec::with_capacity(value.len());
    while let Some(ch) = bytes.next() {
        if ch == b'%' {
            let high = (bytes.next()? as char).to_digit(16)?;
            let low = (bytes.next()? as char).to_digit(16)?;
            result.push((high * 16 + low) as u8);
        } else {
            result.push(ch);
        }
    }
    String::from_utf8(result).ok()
}

fn host_port(value: &str) -> Option<Target> {
    let authority = value.split(['/', '?', '#']).next()?;
    if authority
        .get(..4)
        .is_some_and(|s| s.eq_ignore_ascii_case("www."))
        && authority[4..].contains('.')
    {
        return uri(&format!("https://{value}"));
    }
    let (host, port) = authority.rsplit_once(':')?;
    if !valid_port(port) {
        return None;
    }
    let host = if host.eq_ignore_ascii_case("localhost") {
        host
    } else {
        let ip = host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .parse::<IpAddr>()
            .ok()?;
        if ip.is_unspecified() {
            if ip.is_ipv6() { "[::1]" } else { "127.0.0.1" }
        } else {
            host
        }
    };
    uri(&format!(
        "http://{host}:{port}{}",
        &value[authority.len()..]
    ))
}

pub(crate) fn drive(s: &str) -> bool {
    matches!(s.as_bytes(),[c,b':',b'/'|b'\\',..] if c.is_ascii_alphabetic())
}

pub(crate) fn valid_path(path: &str) -> bool {
    if path.is_empty() || path.len() > 32768 || path.starts_with(r"\\") {
        return false;
    }
    let rest = if drive(path) { &path[2..] } else { path };
    !path.starts_with("//")
        && !path.starts_with(r"/\")
        && !path.starts_with(r"\/")
        && !path.chars().any(unsafe_char)
        && !rest.contains([':', '*', '?', '"', '<', '>', '|'])
}

fn edge(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '"' | '\''
                | '\u{60}'
                | '<'
                | '>'
                | '|'
                | '“'
                | '”'
                | '‘'
                | '’'
                | '「'
                | '」'
                | '『'
                | '』'
                | '（'
                | '）'
                | '【'
                | '】'
                | '《'
                | '》'
                | '，'
                | '。'
                | '、'
                | '；'
                | '：'
                | '！'
                | '？'
                | '…'
                | '\u{2500}'..='\u{257f}'
        )
}

fn separated(c: char) -> bool {
    c.is_whitespace() || edge(c)
}

fn bounds(s: &str, p: usize, stop: impl Fn(char) -> bool) -> Range<usize> {
    let start = s[..p]
        .char_indices()
        .rev()
        .find(|(_, c)| stop(*c))
        .map_or(0, |(i, c)| i + c.len_utf8());
    let end = p + s[p..].find(stop).unwrap_or(s.len() - p);
    start..end
}

/// Keep balanced parentheses inside URLs, as in documentation page names.
fn clean_end(mut s: &str) -> &str {
    let mut balance = [0i32; 3];
    for c in s.chars() {
        match c {
            '(' => balance[0] += 1,
            ')' => balance[0] -= 1,
            '[' => balance[1] += 1,
            ']' => balance[1] -= 1,
            '{' => balance[2] += 1,
            '}' => balance[2] -= 1,
            _ => {}
        }
    }
    loop {
        s = s.trim_end_matches(['.', ',', ';', ':', '!', '?']);
        let index = match s.as_bytes().last() {
            Some(b')') => 0,
            Some(b']') => 1,
            Some(b'}') => 2,
            _ => break,
        };
        if balance[index] >= 0 {
            break;
        }
        balance[index] += 1;
        s = &s[..s.len() - 1];
    }
    s
}

fn annotation_end(s: &str) -> bool {
    let s = s.strip_prefix('.').unwrap_or(s);
    s.is_empty() || s.starts_with([' ', ',', ';', ')', ']', '}', '!', '?'])
}

// A path may end with a compiler location, even when its name contains spaces.
// Accept :12:3 and (12, 3) but reject partial locations and stream names.
fn location(s: &str, paren: bool) -> bool {
    fn number(s: &str) -> Option<&str> {
        let rest = s.trim_start_matches(|c: char| c.is_ascii_digit());
        (rest.len() < s.len()).then_some(rest)
    }
    let Some(mut rest) = number(s) else {
        return false;
    };
    if paren {
        if let Some(column) = rest.strip_prefix(',') {
            let Some(tail) = number(column.trim_start()) else {
                return false;
            };
            rest = tail;
        }
        let Some(tail) = rest.strip_prefix(')') else {
            return false;
        };
        rest = tail;
    } else if let Some(tail) = rest.strip_prefix(':').and_then(number) {
        rest = tail;
    }
    annotation_end(rest.strip_prefix(':').unwrap_or(rest))
}

// Only scan a short lookahead for sizes. A long line full of opening brackets
// must not cause a full suffix scan at each bracket.
fn file_size(s: &str) -> bool {
    let s = s[..s.floor_char_boundary(64.min(s.len()))].trim_start();
    let s = ["文件大小", "大小", "file size", "size"]
        .into_iter()
        .find_map(|key| {
            s.get(..key.len())?
                .eq_ignore_ascii_case(key)
                .then(|| s[key.len()..].trim_start_matches([' ', ':', '：', '=']))
        })
        .unwrap_or(s);
    if !s.starts_with(|c: char| c.is_ascii_digit()) {
        return false;
    }
    let rest = s
        .trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, ',' | '.'))
        .trim_start();
    let end = rest
        .find(|c: char| !c.is_alphabetic())
        .unwrap_or(rest.len());
    let (unit, tail) = rest.split_at(end);
    let tail = tail.strip_prefix([')', ']']).unwrap_or(tail);
    (annotation_end(tail) || tail.starts_with(edge))
        && [
            "B", "KB", "MB", "GB", "TB", "KiB", "MiB", "GiB", "TiB", "byte", "bytes", "字节",
        ]
        .iter()
        .any(|u| unit.eq_ignore_ascii_case(u))
}

fn rooted(s: &str) -> bool {
    drive(s)
        || s.starts_with(['/', '\\'])
        || ["./", ".\\", "../", "..\\", "~/", "~\\"]
            .iter()
            .any(|prefix| s.starts_with(prefix))
}

// The range stops at the column boundary. Read size labels across a full-width
// colon, which is otherwise a field separator. No filesystem I/O on hover.
fn path_prefix(text: &str, field: Range<usize>) -> &str {
    let s = &text[field.clone()];
    let last_sep = s.rfind(['/', '\\']).unwrap_or(0);
    let mut path = s;
    for (i, ch) in s.match_indices([':', '(', '[', ' ', ',', ';']) {
        let after = &s[i + 1..];
        let size = || file_size(&text[field.start + i + 1..]);
        let end = match ch {
            ":" => after.starts_with(' ') || location(after, false),
            "(" | "[" => size() || (ch == "(" && !s[..i].ends_with(' ') && location(after, true)),
            " " => {
                size()
                    || rooted(after)
                    || (i > last_sep && after.starts_with('-'))
                    || ["&& ", "→ ", "· ", "= ", "— ", "– "]
                        .iter()
                        .any(|sep| after.starts_with(sep))
                    || after == "="
            }
            _ => i > last_sep && after.starts_with(' '),
        };
        if end {
            path = s[..i].trim_end();
            break;
        }
    }
    // Inspect prose only after stripping explicit annotations. Dots in
    // "my.app copy.zip (3 MB)" or "My.App backup" belong to the name.
    if !has_extension(path)
        && !text[field.end..].trim_start().starts_with('>')
        && let Some(sep) = path.rfind(['/', '\\'])
    {
        let name = &path[sep + 1..];
        for (i, _) in name.match_indices(' ') {
            if name[i + 1..].starts_with(['(', '[']) || name.ends_with(['.', '!', '?']) {
                let part = name[..i].rsplit(' ').next().unwrap();
                if !part.starts_with('.') && has_extension(part) {
                    return &path[..sep + 1 + i];
                }
            }
        }
    }
    path
}

fn path_token(word: &str) -> &str {
    let token = word.trim_start_matches(['(', '[', '{']);
    if let Some((label, path)) = token.split_once(':')
        && !label.contains(['\\', '/'])
        && drive(path)
    {
        return path;
    }
    token
        .split_once('=')
        .filter(|(key, _)| !key.contains(['\\', '/']))
        .map_or(token, |(_, value)| value)
}

fn resembles_path(s: &str) -> bool {
    if !valid_path(s) {
        return false;
    }
    if s.contains(['/', '\\'])
        || matches!(
            s,
            "." | ".." | "~" | "Makefile" | "Dockerfile" | "LICENSE" | "README"
        )
    {
        return true;
    }
    has_extension(s)
}

fn has_extension(s: &str) -> bool {
    s.rsplit_once('.').is_some_and(|(_, ext)| {
        !ext.is_empty()
            && ext.len() <= 20
            && ext.chars().any(char::is_alphabetic)
            && ext
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
    })
}

fn address(word: &str) -> Option<(usize, Target)> {
    if let Some(scheme) = word.find("://") {
        let prefix = &word[..scheme];
        let start = prefix
            .trim_end_matches(|c: char| c.is_ascii_alphabetic())
            .len();
        if start > 0 && !prefix[..start].ends_with(['=', ':', '(', '[', '{', ',', ';', '@', '→'])
        {
            return None;
        }
        let value = clean_end(&word[start..]);
        return Some((start, uri(value)?));
    }
    let value = word.trim_start_matches(['(', '{']);
    let value = if value.starts_with('[') && !value.contains("]:") {
        &value[1..]
    } else {
        value
    };
    let value = value
        .split_once('=')
        .filter(|(a, _)| !a.contains(['/', ':']))
        .map_or(value, |(_, v)| v);
    let start = word.len() - value.len();
    Some((start, host_port(clean_end(value))?))
}

// Parse the fixed columns of a CMD or PowerShell listing. The entire final
// column is the name, even when it contains spaces or resembles a size.
fn listing_name(line: &str) -> Option<&str> {
    fn column(s: &str) -> Option<(&str, &str)> {
        let (value, rest) = s.split_once(char::is_whitespace)?;
        Some((value, rest.trim_start()))
    }
    let (first, rest) = column(line)?;
    if first == "<DIR>" {
        return Some(rest);
    }
    let mode = first.starts_with(['d', '-'])
        && (5..=6).contains(&first.len())
        && first[1..].chars().all(|c| "-arlhs".contains(c));
    let (date, rest) = if mode {
        column(rest)?
    } else {
        // CMD pads the date column. A timestamp and a numeric log prefix
        // alone do not imply that the remainder is a directory listing.
        if !line[first.len()..].starts_with("  ") {
            return None;
        }
        (first, rest)
    };
    if !date.starts_with(|c: char| c.is_ascii_digit())
        || date.matches(['/', '-', '.']).count() != 2
        || !date
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '/' | '-' | '.'))
    {
        return None;
    }
    let (time, rest) = rest.split_once(char::is_whitespace)?;
    if !time.contains(':') || !time.chars().all(|c| c.is_ascii_digit() || c == ':') {
        return None;
    }
    let rest = match column(rest) {
        Some(("AM" | "PM", name)) => name,
        _ => rest.trim_start(),
    };
    if mode && first.starts_with('d') {
        return Some(rest);
    }
    let (size, name) = column(rest)?;
    (size == "<DIR>"
        || (size.starts_with(|c: char| c.is_ascii_digit())
            && size
                .chars()
                .all(|c| c.is_ascii_digit() || matches!(c, ',' | '.'))))
    .then_some(name)
}

fn cd_arg(prefix: &str) -> bool {
    prefix.split_whitespace().next_back().is_some_and(|prev| {
        ["cd", "chdir", "pushd", "Set-Location"]
            .iter()
            .any(|cmd| prev.eq_ignore_ascii_case(cmd))
    })
}

// Quoting takes precedence over punctuation within filenames. Keep rejected
// URI schemes and non-visible cells out of plain path detection.
fn quoted_path(text: &str, point: usize) -> Option<(Range<usize>, Target)> {
    for (open, close) in [
        ('"', '"'),
        ('\'', '\''),
        ('\u{60}', '\u{60}'),
        ('“', '”'),
        ('‘', '’'),
    ] {
        let Some(left) = text[..point].rfind(open) else {
            continue;
        };
        let Some(right) = text[point..].find(close) else {
            continue;
        };
        if right == 0 {
            continue;
        }
        let hit = left + open.len_utf8()..point + right;
        let value = &text[hit.clone()];
        if let Some(address) = host_port(value) {
            return Some((hit, address));
        }
        if value == value.trim()
            && !value.contains("://")
            && (resembles_path(value) || (cd_arg(&text[..left]) && valid_path(value)))
        {
            return Some((hit, Target::Path(value.into())));
        }
    }
    None
}

pub(super) fn find(text: &str, point: usize) -> Option<(Range<usize>, Target)> {
    let here = text.get(point..)?.chars().next()?;
    let line = text.trim_start();
    if let Some(name) = listing_name(line)
        && !name.contains(['/', '\\'])
        && valid_path(name)
    {
        let start = text.len() - name.len();
        let name = name.trim_end();
        let hit = start..start + name.len();
        return hit
            .contains(&point)
            .then(|| (hit, Target::Path(name.into())));
    }
    if let Some(hit) = quoted_path(text, point) {
        return Some(hit);
    }
    if edge(here) {
        return None;
    }
    let range = bounds(text, point, separated);
    let word = &text[range.clone()];
    if let Some((skip, target)) = address(word) {
        let first = range.start + skip;
        let hit = first..first + clean_end(&word[skip..]).len();
        return hit.contains(&point).then_some((hit, target));
    }
    if word.contains("://") {
        return None;
    }

    if let Some((user_host, rest)) = line.split_once(':')
        && user_host.contains('@')
        && !user_host.contains(char::is_whitespace)
        && rest.starts_with(['/', '~'])
        && let Some((end, _)) = rest.match_indices(['$', '#']).find(|(i, _)| {
            rest[i + 1..].is_empty() || rest[i + 1..].starts_with(char::is_whitespace)
        })
    {
        let start = text.len() - rest.len();
        let hit = start..start + end;
        if hit.contains(&point) && valid_path(&rest[..end]) {
            return Some((hit, Target::Path(rest[..end].into())));
        }
    }
    let field = bounds(text, point, edge);
    let right = text[field.end..].chars().next();
    // Preserve spaces inside a prompt, a table column or a diagnostic.
    let (first, last) = (
        text[..point]
            .rfind("  ")
            .map_or(field.start, |n| field.start.max(n + 2)),
        text[point..]
            .find("  ")
            .map_or(field.end, |n| field.end.min(point + n)),
    );
    let wide = text[first..last].trim_end();
    if wide.contains(' ') {
        let mut start = first;
        let mut origin = None;
        let last_sep = wide.rfind(['/', '\\']).map_or(first, |i| first + i);
        for part in wide.split(' ') {
            let head = path_token(part);
            let from = start + part.len() - head.len();
            if from > point {
                break;
            }
            if rooted(head) {
                origin = Some(from);
            } else if origin.is_none()
                && head.contains(['/', '\\'])
                && !head.starts_with('-')
                && !has_extension(head)
                && valid_path(head)
            {
                // In "git diff src/tools tests/a.rs:12" the two paths are
                // separate arguments. A labeled or standalone column can
                // instead contain a space in a relative directory name.
                let label = text[first..from].trim_end();
                if label.is_empty() || label.ends_with([':', '=']) || last_sep < start + part.len()
                {
                    origin = Some(from);
                }
            }
            start += part.len() + 1;
        }
        if let Some(from) = origin {
            let end = first + wide.len();
            let prefix = path_prefix(text, from..end);
            let candidate = clean_end(prefix);
            let hit = from..from + candidate.len();
            if hit.contains(&point)
                && candidate.contains(' ')
                && (drive(candidate)
                    || prefix.len() < end - from
                    || (candidate.starts_with('~') && right == Some('>')))
                && valid_path(candidate)
            {
                return Some((hit, Target::Path(candidate.into())));
            }
        }
    }
    if here.is_whitespace() {
        return None;
    }
    let token = path_token(word);
    let start = range.start + word.len() - token.len();
    if token == "/?" || file_size(token) {
        return None;
    }
    let path = if matches!(token, "." | "..") {
        token
    } else {
        // A position such as (12, 7) may cross the word boundary.
        let prefix = path_prefix(text, start..last);
        clean_end(&prefix[..prefix.len().min(token.len())])
    };
    let hit = start..start + path.len();
    (hit.contains(&point)
        && (resembles_path(path)
            || (cd_arg(&text[..start]) && !path.starts_with('-') && valid_path(path))))
    .then(|| (hit, Target::Path(path.into())))
}
