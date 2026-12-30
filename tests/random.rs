mod common;

use std::time::Instant;

use md_viewer::core::{
    keys::{self, Key},
    lines,
    markdown::parse,
    style::style,
};

const PIECES: &[&str] = &[
    "- ",
    "1. ",
    "10) ",
    "- [x] ",
    "> ",
    ">",
    "\t",
    "  ",
    "    ",
    "\n",
    "\n\n",
    "\r\n",
    "\r",
    "\0",
    "\u{7}",
    "\u{2028}",
    "\u{2029}",
    "\u{85}",
    "\u{B}",
    "\u{C}",
    "\u{A0}",
    "\u{200B}",
    "\u{FEFF}",
    "\u{202E}",
    "```",
    "```rust\n",
    "~~~\n",
    "`",
    "``",
    "**",
    "*",
    "~~",
    "[a](b)",
    "![x](y.png)",
    "![",
    "](",
    "# ",
    "### ",
    "===",
    "---",
    "| a | b |\n|---|---|\n| c | d |",
    "|",
    "| x |\n|---|\n",
    "текст",
    "мир ",
    "👋🏽",
    "👨\u{200D}👩\u{200D}👧",
    "日本語",
    "abc",
    "\\",
    "<b>",
    "</b>",
    "e\u{301}",
    "\u{E0041}",
    "&amp;",
];

struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit as u64) as usize
    }
}

#[test]
fn random_documents_keep_their_text() {
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    for _ in 0..6_000 {
        let source: String = (0..=random.below(12))
            .map(|_| PIECES[random.below(PIECES.len())])
            .collect();
        check(&source, &mut random);
    }
    check(include_str!("../docs/example.md"), &mut random);
}

fn check(source: &str, random: &mut Random) {
    let units: Vec<u16> = source.encode_utf16().collect();
    let blocks = parse(source);
    let mut position = 0;
    for block in &blocks {
        assert_eq!(block.start, position, "{source:?}");
        position += block.len;
        let caret = Some(random.below(block.len + 1));
        for caret in [None, caret] {
            let mut inside = 0;
            for line in style(block, caret, true, &|_| true) {
                assert_eq!(line.start, inside, "{source:?}");
                let mut covered = 0;
                for (range, _) in &line.runs {
                    assert_eq!(range.start, covered, "{source:?}");
                    covered = range.end;
                }
                assert_eq!(covered, line.len, "{source:?}");
                inside += line.len;
            }
            assert_eq!(inside, block.len, "{source:?}");
        }
        let text = &units[block.start..block.start + block.len];
        for key in [
            Key::Enter,
            Key::ShiftEnter,
            Key::Backspace,
            Key::Delete,
            Key::Tab,
            Key::BackTab,
            Key::Pipe,
            Key::ClearBefore,
            Key::ClearAfter,
        ] {
            for caret in 0..=block.len {
                let is_inside_pair = text
                    .get(caret)
                    .is_some_and(|unit| (0xDC00..0xE000).contains(unit));
                let is_inside_newline = caret > 0 && text[caret - 1] == 13 && text.get(caret) == Some(&10);
                if is_inside_pair || is_inside_newline {
                    continue;
                }
                if let Some(edit) = keys::edit(block, text, caret, key, lines::newline_of(source)) {
                    let context = format!("{key:?} at {caret} in {source:?} gives {edit:?}");
                    assert!(edit.range.end <= block.len, "{context}");
                    let removed = String::from_utf16(&text[edit.range.clone()]).expect(&context);
                    if !matches!(key, Key::Backspace | Key::ClearBefore | Key::ClearAfter) {
                        let kept = |text: &str| -> String {
                            text.chars()
                                .filter(|ch| ch.is_alphabetic() && *ch != 'x')
                                .collect()
                        };
                        assert_eq!(kept(&removed), kept(&edit.text), "{context}");
                    }
                }
            }
        }
    }
    assert_eq!(position, units.len(), "{source:?}");
}

#[test]
fn deep_nesting_does_not_freeze() {
    let quotes = format!("{}a\n{}", ">".repeat(3_000), "b\n".repeat(100));
    let deepest = parse(&quotes)
        .iter()
        .flat_map(|block| style(block, None, false, &|_| true))
        .map(|line| line.look.nesting.len())
        .max();
    assert!(
        deepest.is_some_and(|depth| (10..=100).contains(&depth)),
        "{deepest:?}"
    );

    let strong = |depth| format!("{}{}", "**a ".repeat(depth), "a** ".repeat(depth));
    common::grows_evenly(1_500, |depth| {
        let source = strong(depth);
        let started = Instant::now();
        for block in parse(&source) {
            style(&block, None, false, &|_| true);
        }
        started.elapsed()
    });
}
