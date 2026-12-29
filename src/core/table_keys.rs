use std::ops::Range;

use super::{
    keys::{Edit, Key},
    lines::Line,
    markdown::Block,
    table::{self, Cell, Row, RowKind},
};

pub struct TableKeys<'a> {
    pub lines: &'a [Line],
    pub text: &'a [u16],
    pub index: usize,
    pub newline: &'a str,
}

pub fn starts_table(text: &str) -> Option<usize> {
    let text = text.trim();
    let is_framed = text.len() > 1 && text.starts_with('|') && text.ends_with('|');
    let columns = table::split_cells(text).len();
    (is_framed && columns > 1).then_some(columns)
}

fn is_delimiter(text: &str) -> bool {
    let is_rule = |cell: &str| cell.contains('-') && cell.trim_matches(':').chars().all(|ch| ch == '-');
    starts_table(text).is_some()
        && table::split_cells(text)
            .into_iter()
            .all(|cell| is_rule(text[cell].trim()))
}

pub fn text_for_cell(lines: &[Line], range: &Range<usize>, text: &str) -> Option<String> {
    let row = lines[table::row_at(lines, range.start)?].row.as_ref()?;
    let is_inside = |cell: &&Cell| cell.raw.start <= range.start && range.end <= cell.raw.end;
    let cell = row.cells.iter().find(is_inside)?;
    let mut text = text
        .replace(['\n', '\r'], " ")
        .replace("\\|", "|")
        .replace('|', "\\|");
    let slashes = text.chars().rev().take_while(|ch| *ch == '\\').count();
    if slashes % 2 == 1 && range.end == cell.raw.end {
        text.push(' ');
    }
    Some(text)
}

pub fn selected_rows(lines: &[Line], selection: &Range<usize>, keeps_rows: bool) -> Option<Range<usize>> {
    let first = table::row_at(lines, selection.start)?;
    let last = table::row_at(lines, selection.end)?;
    let row = |index: usize| lines[index].row.as_ref();
    let table = table::bounds(lines, first);
    let text_end = |index: usize| Some(lines[index].range.start + row(index)?.text.len());
    let stops_before = selection.end == lines[last].range.start && last > first;
    let is_whole =
        selection.start <= lines[first].prefix.end && (stops_before || selection.end >= text_end(last)?);
    let is_whole_table = is_whole && first == table.start && selection.end >= text_end(table.end - 1)?;
    let removes_rows = is_whole && !keeps_rows && row(first)?.kind == RowKind::Body;
    let is_one_cell = row(first)?.kind != RowKind::Delimiter
        && row(first)?
            .cells
            .iter()
            .any(|cell| cell.raw.start <= selection.start && selection.end <= cell.raw.end);
    let is_inside = table.contains(&last) && selection.end <= lines[last].range.end;
    (is_inside && !removes_rows && !is_whole_table && !is_one_cell).then_some(first..last + 1)
}

pub fn clear_cells(lines: &[Line], text: &[u16], selection: Range<usize>, keeps_rows: bool) -> Option<Edit> {
    let rows = selected_rows(lines, &selection, keeps_rows)?;
    let texts = filled(&lines[rows], &selection);
    Some(remove(text, &texts, selection.start))
}

