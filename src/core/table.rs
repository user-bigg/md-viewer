use std::ops::Range;

use super::lines::Line;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Alignment {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RowKind {
    Header,
    Delimiter,
    Body,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    pub raw: Range<usize>,
    pub content: Range<usize>,
}

impl Cell {
    pub fn shown(&self, caret: Option<usize>) -> Range<usize> {
        match caret {
            Some(caret) if self.raw.start <= caret && caret <= self.raw.end => {
                self.content.start.min(caret)..self.content.end.max(caret)
            }
            _ => self.content.clone(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.content.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub kind: RowKind,
    pub cells: Vec<Cell>,
    pub alignments: Vec<Alignment>,
    pub text: Vec<u16>,
}

pub fn split_cells(text: &str) -> Vec<Range<usize>> {
    let body = text.trim_end_matches([' ', '\t']);
    let mut start = body.len() - body.trim_start_matches([' ', '\t']).len();
    if body[start..].starts_with('|') {
        start += 1;
    }
    let mut cells = Vec::new();
    let mut is_escaped = false;
    let first = start;
    for (index, ch) in body.char_indices().filter(|(index, _)| *index >= first) {
        if ch == '|' && !is_escaped {
            cells.push(start..index);
            start = index + 1;
        }
        is_escaped = ch == '\\' && !is_escaped;
    }
    if start < body.len() || cells.is_empty() {
        cells.push(start..text.len());
    }
    cells
}

pub fn row(text: &str, prefix: usize, kind: RowKind, alignments: Vec<Alignment>) -> Row {
    let cells = split_cells(&text[prefix..])
        .into_iter()
        .map(|cell| {
            let raw = cell.start + prefix..cell.end + prefix;
            let inner = &text[raw.clone()];
            let blank = |ch| matches!(ch, ' ' | '\t');
            let content = if inner.trim_matches(blank).is_empty() {
                let middle = raw.start + usize::from(!inner.is_empty());
                middle..middle
            } else {
                let start = raw.start + inner.len() - inner.trim_start_matches(blank).len();
                start..start + inner.trim_matches(blank).len()
            };
            Cell { raw, content }
        })
        .collect();
    Row {
        kind,
        cells,
        alignments,
        text: text.encode_utf16().collect(),
    }
}

pub fn alignments(delimiter: &str) -> Vec<Alignment> {
    split_cells(delimiter)
        .into_iter()
        .map(|cell| {
            let cell = delimiter[cell].trim();
            match (cell.starts_with(':'), cell.ends_with(':')) {
                (true, true) => Alignment::Center,
                (false, true) => Alignment::Right,
                _ => Alignment::Left,
            }
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Back,
    Forward,
    Nearest,
}

pub fn row_at(lines: &[Line], caret: usize) -> Option<usize> {
    let index = lines
        .partition_point(|line| line.range.start <= caret)
        .checked_sub(1)?;
    lines[index].row.as_ref().map(|_| index)
}

pub fn bounds(lines: &[Line], index: usize) -> Range<usize> {
    let kind = |index: usize| {
        lines
            .get(index)
            .and_then(|line| line.row.as_ref())
            .map(|row| row.kind)
    };
    let mut start = index;
    while kind(start) != Some(RowKind::Header) && start > 0 && kind(start - 1).is_some() {
        start -= 1;
    }
    let end = (index + 1..lines.len())
        .find(|&index| matches!(kind(index), None | Some(RowKind::Header)))
        .unwrap_or(lines.len());
    start..end
}

pub fn settled_caret(lines: &[Line], caret: usize) -> Option<usize> {
    let row = lines[row_at(lines, caret)?].row.as_ref()?;
    if row.kind == RowKind::Delimiter {
        return legal_caret(lines, caret, Direction::Forward);
    }
    let cell = row
        .cells
        .iter()
        .find(|cell| cell.raw.start <= caret && caret <= cell.raw.end);
    match cell {
        None => legal_caret(lines, caret, Direction::Nearest),
        Some(cell) if cell.is_empty() => None,
        Some(cell) if caret < cell.content.start => Some(cell.content.start),
        Some(cell) if caret > cell.content.end && cell.raw.end - cell.content.end < 2 => {
            Some(cell.content.end)
        }
        Some(_) => None,
    }
}

pub fn column_at(row: &Row, caret: usize) -> usize {
    let cell = row.cells.iter().position(|cell| caret <= cell.raw.end);
    cell.unwrap_or(row.cells.len() - 1)
}

pub fn legal_caret(lines: &[Line], caret: usize, direction: Direction) -> Option<usize> {
    let index = row_at(lines, caret)?;
    let table = bounds(lines, index);
    let stops: Vec<Range<usize>> = table
        .clone()
        .filter_map(|index| lines[index].row.as_ref())
        .filter(|row| row.kind != RowKind::Delimiter)
        .flat_map(|row| row.cells.iter().map(|cell| cell.content.clone()))
        .collect();
    if stops.iter().any(|stop| stop.start <= caret && caret <= stop.end) {
        return None;
    }
    let after = stops
        .iter()
        .find(|stop| stop.start > caret)
        .map(|stop| stop.start);
    let before = stops
        .iter()
        .rev()
        .find(|stop| stop.end < caret)
        .map(|stop| stop.end);
    match direction {
        Direction::Forward => after
            .or_else(|| lines.get(table.end).map(|line| line.range.start))
            .or(before),
        Direction::Back => before
            .or_else(|| lines[table.start].range.start.checked_sub(1))
            .or(after),
        Direction::Nearest => {
            let line = &lines[index].range;
            let on_line = |place: &usize| line.contains(place);
            let after = after.filter(on_line);
            let before = before.filter(on_line);
            match (before, after) {
                (Some(before), Some(after)) if caret - before <= after - caret => Some(before),
                (before, after) => after.or(before),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::markdown::parse;

    fn cells(text: &str) -> Vec<&str> {
        split_cells(text).into_iter().map(|cell| &text[cell]).collect()
    }

    #[test]
    fn splits_rows_like_github() {
        assert_eq!(cells("| a | b |"), [" a ", " b "]);
        assert_eq!(cells("a | b"), ["a ", " b"]);
        assert_eq!(cells(r"| a \| b | c |  "), [r" a \| b ", " c "]);
        assert_eq!(
            cells(r"| a \\| b |"),
            [r" a \\", " b "],
            "the slash is escaped, not the pipe"
        );
        assert_eq!(cells("||"), [""]);
        assert_eq!(cells("|  | привет |"), ["  ", " привет "]);
    }

    #[test]
    fn reads_alignment() {
        use Alignment::{Center, Left, Right};
        assert_eq!(alignments("|---|:-:|--:|:--|"), [Left, Center, Right, Left]);
    }

    #[test]
    fn caret_skips_hidden_syntax() {
        let source = "x\n\n| a | b |\n|---|---|\n| c | d |\n\ny";
        let blocks = parse(source);
        let block = blocks.iter().find(|block| block.lines[0].row.is_some()).unwrap();
        let go = |caret: usize, direction| legal_caret(&block.lines, caret, direction);
        assert_eq!(go(2, Direction::Forward), None);
        assert_eq!(go(4, Direction::Forward), Some(6));
        assert_eq!(go(5, Direction::Back), Some(3));
        assert_eq!(go(8, Direction::Forward), Some(22));
        assert_eq!(go(21, Direction::Back), Some(7));
        assert_eq!(go(0, Direction::Nearest), Some(2));
        assert_eq!(go(28, Direction::Forward), Some(30));
    }

    #[test]
    fn caret_settles_inside_the_cell() {
        let lines = |source: &str| parse(source)[0].lines.clone();
        let source = "| a | qwe |\n|---|---|\n| c |  |";
        assert_eq!(settled_caret(&lines(source), 11), Some(9));
        assert_eq!(settled_caret(&lines(source), 10), Some(9));
        assert_eq!(settled_caret(&lines(source), 9), None);
        assert_eq!(settled_caret(&lines(source), 1), Some(2));
        assert_eq!(settled_caret(&lines("| a  |\n|---|"), 4), None);
    }
}
