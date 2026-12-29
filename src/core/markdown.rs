use std::{
    hash::{DefaultHasher, Hash, Hasher},
    ops::Range,
};

use pulldown_cmark::{Event, Options, Parser, Tag};

use super::offsets::Utf16Offsets;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpanKind {
    Heading(u8),
    CodeBlock,
    Strong,
    Emphasis,
    Strikethrough,
    Code,
    Link,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub kind: SpanKind,
    pub range: Range<usize>,
    pub content: Range<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub start: usize,
    pub len: usize,
    pub fingerprint: u64,
    pub spans: Vec<Span>,
}

struct Node {
    span: Option<usize>,
    content: Option<Range<usize>>,
}

pub fn parse(source: &str) -> Vec<Block> {
    let options = Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS;
    let mut starts = vec![0];
    let mut spans: Vec<Span> = Vec::new();
    let mut stack: Vec<Node> = Vec::new();

    for (event, range) in Parser::new_ext(source, options).into_offset_iter() {
        if let Event::End(_) = event {
            if let Some(node) = stack.pop()
                && let Some(index) = node.span
            {
                let span = &mut spans[index];
                let content = node.content.unwrap_or(span.range.end..span.range.end);
                span.content = content.start..content.end.min(span.range.end);
            }
            continue;
        }

        match stack.last_mut() {
            Some(parent) => {
                let content = parent.content.get_or_insert(range.clone());
                content.start = content.start.min(range.start);
                content.end = content.end.max(range.end);
            }
            None if range.start > 0 => starts.push(line_start(source, range.start)),
            None => {}
        }

        let kind = match &event {
            Event::Start(tag) => span_kind(tag),
            Event::Code(_) => Some(SpanKind::Code),
            _ => None,
        };
        let is_container = matches!(event, Event::Start(_));
        let index = kind.map(|kind| {
            let end = range.start + source[range.clone()].trim_end_matches(['\n', '\r']).len();
            let range = range.start..end;
            let content = if kind == SpanKind::Code {
                let ticks = source[range.clone()].bytes().take_while(|&b| b == b'`').count();
                range.start + ticks..range.end - ticks
            } else {
                range.clone()
            };
            spans.push(Span { kind, range, content });
            spans.len() - 1
        });
        if is_container {
            stack.push(Node {
                span: index,
                content: None,
            });
        }
    }

    starts.dedup();
    tile(source, &starts, spans)
}

fn span_kind(tag: &Tag) -> Option<SpanKind> {
    match tag {
        Tag::Heading { level, .. } => Some(SpanKind::Heading(*level as u8)),
        Tag::CodeBlock(_) => Some(SpanKind::CodeBlock),
        Tag::Strong => Some(SpanKind::Strong),
        Tag::Emphasis => Some(SpanKind::Emphasis),
        Tag::Strikethrough => Some(SpanKind::Strikethrough),
        Tag::Link { .. } => Some(SpanKind::Link),
        _ => None,
    }
}

fn line_start(source: &str, byte: usize) -> usize {
    source[..byte].rfind('\n').map_or(0, |index| index + 1)
}

fn tile(source: &str, starts: &[usize], spans: Vec<Span>) -> Vec<Block> {
    let offsets = Utf16Offsets::new(source);
    let mut spans = spans.into_iter().peekable();
    let mut blocks = Vec::with_capacity(starts.len());
    for (index, &start) in starts.iter().enumerate() {
        let end = starts.get(index + 1).copied().unwrap_or(source.len());
        let base = offsets.at(start);
        let convert = |range: Range<usize>| offsets.at(range.start) - base..offsets.at(range.end) - base;
        let mut hasher = DefaultHasher::new();
        source[start..end].hash(&mut hasher);
        let mut block = Block {
            start: base,
            len: offsets.at(end) - base,
            fingerprint: hasher.finish(),
            spans: Vec::new(),
        };
        while let Some(span) = spans.next_if(|span| span.range.start < end) {
            block.spans.push(Span {
                kind: span.kind,
                range: convert(span.range),
                content: convert(span.content),
            });
        }
        blocks.push(block);
    }
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spans(source: &str) -> Vec<(SpanKind, Range<usize>, Range<usize>)> {
        parse(source)
            .into_iter()
            .flat_map(|block| block.spans)
            .map(|span| (span.kind, span.range, span.content))
            .collect()
    }

    #[test]
    fn finds_inline_content() {
        assert_eq!(spans("a **b** c"), [(SpanKind::Strong, 2..7, 4..5)]);
        assert_eq!(spans("``a`b``"), [(SpanKind::Code, 0..7, 2..5)]);
        assert_eq!(spans("[a](b)"), [(SpanKind::Link, 0..6, 1..2)]);
    }

    #[test]
    fn finds_heading_content() {
        assert_eq!(spans("### abc\n\ntext"), [(SpanKind::Heading(3), 0..7, 4..7)]);
        assert_eq!(spans("## \n"), [(SpanKind::Heading(2), 0..3, 3..3)]);
    }

    #[test]
    fn counts_utf16_units() {
        assert_eq!(spans("👋 **мир**"), [(SpanKind::Strong, 3..10, 5..8)]);
    }

    #[test]
    fn blocks_cover_the_whole_text() {
        for source in [
            "",
            "\n\n# a\n\nпривет\n\n- x\n- y\n\n```\nz\n```\n\n",
            "    code\n\na",
        ] {
            let mut position = 0;
            for block in parse(source) {
                assert_eq!(block.start, position);
                position += block.len;
            }
            assert_eq!(position, source.encode_utf16().count());
        }
    }
}