pub fn clear_across(blocks: &[Block], text: &[u16], selection: Range<usize>) -> Option<Edit> {
    let table_at = |place: usize| {
        let index = blocks
            .partition_point(|block| block.start <= place)
            .checked_sub(1)?;
        let block = &blocks[index];
        let rows = table::bounds(&block.lines, table::row_at(&block.lines, place - block.start)?);
        let last = &block.lines[rows.end - 1];
        let end = last.range.start + last.row.as_ref()?.text.len();
        let whole = block.start + block.lines[rows.start].range.start..block.start + end;
        Some((whole, block, rows))
    };
    let head = table_at(selection.start).filter(|(whole, ..)| whole.start < selection.start);
    let ends_line = |unit: &u16| matches!(char::from_u32(u32::from(*unit)), Some('\n' | '\r' | '\u{2029}'));
    let joins_lines = selection.start > 0 && !ends_line(&text[selection.start - 1]);
    let tail = table_at(selection.end).filter(|(whole, ..)| {
        (whole.start + 1..whole.end).contains(&selection.end) || joins_lines && whole.start == selection.end
    });
    if head.is_none() && tail.is_none()
        || head.as_ref().map(|head| &head.0) == tail.as_ref().map(|tail| &tail.0)
    {
        return None;
    }
    let cells = |table: &Option<(Range<usize>, &Block, Range<usize>)>| {
        let Some((_, block, rows)) = table else {
            return Vec::new();
        };
        let local = selection.start.saturating_sub(block.start)..selection.end - block.start;
        let texts = filled(&block.lines[rows.clone()], &local).into_iter();
        texts
            .map(|text| block.start + text.start..block.start + text.end)
            .collect()
    };
    let is_blank =
        |unit: &u16| char::from_u32(u32::from(*unit)).is_some_and(|ch| ch.is_whitespace() || ch == '>');
    let mut outside = selection.clone();
    if let Some((whole, ..)) = &head {
        outside.start = whole.end.max(selection.start).min(selection.end);
        let blanks = text[outside.clone()].iter().take_while(|unit| is_blank(unit));
        outside.start += blanks.count();
    }
    if tail.is_some() || text[..selection.end].last().is_some_and(ends_line) {
        outside.end = tail
            .as_ref()
            .map_or(outside.end, |(whole, ..)| whole.start)
            .max(outside.start);
        let blanks = text[outside.clone()]
            .iter()
            .rev()
            .take_while(|unit| is_blank(unit));
        outside.end -= blanks.count();
    }
    let mut removed: Vec<Range<usize>> = cells(&head);
    removed.extend(Some(outside.clone()).filter(|range| !range.is_empty()));
    removed.extend(cells(&tail));
    let mut edit = remove(text, &removed, selection.start);
    if let (Some((whole, ..)), None) = (&head, &tail)
        && !outside.is_empty()
        && outside.end == selection.end
    {
        let gap = String::from_utf16_lossy(&text[whole.end..outside.start]);
        let newline = if gap.starts_with("\r\n") {
            "\r\n"
        } else {
            &gap[..gap.chars().next().map_or(0, char::len_utf8)]
        };
        if gap.matches(newline).count() < 2 {
            edit.text.push_str(newline);
        }
    }
    Some(edit)
}

fn filled(rows: &[Line], selection: &Range<usize>) -> Vec<Range<usize>> {
    rows.iter()
        .filter_map(|line| line.row.as_ref())
        .filter(|row| row.kind != RowKind::Delimiter)
        .flat_map(|row| &row.cells)
        .map(|cell| cell.content.start.max(selection.start)..cell.content.end.min(selection.end))
        .filter(|text| !text.is_empty())
        .collect()
}

fn remove(text: &[u16], ranges: &[Range<usize>], caret: usize) -> Edit {
    let (Some(first), Some(last)) = (ranges.first(), ranges.last()) else {
        return Edit::caret(caret);
    };
    let kept: String = ranges
        .windows(2)
        .map(|pair| String::from_utf16_lossy(&text[pair[0].end..pair[1].start]))
        .collect();
    let mut edit = Edit::new(first.start..last.end, kept);
    edit.caret = first.start;
    edit
}

pub fn empty_row(columns: usize) -> String {
    format!("|{}", "  |".repeat(columns))
}

pub fn delimiter_row(columns: usize) -> String {
    format!("|{}", "---|".repeat(columns))
}

