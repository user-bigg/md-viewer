use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    ops::Range,
};

use super::{
    highlight::{Lexer, Tokens},
    specials,
    table::{self, Alignment, Row, RowKind},
};

pub struct Region {
    pub range: Range<usize>,
    pub kind: RegionKind,
}

pub enum RegionKind {
    Heading(u8),
    Code { fenced: bool, language: Option<usize> },
    Table,
    Rule,
    Image(String),
}

pub struct Container {
    pub range: Range<usize>,
    pub kind: ContainerKind,
}

pub enum ContainerKind {
    Quote,
    Item { task: Option<(bool, usize)> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Nesting {
    Quote,
    Item,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum LineKind {
    Text,
    Blank,
    Heading(u8),
    Underline,
    Code,
    Fence,
    Table,
    Rule,
    Image(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MarkerKind {
    Bullet,
    Number,
    Task(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Marker {
    pub kind: MarkerKind,
    pub start: usize,
    pub lead: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Gap {
    None,
    Item,
    Block,
    Section,
    SectionAfterText,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub range: Range<usize>,
    pub prefix: Range<usize>,
    pub prefix_text: String,
    pub reveal: Range<usize>,
    pub kind: LineKind,
    pub nesting: Vec<Nesting>,
    pub joined_above: usize,
    pub joined_below: usize,
    pub marker: Option<Marker>,
    pub gap: Gap,
    pub first: bool,
    pub last: bool,
    pub is_open: bool,
    pub hashes: usize,
    pub fingerprint: u64,
    pub specials: Vec<(Range<usize>, char)>,
    pub tokens: Tokens,
    pub row: Option<Box<Row>>,
}

pub fn split(source: &str, regions: &[Region], containers: &[Container]) -> Vec<Line> {
    let count = source
        .bytes()
        .filter(|byte| matches!(byte, b'\n' | b'\r'))
        .count();
    let mut lines: Vec<Line> = Vec::with_capacity(count + 1);
    let mut regions = regions.iter().peekable();
    let mut upcoming = containers.iter().peekable();
    let mut active: Vec<&Container> = Vec::new();
    let mut previous: Vec<usize> = Vec::new();
    let mut columns = HashMap::new();
    let mut alignments: Vec<Alignment> = Vec::new();
    let mut lexer: Option<Lexer> = None;
    let mut start = 0;
    for full in terminated_lines(source) {
        let end = start + full.len();
        let text = without_newline(full);
        while let Some(container) = upcoming.next_if(|container| container.range.start < end) {
            active.push(container);
        }
        active.retain(|container| container.range.end > start);
        while regions.next_if(|region| region.range.end <= start).is_some() {}
        let region = regions.peek().filter(|region| region.range.start < end);

        let (prefix, marker) = prefix(text, start, &active, region.copied(), &mut columns);
        let rest = &text[prefix..];
        let first = region.is_some_and(|region| region.range.start >= start);
        let last = region.is_some_and(|region| region.range.end <= end);
        let kind = match region.map(|region| &region.kind) {
            Some(RegionKind::Code { fenced: true, .. }) if first || last && is_fence(rest) => LineKind::Fence,
            Some(RegionKind::Code { .. }) => LineKind::Code,
            _ if blanks(rest) == rest.len() && marker.is_none() => LineKind::Blank,
            Some(RegionKind::Heading(_)) if last && !first => LineKind::Underline,
            Some(RegionKind::Heading(level)) => LineKind::Heading(*level),
            Some(RegionKind::Table) => LineKind::Table,
            Some(RegionKind::Rule) => LineKind::Rule,
            Some(RegionKind::Image(path)) => LineKind::Image(path.clone()),
            None => LineKind::Text,
        };
        let hashes = match kind {
            LineKind::Heading(_) if first => rest.bytes().take_while(|&byte| byte == b'#').count(),
            _ => 0,
        };
        let row = (kind == LineKind::Table).then(|| {
            let row_kind = if first {
                RowKind::Header
            } else if lines
                .last()
                .is_some_and(|line: &Line| line.row.as_ref().is_some_and(|row| row.kind == RowKind::Header))
            {
                RowKind::Delimiter
            } else {
                RowKind::Body
            };
            if first {
                let next = terminated_lines(&source[end..]).next().unwrap_or_default();
                let next = without_newline(next).trim_start_matches([' ', '\t', '>']);
                alignments = table::alignments(next);
            }
            table::row(text, prefix, row_kind, alignments.clone())
        });
        if first {
            lexer = match region.map(|region| &region.kind) {
                Some(RegionKind::Code { language, .. }) => language.map(Lexer::new),
                _ => None,
            };
        }
        let tokens = match (&mut lexer, &kind) {
            (Some(lexer), LineKind::Code) => lexer.line(rest),
            _ => Vec::new(),
        };
        let mut hasher = DefaultHasher::new();
        full.hash(&mut hasher);
        let gap = gap(lines.last(), &kind, marker.is_some(), first);
        let current: Vec<usize> = active.iter().map(|container| container.range.start).collect();
        let joined = previous.iter().zip(&current).take_while(|(a, b)| a == b).count();
        if let Some(line) = lines.last_mut() {
            line.joined_below = joined;
        }
        previous = current;
        lines.push(Line {
            range: start..end,
            prefix: start..start + prefix,
            prefix_text: text[..prefix].to_owned(),
            reveal: region.map_or(start..start + text.len(), |region| region.range.clone()),
            kind,
            nesting: active.iter().map(|container| nesting(container)).collect(),
            joined_above: joined,
            joined_below: 0,
            marker,
            gap,
            first,
            last,
            is_open: false,
            hashes,
            fingerprint: hasher.finish(),
            specials: specials::find(full),
            tokens,
            row: row.map(|mut row| {
                for cell in &mut row.cells {
                    cell.raw = cell.raw.start + start..cell.raw.end + start;
                    cell.content = cell.content.start + start..cell.content.end + start;
                }
                Box::new(row)
            }),
        });
        start = end;
    }
    open_blank_lines(source, &mut lines);
    for line in &mut lines {
        line.reveal.start = line.reveal.start.min(line.range.start);
    }
    lines
}

fn open_blank_lines(source: &str, lines: &mut [Line]) {
    let depth = |line: &Line| {
        let quotes = line.nesting.iter().filter(|nesting| **nesting == Nesting::Quote);
        quotes.count()
    };
    let has_end = source.ends_with(['\n', '\r']);
    let mut place = 0;
    for index in 0..lines.len() {
        let own = depth(&lines[index]);
        let before = index.checked_sub(1).map(|before| &lines[before]);
        let is_next = before.is_some_and(|line| line.kind == LineKind::Blank && depth(line) == own);
        place = match (is_next, index) {
            (true, _) => place + 1,
            (false, 0) => 1,
            (false, _) => 0,
        };
        let below = lines.get(index + 1).map(depth);
        let ends_quote = below.unwrap_or(0) < own;
        let is_typed = below.is_none() && !has_end;
        let line = &mut lines[index];
        line.is_open = line.kind == LineKind::Blank && (place % 2 == 1 || ends_quote || is_typed);
        if line.kind == LineKind::Blank
            && ends_quote
            && let [line, next, ..] = &mut lines[index..]
        {
            next.gap = gap_after_text(line, &next.kind, next.marker.is_some(), next.first);
        }
    }
}

pub fn nesting_of_text(line: &Line) -> &[Nesting] {
    let indent = line.prefix_text.rsplit('>').next().unwrap_or_default();
    let is_left = line.kind == LineKind::Blank && indent.len() < 2;
    let mut nesting = &line.nesting[..];
    while let [rest @ .., Nesting::Item] = nesting
        && is_left
    {
        nesting = rest;
    }
    nesting
}

fn nesting(container: &Container) -> Nesting {
    match container.kind {
        ContainerKind::Quote => Nesting::Quote,
        ContainerKind::Item { .. } => Nesting::Item,
    }
}

fn gap(previous: Option<&Line>, kind: &LineKind, starts_item: bool, first: bool) -> Gap {
    let Some(previous) = previous else {
        return Gap::None;
    };
    match kind {
        _ if previous.kind != LineKind::Blank => gap_after_text(previous, kind, starts_item, first),
        LineKind::Heading(_) if first => Gap::Section,
        _ => Gap::None,
    }
}

fn gap_after_text(previous: &Line, kind: &LineKind, starts_item: bool, first: bool) -> Gap {
    match kind {
        LineKind::Heading(_) if first => Gap::SectionAfterText,
        LineKind::Blank => Gap::None,
        LineKind::Underline => Gap::None,
        _ if matches!(previous.kind, LineKind::Heading(_) | LineKind::Underline)
            && !matches!(kind, LineKind::Heading(_)) =>
        {
            Gap::Block
        }
        LineKind::Code | LineKind::Fence if first => Gap::Block,
        _ if matches!(previous.kind, LineKind::Code | LineKind::Fence) && previous.last => Gap::Block,
        _ if starts_item && nesting_of_text(previous).contains(&Nesting::Item) => Gap::Item,
        _ if starts_item => Gap::Block,
        _ => Gap::None,
    }
}

fn prefix(
    text: &str,
    line_start: usize,
    active: &[&Container],
    region: Option<&Region>,
    columns: &mut HashMap<usize, usize>,
) -> (usize, Option<Marker>) {
    let mut cursor = Cursor {
        text,
        position: 0,
        column: 0,
    };
    let code = match region.map(|region| &region.kind) {
        Some(RegionKind::Code { fenced, .. }) => Some(if *fenced { 0 } else { 4 }),
        _ => None,
    };
    let mut marker = None;
    for container in active {
        match container.kind {
            ContainerKind::Quote => {
                let mark = cursor.position + blanks(cursor.rest());
                if text[mark..].starts_with('>') {
                    cursor.move_to(mark + 1);
                    if cursor.rest().starts_with(' ') {
                        cursor.move_to(mark + 2);
                    }
                }
            }
            ContainerKind::Item { task } if container.range.start >= line_start => {
                let start = container.range.start - line_start;
                if start < cursor.position || start >= text.len() {
                    continue;
                }
                cursor.move_to(start);
                let (kind, len) = item_marker(cursor.rest());
                marker = Some(Marker {
                    kind,
                    start: line_start + start,
                    lead: start,
                });
                cursor.move_to(start + len);
                let narrow = cursor.column + 1;
                let mut content = cursor;
                content.skip_blanks(usize::MAX);
                let content_column = if (narrow..narrow + 4).contains(&content.column) {
                    content.column
                } else {
                    narrow
                };
                columns.insert(container.range.start, content_column);
                cursor.skip_blanks(content_column);
                if let Some((checked, end)) = task
                    && end <= line_start + text.len()
                {
                    cursor.move_to(end - line_start);
                    cursor.skip_blanks(cursor.column + 1);
                    marker = marker.map(|marker| Marker {
                        kind: MarkerKind::Task(checked),
                        ..marker
                    });
                }
            }
            ContainerKind::Item { .. } => {
                if let Some(&column) = columns.get(&container.range.start) {
                    cursor.skip_blanks(column);
                }
            }
        }
    }
    cursor.skip_blanks(code.map_or(usize::MAX, |indent| cursor.column + indent));
    (cursor.position, marker)
}

#[derive(Clone, Copy)]
struct Cursor<'a> {
    text: &'a str,
    position: usize,
    column: usize,
}

impl<'a> Cursor<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.position..]
    }

    fn move_to(&mut self, position: usize) {
        for byte in self.text[self.position..position].bytes() {
            self.advance(byte);
        }
    }

    fn skip_blanks(&mut self, column: usize) {
        while self.column < column
            && let Some(byte @ (b' ' | b'\t')) = self.rest().bytes().next()
        {
            self.advance(byte);
        }
    }

    fn advance(&mut self, byte: u8) {
        self.position += 1;
        self.column = if byte == b'\t' {
            (self.column / 4 + 1) * 4
        } else {
            self.column + 1
        };
    }
}

fn item_marker(text: &str) -> (MarkerKind, usize) {
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    let mark = (digits + 1).min(text.len());
    let kind = if digits > 0 {
        MarkerKind::Number
    } else {
        MarkerKind::Bullet
    };
    (kind, mark)
}

fn blanks(text: &str) -> usize {
    text.bytes()
        .take_while(|byte| matches!(byte, b' ' | b'\t'))
        .count()
}

fn is_fence(text: &str) -> bool {
    let text = text.trim();
    text.len() >= 3 && (text.bytes().all(|byte| byte == b'`') || text.bytes().all(|byte| byte == b'~'))
}

pub fn newline_of(text: &str) -> &'static str {
    match text.find(['\n', '\r']) {
        Some(index) if text[index..].starts_with("\r\n") => "\r\n",
        Some(index) if text[index..].starts_with('\r') => "\r",
        _ => "\n",
    }
}

pub fn without_newline(line: &str) -> &str {
    line.trim_end_matches(['\n', '\r', '\u{2029}'])
}

fn terminated_lines(source: &str) -> impl Iterator<Item = &str> {
    let mut rest = source;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let end = match rest.find(['\n', '\r', '\u{2029}']) {
            Some(index) if rest[index..].starts_with("\r\n") => index + 2,
            Some(index) if rest[index..].starts_with('\u{2029}') => index + 3,
            Some(index) => index + 1,
            None => rest.len(),
        };
        let (line, tail) = rest.split_at(end);
        rest = tail;
        Some(line)
    })
}

#[cfg(test)]
mod tests {
    use crate::core::markdown::parse;

    #[test]
    fn opens_the_blank_line_for_the_next_paragraph() {
        let opened = |source: &str| -> Vec<usize> {
            let blocks = parse(source);
            let lines = blocks.iter().flat_map(|block| &block.lines);
            let lines = lines.enumerate().filter(|(_, line)| line.is_open);
            lines.map(|(index, _)| index).collect()
        };
        for (source, lines) in [
            ("a\n\nb", vec![]),
            ("a\n\n\nb", vec![2]),
            ("a\n\n\n\nb", vec![2]),
            ("a\n\n\n\n\nb", vec![2, 4]),
            ("a\n\n", vec![]),
            ("a\n\n\n", vec![2]),
            ("\n\nb", vec![0]),
            ("> ", vec![0]),
            ("> a\n>\n> ", vec![2]),
            ("> a\n>\n> \n\nb", vec![2]),
            ("> a\n>\n> b", vec![]),
            ("- a  \n  \n- b", vec![]),
            (">a\n>\n\nb", vec![1]),
            (">a  \n>\n\nb", vec![1]),
            (">a\n>\n>\n\nb", vec![2]),
            ("> > a\n> >\n> b", vec![1]),
            ("> a\n>\n", vec![1]),
            ("- a\n\n- b", vec![]),
            ("```\na\n\n\n\n```", vec![]),
        ] {
            assert_eq!(opened(source), lines, "{source:?}");
        }
    }
}
