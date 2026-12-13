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

fn without_position(s: &str) -> &str {
    // Common diagnostics: src/main.rs:12:7 and main.go(12,7).
    if let Some((base, loc)) = s.strip_suffix(')').and_then(|s| s.rsplit_once('('))
        && !loc.is_empty()
        && loc.bytes().all(|b| b.is_ascii_digit() || b == b',')
    {
        return base;
    }
    let mut path = s;
    for _ in 0..2 {
        if let Some((base, n)) = path.rsplit_once(':')
            && !n.is_empty()
            && n.bytes().all(|b| b.is_ascii_digit())
        {
            path = base;
        } else {
            break;
        }
    }
    path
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

// Use the shell's own delimiters for bare directory names and for paths
// containing spaces. An arbitrary word in a log must remain ordinary text.
fn shell_field(text: &str, point: usize) -> Option<(Range<usize>, Target)> {
    let line = text.trim_start();
    let mut start = text.len() - line.len();
    let value = if let Some((user_host, rest)) = line.split_once(':')
        && user_host.contains('@')
        && !user_host.contains(char::is_whitespace)
        && rest.starts_with(['/', '~'])
        && let Some(end) = rest.match_indices(['$', '#']).find(|(i, _)| {
            rest[i + 1..].is_empty() || rest[i + 1..].starts_with(char::is_whitespace)
        }) {
        start += user_host.len() + 1;
        &rest[..end.0]
    } else if let Some((_, name)) = line.split_once("<DIR>") {
        let name = name.trim_start();
        start = text.len() - name.len();
        name.trim_end()
    } else if line.starts_with('d')
        && line.split_whitespace().next().is_some_and(|mode| {
            (5..=6).contains(&mode.len())
                && mode.contains('-')
                && mode[1..].chars().all(|c| "-arlhs".contains(c))
        })
        && let Some((stamp, name)) = line.trim_end().rsplit_once("   ")
        && stamp.contains(':')
    {
        start += stamp.len() + 3;
        name
    } else {
        return None;
    };
    let hit = start..start + value.len();
    (hit.contains(&point) && valid_path(value)).then(|| (hit, Target::Path(value.into())))
}

pub(super) fn find(text: &str, point: usize) -> Option<(Range<usize>, Target)> {
    let here = text.get(point..)?.chars().next()?;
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

    if let Some(hit) = shell_field(text, point) {
        return Some(hit);
    }
    let field = bounds(text, point, edge);
    let left = text[..field.start].chars().next_back();
    let right = text[field.end..].chars().next();
    let quoted = matches!(
        (left, right),
        (Some('"'), Some('"'))
            | (Some('\''), Some('\''))
            | (Some('\u{60}'), Some('\u{60}'))
            | (Some('“'), Some('”'))
            | (Some('‘'), Some('’'))
    );
    let whole = &text[field.clone()];
    let cd_arg = |i: usize| {
        text[..i]
            .split_whitespace()
            .next_back()
            .is_some_and(|prev| {
                ["cd", "chdir", "pushd", "Set-Location"]
                    .iter()
                    .any(|cmd| prev.eq_ignore_ascii_case(cmd))
            })
    };
    if quoted
        && (resembles_path(whole) || (cd_arg(field.start - left?.len_utf8()) && valid_path(whole)))
    {
        return Some((field, Target::Path(whole.into())));
    }
    // Preserve spaces in a drive path in a prompt, a table field or a log.
    let (first, last) = (
        text[..point]
            .rfind("  ")
            .map_or(field.start, |n| field.start.max(n + 2)),
        text[point..]
            .find("  ")
            .map_or(field.end, |n| field.end.min(point + n)),
    );
    let wide = &text[first..last];
    let trimmed = wide
        .char_indices()
        .find(|(i, _)| drive(&wide[*i..]) && (*i == 0 || wide[..*i].ends_with([' ', '='])))
        .map_or_else(|| wide.trim_start(), |(i, _)| &wide[i..]);
    let start = first + wide.len() - trimmed.len();
    let candidate = without_position(trimmed.trim_end());
    if drive(candidate)
        && candidate.contains(' ')
        && valid_path(candidate)
        && !candidate
            .split(' ')
            .skip(1)
            .any(|part| drive(part) || part.starts_with('-'))
    {
        let hit = start..start + candidate.len();
        if hit.contains(&point) {
            return Some((hit, Target::Path(candidate.into())));
        }
    }
    if here.is_whitespace() {
        return None;
    }
    let token = word.trim_start_matches(['(', '[', '{']);
    let token = token
        .split_once('=')
        .filter(|(key, _)| !key.contains(['\\', '/']))
        .map_or(token, |(_, value)| value);
    let start = range.start + word.len() - token.len();
    if token == "/?" {
        return None;
    }
    let path = if matches!(token, "." | "..") {
        token
    } else {
        without_position(clean_end(token))
    };
    let hit = start..start + path.len();
    (hit.contains(&point)
        && (resembles_path(path) || (cd_arg(start) && !path.starts_with('-') && valid_path(path))))
    .then(|| (hit, Target::Path(path.into())))
}
