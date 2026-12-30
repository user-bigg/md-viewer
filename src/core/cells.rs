use std::ops::Range;

use super::{
    keys::Edit,
    lines::Line,
    markdown::Block,
    table::{self, Row, RowKind},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CopiedCells {
    rows: Vec<CopiedRow>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CopiedRow {
    column: usize,
    cells: Vec<String>,
}

struct SelectedRow {
    index: usize,
    column: usize,
    cells: Vec<Range<usize>>,
}

impl SelectedRow {
    fn cell(&self, column: usize) -> Option<&Range<usize>> {
        self.cells.get(column.checked_sub(self.column)?)
    }
}

pub fn copy(block: &Block, text: &[u16], selection: &Range<usize>) -> Option<CopiedCells> {
    let rows = selected(block, selection)?;
    if count(&rows) < 2 {
        return None;
    }
    let rows = rows.into_iter().map(|row| CopiedRow {
        column: row.column,
        cells: row
            .cells
            .into_iter()
            .map(|cell| escaped(&String::from_utf16_lossy(&text[cell]).replace('\t', " ")))
            .collect(),
    });
    Some(CopiedCells { rows: rows.collect() })
}

fn count(rows: &[SelectedRow]) -> usize {
    rows.iter().map(|row| row.cells.len()).sum()
}

fn escaped(cell: &str) -> String {
    let mut result = String::with_capacity(cell.len());
    let mut is_escaped = false;
    for ch in cell.chars() {
        if ch == '|' && !is_escaped {
            result.push('\\');
        }
        is_escaped = ch == '\\' && !is_escaped;
        result.push(ch);
    }
    result
}

fn ends_with_escape(units: &[u16]) -> bool {
    let slashes = units.iter().rev().take_while(|unit| **unit == u16::from(b'\\'));
    slashes.count() % 2 == 1
}

fn selected(block: &Block, selection: &Range<usize>) -> Option<Vec<SelectedRow>> {
    let first = table::row_at(&block.lines, selection.start)?;
    let last = table::row_at(&block.lines, selection.end)?;
    let bounds = table::bounds(&block.lines, first);
    if !bounds.contains(&last) || selection.end > block.len {
        return None;
    }
    let mut rows = Vec::new();
    let lines = block.lines.iter().enumerate().take(last + 1).skip(first);
    for (index, line) in lines {
        let row = line.row.as_ref()?;
        let is_untouched = index > first && selection.end <= line.prefix.end;
        if row.kind == RowKind::Delimiter || is_untouched {
            continue;
        }
        let mut from = 0;
        let mut to = row.cells.len();
        if index == first {
            from = table::column_at(row, selection.start);
            let cell = &row.cells[from];
            from += usize::from(!cell.is_empty() && selection.start >= cell.content.end);
        }
        if index == last {
            to = table::column_at(row, selection.end) + 1;
            let cell = &row.cells[to - 1];
            to -= usize::from(!cell.is_empty() && selection.end <= cell.content.start);
        }
        if from >= to {
            continue;
        }
        let cells = row.cells[from..to].iter().map(|cell| {
            let start = cell.content.start.max(selection.start);
            start..cell.content.end.min(selection.end).max(start)
        });
        rows.push(SelectedRow {
            index,
            column: from,
            cells: cells.collect(),
        });
    }
    Some(rows)
}

impl CopiedCells {
    pub fn encode(&self) -> String {
        let rows = self
            .rows
            .iter()
            .map(|row| format!("{}\t{}", row.column, row.cells.join("\t")));
        rows.collect::<Vec<_>>().join("\n")
    }

    pub fn decode(text: &str) -> Option<Self> {
        let rows = text.split('\n').map(|row| {
            let mut parts = row.split('\t');
            let column = parts.next()?.parse().ok()?;
            let cells: Vec<String> = parts.map(str::to_owned).collect();
            (!cells.is_empty()).then_some(CopiedRow { column, cells })
        });
        rows.collect::<Option<Vec<_>>>().map(|rows| Self { rows })
    }

    fn placed(&self, column: usize, columns: usize, can_shift: bool) -> Vec<CopiedRow> {
        let origin = self.rows.first().map_or(0, |row| row.column);
        let place = |row: &CopiedRow| (row.column + column).saturating_sub(origin);
        let widest = self.rows.iter().map(|row| place(row) + row.cells.len()).max();
        let excess = match can_shift {
            true => widest.unwrap_or(0).saturating_sub(columns),
            false => 0,
        };
        let rows = self.rows.iter().map(|row| {
            let column = place(row).saturating_sub(excess).min(columns - 1);
            let room = columns - column;
            let mut cells = row.cells.clone();
            if cells.len() > room {
                let rest = cells.split_off(room);
                let last = cells.iter_mut().last();
                last.into_iter().for_each(|last| {
                    for cell in &rest {
                        last.push(' ');
                        last.push_str(cell);
                    }
                });
            }
            CopiedRow { column, cells }
        });
        rows.collect()
    }
}

pub fn paste(
    block: &Block,
    text: &[u16],
    selection: &Range<usize>,
    copied: &CopiedCells,
    newline: &str,
) -> Option<Edit> {
    let lines = &block.lines;
    let selected = match selection.is_empty() {
        true => None,
        false => Some(selected(block, selection)?),
    };
    let (index, caret_column) = match &selected {
        Some(rows) => rows.first().map(|row| (row.index, row.column))?,
        None => {
            let index = table::row_at(lines, selection.start)?;
            (index, table::column_at(row(lines, index)?, selection.start))
        }
    };
    let bounds = table::bounds(lines, index);
    let is_whole =
        selection.start <= lines[bounds.start].prefix.end && selection.end >= row_end(lines, bounds.end - 1)?;
    if is_whole && !selection.is_empty() {
        return None;
    }
    let current = row(lines, index)?;
    let widest = bounds
        .clone()
        .filter_map(|index| Some(row(lines, index)?.cells.len()));
    let columns = match current.kind {
        RowKind::Header => current.cells.len(),
        _ => widest.max()?,
    };
    let is_range = selected.as_ref().is_some_and(|rows| count(rows) > 1);
    let rows = copied.placed(caret_column, columns, !is_range);
    let first = rows.first()?;
    let has_target = selected.is_some();
    let mut targets = current
        .cells
        .iter()
        .enumerate()
        .skip(first.column)
        .take(first.cells.len());
    let fits = first.column == caret_column || current.cells.iter().all(|cell| cell.is_empty());
    let is_free = fits
        && current.kind != RowKind::Delimiter
        && targets.all(|(column, cell)| cell.is_empty() || has_target && column == caret_column);
    let selected = selected.filter(|_| is_range || is_free);
    let filled: Vec<usize> = match &selected {
        Some(selected) => selected.iter().map(|row| row.index).take(rows.len()).collect(),
        None => (index..index + usize::from(is_free)).collect(),
    };

    let mut parts: Vec<(Range<usize>, String)> = Vec::new();
    for (&index, copied) in filled.iter().zip(&rows) {
        let target = row(lines, index)?;
        let selected = selected.iter().flatten().find(|row| row.index == index);
        for (offset, cell) in copied.cells.iter().enumerate() {
            let column = copied.column + offset;
            let part = selected.and_then(|row| row.cell(column));
            parts.push(match (part, target.cells.get(column)) {
                (Some(part), _) => (part.clone(), cell.clone()),
                (None, Some(place)) if place.is_empty() => (place.content.clone(), cell.clone()),
                (None, Some(place)) => (place.content.end..place.content.end, format!(" {cell}")),
                (None, None) => {
                    let end = row_end(lines, index)?;
                    (end..end, added_cell(target, cell))
                }
            });
        }
    }
    for part in selected.iter().flatten().flat_map(|row| &row.cells) {
        if parts.iter().all(|(range, _)| range != part) {
            parts.push((part.clone(), String::new()));
        }
    }
    for (range, part) in &mut parts {
        let is_pipe = |unit: Option<&u16>| unit == Some(&u16::from(b'|'));
        if part.starts_with("\\|") && ends_with_escape(&text[..range.start]) {
            part.remove(0);
        }
        let units: Vec<u16> = part.encode_utf16().collect();
        if ends_with_escape(&units) && is_pipe(text.get(range.end)) {
            part.push(' ');
        }
        if part.trim().is_empty() {
            keep_edge(lines, text, range, part);
        }
    }
    let above = match filled.last() {
        Some(&last) if row(lines, last)?.kind == RowKind::Body => last,
        None if current.kind == RowKind::Body => index,
        _ => (bounds.start + 1).min(bounds.end - 1),
    };
    let prefix: String = lines[above]
        .prefix_text
        .chars()
        .map(|ch| if matches!(ch, '>' | '\t') { ch } else { ' ' })
        .collect();
    for copied in &rows[filled.len()..] {
        let mut cells = vec![String::new(); copied.column];
        cells.extend(copied.cells.iter().cloned());
        cells.resize(columns, String::new());
        let line = format!("{newline}{prefix}| {} |", cells.join(" | "));
        let end = row_end(lines, above)?;
        parts.push((end..end, line));
    }
    joined(text, parts)
}

fn joined(text: &[u16], mut parts: Vec<(Range<usize>, String)>) -> Option<Edit> {
    parts.sort_by_key(|(range, _)| (range.start, range.end));
    let start = parts.first()?.0.start;
    let end = parts.last()?.0.end;
    let mut result = String::new();
    let mut position = start;
    let mut caret = 0;
    for (range, part) in &parts {
        result.push_str(&String::from_utf16_lossy(text.get(position..range.start)?));
        result.push_str(part);
        position = range.end;
        if !part.is_empty() {
            caret = shown_length(&result);
        }
    }
    Some(Edit {
        range: start..end,
        text: result,
        caret: start + caret,
    })
}

fn shown_length(text: &str) -> usize {
    let shown = text.trim_end_matches([' ', '|']);
    let shown = if shown.ends_with('\\') { text } else { shown };
    shown.encode_utf16().count()
}

fn row(lines: &[Line], index: usize) -> Option<&Row> {
    lines[index].row.as_deref()
}

fn keep_edge(lines: &[Line], text: &[u16], range: &Range<usize>, part: &mut String) {
    let Some((line, row)) = table::row_at(lines, range.start).and_then(|index| {
        let row = row(lines, index)?;
        Some((&lines[index], row))
    }) else {
        return;
    };
    let end = line.range.start + row.text.len();
    let is_blank = |units: &[u16]| units.iter().all(|unit| matches!(unit, 0x20 | 0x09));
    if row.cells.len() < 2 {
        return;
    }
    if is_blank(&text[line.prefix.end..range.start]) {
        part.insert_str(0, "| ");
    } else if is_blank(&text[range.end..end]) {
        part.push_str(" |");
    }
}

fn row_end(lines: &[Line], index: usize) -> Option<usize> {
    Some(lines[index].range.start + row(lines, index)?.text.len())
}

fn added_cell(row: &Row, cell: &str) -> String {
    let blanks = [u16::from(b' '), u16::from(b'\t')];
    let last = row.text.iter().rev().find(|unit| !blanks.contains(unit));
    match last == Some(&u16::from(b'|')) {
        true => format!(" {cell} |"),
        false => format!(" | {cell}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::markdown::parse;

    const TABLE: &str = "| a | b | c |\n|---|---|---|\n| кот | **e** | x \\| y |\n| g |  | i |";

    fn at(part: &str) -> usize {
        TABLE[..TABLE.find(part).unwrap()].encode_utf16().count()
    }

    fn copied(from: &str, to: &str) -> CopiedCells {
        let units: Vec<u16> = TABLE.encode_utf16().collect();
        let range = at(from)..at(to) + to.encode_utf16().count();
        let cells = copy(&parse(TABLE)[0], &units, &range).unwrap();
        assert_eq!(CopiedCells::decode(&cells.encode()), Some(cells.clone()));
        cells
    }

    fn pasted(source: &str, cells: &CopiedCells) -> String {
        let caret = source[..source.find('^').unwrap()].encode_utf16().count();
        let source = source.replace('^', "");
        let mut units: Vec<u16> = source.encode_utf16().collect();
        let edit = paste(&parse(&source)[0], &units, &(caret..caret), cells, "\n").unwrap();
        let new: Vec<u16> = edit.text.encode_utf16().collect();
        units.splice(edit.range, new);
        units.insert(edit.caret, u16::from(b'^'));
        String::from_utf16(&units).unwrap()
    }

    #[test]
    fn one_cell_is_plain_text() {
        let units: Vec<u16> = TABLE.encode_utf16().collect();
        let range = at("кот")..at("кот") + 2;
        assert_eq!(copy(&parse(TABLE)[0], &units, &range), None);
        assert_eq!(CopiedCells::decode("text"), None);
    }

    #[test]
    fn fills_free_cells_and_adds_rows() {
        let row = copied("кот", "x \\| y");
        assert_eq!(
            pasted("| a | b | c |\n|---|---|---|\n| ^ |  |  |", &row),
            "| a | b | c |\n|---|---|---|\n| кот | **e** | x \\| y^ |"
        );
        assert_eq!(
            pasted(
                "| a | b | c |\n|---|---|---|\n| d^ | e | f |\n| g | h | i |",
                &row
            ),
            "| a | b | c |\n|---|---|---|\n| d | e | f |\n| кот | **e** | x \\| y^ |\n| g | h | i |"
        );
        assert_eq!(
            pasted("| a^ | b | c |\n|---|---|---|\n| d | e | f |", &row),
            "| a | b | c |\n|---|---|---|\n| кот | **e** | x \\| y^ |\n| d | e | f |"
        );
        assert_eq!(
            pasted("| a | b |\n|---|---|\n| c^ | d |", &row),
            "| a | b |\n|---|---|\n| c | d |\n| кот | **e** x \\| y^ |"
        );
        assert_eq!(
            pasted(
                "| a | b | c |\n|---|---|---|\n| d | ^ |  |",
                &copied("**e**", "x \\| y")
            ),
            "| a | b | c |\n|---|---|---|\n| d | **e** | x \\| y^ |"
        );
    }

    #[test]
    fn several_rows_keep_their_columns() {
        let rows = copied("**e**", "| g");
        assert_eq!(
            pasted("| a | b | c |\n|---|---|---|\n| d | ^ |  |", &rows),
            "| a | b | c |\n|---|---|---|\n| d | **e** | x \\| y |\n| g^ |  |  |"
        );
    }

    fn replaced(source: &str, cells: &CopiedCells) -> Option<String> {
        let places: Vec<usize> = source.match_indices('^').map(|(index, _)| index).collect();
        let plain = source.replace('^', "");
        let unit = |byte: usize| plain[..byte].encode_utf16().count();
        let selection = unit(places[0])..unit(places[1] - 1);
        let mut units: Vec<u16> = plain.encode_utf16().collect();
        let edit = paste(&parse(&plain)[0], &units, &selection, cells, "\n")?;
        units.splice(edit.range, edit.text.encode_utf16());
        let result = String::from_utf16(&units).unwrap();
        assert!(
            parse(&result)[0].lines[0].row.is_some(),
            "still a table: {result:?}"
        );
        Some(result)
    }

    fn row_of(cells: &[&str]) -> CopiedCells {
        CopiedCells {
            rows: vec![CopiedRow {
                column: 0,
                cells: cells.iter().map(|cell| (*cell).to_owned()).collect(),
            }],
        }
    }

    #[test]
    fn a_selection_is_filled_and_nothing_else_changes() {
        let head = "| a | b | c |\n|---|---|---|\n";
        let three = row_of(&["X", "Y", "Z"]);
        let body = |row: &str, cells: &CopiedCells| {
            replaced(&format!("{head}{row}"), cells).map(|text| text[head.len()..].to_owned())
        };
        assert_eq!(body("| g | ^h | i^ |", &three).unwrap(), "| g | X | Y Z |");
        assert_eq!(
            body("| g | ^h^ | i |", &three).unwrap(),
            "| g | h | i |\n| X | Y | Z |"
        );
        assert_eq!(body("| ^g^ |  |  |", &three).unwrap(), "| X | Y | Z |");
        assert_eq!(body("| ^g | h^ | i |", &row_of(&["X"])).unwrap(), "| X |  | i |");
        let two = row_of(&["X", "Y"]);
        assert_eq!(
            body("| g | ^h | ^i |", &two).unwrap(),
            "| g | h | i |\n|  | X | Y |"
        );
        assert_eq!(replaced("^| a | b |\n|---|---|\n| c | d |^", &three), None);
    }

    #[test]
    fn a_table_stays_a_table() {
        let three = row_of(&["X", "Y", "Z"]);
        assert_eq!(
            replaced("| ^a | b^ |\n|---|---|\n| 1 | 2 | 3 |", &three).unwrap(),
            "| X | Y Z |\n|---|---|\n| 1 | 2 | 3 |"
        );
        let bare = "a | b\n---|---\n^c | d^";
        assert_eq!(
            replaced(bare, &row_of(&["", "X"])).unwrap(),
            "a | b\n---|---\n|  | X"
        );
        assert_eq!(
            replaced(bare, &row_of(&["X", ""])).unwrap(),
            "a | b\n---|---\nX |  |"
        );
        let compact = "|a|b|\n|---|---|\n|^c|d^|";
        assert_eq!(
            replaced(compact, &row_of(&["\\", "x"])).unwrap(),
            "|a|b|\n|---|---|\n|\\ |x|"
        );
    }

    #[test]
    fn half_an_escape_stays_one_cell() {
        let source = "| a | b |\n|---|---|\n| x \\| y | z |";
        let units: Vec<u16> = source.encode_utf16().collect();
        let start = source.find("| y").unwrap();
        let selection = start..source.len() - 2;
        let block = &parse(source)[0];
        let cells = copy(block, &units, &selection).unwrap();
        assert_eq!(cells.rows[0].cells, ["\\| y", "z"]);
        let edit = paste(block, &units, &selection, &cells, "\n").unwrap();
        assert_eq!(edit.text, "| y | z", "pasting over itself changes nothing");
    }

    #[test]
    fn random_tables_survive() {
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut below = |limit: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % limit as u64) as usize
        };
        let words = ["", "a", "кот", "**b**", "x \\| y", "👋", "`c`", "two words"];
        for _ in 0..4_000 {
            let columns = 2 + below(3);
            let prefix = ["", "> ", "- "][below(3)];
            let rest = if prefix == "- " { "  " } else { prefix };
            let mut line = |start: &str| {
                let cells: Vec<&str> = (0..columns).map(|_| words[below(words.len())]).collect();
                format!("{start}| {} |\n", cells.join(" | "))
            };
            let source = format!(
                "{}{rest}{}\n{}{}",
                line(prefix),
                table_rule(columns),
                line(rest),
                line(rest)
            );
            let units: Vec<u16> = source.encode_utf16().collect();
            let block = &parse(&source)[0];
            let stops: Vec<usize> = block
                .lines
                .iter()
                .filter_map(|line| line.row.as_ref())
                .filter(|row| row.kind != RowKind::Delimiter)
                .flat_map(|row| &row.cells)
                .flat_map(|cell| [cell.content.start, cell.content.end])
                .collect();
            let pick = |a: usize, b: usize| stops[a.min(b)]..stops[a.max(b)];
            let selection = pick(below(stops.len()), below(stops.len()));
            let Some(cells) = copy(block, &units, &selection) else {
                continue;
            };
            let apply = |selection: &Range<usize>| {
                let edit = paste(block, &units, selection, &cells, "\n")?;
                let mut units = units.clone();
                units.splice(edit.range, edit.text.encode_utf16());
                Some(String::from_utf16(&units).unwrap())
            };
            assert_eq!(apply(&selection).as_ref(), Some(&source), "{selection:?}");
            let target = pick(below(stops.len()), below(stops.len()));
            let Some(result) = apply(&target) else {
                continue;
            };
            let rows = |text: &str| {
                let blocks = parse(text);
                let rows = blocks.iter().flat_map(|block| &block.lines);
                rows.filter(|line| line.row.is_some()).count()
            };
            assert!(rows(&result) >= rows(&source), "{source:?} {target:?} {result:?}");
            let head = String::from_utf16(&units[..target.start]).unwrap();
            let tail = String::from_utf16(&units[target.end..]).unwrap();
            let count = |text: &str, word: &str| {
                let parts = text.split(['|', '\n']);
                parts.filter(|part| part.contains(word)).count()
            };
            for word in ["кот", "**b**", "👋", "`c`", "two words"] {
                let kept = count(&head, word) + count(&tail, word);
                assert!(
                    count(&result, word) >= kept,
                    "{word:?} is lost: {source:?} {target:?} {result:?}"
                );
            }
        }
    }

    fn table_rule(columns: usize) -> String {
        format!("|{}", "---|".repeat(columns))
    }
}
