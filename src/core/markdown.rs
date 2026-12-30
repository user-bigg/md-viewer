use std::{
    borrow::Cow,
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    ops::Range,
    rc::Rc,
};

use pulldown_cmark::{CodeBlockKind, Event, LinkType, Options, Parser, Tag, TagEnd};

use super::{
    formats::Format,
    highlight,
    lines::{self, Container, ContainerKind, Line, Region, RegionKind},
    links,
    offsets::Utf16Offsets,
};

const MAX_DEPTH: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpanKind {
    Heading,
    Strong,
    Emphasis,
    Strikethrough,
    Code,
    Link,
    Image,
    Escape,
    Break,
    OpenBreak,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub kind: SpanKind,
    pub range: Range<usize>,
    pub content: Range<usize>,
    pub target: Option<Rc<str>>,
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
    is_literal: bool,
    is_code: bool,
    is_table: bool,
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
    linked_until: usize,
    read_until: usize,
    tables: usize,
}

fn options() -> Options {
    Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS
}

pub fn find_section(source: &str, wanted: &str) -> Option<usize> {
    let wanted = wanted.to_lowercase();
    let place = |byte: usize| Some(source[..byte].encode_utf16().count());
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut heading: Option<(usize, String)> = None;
    for (event, range) in Parser::new_ext(source, options()).into_offset_iter() {
        match event {
            Event::Start(Tag::Heading { .. }) => heading = Some((range.start, String::new())),
            Event::Text(part) | Event::Code(part) => {
                if let Some((_, text)) = &mut heading {
                    text.push_str(&part);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some((_, text)) = &mut heading {
                    text.push(' ');
                }
            }
            Event::Html(tag) | Event::InlineHtml(tag) if has_anchor(&tag, &wanted) => {
                return place(range.start);
            }
            Event::End(TagEnd::Heading(_)) => {
                let (start, text) = heading.take()?;
                let name = links::heading_name(&text);
                let count = seen.entry(name.clone()).or_default();
                let full = match *count {
                    0 => name,
                    count => format!("{name}-{count}"),
                };
                *count += 1;
                if full == wanted {
                    return place(start);
                }
            }
            _ => {}
        }
    }
    None
}

fn has_anchor(html: &str, wanted: &str) -> bool {
    let html = html.to_lowercase();
    !wanted.is_empty()
        && [" id=", " name="].iter().any(|key| {
            html.match_indices(key).any(|(at, _)| {
                let value = html[at + key.len()..].trim_start_matches(['"', '\'']);
                let end = value.find(['"', '\'', ' ', '>']).unwrap_or(value.len());
                value[..end] == *wanted
            })
        })
}

pub fn parse(source: &str) -> Vec<Block> {
    let mut collector = Collector {
        starts: vec![0],
        ..Collector::default()
    };
    let empty = empty_nested_items(source);
    let filled = with_letters(source, &empty);
    let letters: Vec<usize> = empty.iter().enumerate().map(|(order, at)| at + order).collect();
    let place = |byte: usize| byte - letters.partition_point(|letter| *letter < byte);
    for (event, range) in Parser::new_ext(&filled, options()).into_offset_iter() {
        collector.event(source, event, place(range.start)..place(range.end));
    }
    collector.starts.dedup();
    let lines = lines::split(source, &collector.regions, &collector.containers);
    for span in open_breaks(source, &lines) {
        let next = collector
            .starts
            .partition_point(|start| *start <= span.range.start);
        if collector
            .starts
            .get(next)
            .is_some_and(|start| *start <= span.range.end)
        {
            continue;
        }
        let spans = &mut collector.spans;
        let index = spans.partition_point(|other| other.range.start <= span.range.start);
        spans.insert(index, span);
    }
    tile(source, &collector.starts, collector.spans, lines)
}

fn open_breaks(source: &str, lines: &[Line]) -> Vec<Span> {
    let text = |line: &Line| lines::without_newline(&source[line.prefix.end..line.range.end]).to_owned();
    let mut found = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let is_candidate = line.kind == lines::LineKind::Text
            && source[line.range.clone()]
                .trim_end_matches(['\n', '\r', '\u{2029}'])
                .ends_with('\\');
        if !is_candidate {
            continue;
        }
        let content = text(line);
        let slashes = content.len() - content.trim_end_matches('\\').len();
        let place = line.prefix.end + content.len();
        let end = match lines.get(index + 1) {
            Some(next) if next.marker.is_some() || !text(next).trim().is_empty() => continue,
            Some(next) => next.prefix.end + text(next).len(),
            None if place == source.len() => continue,
            None => source.len(),
        };
        if slashes % 2 == 1 {
            found.push(Span {
                kind: SpanKind::OpenBreak,
                range: place - 1..end,
                content: place..end,
                target: None,
            });
        }
    }
    found
}

