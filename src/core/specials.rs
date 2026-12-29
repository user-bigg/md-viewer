use std::ops::Range;

const TERMINAL: &str = "Not text but a command for a terminal. Often left over from copying program output.";
const INVISIBLE: &str = "Takes no space, so words, links and passwords look right but do not match.";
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

pub fn label(ch: char) -> String {
    match u32::from(ch) {
        0 => "\\0".to_owned(),
        code @ ..=0xFF => format!("\\x{code:02X}"),
        code => format!("U+{code:04X}"),
    }
}

pub fn explain(ch: char) -> String {
    let (name, effect) = match ch {
        '\0' => (
            "Null character",
            "Usually means binary data or text saved in another encoding.",
        ),
        '\u{07}' => ("Bell", TERMINAL),
        '\u{08}' => ("Backspace", TERMINAL),
        '\u{1B}' => (
            "Escape",
            "Starts color codes and other commands when the text is printed in a terminal.",
        ),
        '\u{7F}' => ("Delete character", TERMINAL),
        '\u{0B}' | '\u{0C}' | '\u{85}' | '\u{2028}' | '\u{2029}' => (
            "Unusual line break",
            "Some programs start a new line here, others do not.",
        ),
        '\u{AD}' => (
            "Soft hyphen",
            "Shows only where a word is split between lines. Search may not find the word.",
        ),
        '\u{200B}' => ("Zero-width space", INVISIBLE),
        '\u{200C}' => ("Zero-width non-joiner", INVISIBLE),
        '\u{200D}' => ("Zero-width joiner", INVISIBLE),
        '\u{2060}' => ("Word joiner", INVISIBLE),
        '\u{FEFF}' => ("Byte order mark", INVISIBLE),
        '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' => (
            "Text direction mark",
            "Can show text in a different order than it is stored, which hides what it really says.",
        ),
        '\u{FFFC}' => (
            "Object placeholder",
            "Marks the place of a picture or another object that was lost when the text was copied.",
        ),
        ch if is_tag(ch) => (
            "Tag character",
            "Invisible, but can carry a hidden message that programs read and people do not see.",
        ),
        '\u{80}'..='\u{9F}' => (
            "Control character",
            "Usually a sign of text read in the wrong encoding.",
        ),
        ch if ch.is_control() => ("Control character", TERMINAL),
        _ => ("Invisible character", INVISIBLE),
    };
    let code = u32::from(ch);
    let place = match ch {
        '\u{2029}' => "at the start of the next line",
        _ => "after the badge",
    };
    format!("{name}, U+{code:04X}\n{effect}\nTo remove it, click {place} and press ⌫.")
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
    fn explains_every_hidden_character() {
        assert!(explain('\u{200B}').starts_with("Zero-width space, U+200B\n"));
        assert!(explain('\u{7}').starts_with("Bell, U+0007\n"));
        assert!(explain('\u{E0041}').starts_with("Tag character, U+E0041\n"));
        for (_, ch) in (0..=0xE_007F)
            .filter_map(char::from_u32)
            .flat_map(|ch| find(&ch.to_string()))
        {
            assert_eq!(explain(ch).lines().count(), 3);
        }
    }

    #[test]
    fn ignores_ordinary_text() {
        assert!(labels("tab\t, текст\u{A0}№\u{202F}1 — «ё»\r\n").is_empty());
        assert!(labels("👨\u{200D}👩\u{200D}👧 ❤\u{FE0F}\u{200D}🔥 می\u{200C}خواهم").is_empty());
        assert!(labels("🏴\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}").is_empty());
    }
}
