use std::ops::Range;

use super::{
    lines::{Line, LineKind, MarkerKind, Nesting, without_newline},
    markdown::{self, Block, SpanKind},
    table,
    table_keys::{self, TableKeys},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Enter,
    ShiftEnter,
    Backspace,
    Delete,
    Tab,
    BackTab,
    Pipe,
    Backslash,
    ClearBefore,
    ClearAfter,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Edit {
    pub range: Range<usize>,
    pub text: String,
    pub caret: usize,
}

impl Edit {
    pub fn caret(caret: usize) -> Self {
        Self {
            range: caret..caret,
            text: String::new(),
            caret,
        }
    }

    pub fn new(range: Range<usize>, text: String) -> Self {
        let caret = range.start + utf16_len(&text);
        Self { range, text, caret }
    }
}

pub fn paste(block: &Block, text: &[u16], caret: usize, pasted: &str, newline: &str) -> Option<Edit> {
    let index = table::row_at(&block.lines, caret)?;
    let table = TableKeys {
        lines: &block.lines,
        text,
        index,
        newline,
    };
    Some(table.paste(caret, pasted))
}

pub fn break_code(block: &Block, text: &[u16], selection: &Range<usize>, newline: &str) -> Option<Edit> {
    let mut touched = block
        .lines
        .iter()
        .filter(|line| line.range.start <= selection.end && line.range.end > selection.start);
    if !touched.all(|line| line.kind == LineKind::Code) {
        return None;
    }
    let edit = edit(block, text, selection.start, Key::Enter, newline)?;
    Some(Edit {
        range: selection.clone(),
        ..edit
    })
}

pub fn join_paragraphs(blocks: &[Block], text: &[u16]) -> Option<Edit> {
    let caret = text.len();
    let last = blocks
        .partition_point(|block| block.start < caret)
        .checked_sub(1)?;
    let above = &blocks[last.saturating_sub(1)..=last];
    let lines = above
        .iter()
        .flat_map(|block| block.lines.iter().map(move |line| (block.start, line)));
    let mut lines = lines
        .rev()
        .skip_while(|(start, line)| start + line.range.start >= caret);
    let (start, blank) = lines.next()?;
    let (above_start, above) = lines.next()?;
    let is_text = matches!(
        above.kind,
        LineKind::Text | LineKind::Heading(_) | LineKind::Image(_)
    );
    if start + blank.range.end != caret
        || !ends_line(text)
        || blank.kind != LineKind::Blank
        || !blank.nesting.is_empty()
        || !above.nesting.is_empty()
        || !is_text
    {
        return None;
    }
    let line =
        String::from_utf16_lossy(&text[above_start + above.range.start..above_start + above.range.end]);
    let end = above_start + above.range.start + utf16_len(without_newline(&line));
    Some(Edit::new(end..caret, String::new()))
}

fn ends_line(text: &[u16]) -> bool {
    let last = text.last().and_then(|unit| char::from_u32(u32::from(*unit)));
    matches!(last, Some('\n' | '\r' | '\u{2029}'))
}

pub fn edit(block: &Block, text: &[u16], caret: usize, key: Key, newline: &str) -> Option<Edit> {
    let index = block.lines.iter().position(|line| line.range.contains(&caret));
    let index = match index {
        Some(index) => index,
        None => {
            let last = block.lines.last()?;
            let source = String::from_utf16_lossy(&text[last.range.clone()]);
            if caret != block.len {
                return None;
            }
            if without_newline(&source) != source {
                return edit_after_last_line(block, text, key, newline);
            }
            block.lines.len() - 1
        }
    };
    let context = Context {
        block,
        text,
        index,
        newline,
    };
    if caret < context.line().prefix.end {
        return None;
    }
    if context.line().row.is_some() {
        let table = TableKeys {
            lines: &block.lines,
            text,
            index,
            newline,
        };
        return table.press(caret, key);
    }
    match key {
        Key::Delete => context.delete(caret),
        Key::Tab | Key::BackTab | Key::Pipe | Key::Backslash | Key::ClearBefore | Key::ClearAfter => None,
        Key::Enter => context.enter_without_breaks(caret),
        Key::ShiftEnter => context.shift_enter(caret),
        Key::Backspace => context.backspace(caret),
    }
}

fn edit_after_last_line(block: &Block, text: &[u16], key: Key, newline: &str) -> Option<Edit> {
    let place = unfinished_break(block.lines.last()?, text)?;
    match key {
        Key::Enter | Key::ShiftEnter => {
            let edit = Edit::new(text.len()..text.len(), newline.to_owned());
            Some(without_backslash(edit, text, place))
        }
        Key::Backspace => Some(Edit::new(place..text.len(), String::new())),
        _ => None,
    }
}

fn unfinished_break(line: &Line, text: &[u16]) -> Option<usize> {
    let source = String::from_utf16_lossy(&text[line.prefix.end..line.range.end]);
    let content = without_newline(&source);
    let slashes = content.len() - content.trim_end_matches('\\').len();
    let is_break = line.kind == LineKind::Text && slashes % 2 == 1;
    is_break.then(|| line.prefix.end + utf16_len(content) - 1)
}

fn without_backslash(edit: Edit, text: &[u16], place: usize) -> Edit {
    let kept = String::from_utf16_lossy(&text[place + 1..edit.range.start]);
    Edit {
        range: place..edit.range.end,
        text: kept + &edit.text,
        caret: edit.caret - 1,
    }
}

struct Context<'a> {
    block: &'a Block,
    text: &'a [u16],
    index: usize,
    newline: &'a str,
}