pub fn parse_as(source: &str, format: Format) -> Vec<Block> {
    let regions = match format {
        Format::Markdown => return parse(source),
        Format::Code(language) if !source.is_empty() => vec![Region {
            range: 0..source.len(),
            kind: RegionKind::Code {
                fenced: false,
                language,
            },
        }],
        _ => Vec::new(),
    };
    let mut lines = lines::split(source, &regions, &[]);
    for line in &mut lines {
        line.reveal = line.range.clone();
        let shift = line.prefix.len();
        for (range, _) in &mut line.tokens {
            *range = range.start + shift..range.end + shift;
        }
        line.prefix = line.range.start..line.range.start;
        line.prefix_text.clear();
    }
    let mut starts: Vec<usize> = lines.iter().map(|line| line.range.start).collect();
    if starts.is_empty() {
        starts.push(0);
    }
    tile(source, &starts, Vec::new(), lines)
}

fn empty_nested_items(source: &str) -> Vec<usize> {
    let mut found = Vec::new();
    let mut contents: Vec<usize> = Vec::new();
    let mut quotes = 0;
    let mut previous: Option<usize> = None;
    let mut start = 0;
    let mut lines = source.split_inclusive(['\n', '\r']).peekable();
    while let Some(line) = lines.next() {
        let text = line.trim_end_matches(['\n', '\r']);
        let end = start + text.len();
        start += line.len();
        if text.is_empty() && line == "\n" && source[..end].ends_with('\r') {
            continue;
        }
        let (depth, indent, inner) = indented(text);
        if depth != quotes {
            contents.clear();
            (quotes, previous) = (depth, None);
        }
        if inner.is_empty() {
            previous = None;
            continue;
        }
        let Some(width) = marker_width(inner) else {
            previous = Some(usize::MAX);
            continue;
        };
        contents.retain(|content| *content <= indent);
        let is_child = contents.last().is_some_and(|content| indent < content + 4);
        let is_after_text = previous.is_some_and(|previous| previous != indent);
        let is_short = inner.len() - inner.trim_end().len() <= 4 && inner.ends_with(' ');
        let next = lines.peek().filter(|_| line.len() > text.len());
        let (_, after, following) = indented(next.map_or("", |next| next.trim_end_matches(['\n', '\r'])));
        let is_open = following.is_empty() || marker_width(following).is_some() && after <= indent;
        if is_child && is_after_text && is_short && is_open && is_only_marker(inner.trim_end()) {
            found.push(end);
        }
        contents.push(indent + width);
        previous = Some(indent);
    }
    found
}

fn indented(text: &str) -> (usize, usize, &str) {
    let mut quotes = 0;
    let mut rest = text;
    while let Some(inner) = rest.trim_start_matches(' ').strip_prefix('>') {
        rest = inner.strip_prefix(' ').unwrap_or(inner);
        quotes += 1;
    }
    let inner = rest.trim_start_matches([' ', '\t']);
    let blanks = &rest[..rest.len() - inner.len()];
    let column = blanks.chars().fold(0, |column, ch| match ch {
        '\t' => (column / 4 + 1) * 4,
        _ => column + 1,
    });
    (quotes, column, inner)
}

fn marker_width(text: &str) -> Option<usize> {
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    let sign = text[digits..].chars().next()?;
    let is_marker = match digits {
        0 => matches!(sign, '-' | '*' | '+'),
        1..=9 => matches!(sign, '.' | ')'),
        _ => false,
    };
    let after = text[digits..].get(1..)?;
    let blanks = after.len() - after.trim_start_matches(' ').len();
    let is_free = after.is_empty() || after.starts_with([' ', '\t']);
    (is_marker && is_free).then(|| digits + 1 + if (1..=4).contains(&blanks) { blanks } else { 1 })
}

