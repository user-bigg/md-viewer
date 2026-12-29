use std::ops::Range;

use super::workspace::is_markdown;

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

pub fn find_bare(source: &str, range: Range<usize>) -> Option<Range<usize>> {
    let text = &source[range.clone()];
    if !text.contains(':') {
        return None;
    }
    let start = ["https://", "http://"]
        .iter()
        .filter_map(|scheme| text.find(scheme))
        .min()?;
    let start = range.start + start;
    if source[..start].ends_with(char::is_alphanumeric) {
        return None;
    }
    let ends_url =
        |ch: char| ch.is_whitespace() || ch.is_control() || matches!(ch, '<' | '>' | '"' | '`' | '|');
    let rest = &source[start..];
    let mut url = &rest[..rest.find(ends_url).unwrap_or(rest.len())];
    loop {
        let trimmed = url.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '*', '_', '~', '»', '…']);
        let has_extra_bracket =
            trimmed.ends_with(')') && trimmed.matches(')').count() > trimmed.matches('(').count();
        let shorter = if has_extra_bracket {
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
    fn finds_bare_addresses() {
        assert_eq!(bare("см. https://a.b/c_d?e=1."), Some("https://a.b/c_d?e=1"));
        assert_eq!(bare("(https://a.b/x_(y))"), Some("https://a.b/x_(y)"));
        assert_eq!(
            bare("«http://example.com/путь»,"),
            Some("http://example.com/путь")
        );
        assert_eq!(bare("https://"), None);
        assert_eq!(bare("xhttps://a.b"), None);
    }
}