impl Context<'_> {
    fn line(&self) -> &Line {
        &self.block.lines[self.index]
    }

    fn previous(&self) -> Option<&Line> {
        self.block.lines.get(self.index.checked_sub(1)?)
    }

    fn slice(&self, range: Range<usize>) -> String {
        String::from_utf16_lossy(&self.text[range])
    }

    fn content_end(&self, line: &Line) -> usize {
        let text = self.slice(line.range.clone());
        line.range.start + utf16_len(without_newline(&text))
    }

    fn is_empty(&self) -> bool {
        let line = self.line();
        let text = self.slice(line.prefix.end..line.range.end);
        without_newline(&text).chars().all(|ch| matches!(ch, ' ' | '\t'))
    }

    fn has_break_at(&self, place: usize) -> bool {
        let mut spans = self.block.spans.iter();
        spans.any(|span| span.kind == SpanKind::Break && span.range.start == place)
    }

    fn break_above(&self) -> Option<usize> {
        let place = unfinished_break(self.previous()?, self.text)?;
        let is_unfinished = self.line().marker.is_none() && self.is_empty();
        (is_unfinished || self.has_break_at(place)).then_some(place)
    }

    fn starts_line(&self, caret: usize) -> bool {
        self.slice(self.line().prefix.end..caret).trim().is_empty()
    }

    fn can_break(&self, caret: usize, next: &str) -> bool {
        let before = self.slice(self.line().prefix.end..caret);
        if self.starts_line(caret)
            || before.ends_with("  ")
            || matches!(self.line().kind, LineKind::Heading(_))
        {
            return false;
        }
        let (head, tail) = (self.slice(0..caret), self.slice(caret..self.text.len()));
        let blocks = markdown::parse(&format!("{head}\\{next}x{tail}"));
        blocks.iter().any(|block| {
            let mut spans = block.spans.iter();
            spans.any(|span| span.kind == SpanKind::Break && block.start + span.range.start == caret)
        })
    }

    fn enter_without_breaks(&self, caret: usize) -> Option<Edit> {
        let caret = caret + usize::from(self.has_break_at(caret));
        let own = caret.checked_sub(1).filter(|&place| self.has_break_at(place));
        let own = own.filter(|&place| place >= self.line().prefix.end);
        let above = self.break_above().filter(|_| self.starts_line(caret));
        let edit = self.enter(caret);
        if own.is_none() && above.is_none() {
            return edit;
        }
        let edit = edit.unwrap_or_else(|| Edit::new(caret..caret, self.newline.to_owned()));
        let places = own.into_iter().chain(above);
        Some(places.fold(edit, |edit, place| without_backslash(edit, self.text, place)))
    }

    fn delete(&self, caret: usize) -> Option<Edit> {
        let place = caret.checked_sub(1).filter(|&place| self.has_break_at(place))?;
        let next = self.block.lines.get(self.index + 1)?;
        (place >= self.line().prefix.end).then(|| Edit::new(place..next.prefix.end, String::new()))
    }

    fn enter(&self, caret: usize) -> Option<Edit> {
        let line = self.line();
        if is_verbatim(&line.kind) {
            return Some(self.code_line(caret));
        }
        if let Some(edit) = self.start_table(caret) {
            return Some(edit);
        }
        match line.nesting.last() {
            Some(Nesting::Item) => {
                let opener = self.opener(line.nesting.len())?;
                if opener == self.index && self.is_empty() {
                    return Some(self.leave_item());
                }
                Some(self.insert_item(caret..caret, self.newline, opener))
            }
            Some(Nesting::Quote) if self.is_empty() => Some(self.leave_quote()),
            Some(Nesting::Quote) => {
                let prefix = continuation(line);
                let text = format!("{0}{1}{0}{prefix}", self.newline, prefix.trim_end());
                Some(Edit::new(caret..caret, text))
            }
            None if line.kind == LineKind::Blank || caret == line.range.start => None,
            None => Some(Edit::new(caret..caret, self.newline.repeat(2))),
        }
    }

    fn code_line(&self, caret: usize) -> Edit {
        let line = self.line();
        let before = self.slice(line.prefix.end..caret);
        let indent = &before[..before.len() - before.trim_start_matches([' ', '\t']).len()];
        let text = format!("{}{}{indent}", self.newline, continuation(line));
        Edit::new(caret..caret, text)
    }

    fn start_table(&self, caret: usize) -> Option<Edit> {
        let line = self.line();
        let end = self.content_end(line);
        if line.kind != LineKind::Text || caret != end {
            return None;
        }
        let columns = table_keys::starts_table(&self.slice(line.prefix.end..end))?;
        let prefix = continuation(line);
        let delimiter = table_keys::delimiter_row(columns);
        let row = table_keys::empty_row(columns);
        let mut edit = Edit::new(
            caret..caret,
            format!("{0}{prefix}{delimiter}{0}{prefix}{row}", self.newline),
        );
        edit.caret -= utf16_len(&row) - 2;
        Some(edit)
    }

    fn shift_enter(&self, caret: usize) -> Option<Edit> {
        let line = self.line();
        if is_verbatim(&line.kind) {
            return Some(self.code_line(caret));
        }
        let is_after_break = caret > line.prefix.end && self.has_break_at(caret - 1);
        let caret = caret - usize::from(is_after_break);
        let next = format!("{}{}", self.newline, continuation(line));
        if self.can_break(caret, &next) {
            return Some(Edit::new(caret..caret, format!("\\{next}")));
        }
        let edit = Edit::new(caret..caret, next);
        Some(match self.break_above().filter(|_| self.starts_line(caret)) {
            Some(place) => without_backslash(edit, self.text, place),
            None => edit,
        })
    }

    fn backspace(&self, caret: usize) -> Option<Edit> {
        let line = self.line();
        if caret == line.prefix.end
            && line.marker.is_none()
            && let Some(place) = self.break_above()
        {
            return Some(Edit::new(place..caret, String::new()));
        }
        if caret != line.prefix.end || line.prefix.is_empty() || line.nesting.is_empty() {
            return None;
        }
        if let Some(marker) = line.marker {
            return Some(Edit::new(marker.start..caret, String::new()));
        }
        match self.previous() {
            Some(previous) if previous.nesting.len() >= line.nesting.len() => {
                let text = self.slice(previous.prefix.end..self.content_end(previous));
                let kept = if is_verbatim(&previous.kind) {
                    text.as_str()
                } else {
                    text.trim_end_matches(' ')
                };
                let end = previous.prefix.end + utf16_len(kept);
                Some(Edit::new(end..caret, String::new()))
            }
            _ => {
                let mark = utf16_len(&line.prefix_text[..line.prefix_text.rfind('>')?]);
                Some(Edit::new(line.prefix.start + mark..caret, String::new()))
            }
        }
    }

    fn opener(&self, depth: usize) -> Option<usize> {
        (0..=self.index).rev().find(|&index| {
            let line = &self.block.lines[index];
            line.marker.is_some() && line.nesting.len() == depth
        })
    }

    fn leave_item(&self) -> Edit {
        let line = self.line();
        let depth = line.nesting.len();
        let parent = (1..depth)
            .rev()
            .filter(|&depth| line.nesting[depth - 1] == Nesting::Item)
            .find_map(|depth| self.opener(depth));
        if let Some(parent) = parent {
            return self.insert_item(line.prefix.clone(), "", parent);
        }
        let lead = blank_out(marker_lead(line));
        let text = if self.previous().is_some_and(|line| line.kind != LineKind::Blank) {
            format!("{}{}{lead}", lead.trim_end(), self.newline)
        } else {
            lead
        };
        Edit::new(line.prefix.clone(), text)
    }

    fn leave_quote(&self) -> Edit {
        let line = self.line();
        let mark = line.prefix_text.rfind('>').unwrap_or(0);
        let outer = blank_out(&line.prefix_text[..mark]);
        let start = match self.previous() {
            Some(previous) if previous.kind == LineKind::Blank && !previous.nesting.is_empty() => {
                previous.range.start
            }
            Some(_) => line.range.start,
            None => return Edit::new(line.prefix.clone(), outer),
        };
        Edit::new(
            start..line.prefix.end,
            format!("{}{}{outer}", outer.trim_end(), self.newline),
        )
    }

    fn insert_item(&self, range: Range<usize>, before: &str, opener: usize) -> Edit {
        let line = &self.block.lines[opener];
        let depth = line.nesting.len();
        let lead = marker_lead(line);
        let marker = &line.prefix_text[lead.len()..];
        let kind = line.marker.map(|marker| marker.kind);
        let edit = |marker: String| Edit::new(range.clone(), format!("{before}{}{marker}", blank_out(lead)));
        match kind {
            Some(MarkerKind::Task(_)) => edit(marker.replacen("[x]", "[ ]", 1).replacen("[X]", "[ ]", 1)),
            Some(MarkerKind::Number) => {
                let (number, rest) = split_number(marker);
                let siblings = self.numbered_siblings(depth, rest.chars().next());
                if siblings.first().is_some_and(|(_, next)| *next == number) {
                    return edit(marker.to_owned());
                }
                let mut free = number.saturating_add(1);
                let mut edit = edit(format!("{free}{rest}"));
                for (digits, number) in siblings {
                    if number > free {
                        break;
                    }
                    free = free.saturating_add(1);
                    edit.text.push_str(&self.slice(edit.range.end..digits.start));
                    edit.text.push_str(&free.to_string());
                    edit.range.end = digits.end;
                }
                edit
            }
            _ => edit(marker.to_owned()),
        }
    }

    fn numbered_siblings(&self, depth: usize, delimiter: Option<char>) -> Vec<(Range<usize>, u64)> {
        let mut siblings = Vec::new();
        for line in &self.block.lines[self.index + 1..] {
            if line.kind == LineKind::Blank {
                continue;
            }
            if line.nesting.len() < depth {
                break;
            }
            let Some(marker) = line.marker.filter(|_| line.nesting.len() == depth) else {
                continue;
            };
            let text = &line.prefix_text[marker.lead..];
            let (number, rest) = split_number(text);
            if marker.kind != MarkerKind::Number || rest.chars().next() != delimiter {
                break;
            }
            let digits = text.len() - rest.len();
            siblings.push((marker.start..marker.start + digits, number));
        }
        siblings
    }
}