fn is_only_marker(text: &str) -> bool {
    let text = text.strip_suffix("[ ]").map_or(text, str::trim_end);
    let number = text.strip_suffix(['.', ')']);
    let is_number = |digits: &str| !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit());
    matches!(text, "-" | "*" | "+") || number.is_some_and(is_number)
}

fn with_letters<'a>(source: &'a str, places: &[usize]) -> Cow<'a, str> {
    if places.is_empty() {
        return Cow::Borrowed(source);
    }
    let mut filled = String::with_capacity(source.len() + places.len());
    let mut position = 0;
    for &place in places {
        filled.push_str(&source[position..place]);
        filled.push('x');
        position = place;
    }
    filled.push_str(&source[position..]);
    Cow::Owned(filled)
}

pub fn plain_description(description: &str) -> String {
    let source = format!("![{description}](_)");
    let parts = Parser::new_ext(&source, Options::ENABLE_STRIKETHROUGH).filter_map(|event| match event {
        Event::Text(text) | Event::Code(text) => Some(text.to_string()),
        Event::SoftBreak | Event::HardBreak => Some(" ".to_owned()),
        _ => None,
    });
    parts.collect()
}

impl Collector {
    fn event(&mut self, source: &str, event: Event, range: Range<usize>) {
        if let Event::End(_) = event {
            self.close(source);
            return;
        }
        let mut range = trim_start(source, &event, range);
        let is_escaped = matches!(event, Event::Text(_)) && self.is_escaped(source, &range);
        range.start -= usize::from(is_escaped);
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
            Event::Start(tag) => {
                if matches!(tag, Tag::Table(_)) {
                    self.find_task_before(source, range.start);
                }
                self.open(tag, range);
            }
            Event::Code(_) => {
                let content = code_content(source, &range);
                self.spans.push(Span {
                    kind: SpanKind::Code,
                    range,
                    content: content.clone(),
                    target: None,
                });
                if self.tables > 0 {
                    let pipes = source[content.clone()].match_indices("\\|");
                    let places: Vec<usize> = pipes.map(|(index, _)| content.start + index).collect();
                    places.into_iter().for_each(|place| self.escape(place));
                }
            }
            Event::Text(_) => {
                if is_escaped {
                    self.escape(range.start);
                }
                self.read_until = range.end;
                self.link_bare_addresses(source, range);
            }
            Event::HardBreak if source[range.clone()].starts_with('\\') => {
                let end = range.start + 1;
                self.spans.push(Span {
                    kind: SpanKind::Break,
                    range: range.start..end,
                    content: end..end,
                    target: None,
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

    fn find_task_before(&mut self, source: &str, table: usize) {
        if let Some(Container {
            range,
            kind: ContainerKind::Item { task: task @ None },
        }) = self.containers.last_mut()
        {
            let before = source[range.start..table].trim_end_matches([' ', '\t']);
            let boxes = [("[ ]", false), ("[x]", true), ("[X]", true)];
            let found = boxes.iter().find(|(mark, _)| before.ends_with(mark));
            *task = found.map(|(_, checked)| (*checked, range.start + before.len()));
        }
    }

    fn is_escaped(&self, source: &str, range: &Range<usize>) -> bool {
        let is_literal = self.stack.iter().any(|node| node.is_code);
        let text = &source.as_bytes()[..range.end];
        !is_literal
            && range.start > self.read_until
            && text[range.start - 1] == b'\\'
            && text.get(range.start).is_some_and(u8::is_ascii_punctuation)
    }

    fn escape(&mut self, place: usize) {
        self.spans.push(Span {
            kind: SpanKind::Escape,
            range: place..place + 2,
            content: place + 1..place + 2,
            target: None,
        });
    }

    fn link_bare_addresses(&mut self, source: &str, range: Range<usize>) {
        if self.stack.iter().any(|node| node.is_literal) {
            return;
        }
        let mut start = range.start.max(self.linked_until);
        while start < range.end
            && let Some(address) = links::find_bare(source, start..range.end)
        {
            start = address.end;
            self.linked_until = address.end;
            self.spans.push(Span {
                kind: SpanKind::Link,
                target: Some(source[address.clone()].into()),
                content: address.clone(),
                range: address,
            });
        }
    }

    fn open(&mut self, tag: &Tag, range: Range<usize>) {
        let region = match tag {
            Tag::CodeBlock(kind) => Some(RegionKind::Code {
                fenced: matches!(kind, CodeBlockKind::Fenced(_)),
                language: match kind {
                    CodeBlockKind::Fenced(info) => highlight::language(info),
                    CodeBlockKind::Indented => None,
                },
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
        self.tables += usize::from(matches!(tag, Tag::Table(_)));
        let paragraph = matches!(tag, Tag::Paragraph).then(|| range.clone());
        let kind = span_kind(tag).filter(|_| self.stack.len() < MAX_DEPTH);
        let span = kind.map(|kind| {
            self.spans.push(Span {
                kind,
                content: range.clone(),
                range,
                target: target(tag),
            });
            self.spans.len() - 1
        });
        self.stack.push(Node {
            span,
            is_code: matches!(tag, Tag::CodeBlock(_) | Tag::HtmlBlock),
            is_table: matches!(tag, Tag::Table(_)),
            is_literal: matches!(
                tag,
                Tag::CodeBlock(_) | Tag::Link { .. } | Tag::Image { .. } | Tag::HtmlBlock
            ),
            content: None,
            paragraph,
        });
    }

    fn close(&mut self, source: &str) {
        let Some(node) = self.stack.pop() else {
            return;
        };
        self.tables -= usize::from(node.is_table);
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

fn target(tag: &Tag) -> Option<Rc<str>> {
    match tag {
        Tag::Link {
            link_type: LinkType::Email,
            dest_url,
            ..
        } => Some(format!("mailto:{dest_url}").into()),
        Tag::Link { dest_url, .. } => Some(dest_url.as_ref().into()),
        _ => None,
    }
}

fn span_kind(tag: &Tag) -> Option<SpanKind> {
    match tag {
        Tag::Heading { .. } => Some(SpanKind::Heading),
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
    let mut spans = spans.into_iter();
    let mut lines = lines.into_iter();
    let mut blocks = Vec::with_capacity(starts.len());
    for (index, &start) in starts.iter().enumerate() {
        let end = starts.get(index + 1).copied().unwrap_or(source.len());
        let base = offsets.at(start);
        let convert = |range: Range<usize>| offsets.at(range.start) - base..offsets.at(range.end) - base;
        let mut hasher = DefaultHasher::new();
        source[start..end].hash(&mut hasher);
        let len = offsets.at(end) - base;
        let count = spans
            .as_slice()
            .iter()
            .take_while(|span| span.range.start < end)
            .count();
        let block_spans = spans.by_ref().take(count).map(|span| Span {
            range: convert(span.range),
            content: convert(span.content),
            ..span
        });
        let block_spans = block_spans.collect();
        let mut region = (0..0, 0..0);
        let count = lines
            .as_slice()
            .iter()
            .take_while(|line| line.range.start < end)
            .count();
        let block_lines = lines.by_ref().take(count).map(|mut line| {
            line.range = convert(line.range);
            line.prefix = convert(line.prefix);
            if line.reveal != region.0 {
                region = (line.reveal.clone(), convert(line.reveal));
            }
            line.reveal = region.1.clone();
            if let Some(marker) = &mut line.marker {
                marker.start = offsets.at(marker.start) - base;
            }
            for cell in line.row.iter_mut().flat_map(|row| &mut row.cells) {
                cell.raw = convert(cell.raw.clone());
                cell.content = convert(cell.content.clone());
            }
            line
        });
        blocks.push(Block {
            start: base,
            len,
            fingerprint: hasher.finish(),
            spans: block_spans,
            lines: block_lines.collect(),
        });
    }
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{lines::MarkerKind, testing};

    fn spans(source: &str) -> Vec<(SpanKind, Range<usize>, Range<usize>)> {
        parse(source)
            .into_iter()
            .flat_map(|block| block.spans)
            .map(|span| (span.kind, span.range, span.content))
            .collect()
    }

    #[test]
    fn leaves_other_formats_plain() {
        let text = "# not a heading\n\n- [ ] *x*\r\nlast";
        let blocks = parse_as(text, Format::Text);
        let kinds: Vec<_> = blocks.iter().flat_map(|block| &block.lines).collect();
        assert!(blocks.iter().all(|block| block.spans.is_empty()));
        assert!(
            kinds
                .iter()
                .all(|line| line.marker.is_none() && line.prefix.is_empty())
        );
        assert_eq!(kinds.len(), 4);
        let rust = Format::Code(highlight::language("rs"));
        let inner = "fn a() {\n        let x = 1;\n}\n";
        let blocks = parse_as(inner, rust);
        let line = blocks.iter().flat_map(|block| &block.lines).nth(1).unwrap();
        assert!(line.prefix.is_empty(), "indents are part of the text");
        assert_eq!(line.tokens[0].0, 8..11);
        let blocks = parse_as("/* a\n b */ fn main() {}\n", rust);
        let lines: Vec<_> = blocks.iter().flat_map(|block| &block.lines).collect();
        assert!(lines[0].first && !lines[1].first);
        assert!(lines[1].tokens.len() > 1, "a comment goes on over lines");
        for format in [Format::Text, rust, Format::Code(None)] {
            let total: usize = parse_as("", format).iter().map(|block| block.len).sum();
            assert_eq!(total, 0);
        }
    }

    #[test]
    fn finds_inline_content() {
        assert_eq!(spans("a **b** c"), [(SpanKind::Strong, 2..7, 4..5)]);
        assert_eq!(spans("``a`b``"), [(SpanKind::Code, 0..7, 2..5)]);
        assert_eq!(spans("`` ` ``"), [(SpanKind::Code, 0..7, 3..4)]);
        assert_eq!(spans("[a](b)"), [(SpanKind::Link, 0..6, 1..2)]);
    }

    #[test]
    fn an_empty_nested_item_is_an_item() {
        for source in [
            "- a\n  - ",
            "- a\n  - \n- b",
            "1. a\n   1. \n",
            "- a\n  - [ ] \n",
            "- a\n\t- ",
        ] {
            let block = &parse(source)[0];
            assert!(block.lines[1].marker.is_some(), "{source:?}");
            assert_eq!(block.lines[1].nesting.len(), 2, "{source:?}");
            assert_eq!(
                block.lines[0].kind,
                lines::LineKind::Text,
                "{source:?} has no heading"
            );
            let end = block.lines.last().unwrap().range.end;
            assert_eq!(end, source.encode_utf16().count());
        }
        let same = |source: &str| assert!(empty_nested_items(source).is_empty(), "{source:?}");
        same("Title\n  - ");
        same("> Title\n> - ");
        same("- a\n  -      ");
        same("- a\n  - \n    2. b");
        same("- a\n  - \n    ---");
        same("  * \n| a | b |\n|---|---|\n| c | d |");
        same("- a\n  * \n| a | b |\n|---|---|");
        same("- a\n\n  - ");
        same("- a\n  - b\n  - ");
        assert_eq!(empty_nested_items("> - a\n>   - \r\n> - b").len(), 1);
        let long = |count| "- a\n  - \n".repeat(count);
        testing::grows_evenly(4_000, long, |source| drop(parse(source)));
        assert_eq!(parse("Title\n-")[0].lines[0].kind, lines::LineKind::Heading(2));
        assert_eq!(parse("Title\n- ")[0].lines[0].kind, lines::LineKind::Heading(2));
    }

    #[test]
    fn finds_escaped_characters() {
        let escapes = |source: &str| -> Vec<usize> {
            let found = spans(source).into_iter();
            found
                .filter(|(kind, ..)| *kind == SpanKind::Escape)
                .map(|(_, range, _)| range.start)
                .collect()
        };
        assert_eq!(escapes("\\*a\\* мир \\# x"), [0, 3, 10]);
        assert_eq!(escapes("a\\\\b"), [1], "an escaped backslash");
        assert_eq!(escapes("**\\*a**"), [2]);
        assert_eq!(escapes("| a \\| b | `c \\| d` |\n|---|---|"), [4, 14]);
        for source in [
            "C:\\dir",
            "`a \\* b`",
            "```\n\\*\n```",
            "a\\\nb",
            "\\a",
            "<div>\\*</div>",
        ] {
            assert_eq!(escapes(source), Vec::<usize>::new(), "{source:?}");
        }
    }

    #[test]
    fn finds_backslashes_that_break_lines() {
        let breaks = |source: &str| -> Vec<usize> {
            let found = spans(source).into_iter();
            found
                .filter(|(kind, ..)| *kind == SpanKind::Break)
                .map(|(_, range, _)| range.start)
                .collect()
        };
        assert_eq!(breaks("я\\\nb\\\r\nc"), [1, 4]);
        assert_eq!(breaks("> a\\\n> **b\\\n> c**"), [3, 10]);
        assert_eq!(breaks("- a\\\n  b"), [3]);
        for source in [
            "a\\",
            "a\\\n",
            "a  \nb",
            "a\\\\\nb",
            "`a\\\nb`",
            "# a\\\nb",
            "```\na\\\nb\n```",
        ] {
            assert_eq!(breaks(source), Vec::<usize>::new(), "{source:?}");
        }
    }

    #[test]
    fn describes_images_without_markup() {
        assert_eq!(plain_description("A **b** \\[x\\] &amp; `c`"), "A b [x] & c");
        assert_eq!(plain_description(""), "");
    }

    #[test]
    fn a_table_right_after_a_checkbox_keeps_its_columns() {
        for (mark, checked) in [("[ ]", false), ("[x]", true), ("[X]", true)] {
            let source = format!("- {mark} | a | b |\n  |---|---|\n  | c | d |\n");
            let lines = &parse(&source)[0].lines;
            assert_eq!(lines[0].marker.unwrap().kind, MarkerKind::Task(checked));
            assert_eq!(lines[0].prefix_text, format!("- {mark} "));
            let rows = lines.iter().map(|line| line.row.as_ref().unwrap().cells.len());
            assert_eq!(rows.collect::<Vec<_>>(), [2, 2, 2]);
        }
        let plain = &parse("- | [ ] | b |\n  |---|---|\n")[0].lines[0];
        assert_eq!(plain.marker.unwrap().kind, MarkerKind::Bullet);
    }

    #[test]
    fn finds_sections() {
        let source = "# Я\n\n[MCP](#mcp)\n\n```\n# mcp\n```\n\n## `GET` it\n\n## MCP\n\n## MCP\n\n<a id=\"old\"></a>\n";
        let at = |name: &str| {
            let place = find_section(source, name)?;
            Some(String::from_utf16_lossy(
                &source.encode_utf16().skip(place).take(6).collect::<Vec<_>>(),
            ))
        };
        assert_eq!(at("get-it").as_deref(), Some("## `GE"));
        assert_eq!(at("mcp").as_deref(), Some("## MCP"));
        assert_eq!(at("MCP"), at("mcp"));
        assert!(find_section(source, "mcp-1") > find_section(source, "mcp"));
        assert_eq!(at("old").as_deref(), Some("<a id="));
        assert_eq!(at("none"), None);
        assert_eq!(find_section("a\n\n<a id=\"\"></a>\n", ""), None);
    }

    #[test]
    fn finds_link_targets() {
        let targets = |source: &str| -> Vec<String> {
            let spans = parse(source).into_iter().flat_map(|block| block.spans);
            spans.filter_map(|span| Some(span.target?.to_string())).collect()
        };
        assert_eq!(
            targets("[a](https://b.c) https://d.e_f_g."),
            ["https://b.c", "https://d.e_f_g"]
        );
        assert_eq!(
            targets("<https://a.b> <me@a.b>"),
            ["https://a.b", "mailto:me@a.b"]
        );
        assert_eq!(targets("[a][r]\n\n[r]: https://b.c"), ["https://b.c"]);
        assert!(targets("`https://a.b`\n\n```\nhttps://a.b\n```").is_empty());
    }
}
