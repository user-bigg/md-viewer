use std::ops::Range;

use super::markdown::{Block, Span, SpanKind};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Visibility {
    #[default]
    Normal,
    Pale,
    Hidden,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Style {
    pub heading: u8,
    pub hanging_hashes: u8,
    pub bold: bool,
    pub italic: bool,
    pub strikethrough: bool,
    pub link: bool,
    pub code: bool,
    pub code_block: bool,
    pub visibility: Visibility,
}

pub type Run = (Range<usize>, Style);

pub fn runs(block: &Block, selection: Option<&Range<usize>>) -> Vec<Run> {
    let mut edges = vec![0, block.len];
    for span in &block.spans {
        edges.extend([
            span.range.start,
            span.content.start,
            span.content.end,
            span.range.end,
        ]);
        if matches!(span.kind, SpanKind::Heading(_)) && span.content.start > span.range.start {
            edges.extend([span.range.start + 1, span.content.start - 1]);
        }
    }
    edges.sort_unstable();
    edges.dedup();

    let mut runs: Vec<Run> = Vec::new();
    let mut upcoming = block.spans.iter().peekable();
    let mut active: Vec<&Span> = Vec::new();
    for pair in edges.windows(2) {
        let segment = pair[0]..pair[1];
        while let Some(span) = upcoming.next_if(|span| span.range.start <= segment.start) {
            active.push(span);
        }
        active.retain(|span| span.range.end > segment.start);
        let mut style = Style::default();
        for span in &active {
            apply(&mut style, span, &segment, is_revealed(span, selection));
        }
        match runs.last_mut() {
            Some((range, last)) if *last == style => range.end = segment.end,
            _ => runs.push((segment, style)),
        }
    }
    runs
}

fn is_revealed(span: &Span, selection: Option<&Range<usize>>) -> bool {
    selection.is_some_and(|s| s.start <= span.range.end && s.end >= span.range.start)
}

fn apply(style: &mut Style, span: &Span, segment: &Range<usize>, revealed: bool) {
    let in_content = span.content.start <= segment.start && segment.end <= span.content.end;
    let mut keep = revealed;
    match span.kind {
        SpanKind::Heading(level) => {
            style.heading = level;
            let prefix = span.content.start - span.range.start;
            if prefix > 0 {
                let first = segment.start == span.range.start;
                let gap = segment.end == span.content.start;
                keep |= first || gap;
                if span.range.start == 0 {
                    style.hanging_hashes = if revealed { level } else { 1 };
                }
            }
        }
        SpanKind::CodeBlock => style.code_block = true,
        SpanKind::Strong => style.bold = true,
        SpanKind::Emphasis => style.italic = true,
        SpanKind::Strikethrough => style.strikethrough |= in_content,
        SpanKind::Code => style.code = true,
        SpanKind::Link => style.link |= in_content,
    }
    if !in_content && style.visibility != Visibility::Hidden {
        style.visibility = if keep {
            Visibility::Pale
        } else {
            Visibility::Hidden
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::markdown::parse;

    fn visible(source: &str, caret: Option<usize>) -> String {
        let units: Vec<u16> = source.encode_utf16().collect();
        let selection = caret.map(|caret| caret..caret);
        let block = &parse(source)[0];
        runs(block, selection.as_ref())
            .into_iter()
            .filter(|(_, style)| style.visibility != Visibility::Hidden)
            .map(|(range, _)| String::from_utf16(&units[range]).unwrap())
            .collect()
    }

    #[test]
    fn shows_one_hash_for_any_level() {
        for source in ["# a", "## a", "###### a"] {
            assert_eq!(visible(source, None), "# a");
            assert_eq!(visible(source, Some(source.len())), source);
        }
    }

    #[test]
    fn reveals_only_the_span_with_the_caret() {
        let source = "**a** и *b* [c](d)";
        assert_eq!(visible(source, None), "a и b c");
        assert_eq!(visible(source, Some(0)), "**a** и b c");
        assert_eq!(visible(source, Some(6)), "a и b c");
        assert_eq!(visible(source, Some(9)), "a и *b* c");
        assert_eq!(visible(source, Some(18)), "a и b [c](d)");
    }

    #[test]
    fn hides_fences_and_keeps_code() {
        assert_eq!(visible("```rust\na\n```", None), "a\n");
        assert_eq!(visible("```rust\na\n```", Some(9)), "```rust\na\n```");
    }

    #[test]
    fn combines_nested_styles() {
        let block = &parse("***a***")[0];
        let content = runs(block, None).into_iter().find(|(range, _)| range.start == 3);
        let style = content.unwrap().1;
        assert!(style.bold && style.italic);
    }
}