fn is_verbatim(kind: &LineKind) -> bool {
    matches!(kind, LineKind::Code | LineKind::Fence)
}

fn marker_lead(line: &Line) -> &str {
    &line.prefix_text[..line.marker.map_or(0, |marker| marker.lead)]
}

fn continuation(line: &Line) -> String {
    let Some(marker) = line.marker else {
        return line.prefix_text.clone();
    };
    let lead = marker_lead(line);
    let own = &line.prefix_text[lead.len()..];
    let width = match marker.kind {
        MarkerKind::Task(_) => own.find('[').unwrap_or(own.len()),
        _ => own.len(),
    };
    format!("{}{}", blank_out(lead), blank_out(&own[..width]))
}

fn blank_out(lead: &str) -> String {
    lead.chars()
        .map(|ch| if matches!(ch, '>' | '\t') { ch } else { ' ' })
        .collect()
}

fn split_number(marker: &str) -> (u64, &str) {
    let digits = marker.bytes().take_while(u8::is_ascii_digit).count();
    (marker[..digits].parse().unwrap_or(0), &marker[digits..])
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{
        lines::newline_of,
        markdown::parse,
        table_keys::{clear_across, clear_cells},
    };

    fn press(source: &str, key: Key) -> String {
        let newline = newline_of(source);
        let caret = source[..source.find('|').unwrap()].encode_utf16().count();
        let source = source.replacen('|', "", 1);
        let units: Vec<u16> = source.encode_utf16().collect();
        let blocks = parse(&source);
        let block = blocks.iter().rev().find(|block| block.start <= caret).unwrap();
        let text = &units[block.start..block.start + block.len];
        let default = match key {
            Key::Backspace => Edit::new(caret - 1..caret, String::new()),
            _ => Edit::new(caret..caret, newline.to_owned()),
        };
        let edit = edit(block, text, caret - block.start, key, newline).map_or(default, |edit| Edit {
            range: edit.range.start + block.start..edit.range.end + block.start,
            caret: edit.caret + block.start,
            ..edit
        });
        let mut result = units;
        result.splice(edit.range, edit.text.encode_utf16());
        result.insert(edit.caret, u16::from(b'|'));
        String::from_utf16(&result).unwrap()
    }

    fn check(key: Key, cases: &[(&str, &str)]) {
        for (before, after) in cases {
            assert_eq!(press(before, key), *after, "{key:?} in {before:?}");
        }
    }

    #[test]
    fn enter_starts_the_next_element() {
        check(
            Key::Enter,
            &[
                ("текст|", "текст\n\n|"),
                ("# a|\n\nb", "# a\n\n|\n\nb"),
                ("a\n|\nb", "a\n\n|\nb"),
                ("- a|", "- a\n- |"),
                ("- [x] дело|", "- [x] дело\n- [ ] |"),
                ("- [x] a|b\n- [ ] c", "- [x] a\n- [ ] |b\n- [ ] c"),
                ("- a\n  - b|", "- a\n  - b\n  - |"),
                ("- a  \n  b|", "- a  \n  b\n- |"),
                ("> a|", "> a\n>\n> |"),
                ("> - a|", "> - a\n> - |"),
                ("```\na|\n```", "```\na\n|\n```"),
                ("```\n  a|b\n```", "```\n  a\n  |b\n```"),
                ("> ```\n> \ta|\n> ```", "> ```\n> \ta\n> \t|\n> ```"),
                ("1. ```\n   a|\n   ```", "1. ```\n   a\n   |\n   ```"),
                ("- > a|", "- > a\n  >\n  > |"),
                ("|", "\n|"),
            ],
        );
    }

    #[test]
    fn keeps_the_newline_style() {
        check(
            Key::Enter,
            &[
                ("- x|\r\n- y\r\n", "- x\r\n- |\r\n- y\r\n"),
                ("a|\r\nb", "a\r\n\r\n|\r\nb"),
                ("- a|\r- b", "- a\r- |\r- b"),
                ("👋\r- a|", "👋\r- a\r- |"),
            ],
        );
        check(Key::ShiftEnter, &[("|", "\n|"), ("a|\r\n", "a\\\r\n|\r\n")]);
    }

    #[test]
    fn handles_lists_indented_with_tabs() {
        check(
            Key::Enter,
            &[
                ("- item|\n\t- nested\n", "- item\n- |\n\t- nested\n"),
                ("- Пункт|\n\t- Вложенный\n", "- Пункт\n- |\n\t- Вложенный\n"),
                ("- Пункт\n\t- Вложенный|\n", "- Пункт\n\t- Вложенный\n\t- |\n"),
                ("- a|\r\n\t- b\r\n", "- a\r\n- |\r\n\t- b\r\n"),
                ("1. один\n\t- два|", "1. один\n\t- два\n\t- |"),
            ],
        );
    }

    #[test]
    fn enter_keeps_numbers_in_order() {
        check(
            Key::Enter,
            &[
                ("1. a|", "1. a\n2. |"),
                ("1. a|\n2. b\n   1. x\n3. c", "1. a\n2. |\n3. b\n   1. x\n4. c"),
                ("9. a|\n10. b", "9. a\n10. |\n11. b"),
                ("1. a|\n1. b", "1. a\n1. |\n1. b"),
                ("1. a|\n5. b", "1. a\n2. |\n5. b"),
                (
                    "- x\n  1. a\n  2. b|\n  1) c",
                    "- x\n  1. a\n  2. b\n  3. |\n  1) c",
                ),
                (
                    "- x\n  1. a|\n  - y\n  2. z",
                    "- x\n  1. a\n  2. |\n  - y\n  2. z",
                ),
            ],
        );
    }

    #[test]
    fn enter_on_an_empty_element_leaves_it() {
        check(
            Key::Enter,
            &[
                ("- a\n- |", "- a\n\n|"),
                ("- [ ] a\n- [ ] |", "- [ ] a\n\n|"),
                ("- a\n  - b\n  - |", "- a\n  - b\n- |"),
                ("> a\n>\n> |", "> a\n\n|"),
                ("> a\n> > b\n> >\n> > |", "> a\n> > b\n>\n> |"),
            ],
        );
    }

    #[test]
    fn shift_enter_stays_in_the_element() {
        check(
            Key::ShiftEnter,
            &[
                ("a|", "a\\\n|"),
                ("a|b", "a\\\n|b"),
                ("a  |", "a  \n|"),
                ("- a|", "- a\\\n  |"),
                ("* a|\n* b", "* a\\\n  |\n* b"),
                ("- [ ] a|", "- [ ] a\\\n  |"),
                ("10. a|", "10. a\\\n    |"),
                ("> a|", "> a\\\n> |"),
                ("```\na|\n```", "```\na\n|\n```"),
                ("```\n  a|b\n```", "```\n  a\n  |b\n```"),
                ("> ```\n> \ta|\n> ```", "> ```\n> \ta\n> \t|\n> ```"),
            ],
        );
    }

    #[test]
    fn shift_enter_writes_a_backslash_only_where_it_breaks_the_line() {
        check(
            Key::ShiftEnter,
            &[
                ("# a|", "# a\n|"),
                ("a|\n===", "a\n|\n==="),
                ("a\n|b", "a\n\n|b"),
                ("`a|b`", "`a\n|b`"),
                ("**a|b**", "**a\\\n|b**"),
                ("<div>|</div>", "<div>\n|</div>"),
                ("[a]: b|", "[a]: b\n|"),
                ("a\\|", "a\\\n|"),
                ("a\\|\nb", "a\\\n|\\\nb"),
                ("a\\\n|", "a\n\n|"),
                ("> a\\\n> |", "> a\n> \n> |"),
            ],
        );
    }

    #[test]
    fn keys_leave_no_backslash_without_a_line_break() {
        check(
            Key::Enter,
            &[
                ("a\\\n|", "a\n\n|"),
                ("a\\\r\n|", "a\r\n\r\n|"),
                ("a\\\n|\n\nb", "a\n\n|\n\nb"),
                ("a\\\n|b", "a\n\n|b"),
                ("a\\|\nb", "a\n\n|\nb"),
                ("a|\\\nb", "a\n\n|\nb"),
                ("> a\\\n> |", "> a\n\n|"),
                ("- a\\\n  b|", "- a\\\n  b\n- |"),
                ("1. a\\|\n   b\n2. c", "1. a\n2. |\n   b\n3. c"),
                ("- a\\\n- |", "- a\\\n\n|"),
            ],
        );
        check(
            Key::Backspace,
            &[
                ("a\\\n|", "a|"),
                ("a\\\n|b", "a|b"),
                ("> a\\\n> |b", "> a|b"),
                ("- a\\\n  |", "- a|"),
                ("a\\\\\n|b", "a\\\\|b"),
            ],
        );
        let source = "> a\\\n> b";
        let text: Vec<u16> = source.encode_utf16().collect();
        let block = &parse(source)[0];
        let joined = edit(block, &text, 4, Key::Delete, "\n");
        assert_eq!(joined, Some(Edit::new(3..7, String::new())));
    }

    #[test]
    fn backspace_removes_a_whole_marker() {
        check(
            Key::Backspace,
            &[
                ("- [ ] |a", "|a"),
                ("- a\n- |b", "- a\n|b"),
                ("> |a", "|a"),
                ("> > |a", "> |a"),
                ("- a  \n  |b", "- a|b"),
                ("> a\n> |b", "> a|b"),
                ("- ab|", "- a|"),
                ("- ```\n  a  \n  |b\n  ```", "- ```\n  a  |b\n  ```"),
            ],
        );
    }

    fn check_table(key: Key, cases: &[(&str, &str)]) {
        for (before, after) in cases {
            let caret = before.find('^').unwrap();
            let caret = before[..caret].encode_utf16().count();
            let source = before.replacen('^', "", 1);
            let units: Vec<u16> = source.encode_utf16().collect();
            let block = &parse(&source)[0];
            let edit = edit(block, &units, caret, key, newline_of(&source)).expect(before);
            let mut result = units;
            result.splice(edit.range, edit.text.encode_utf16());
            result.insert(edit.caret, u16::from(b'^'));
            assert_eq!(
                String::from_utf16(&result).unwrap(),
                *after,
                "{key:?} in {before:?}"
            );
        }
    }

    #[test]
    fn enter_in_a_table_adds_and_leaves_rows() {
        check_table(
            Key::Enter,
            &[
                (
                    "| a^ | b |\n|---|---|\n| c | d |",
                    "| a | b |\n|---|---|\n| ^ |  |\n| c | d |",
                ),
                (
                    "| a | b |\n|---|---|\n| c^ | d |",
                    "| a | b |\n|---|---|\n| c | d |\n| ^ |  |",
                ),
                ("| a | b |\n|---|---|\n| ^ |  |", "| a | b |\n|---|---|\n\n^"),
                (
                    "> | a | b |\n> |---|---|\n> | c^ | d |",
                    "> | a | b |\n> |---|---|\n> | c | d |\n> | ^ |  |",
                ),
                ("| a | b |^", "| a | b |\n|---|---|\n| ^ |  |"),
            ],
        );
    }

    #[test]
    fn tab_walks_through_cells() {
        check_table(
            Key::Tab,
            &[
                (
                    "| ^a | b |\n|---|---|\n| c | d |",
                    "| a | b^ |\n|---|---|\n| c | d |",
                ),
                (
                    "| a | b^ |\n|---|---|\n| c | d |",
                    "| a | b |\n|---|---|\n| c^ | d |",
                ),
                (
                    "| a | b |\n|---|---|\n| c | d^ |",
                    "| a | b |\n|---|---|\n| c | d |\n| ^ |  |",
                ),
            ],
        );
        check_table(
            Key::BackTab,
            &[(
                "| a | b |\n|---|---|\n| c^ | d |",
                "| a | b^ |\n|---|---|\n| c | d |",
            )],
        );
    }

    #[test]
    fn pipe_adds_a_column_and_backspace_removes_it() {
        check_table(
            Key::Pipe,
            &[(
                "| a | b |\n|---|---|\n| я^ | d |",
                "| a |  | b |\n|---|---|---|\n| я | ^ | d |",
            )],
        );
        check_table(
            Key::Backspace,
            &[
                (
                    "| a |  | b |\n|---|---|---|\n| я | ^ | d |",
                    "| a | b |\n|---|---|\n| я^ | d |",
                ),
                ("| a | b |\n|---|---|\n| ^ |  |", "| a | b^ |\n|---|---|"),
                (
                    "| a | ^b |\n|---|---|\n| c | d |",
                    "| a | ^b |\n|---|---|\n| c | d |",
                ),
            ],
        );
    }

    #[test]
    fn a_backslash_never_swallows_the_pipe() {
        check_table(
            Key::Backslash,
            &[
                ("|a|b|\n|---|---|\n|c^|d|", "|a|b|\n|---|---|\n|c\\^ |d|"),
                ("|a|b|\n|---|---|\n|c\\\\^|d|", "|a|b|\n|---|---|\n|c\\\\\\^ |d|"),
            ],
        );
        let source = "|a|b|\n|---|---|\n|c|d|";
        let units: Vec<u16> = source.encode_utf16().collect();
        let edit = paste(&parse(source)[0], &units, 18, "C:\\", "\n").unwrap();
        assert_eq!(edit.text, "C:\\ ");
    }

    #[test]
    fn clearing_a_selection_keeps_the_cells() {
        let cleared = |marked: &str| {
            let start = marked.find('[').unwrap();
            let end = marked.find(']').unwrap() - 1;
            let source = marked.replace(['[', ']'], "");
            let units: Vec<u16> = source.encode_utf16().collect();
            let lines = &parse(&source)[0].lines;
            let edit = clear_cells(lines, &units, start..end, false)?;
            let mut result = units;
            result.splice(edit.range, edit.text.encode_utf16());
            result.insert(edit.caret, u16::from(b'^'));
            Some(String::from_utf16(&result).unwrap())
        };
        let check = |marked: &str, after: &str| assert_eq!(cleared(marked).as_deref(), Some(after));
        check("| a[b | c]d |\n|---|---|\n", "| a^ | d |\n|---|---|\n");
        check(
            "| a | [b |\n|---|---|\n| c | d] |\n",
            "| a | ^ |\n|---|---|\n|  |  |\n",
        );
        check(
            "[| a | b |\n]|---|---|\n| c | d |\n",
            "| ^ |  |\n|---|---|\n| c | d |\n",
        );
        check("[| a ]| b |\n|---|---|\n", "| ^ | b |\n|---|---|\n");
        for whole in [
            "| a[a] | b |\n|---|---|\n",
            "| a | b |\n|---|---|\n[| c | d |\n]| e | f |\n",
            "| a | b |\n|---|---|\n[| c | d |]\n",
            "[| a | b |\n|---|---|\n| c | d |]\n",
        ] {
            assert_eq!(cleared(whole), None, "{whole:?} is deleted as usual");
        }
    }

    #[test]
    fn a_selection_that_leaves_a_table_keeps_it_whole() {
        let cleared = |marked: &str| {
            let place = |mark| marked[..marked.find(mark).unwrap()].encode_utf16().count();
            let (start, end) = (place('['), place(']') - 1);
            let source = marked.replace(['[', ']'], "");
            let units: Vec<u16> = source.encode_utf16().collect();
            let edit = clear_across(&parse(&source), &units, start..end)?;
            let mut result = units;
            result.splice(edit.range, edit.text.encode_utf16());
            result.insert(edit.caret, u16::from(b'^'));
            Some(String::from_utf16(&result).unwrap())
        };
        let table = "| a | b |\n|---|---|\n";
        for (marked, after) in [
            (
                format!("{table}| c | д[д |\n\nte]xt\n"),
                format!("{table}| c | д^ |\n\nxt\n"),
            ),
            (
                "te[xt\n\n| a | b] |\n|---|---|\n| c | d |\n".to_owned(),
                "te^\n\n|  |  |\n|---|---|\n| c | d |\n".to_owned(),
            ),
            (
                format!("{table}| c | [d |\n\ntext\n\n| e] | f |\n|---|---|\n"),
                format!("{table}| c | ^ |\n\n\n\n|  | f |\n|---|---|\n"),
            ),
            (
                format!("{table}| c | [d |\n\ntext\n\n]| e | f |\n|---|---|\n"),
                format!("{table}| c | ^ |\n\n\n\n| e | f |\n|---|---|\n"),
            ),
            (
                format!("{table}| c | [d |\n- o]ne\n"),
                format!("{table}| c | ^ |\n\nne\n"),
            ),
            (format!("te[xt\n\n]{table}"), format!("te^\n\n{table}")),
        ] {
            assert_eq!(cleared(&marked).as_ref(), Some(&after), "{marked:?}");
        }
        assert_eq!(cleared(&format!("[text\n\n]{table}")), None);
        for ordinary in ["a[b\n\nc]d", "[| a | b |\n|---|---|\n| c | d |\n\nte]xt\n"] {
            assert_eq!(cleared(ordinary), None, "{ordinary:?}");
        }
    }

    #[test]
    fn paste_into_a_table_adds_rows_or_cell_text() {
        let source = "| a | b |\n|---|---|\n| c | d |";
        let units: Vec<u16> = source.encode_utf16().collect();
        let block = &parse(source)[0];
        let pasted = |caret: usize, text: &str| {
            let edit = paste(block, &units, caret, text, "\n").unwrap();
            let mut result = units.clone();
            result.splice(edit.range, edit.text.encode_utf16());
            result.insert(edit.caret, u16::from(b'^'));
            String::from_utf16(&result).unwrap()
        };
        assert_eq!(
            pasted(23, "| x | y |\n"),
            "| a | b |\n|---|---|\n| c | d |\n| x | y^ |"
        );
        assert_eq!(
            pasted(3, "| x | y |"),
            "| a | b |\n|---|---|\n| x | y^ |\n| c | d |"
        );
        assert_eq!(pasted(3, "1|2"), "| a1\\|2^ | b |\n|---|---|\n| c | d |");
        assert_eq!(
            pasted(3, " two\nlines\n"),
            "| atwo lines^ | b |\n|---|---|\n| c | d |"
        );
        assert_eq!(pasted(23, "1|2\n3"), "| a | b |\n|---|---|\n| c1\\|2 3^ | d |");
        assert_eq!(
            pasted(23, "| h | i |\n|---|:-:|\n| x | y |"),
            "| a | b |\n|---|---|\n| c | d |\n| h | i |\n| x | y^ |",
            "the delimiter of a pasted table is not data"
        );
    }

    #[test]
    fn backspace_takes_back_a_whole_enter() {
        let join = |marked: &str| {
            let (before, after) = marked.split_once('^').unwrap();
            let blocks = parse(&format!("{before}{after}"));
            let mut text: Vec<u16> = before.encode_utf16().collect();
            let edit = join_paragraphs(&blocks, &text)?;
            text.splice(edit.range, edit.text.encode_utf16());
            Some(format!("{}^{after}", String::from_utf16(&text).unwrap()))
        };
        for (before, after) in [
            ("текст\n\n^", "текст^"),
            ("one\n\n^two", "one^two"),
            ("one\r\n\r\n^two\r\n", "one^two\r\n"),
            ("# one\n\n^two", "# one^two"),
            ("one\n\n^\n\ntwo", "one^\n\ntwo"),
            ("- a\n\ntext\n\n^two", "- a\n\ntext^two"),
        ] {
            assert_eq!(join(before).as_deref(), Some(after), "{before:?}");
        }
        for alone in [
            "^one",
            "one\n^",
            "one\n^two",
            "one\n\nt^wo",
            "one\n\n\n^",
            "```\ncode\n```\n\n^",
            "|a|b|\n|---|---|\n\n^",
            "- a\n\n^b",
            "> a\n\n^b",
            "\n\n^",
        ] {
            assert_eq!(join(alone), None, "{alone:?}");
        }
    }
}