impl TableKeys<'_> {
    pub fn press(&self, caret: usize, key: Key) -> Option<Edit> {
        match key {
            Key::Enter | Key::ShiftEnter => Some(self.enter()),
            Key::Tab => Some(self.next_cell(caret)),
            Key::BackTab => Some(self.previous_cell(caret)),
            Key::Backspace => self.backspace(caret),
            Key::Delete => self.delete(caret),
            Key::Pipe => self.pipe(caret),
            Key::Backslash => {
                let edit = self.insert_text(caret, "\\".to_owned());
                (edit.text.len() > 1).then_some(edit)
            }
            Key::ClearBefore => {
                let start = self.cell(caret).content.start.min(caret);
                Some(Edit::new(start..caret, String::new()))
            }
            Key::ClearAfter => {
                let end = self.cell(caret).content.end.max(caret);
                Some(Edit::new(caret..end, String::new()))
            }
        }
    }

    fn row(&self, index: usize) -> &Row {
        self.lines[index].row.as_ref().expect("the line is a table row")
    }

    fn table(&self) -> Range<usize> {
        table::bounds(self.lines, self.index)
    }

    fn columns(&self) -> usize {
        let table = self.table();
        table.map(|index| self.row(index).cells.len()).max().unwrap_or(1)
    }

    fn text_end(&self, index: usize) -> usize {
        self.lines[index].range.start + self.row(index).text.len()
    }

    fn cell_at(&self, caret: usize) -> usize {
        table::column_at(self.row(self.index), caret)
    }

    fn cell(&self, caret: usize) -> &Cell {
        &self.row(self.index).cells[self.cell_at(caret)]
    }

    fn insert_text(&self, caret: usize, mut text: String) -> Edit {
        let before = self.text[..caret].iter().rev();
        let mut slashes = text.chars().rev().take_while(|ch| *ch == '\\').count();
        if slashes == text.chars().count() {
            slashes += before.take_while(|unit| **unit == u16::from(b'\\')).count();
        }
        let escapes_pipe = slashes % 2 == 1 && self.text.get(caret) == Some(&u16::from(b'|'));
        let length = utf16_len(&text);
        if escapes_pipe {
            text.push(' ');
        }
        let mut edit = Edit::new(caret..caret, text);
        edit.caret = caret + length;
        edit
    }

    pub fn paste(&self, caret: usize, pasted: &str) -> Edit {
        let rows: Vec<&str> = pasted
            .split(['\n', '\r'])
            .map(str::trim)
            .filter(|row| !row.is_empty() && !is_delimiter(row))
            .collect();
        let are_rows = !rows.is_empty() && rows.iter().all(|row| starts_table(row).is_some());
        if !are_rows {
            let text = rows.join(" ").replace("\\|", "|").replace('|', "\\|");
            let keeps_edges = pasted.trim().is_empty() || rows.len() < 2;
            let text = if keeps_edges && !pasted.contains(['\n', '\r']) {
                pasted.replace("\\|", "|").replace('|', "\\|")
            } else {
                text
            };
            return self.insert_text(caret, text);
        }
        let table = self.table();
        let above = if self.row(self.index).kind == RowKind::Body {
            self.index
        } else {
            (table.start + 1).min(table.end - 1)
        };
        let end = self.text_end(above);
        let prefix = self.blank_prefix(above);
        let text: String = rows
            .iter()
            .map(|row| format!("{}{prefix}{row}", self.newline))
            .collect();
        let mut edit = Edit::new(end..end, text);
        let last = rows.last().copied().unwrap_or_default();
        let tail = last.trim_end_matches('|').trim_end();
        edit.caret -= utf16_len(last) - utf16_len(tail);
        edit
    }

    fn is_empty_row(&self, index: usize) -> bool {
        self.row(index).cells.iter().all(Cell::is_empty)
    }

    fn enter(&self) -> Edit {
        let table = self.table();
        let is_last = self.index + 1 == table.end;
        let is_body = self.row(self.index).kind == RowKind::Body;
        let prefix = self.blank_prefix(self.index);
        if is_last && is_body && self.is_empty_row(self.index) {
            let line = &self.lines[self.index];
            let text = format!("{}{}{prefix}", prefix.trim_end(), self.newline);
            return Edit::new(line.range.start..self.text_end(self.index), text);
        }
        let above = if is_body {
            self.index
        } else {
            (table.start + 1).min(table.end - 1)
        };
        self.insert_row(above)
    }

    fn insert_row(&self, above: usize) -> Edit {
        let end = self.text_end(above);
        let prefix = self.blank_prefix(above);
        let row = empty_row(self.columns());
        let caret = end + utf16_len(self.newline) + utf16_len(&prefix) + 2;
        Edit {
            range: end..end,
            text: format!("{}{prefix}{row}", self.newline),
            caret,
        }
    }

    fn blank_prefix(&self, index: usize) -> String {
        let prefix = &self.lines[index].prefix_text;
        prefix
            .chars()
            .map(|ch| if matches!(ch, '>' | '\t') { ch } else { ' ' })
            .collect()
    }

    fn next_cell(&self, caret: usize) -> Edit {
        let table = self.table();
        let cell = self.cell_at(caret) + 1;
        if let Some(cell) = self.row(self.index).cells.get(cell) {
            return Edit::caret(cell.content.end);
        }
        let next = (self.index + 1..table.end).find(|&index| self.row(index).kind == RowKind::Body);
        match next {
            Some(index) => Edit::caret(self.row(index).cells[0].content.end),
            None => self.insert_row(table.end - 1),
        }
    }

    fn previous_cell(&self, caret: usize) -> Edit {
        let table = self.table();
        if let Some(cell) = self.cell_at(caret).checked_sub(1) {
            return Edit::caret(self.row(self.index).cells[cell].content.end);
        }
        Edit::caret(self.end_of_row_above(&table).unwrap_or(caret))
    }

    fn end_of_row_above(&self, table: &Range<usize>) -> Option<usize> {
        let index = (table.start..self.index)
            .rev()
            .find(|&index| self.row(index).kind != RowKind::Delimiter)?;
        Some(self.row(index).cells.last()?.content.end)
    }

    fn backspace(&self, caret: usize) -> Option<Edit> {
        let row = self.row(self.index);
        let column = self.cell_at(caret);
        let cell = &row.cells[column];
        if caret > cell.content.start {
            return None;
        }
        let table = self.table();
        if row.kind == RowKind::Body && self.is_empty_row(self.index) {
            let above = self.end_of_row_above(&table)?;
            let start = self.text_end(self.index - 1);
            return Some(Edit {
                range: start..self.text_end(self.index),
                text: String::new(),
                caret: above,
            });
        }
        let is_empty_column = table.clone().all(|index| {
            let row = self.row(index);
            row.kind == RowKind::Delimiter || row.cells.get(column).is_none_or(Cell::is_empty)
        });
        if !is_empty_column || self.columns() < 2 {
            return Some(Edit::caret(caret));
        }
        let mut edit = self.edit_rows(&table, |row, _| {
            let cell = row.cells.get(column)?;
            let start = if column > 0 {
                cell.raw.start - 1..cell.raw.end
            } else {
                cell.raw.start..(cell.raw.end + 1).min(row.cells.get(1)?.raw.start)
            };
            Some((start, String::new()))
        });
        let before = (table.start..self.index)
            .filter_map(|index| self.row(index).cells.get(column))
            .map(|cell| cell.raw.len() + 1)
            .sum::<usize>();
        edit.caret = match column.checked_sub(1) {
            Some(left) => row.cells[left].content.end - before,
            None => {
                cell.raw.start - before
                    + row
                        .cells
                        .get(1)
                        .map_or(0, |next| next.content.end - next.raw.start)
            }
        };
        Some(edit)
    }

    fn delete(&self, caret: usize) -> Option<Edit> {
        let cell = &self.row(self.index).cells[self.cell_at(caret)];
        (caret >= cell.content.end).then(|| Edit::caret(caret))
    }

    fn pipe(&self, caret: usize) -> Option<Edit> {
        if caret > 0 && self.text[caret - 1] == u16::from(b'\\') {
            return None;
        }
        let column = self.cell_at(caret);
        let table = self.table();
        let mut before = 0;
        let mut edit = self.edit_rows(&table, |row, index| {
            let cell = row.cells.get(column)?;
            let fill = if row.kind == RowKind::Delimiter {
                "---"
            } else {
                "  "
            };
            let end = self.lines[index].range.start + row.text.len();
            let text = if cell.raw.end == end {
                format!("|{fill}|")
            } else {
                format!("|{fill}")
            };
            if index < self.index {
                before += utf16_len(&text);
            }
            Some((cell.raw.end..cell.raw.end, text))
        });
        edit.caret = self.row(self.index).cells[column].raw.end + before + 2;
        Some(edit)
    }

    fn edit_rows(
        &self,
        table: &Range<usize>,
        mut change: impl FnMut(&Row, usize) -> Option<(Range<usize>, String)>,
    ) -> Edit {
        let changes: Vec<_> = table
            .clone()
            .filter_map(|index| change(self.row(index), index))
            .collect();
        let start = changes.first().map_or(0, |(range, _)| range.start);
        let mut end = start;
        let mut text = String::new();
        for (range, replacement) in changes {
            text.push_str(&String::from_utf16_lossy(&self.text[end..range.start]));
            text.push_str(&replacement);
            end = range.end;
        }
        Edit::new(start..end, text)
    }
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}
