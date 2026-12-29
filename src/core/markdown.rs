use std::{
    hash::{DefaultHasher, Hash, Hasher},
    ops::Range,
};

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag};

use super::{
    lines::{self, Container, ContainerKind, Line, Region, RegionKind},
    offsets::Utf16Offsets,
};

const MAX_DEPTH: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpanKind {
    Heading(u8),
    Strong,
    Emphasis,
    Strikethrough,
    Code,
    Link,
    Image,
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
    pub lines: Vec<Line>,
}

struct Node {
    span: Option<usize>,
    content: Option<Range<usize>>,
    paragraph: Option<Range<usize>>,
}

#[derive(Default)]
struct Collector {
    starts: Vec<usize>,
    spans: Vec<Span>,
    regions: Vec<Region>,
    containers: Vec<Container>,
    stack: Vec<Node>,
    last_image: Option<(Range<usize>, String)>,
}

pub fn parse(source: &str) -> Vec<Block> {
    let options = Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS;
    let mut collector = Collector {
        starts: vec![0],
        ..Collector::default()
    };
    for (event, range) in Parser::new_ext(source, options).into_offset_iter() {
        collector.event(source, event, range);
    }
    collector.starts.dedup();
    let lines = lines::split(source, &collector.regions, &collector.containers);
    tile(source, &collector.starts, collector.spans, lines)
}

impl Collector {
    fn event(&mut self, source: &str, event: Event, range: Range<usize>) {
        if let Event::End(_) = event {
            self.close(source);
            return;
        }
        let range = trim_start(source, &event, range);
        match self.stack.last_mut() {
            Some(parent) => {
                let content = parent.content.get_or_insert(range.clone());
                content.start = content.start.min(range.start);
                content.end = content.end.max(range.end);
            }
            None if range.start > 0 => self.starts.push(line_start(source, range.start)),
            None => {}
        }
        let range = trim_end(source, range);
        match &event {
            Event::Start(tag) => self.open(tag, range),
            Event::Code(_) => {
                let content = code_content(source, &range);
                self.spans.push(Span {
                    kind: SpanKind::Code,
                    range,
                    content,
                });
            }
            Event::Rule => self.regions.push(Region {
                range,
                kind: RegionKind::Rule,
            }),
            Event::TaskListMarker(checked) => {
                if let Some(Container {
                    kind: ContainerKind::Item { task },
                    ..
                }) = self.containers.last_mut()
                {
                    *task = Some((*checked, range.end));
                }
            }
            _ => {}
        }
    }

    fn open(&mut self, tag: &Tag, range: Range<usize>) {
        let region = match tag {
            Tag::CodeBlock(kind) => Some(RegionKind::Code {
                fenced: matches!(kind, CodeBlockKind::Fenced(_)),
            }),
            Tag::Heading { level, .. } => Some(RegionKind::Heading(*level as u8)),
            Tag::Table(_) => Some(RegionKind::Table),
            _ => None,
        };
        if let Some(kind) = region {
            let range = range.clone();
            self.regions.push(Region { range, kind });
        }
        let container = match tag {
            _ if self.stack.len() >= MAX_DEPTH => None,
            Tag::Item => Some(ContainerKind::Item { task: None }),
            Tag::BlockQuote(_) => Some(ContainerKind::Quote),
            _ => None,
        };
        if let Some(kind) = container {
            let range = range.clone();
            self.containers.push(Container { range, kind });
        }
        if let Tag::Image { dest_url, .. } = tag {
            self.last_image = Some((range.clone(), dest_url.to_string()));
        }
        let paragraph = matches!(tag, Tag::Paragraph).then(|| range.clone());
        let kind = span_kind(tag).filter(|_| self.stack.len() < MAX_DEPTH);
        let span = kind.map(|kind| {
            self.spans.push(Span {
                kind,
                content: range.clone(),
                range,
            });
            self.spans.len() - 1
        });
        self.stack.push(Node {
            span,
            content: None,
            paragraph,
        });
    }

