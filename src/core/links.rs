use std::ops::Range;

use super::{settings::MAKE_DEFAULT, workspace::is_markdown};

const SCHEMES: [&str; 3] = ["http://", "https://", "mailto:"];

pub fn is_openable(target: &str) -> bool {
    let has_scheme = SCHEMES.iter().any(|scheme| {
        target
            .get(..scheme.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(scheme) && target.len() > scheme.len())
    });
    has_scheme && !target.chars().any(char::is_control)
}

pub fn local_document(target: &str) -> Option<&str> {
    let path = target.split('#').next().filter(|path| !path.is_empty())?;
    let is_document = is_markdown(path.rsplit('/').next()?);
    let has_scheme = path
        .split_once(':')
        .is_some_and(|(scheme, _)| !scheme.contains('/'));
    (is_document && !has_scheme && !path.starts_with("//")).then_some(path)
}

pub fn is_followed(target: &str) -> bool {
    let is_button = target == MAKE_DEFAULT;
    is_button || is_openable(target) || target.starts_with('#') || local_document(target).is_some()
}

pub fn section(target: &str) -> Option<&str> {
    target.split_once('#').map(|(_, section)| section)
}

pub fn heading_name(text: &str) -> String {
    let kept = text.trim().chars().filter_map(|ch| match ch {
        ' ' => Some('-'),
        '-' | '_' => Some(ch),
        _ => ch.is_alphanumeric().then_some(ch),
    });
    kept.flat_map(char::to_lowercase).collect()
}

pub fn find_bare(source: &str, range: Range<usize>) -> Option<Range<usize>> {
    let text = &source[range.clone()];
    let mut places = text.match_indices("http").map(|(at, _)| at);
    let start = range.start
        + places.find(|&at| {
            let rest = &text[at + 4..];
            rest.starts_with("://") || rest.starts_with("s://")
        })?;
    if source[..start].ends_with(char::is_alphanumeric) {
        return None;
    }
    let ends_url =
        |ch: char| ch.is_whitespace() || ch.is_control() || matches!(ch, '<' | '>' | '"' | '`' | '|');
    let rest = &source[start..];
    let mut url = &rest[..rest.find(ends_url).unwrap_or(rest.len())];
    let opened = url.matches('(').count();
    let mut closed = url.matches(')').count();
    loop {
        let trimmed = url.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '*', '_', '~', '»', '…']);
        let shorter = if trimmed.ends_with(')') && closed > opened {
            closed -= 1;
            &trimmed[..trimmed.len() - 1]
        } else {
            trimmed
        };
        if shorter.len() == url.len() {
            break;
        }
        url = shorter;
    }
    let is_url = url.find("://").is_some_and(|scheme| url.len() > scheme + 3);
    is_url.then(|| start..start + url.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bare(text: &str) -> Option<&str> {
        find_bare(text, 0..text.len()).map(|range| &text[range])
    }

    #[test]
    fn opens_only_web_and_mail() {
        for target in ["https://a.b", "HTTP://a.b", "mailto:a@b.c"] {
            assert!(is_openable(target), "{target}");
        }
        for target in [
            "file:///etc/hosts",
            "javascript:alert(1)",
            "ssh://a",
            "a.md",
            "#top",
            "https://",
            "https://a\0",
        ] {
            assert!(!is_openable(target), "{target}");
        }
    }

    #[test]
    fn recognizes_neighbour_documents() {
        assert_eq!(local_document("../a b.md#top"), Some("../a b.md"));
        assert_eq!(local_document("README.MARKDOWN"), Some("README.MARKDOWN"));
        for target in [
            "#top",
            "a.png",
            "https://a.b/c.md",
            "file:///a.md",
            "//host/a.md",
            "a.app",
        ] {
            assert_eq!(local_document(target), None, "{target}");
        }
    }

    #[test]
    fn names_headings_like_github() {
        for (text, name) in [
            ("MCP", "mcp"),
            ("Build & Deploy", "build--deploy"),
            ("GET /api/v1/build?id=", "get-apiv1buildid"),
            ("Первый раздел: snake_case", "первый-раздел-snake_case"),
        ] {
            assert_eq!(heading_name(text), name);
        }
    }

    #[test]
    fn follows_sections() {
        assert!(is_followed("#mcp") && is_followed("a.md#b"));
        assert!(!is_followed("a.png#b") && !is_followed("file:///a.md#b"));
        assert_eq!(section("a.md#b"), Some("b"));
        assert_eq!(section("a.md"), None);
    }

    #[test]
    fn finds_bare_addresses() {
        assert_eq!(bare("см. https://a.b/c_d?e=1."), Some("https://a.b/c_d?e=1"));
        assert_eq!(bare("(https://a.b/x_(y))"), Some("https://a.b/x_(y)"));
        assert_eq!(
            bare("«http://example.com/путь»,"),
            Some("http://example.com/путь")
        );
        let long = format!("https://a.b/{}", ")".repeat(200_000));
        assert_eq!(bare(&long), Some("https://a.b/"));
        assert_eq!(bare("https://"), None);
        assert_eq!(bare("xhttps://a.b"), None);
    }
}
