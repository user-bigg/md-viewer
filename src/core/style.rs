use std::{ops::Range, rc::Rc};

use super::{
    highlight::{Token, Tokens},
    lines::{self, Gap, Line, LineKind, MarkerKind, Nesting},
    links,
    markdown::{Block, Span, SpanKind},
    table::{Alignment, RowKind},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Visibility {
    #[default]
    Normal,
    Pale,
    Hidden,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Face {
    #[default]
    Body,
    Heading(u8),
    Code,
    Fence,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Style {
    pub face: Face,
    pub bold: bool,
    pub italic: bool,
    pub strikethrough: bool,
    pub link: bool,
    pub inline_code: bool,
    pub code_edge: bool,
    pub is_escape: bool,
    pub special: Option<char>,
    pub token: Option<Token>,
    pub visibility: Visibility,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Look {
    pub kind: LineKind,
    pub nesting: Vec<Nesting>,
    pub joined_above: usize,
    pub joined_below: usize,
    pub marker: Option<MarkerKind>,
    pub hanging: String,
    pub revealed: bool,
    pub is_open: bool,
    pub gap: Gap,
    pub first: bool,
    pub last: bool,
    pub tabs_before: usize,
    pub tabs_after: usize,
    pub closed_prefix: usize,
    pub has_specials: bool,
    pub table: Option<TableLook>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TableMode {
    Grid,
    Drawn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TableLook {
    pub mode: TableMode,
    pub kind: RowKind,
    pub width: u32,
    pub indent: u32,
    pub key: u64,
    pub live: Option<LiveCell>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LiveCell {
    pub column: usize,
    pub left: u32,
    pub right: u32,
    pub lines: u32,
    pub row_lines: u32,
    pub alignment: Alignment,
}

impl Look {
    pub fn face(&self) -> Face {
        match self.kind {
            LineKind::Heading(level) => Face::Heading(level),
            LineKind::Code => Face::Code,
            LineKind::Fence | LineKind::Underline => Face::Fence,
            _ => Face::Body,
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct StyledLine {
    pub start: usize,
    pub len: usize,
    pub fingerprint: u64,
    pub look: Look,
    pub runs: Vec<(Range<usize>, Style)>,
    pub links: Vec<(Range<usize>, Rc<str>)>,
    pub kerns: Vec<(usize, f64)>,
    pub column_ends: Vec<f64>,
}

impl StyledLine {
    pub fn looks_like(&self, other: &Self) -> bool {
        self.len == other.len
            && self.fingerprint == other.fingerprint
            && self.look == other.look
            && self.runs == other.runs
            && self.links == other.links
            && self.kerns == other.kerns
    }
}

pub fn style(block: &Block, caret: Option<usize>, can_show_image: &dyn Fn(&str) -> bool) -> Vec<StyledLine> {
    let mut edges = vec![0, block.len];
    for span in &block.spans {
        edges.extend([
            span.range.start,
            span.content.start,
            span.content.end,
            span.range.end,
        ]);
        if span.content.start > span.range.start {
            edges.extend([span.range.start + 1, span.content.start - 1]);
        }
        if span.range.end > span.content.end {
            edges.push(span.content.end + 1);
        }
    }
    for line in &block.lines {
        edges.extend([
            line.range.start,
            line.range.start + leading_blanks(line),
            line.prefix.end,
        ]);
        edges.extend(line.marker.map(|marker| marker.start));
        edges.push(line.range.start + number_end(line));
        for cell in line.row.iter().flat_map(|row| &row.cells) {
            let shown = cell.shown(caret);
            edges.extend([shown.start, shown.end]);
        }
        for (range, _) in &line.specials {
            edges.extend([line.range.start + range.start, line.range.start + range.end]);
        }
        for (range, _) in &line.tokens {
            edges.extend([line.prefix.end + range.start, line.prefix.end + range.end]);
        }
    }
    edges.sort();
    edges.dedup();

    let mut styled = Vec::with_capacity(block.lines.len());
    for line in &block.lines {
        let mut look = look(line, caret, can_show_image);
        look.revealed &= look.kind != LineKind::Blank;
        look.table = line.row.as_ref().map(|row| TableLook {
            mode: TableMode::Grid,
            kind: row.kind,
            width: 0,
            indent: 0,
            key: 0,
            live: None,
        });
        styled.push(StyledLine {
            start: line.range.start,
            len: line.range.len(),
            fingerprint: line.fingerprint,
            look,
            runs: Vec::new(),
            links: Vec::new(),
            kerns: Vec::new(),
            column_ends: Vec::new(),
        });
    }

    let mut upcoming = block.spans.iter().peekable();
    let mut active: Vec<&Span> = Vec::new();
    let mut line_index = 0;
    for pair in edges.windows(2) {
        let segment = pair[0]..pair[1];
        while block.lines[line_index].range.end <= segment.start {
            line_index += 1;
        }
        while let Some(span) = upcoming.next_if(|span| span.range.start <= segment.start) {
            active.push(span);
        }
        active.retain(|span| span.range.end > segment.start);

        let line = &block.lines[line_index];
        let mut style = line_style(line, &styled[line_index].look);
        for span in &active {
            apply(&mut style, span, &segment, caret);
        }
        if let Some(row) = &line.row {
            style.bold |= row.kind == RowKind::Header;
            let is_in_cell = row.kind != RowKind::Delimiter
                && row.cells.iter().any(|cell| {
                    let shown = cell.shown(caret);
                    shown.start <= segment.start && segment.end <= shown.end
                });
            if !is_in_cell {
                style = Style {
                    visibility: Visibility::Hidden,
                    ..Style::default()
                };
            }
        }
        style.token = segment
            .start
            .checked_sub(line.prefix.end)
            .and_then(|offset| token_at(&line.tokens, offset));
        if segment.end <= line.prefix.end {
            style = prefix_style(line, &segment, caret);
        }
        let offset = segment.start - line.range.start;
        let is_covered =
            matches!(styled[line_index].look.kind, LineKind::Image(_)) && !styled[line_index].look.revealed;
        if !is_covered
            && let Ok(index) = line
                .specials
                .binary_search_by_key(&offset, |(range, _)| range.start)
        {
            style = Style {
                special: Some(line.specials[index].1),
                visibility: Visibility::Hidden,
                ..Style::default()
            };
        }
        let line = &mut styled[line_index];
        let segment = segment.start - line.start..segment.end - line.start;
        let target = active.iter().rev().find_map(|span| span.target.as_ref());
        if let Some(target) = target.filter(|target| links::is_followed(target)) {
            match line.links.last_mut() {
                Some((range, last)) if range.end == segment.start && last == target => {
                    range.end = segment.end
                }
                _ => line.links.push((segment.clone(), target.clone())),
            }
        }
        match line.runs.last_mut() {
            Some((range, last)) if *last == style && !style.code_edge => range.end = segment.end,
            _ => line.runs.push((segment, style)),
        }
    }
    styled
}

fn look(line: &Line, caret: Option<usize>, can_show_image: &dyn Fn(&str) -> bool) -> Look {
    let kind = match &line.kind {
        LineKind::Image(path) if !can_show_image(path) => LineKind::Text,
        kind => kind.clone(),
    };
    let revealed = touches(&line.reveal, caret);
    let prefix_revealed = in_prefix(line, caret);
    let hanging = match (&line.marker, &kind) {
        _ if prefix_revealed => line.prefix_text[leading_blanks(line)..].replace('\t', " "),
        (Some(marker), _) if marker.kind == MarkerKind::Number => {
            line.prefix_text[marker.lead..number_end(line)].replace('\t', " ")
        }
        (None, LineKind::Heading(_)) if line.nesting.is_empty() && line.hashes > 0 => {
            format!("{} ", "#".repeat(if revealed { line.hashes } else { 1 }))
        }
        _ => String::new(),
    };
    let hidden = match line.marker {
        _ if prefix_revealed => leading_blanks(line),
        Some(marker) if marker.kind == MarkerKind::Number => marker.lead,
        _ => line.prefix_text.len(),
    };
    let tabs = |text: &str| text.matches('\t').count();
    Look {
        kind,
        tabs_before: tabs(&line.prefix_text[..hidden]),
        tabs_after: tabs(&line.prefix_text[hidden..]),
        closed_prefix: match caret {
            Some(caret) if line.prefix.contains(&caret) => leading_blanks(line),
            _ => line.prefix_text.len(),
        },
        has_specials: !line.specials.is_empty(),
        table: None,
        nesting: shown_nesting(line),
        joined_above: line.joined_above,
        joined_below: line.joined_below,
        marker: line.marker.map(|marker| marker.kind).filter(|_| !prefix_revealed),
        hanging,
        revealed,
        is_open: line.is_open,
        gap: line.gap,
        first: line.first,
        last: line.last,
    }
}

fn shown_nesting(line: &Line) -> Vec<Nesting> {
    match line.nesting.contains(&Nesting::Quote) {
        true => lines::nesting_of_text(line).to_vec(),
        false => line.nesting.clone(),
    }
}

fn token_at(tokens: &Tokens, offset: usize) -> Option<Token> {
    let next = tokens.partition_point(|(range, _)| range.start <= offset);
    let (range, token) = &tokens[next.checked_sub(1)?];
    range.contains(&offset).then_some(*token)
}

fn number_end(line: &Line) -> usize {
    let text = &line.prefix_text;
    let after = line.marker.map_or(0, |marker| marker.lead);
    text[after..].find('>').map_or(text.len(), |index| after + index)
}

fn leading_blanks(line: &Line) -> usize {
    let text = line.prefix_text.trim_start_matches([' ', '\t']);
    line.prefix_text.len() - text.len()
}

fn touches(range: &Range<usize>, caret: Option<usize>) -> bool {
    caret.is_some_and(|caret| range.start <= caret && caret <= range.end)
}

fn in_prefix(line: &Line, caret: Option<usize>) -> bool {
    line.marker
        .is_some_and(|marker| marker.kind != MarkerKind::Number)
        | line.nesting.contains(&Nesting::Quote)
        && caret.is_some_and(|caret| line.prefix.contains(&caret))
}

fn line_style(line: &Line, look: &Look) -> Style {
    let is_syntax = matches!(line.kind, LineKind::Fence | LineKind::Rule | LineKind::Underline)
        || matches!(look.kind, LineKind::Image(_));
    let visibility = match (is_syntax, look.revealed) {
        (false, _) => Visibility::Normal,
        (true, true) => Visibility::Pale,
        (true, false) => Visibility::Hidden,
    };
    Style {
        face: look.face(),
        visibility,
        ..Style::default()
    }
}

fn prefix_style(line: &Line, segment: &Range<usize>, caret: Option<usize>) -> Style {
    let numbered = line
        .marker
        .is_some_and(|marker| marker.kind == MarkerKind::Number && segment.start >= marker.start)
        && segment.start < line.range.start + number_end(line);
    let visibility = if in_prefix(line, caret) && segment.start >= line.range.start + leading_blanks(line) {
        Visibility::Pale
    } else if numbered {
        Visibility::Normal
    } else {
        Visibility::Hidden
    };
    Style {
        visibility,
        ..Style::default()
    }
}

fn apply(style: &mut Style, span: &Span, segment: &Range<usize>, caret: Option<usize>) {
    let in_content = span.content.start <= segment.start && segment.end <= span.content.end;
    let mut keep = touches(&span.range, caret);
    match span.kind {
        SpanKind::Heading => {
            keep |= segment.start == span.range.start || segment.end == span.content.start;
        }
        SpanKind::Strong => style.bold = true,
        SpanKind::Emphasis => style.italic = true,
        SpanKind::Strikethrough => style.strikethrough |= in_content,
        SpanKind::Code => {
            style.inline_code = true;
            style.code_edge = segment.end == span.content.start || segment.start == span.content.end;
        }
        SpanKind::Link => style.link |= in_content,
        SpanKind::Image => style.italic = true,
        SpanKind::Escape => style.is_escape = !in_content,
        SpanKind::Break => {}
        SpanKind::OpenBreak if !keep => return,
        SpanKind::OpenBreak => {}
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
        parse(source)
            .iter()
            .flat_map(|block| {
                let local = caret
                    .and_then(|caret| caret.checked_sub(block.start))
                    .filter(|&caret| caret <= block.len);
                style(block, local, &|_| true)
                    .into_iter()
                    .flat_map(|line| {
                        let shift =
                            move |range: Range<usize>| line.start + range.start..line.start + range.end;
                        line.runs
                            .into_iter()
                            .map(move |(range, style)| (shift(range), style))
                    })
                    .filter(|(_, style)| style.visibility != Visibility::Hidden)
                    .map(|(range, _)| {
                        String::from_utf16(&units[block.start + range.start..block.start + range.end])
                            .unwrap()
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    fn looks(source: &str) -> Vec<Look> {
        parse(source)
            .iter()
            .flat_map(|block| style(block, None, &|_| true))
            .map(|line| line.look)
            .collect()
    }

    #[test]
    fn shows_one_hash_for_any_level() {
        for source in ["# a", "## a", "###### a"] {
            assert_eq!(visible(source, None), "# a");
            assert_eq!(visible(source, Some(source.len())), source);
        }
        assert_eq!(visible("## \n", None), "# \n", "an empty heading");
    }

    #[test]
    fn a_blank_line_looks_the_same_with_the_caret() {
        let block = &parse("a\n\nb\n")[0];
        let look = |caret| style(block, caret, &|_| true).swap_remove(1).look;
        assert_eq!(look(Some(2)).revealed, look(None).revealed);
        assert_eq!(look(Some(2)).kind, LineKind::Blank);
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
        assert_eq!(visible("    a\n      b", None), "a\n  b");
    }

    #[test]
    fn colors_code_inside_containers() {
        let source = "> - x\n>\n>   ```js\n>   let я = `a\n>   b`\n>   ```\n\n```\nlet a\n```";
        let units: Vec<u16> = source.encode_utf16().collect();
        let mut colored = Vec::new();
        for block in parse(source) {
            for line in style(&block, None, &|_| true) {
                for (range, style) in line.runs {
                    let start = block.start + line.start;
                    let text = String::from_utf16(&units[start + range.start..start + range.end]).unwrap();
                    colored.extend(style.token.map(|token| (text, token)));
                }
            }
        }
        let expected = [
            ("let", Token::Keyword),
            ("`a", Token::String),
            ("b`", Token::String),
        ];
        assert_eq!(colored, expected.map(|(text, token)| (text.to_owned(), token)));
    }

    #[test]
    fn combines_nested_styles() {
        let lines = style(&parse("***a***")[0], None, &|_| true);
        let content = lines[0].runs.iter().find(|(range, _)| range.start == 3);
        let style = content.unwrap().1;
        assert!(style.bold && style.italic);
    }

    #[test]
    fn replaces_list_markers_and_keeps_numbers() {
        assert_eq!(visible("- a\n  - b\n- [x] c", None), "a\nb\nc");
        assert_eq!(visible("- a\n- b", Some(4)), "a\n- b");
        assert_eq!(visible("1. a\n2. b", None), "1. a\n2. b");
        let looks = looks("- a\n  - b\n- [x] c");
        assert_eq!(looks[1].nesting, [Nesting::Item, Nesting::Item]);
        assert_eq!(looks[1].gap, Gap::Item);
        assert_eq!(looks[2].marker, Some(MarkerKind::Task(true)));
    }

    #[test]
    fn hides_quote_markers_on_every_line() {
        assert_eq!(visible("> a\n> b\n>> c", None), "a\nb\nc");
        assert_eq!(visible("1. > a\n   > b", None), "1. a\nb");
        assert_eq!(visible("1. > a", Some(3)), "1. > a");
        assert_eq!(looks("> a\n>\n> b")[1].nesting, [Nesting::Quote]);
    }

    #[test]
    fn shows_alt_text_when_the_image_is_missing() {
        let block = &parse("![alt](a.png)")[0];
        assert_eq!(
            style(block, None, &|_| true)[0].look.kind,
            LineKind::Image("a.png".into())
        );
        assert_eq!(style(block, None, &|_| false)[0].look.kind, LineKind::Text);
    }

    #[test]
    fn keeps_text_of_lists_indented_with_tabs() {
        assert_eq!(visible("- item\n\t- nested\n", None), "item\nnested\n");
        assert_eq!(visible("- a\r\n\t- b\r\n", None), "a\r\nb\r\n");
        assert_eq!(visible("1. один\n\t- два", None), "1. один\nдва");
        assert_eq!(visible("- a\r- b\r", None), "a\rb\r");
    }

    #[test]
    fn hides_only_the_indent_of_code() {
        assert_eq!(visible("\tif x:\n\t\ty", None), "if x:\n\ty");
        assert_eq!(visible("1. ```\n   a\n     b\n   ```", None), "1. a\n  b\n");
        assert_eq!(visible("10. x\n\n    ```\n    a\n    ```", None), "10. x\n\na\n");
    }

    #[test]
    fn underlined_heading_has_no_hash() {
        let looks = looks("Title\n===\n\ntext");
        assert_eq!(looks[0].hanging, "");
        assert_eq!(looks[1].kind, LineKind::Underline);
        assert_eq!(visible("Title\n===", None), "Title");
    }

    #[test]
    fn image_with_a_two_line_description_is_drawn_as_text() {
        assert!(
            looks("![alt\ntext](a.png)")
                .iter()
                .all(|look| look.kind == LineKind::Text)
        );
    }

    #[test]
    fn hides_the_backslash_of_an_escape() {
        let source = "\\*a\\* b";
        assert_eq!(visible(source, None), "*a* b");
        assert_eq!(visible(source, Some(1)), "\\*a* b");
        assert_eq!(visible(source, Some(7)), "*a* b");
        let table = "| `a \\| b` | c \\| d |\n|---|---|";
        assert_eq!(visible(table, None), "a | bc | d");
        assert_eq!(visible(table, Some(5)), "`a \\| b`c | d");
    }

    #[test]
    fn hides_the_backslash_of_a_line_break() {
        let source = "> a\\\n> b";
        assert_eq!(visible(source, None), "a\nb");
        assert_eq!(visible(source, Some(4)), "a\\\nb");
        assert_eq!(visible(source, Some(8)), "a\nb");
        assert_eq!(visible("a\\\n", None), "a\\\n", "it breaks nothing yet");
    }

    #[test]
    fn a_backslash_above_the_empty_line_with_the_caret_is_pale() {
        let is_pale = |source: &str, caret: Option<usize>| {
            let units: Vec<u16> = source.encode_utf16().collect();
            let place = units.iter().position(|unit| *unit == u16::from(b'\\')).unwrap();
            let block = &parse(source)[0];
            let lines = style(block, caret, &|_| true);
            let (_, style) = lines[0]
                .runs
                .iter()
                .find(|(range, _)| range.contains(&place))
                .unwrap();
            assert_ne!(style.visibility, Visibility::Hidden, "{source:?}");
            style.visibility == Visibility::Pale
        };
        for source in ["я\\\n", "a\\\r\n", "> a\\\n> ", "- a\\\n  ", "**a**\\\n"] {
            let end = source.encode_utf16().count();
            assert!(is_pale(source, Some(end)), "{source:?}");
            assert!(!is_pale(source, None), "{source:?}");
        }
        assert!(is_pale("a\\\n\n\nb", Some(3)));
        assert!(!is_pale("a\\\n\n\nb", Some(4)));
        assert!(!is_pale("a\\", Some(2)));
        assert!(!is_pale("- a\\\n- ", Some(7)));
    }

    #[test]
    fn hides_table_syntax_in_the_grid() {
        let source = "| a | **b** |\n|---|:-:|\n| `c` | d |";
        assert_eq!(visible(source, None), "abcd");
        assert_eq!(visible(source, Some(2)), "abcd");
        assert_eq!(visible(source, Some(8)), "a**b**cd");
        assert_eq!(visible("| a  |\n|---|", Some(4)), "a ");
    }
}