    fn close(&mut self, source: &str) {
        let Some(node) = self.stack.pop() else {
            return;
        };
        if let Some(index) = node.span {
            let span = &mut self.spans[index];
            let end = span.range.end;
            let content = node.content.unwrap_or(end..end);
            span.content = content.start.min(end)..content.end.min(end);
        }
        if let Some(paragraph) = node.paragraph
            && !source[paragraph.clone()].contains(['\n', '\r'])
            && let Some((range, path)) = self.last_image.take_if(|(range, _)| *range == paragraph)
        {
            self.regions.push(Region {
                range,
                kind: RegionKind::Image(path),
            });
        }
    }
}

fn span_kind(tag: &Tag) -> Option<SpanKind> {
    match tag {
        Tag::Heading { level, .. } => Some(SpanKind::Heading(*level as u8)),
        Tag::Strong => Some(SpanKind::Strong),
        Tag::Emphasis => Some(SpanKind::Emphasis),
        Tag::Strikethrough => Some(SpanKind::Strikethrough),
        Tag::Link { .. } => Some(SpanKind::Link),
        Tag::Image { .. } => Some(SpanKind::Image),
        _ => None,
    }
}

fn code_content(source: &str, range: &Range<usize>) -> Range<usize> {
    let text = &source[range.clone()];
    let ticks = text.bytes().take_while(|&byte| byte == b'`').count();
    let inner = &text[ticks..text.len() - ticks];
    let padded =
        inner.len() > 2 && inner.starts_with(' ') && inner.ends_with(' ') && !inner.trim().is_empty();
    let edge = ticks + usize::from(padded);
    range.start + edge..range.end - edge
}

fn trim_start(source: &str, event: &Event, range: Range<usize>) -> Range<usize> {
    let text = &source[range.clone()];
    let trimmed = match event {
        Event::Start(Tag::Item | Tag::BlockQuote(_)) => text.trim_start_matches(['\n', '\r', ' ', '\t']),
        Event::Start(_) => text.trim_start_matches(['\n', '\r']),
        _ => text,
    };
    if trimmed.is_empty() {
        return range;
    }
    range.end - trimmed.len()..range.end
}

fn trim_end(source: &str, range: Range<usize>) -> Range<usize> {
    range.start..range.start + source[range.clone()].trim_end_matches(['\n', '\r']).len()
}

fn line_start(source: &str, byte: usize) -> usize {
    source[..byte].rfind(['\n', '\r']).map_or(0, |index| index + 1)
}

fn tile(source: &str, starts: &[usize], spans: Vec<Span>, lines: Vec<Line>) -> Vec<Block> {
    let offsets = Utf16Offsets::new(source);
    let mut spans = spans.into_iter().peekable();
    let mut lines = lines.into_iter().peekable();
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
            lines: Vec::new(),
        };
        while let Some(span) = spans.next_if(|span| span.range.start < end) {
            block.spans.push(Span {
                kind: span.kind,
                range: convert(span.range),
                content: convert(span.content),
            });
        }
        while let Some(mut line) = lines.next_if(|line| line.range.start < end) {
            line.range = convert(line.range);
            line.prefix = convert(line.prefix);
            line.reveal = convert(line.reveal);
            if let Some(marker) = &mut line.marker {
                marker.start = offsets.at(marker.start) - base;
            }
            block.lines.push(line);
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
        assert_eq!(spans("`` ` ``"), [(SpanKind::Code, 0..7, 3..4)]);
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
    fn blocks_and_lines_cover_the_whole_text() {
        for source in [
            "",
            "\n\n# a\n\nпривет\n\n- x\n- y\n\n```\nz\n```\n\n",
            "    code\n\na",
            include_str!("../../docs/example.md"),
        ] {
            let mut position = 0;
            for block in parse(source) {
                assert_eq!(block.start, position);
                let mut line_position = 0;
                for line in &block.lines {
                    assert_eq!(line.range.start, line_position);
                    assert!(line.prefix.end <= line.range.end);
                    line_position = line.range.end;
                }
                assert_eq!(line_position, block.len);
                position += block.len;
            }
            assert_eq!(position, source.encode_utf16().count());
        }
    }
}
