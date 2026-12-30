use std::ops::Range;

const LONGEST_NAME: usize = 80;
const BLACK_FLAG: char = '\u{1F3F4}';

pub fn find(text: &str) -> Vec<(Range<usize>, char)> {
    let mut found = Vec::new();
    if text
        .bytes()
        .all(|byte| (0x20..0x7F).contains(&byte) || byte == b'\t')
    {
        return found;
    }
    let mut previous = None;
    let mut in_flag = false;
    let mut start = 0;
    for ch in text.chars() {
        let end = start + ch.len_utf16();
        in_flag = ch == BLACK_FLAG || in_flag && is_tag(ch);
        let after_special = found
            .last()
            .is_some_and(|(range, _): &(Range<usize>, char)| range.end == start);
        if is_special(ch, previous.filter(|_| !after_special), in_flag) {
            found.push((start..end, ch));
        }
        previous = Some(ch);
        start = end;
    }
    found
}

pub fn shown(text: &str) -> String {
    let mut specials = find(text).into_iter().peekable();
    let mut shown = String::with_capacity(text.len());
    let mut place = 0;
    for ch in text.chars() {
        let is_special = specials.next_if(|(range, _)| range.start == place).is_some();
        match ch {
            '\t' | '\n' | '\r' => shown.push(' '),
            _ if is_special => shown.extend(std::iter::repeat_n('\u{FFFD}', ch.len_utf16())),
            _ => shown.push(ch),
        }
        place += ch.len_utf16();
    }
    shown
}

pub fn shown_short(text: &str) -> String {
    let shown = shown(text);
    let count = shown.chars().count();
    if count <= LONGEST_NAME {
        return shown;
    }
    let half = LONGEST_NAME / 2;
    let start = shown.chars().take(half);
    let end = shown.chars().skip(count - half);
    start.chain(['…']).chain(end).collect()
}

pub fn label(ch: char) -> String {
    match u32::from(ch) {
        0 => "\\0".to_owned(),
        code @ ..=0xFF => format!("\\x{code:02X}"),
        code => format!("U+{code:04X}"),
    }
}

fn is_special(ch: char, previous: Option<char>, in_flag: bool) -> bool {
    match ch {
        '\t' | '\n' | '\r' => false,
        '\u{00AD}' | '\u{FEFF}' | '\u{FFFC}' | '\u{180E}' => true,
        '\u{200B}' | '\u{200E}' | '\u{200F}' | '\u{2028}' | '\u{2029}' => true,
        '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{206F}' => true,
        '\u{200C}' | '\u{200D}' => previous.is_none_or(|ch| ch.is_ascii() || is_european(ch)),
        ch if is_tag(ch) => !in_flag,
        ch => ch.is_control(),
    }
}

fn is_tag(ch: char) -> bool {
    ('\u{E0000}'..='\u{E007F}').contains(&ch)
}

fn is_european(ch: char) -> bool {
    ('\u{0080}'..='\u{052F}').contains(&ch) && !matches!(ch, '©' | '®')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(text: &str) -> Vec<String> {
        find(text).into_iter().map(|(_, ch)| label(ch)).collect()
    }

    #[test]
    fn finds_hidden_characters() {
        assert_eq!(
            labels("a\0b\u{7}\u{1b}\u{7f}\u{85}"),
            ["\\0", "\\x07", "\\x1B", "\\x7F", "\\x85"]
        );
        assert_eq!(
            labels("па\u{200B}роль\u{202E}\u{FEFF}"),
            ["U+200B", "U+202E", "U+FEFF"]
        );
        assert_eq!(labels("a\u{200D}b\u{E0041}"), ["U+200D", "U+E0041"]);
        assert_eq!(labels("n\u{200D}\u{200D}m"), ["U+200D", "U+200D"]);
        assert_eq!(labels("a\u{2066}b\u{2069}"), ["U+2066", "U+2069"]);
        assert_eq!(find("👋\0"), [(2..3, '\0')]);
    }

    #[test]
    fn shows_names_on_one_line() {
        assert_eq!(shown("rlo\u{202E}fdp"), "rlo\u{FFFD}fdp");
        assert_eq!(shown("a\nb\tc\0"), "a b c\u{FFFD}");
        assert_eq!(shown("отчёт 👨\u{200D}👩.md"), "отчёт 👨\u{200D}👩.md");
        for text in ["x\u{E0041}y", "\u{2066}я👋\0"] {
            assert_eq!(shown(text).encode_utf16().count(), text.encode_utf16().count());
        }
        assert_eq!(shown_short("short"), "short");
        let long = shown_short(&format!("start{}end", "я".repeat(500)));
        assert!(long.starts_with("start") && long.ends_with("end") && long.chars().count() == 81);
    }

    #[test]
    fn ignores_ordinary_text() {
        assert!(labels("tab\t, текст\u{A0}№\u{202F}1 — «ё»\r\n").is_empty());
        assert!(labels("👨\u{200D}👩\u{200D}👧 ❤\u{FE0F}\u{200D}🔥 می\u{200C}خواهم").is_empty());
        assert!(labels("🏴\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}").is_empty());
    }
}
