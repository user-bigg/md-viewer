use std::ops::Range;

use super::{
    indent::Shift,
    keys::Edit,
    lines::{Line, LineKind, MarkerKind, Nesting},
    markdown::{self, Block},
};

const TAB_COLUMNS: usize = 4;
const WIDEST_EXTRA: usize = 3;

#[derive(Clone)]
struct Parent {
    lead: usize,
    content: usize,
    wanted: usize,
    is_moved: bool,
}

struct Moved {
    first: usize,
    end: usize,
    depth: usize,
    top: usize,
}

struct Item {
    lead: String,
    token: String,
    width: usize,
    number: Option<(u64, char)>,
}

impl Item {
    fn read(line: &Line) -> Option<Self> {
        let marker = line.marker?;
        let (lead, own) = line.prefix_text.split_at(marker.lead);
        let digits = own.bytes().take_while(u8::is_ascii_digit).count();
        let sign = own[digits..].chars().next().filter(|_| digits > 0);
        let token = own[..(digits + 1).min(own.len())].to_owned();
        let width = match marker.kind {
            MarkerKind::Task(_) => own.find('[').unwrap_or(own.len()),
            _ => own.len(),
        };
        let blank = |ch: char| if matches!(ch, '>' | '\t') { ch } else { ' ' };
        Some(Self {
            lead: lead.chars().map(blank).collect(),
            token,
            width,
            number: sign.and_then(|sign| Some((own[..digits].parse().ok()?, sign))),
        })
    }

    fn content(&self) -> usize {
        self.lead.len() + self.width
    }
}

pub fn shift(
    blocks: &[Block],
    text: &[u16],
    selection: &Range<usize>,
    shift: Shift,
) -> Option<(Edit, Range<usize>)> {
    let (lines, whole) = lists_around(blocks, selection)?;
    let base = whole.start;
    let local = selection.start - base..selection.end.min(whole.end) - base;
    let nothing = || {
        let edit = Edit {
            range: selection.end..selection.end,
            text: String::new(),
            caret: selection.end,
        };
        Some((edit, selection.clone()))
    };
    if selection.end > whole.end {
        return nothing();
    }
    let moved = moved_items(&lines, &local)?;
    let items: Vec<Option<Item>> = lines.iter().map(Item::read).collect();
    let lead = match shift {
        Shift::In => lead_inside(&lines, &items, &moved),
        Shift::Out => lead_outside(&lines, &items, &moved),
    };
    let quotes = |lead: &str| lead.matches('>').count();
    let old_lead = items[moved.top].as_ref().map_or("", |item| item.lead.as_str());
    let Some(lead) = lead.filter(|lead| quotes(lead) == quotes(old_lead)) else {
        return nothing();
    };
    let text = &text[whole];
    let depths = new_depths(&lines, &moved, shift);
    let tokens = new_tokens(&lines, &items, &depths, &moved, shift);
    let result = rebuilt(&lines, &items, &depths, &tokens, text, &moved, &lead, shift);
    let after = parsed(&result);
    let units: Vec<u16> = result.encode_utf16().collect();
    if !has_structure(&lines, &after, &depths) || !has_same_text(&lines, text, &after, &units) {
        return nothing();
    }
    let place = |old: usize| {
        let index = lines.partition_point(|line| line.range.start <= old).max(1) - 1;
        let from_end = lines[index].range.end - old;
        let line = &after[index].range;
        base + line.end.saturating_sub(from_end).max(line.start)
    };
    let selection = place(local.start)..place(local.end);
    let mut edit = difference(text, &result, selection.end);
    edit.range = edit.range.start + base..edit.range.end + base;
    Some((edit, selection))
}

fn is_list(block: &Block) -> bool {
    block.lines.iter().any(|line| line.marker.is_some())
}

fn lists_around(blocks: &[Block], selection: &Range<usize>) -> Option<(Vec<Line>, Range<usize>)> {
    let index = blocks
        .partition_point(|block| block.start <= selection.start)
        .checked_sub(1)?;
    if !is_list(&blocks[index]) {
        return None;
    }
    let first = blocks[..index].iter().rposition(|block| !is_list(block));
    let first = first.map_or(0, |index| index + 1);
    let last = blocks[index..].iter().position(|block| !is_list(block));
    let last = last.map_or(blocks.len(), |count| index + count);
    let base = blocks[first].start;
    let end = blocks[last - 1].start + blocks[last - 1].len;
    let lines = blocks[first..last].iter().flat_map(|block| {
        block.lines.iter().map(move |line| {
            let mut line = line.clone();
            line.range = line.range.start + block.start - base..line.range.end + block.start - base;
            line.prefix = line.prefix.start + block.start - base..line.prefix.end + block.start - base;
            line
        })
    });
    Some((lines.collect(), base..end))
}

fn parsed(source: &str) -> Vec<Line> {
    let blocks = markdown::parse(source).into_iter();
    let lines = blocks.flat_map(|block| {
        block.lines.into_iter().map(move |mut line| {
            line.range = line.range.start + block.start..line.range.end + block.start;
            line.prefix = line.prefix.start + block.start..line.prefix.end + block.start;
            line
        })
    });
    lines.collect()
}

fn is_item(line: &Line, depth: usize) -> bool {
    line.marker.is_some() && line.nesting.len() == depth
}

fn moved_items(lines: &[Line], selection: &Range<usize>) -> Option<Moved> {
    let line_at = |place: usize| {
        lines
            .partition_point(|line| line.range.start <= place)
            .checked_sub(1)
    };
    let start = line_at(selection.start)?;
    let mut end = line_at(selection.end)?;
    if end > start && lines[end].range.start == selection.end {
        end -= 1;
    }
    let line = &lines[start];
    let is_text = !matches!(line.kind, LineKind::Code | LineKind::Fence | LineKind::Table);
    if line.nesting.last() != Some(&Nesting::Item) || !is_text {
        return None;
    }
    let depth = line.nesting.len();
    let first = (0..=start).rev().find(|&index| is_item(&lines[index], depth))?;
    let markers = lines[first..=end].iter().filter(|line| line.marker.is_some());
    let depth = markers.map(|line| line.nesting.len()).min()?;
    let top = (first..=end).find(|&index| is_item(&lines[index], depth))?;
    let is_outside = |line: &Line| {
        let is_next = line.marker.is_some() && line.nesting.len() <= depth;
        line.kind != LineKind::Blank && (is_next || line.nesting.len() < depth)
    };
    let after = (end + 1..lines.len()).find(|&index| is_outside(&lines[index]));
    Some(Moved {
        first,
        end: after.unwrap_or(lines.len()),
        depth,
        top,
    })
}

fn columns(text: &str) -> usize {
    text.chars().fold(0, |column, ch| match ch {
        '\t' => (column / TAB_COLUMNS + 1) * TAB_COLUMNS,
        _ => column + 1,
    })
}

fn lead_inside(lines: &[Line], items: &[Option<Item>], moved: &Moved) -> Option<String> {
    let depth = moved.depth;
    let is_near =
        |&index: &usize| lines[index].kind == LineKind::Blank || lines[index].nesting.len() >= depth;
    let parent = (0..moved.first)
        .rev()
        .take_while(is_near)
        .find(|&index| is_item(&lines[index], depth))?;
    let is_child = |&index: &usize| {
        is_item(&lines[index], depth + 1) && lines[index].nesting.last() == Some(&Nesting::Item)
    };
    if let Some(child) = (parent + 1..moved.first).rev().find(is_child) {
        return Some(items[child].as_ref()?.lead.clone());
    }
    let own = items[parent].as_ref()?;
    let marker = &lines[parent].prefix_text[..own.content()];
    let least = columns(marker) - columns(&own.lead);
    let mut outer: Vec<Option<usize>> = Vec::new();
    let mut known = None;
    for (index, line) in lines.iter().enumerate().filter(|(_, line)| line.marker.is_some()) {
        let level = line.nesting.len();
        outer.resize(level + 1, None);
        outer[level] = Some(index);
        let Some(outer_index) = outer[level - 1].filter(|_| line.nesting.last() == Some(&Nesting::Item))
        else {
            continue;
        };
        let (Some(inner), Some(above)) = (&items[index], &items[outer_index]) else {
            continue;
        };
        let Some(step) = inner
            .lead
            .strip_prefix(&above.lead)
            .filter(|step| !step.contains('>'))
        else {
            continue;
        };
        let width = columns(&format!("{}{step}", own.lead)) - columns(&own.lead);
        let natural = columns(&lines[outer_index].prefix_text[..above.content()]) - columns(&above.lead);
        if columns(step) != natural && (least..=least + WIDEST_EXTRA).contains(&width) {
            known = Some(step.to_owned());
            break;
        }
    }
    let mut inner = lines[moved.first + 1..moved.end].iter();
    let has_tabs = inner.any(|line| {
        let after = line.prefix_text.get(own.lead.len()..);
        after.is_some_and(|after| after.starts_with('\t'))
    });
    let tab = columns(&format!("{}\t", own.lead)) - columns(&own.lead);
    let fits_tab = has_tabs && (least..=least + WIDEST_EXTRA).contains(&tab);
    let step = known.unwrap_or_else(|| match marker.ends_with('\t') || fits_tab {
        true => "\t".to_owned(),
        false if own.lead.ends_with('>') => " ".repeat(least + 1),
        false => " ".repeat(least),
    });
    Some(format!("{}{step}", own.lead))
}

fn lead_outside(lines: &[Line], items: &[Option<Item>], moved: &Moved) -> Option<String> {
    let nesting = &lines[moved.top].nesting;
    if nesting.len() < 2 || nesting[nesting.len() - 2] != Nesting::Item {
        return None;
    }
    let parent = (0..moved.top)
        .rev()
        .find(|&index| is_item(&lines[index], moved.depth - 1))?;
    Some(items[parent].as_ref()?.lead.clone())
}

fn new_depths(lines: &[Line], moved: &Moved, shift: Shift) -> Vec<usize> {
    let depths = lines.iter().enumerate().map(|(index, line)| {
        let depth = line.nesting.len();
        match shift {
            _ if !(moved.first..moved.end).contains(&index) => depth,
            Shift::In => depth + 1,
            Shift::Out => depth.saturating_sub(1),
        }
    });
    depths.collect()
}

fn siblings(lines: &[Line], depths: &[usize]) -> Vec<Option<usize>> {
    let mut last: Vec<Option<usize>> = Vec::new();
    let pairs = lines.iter().zip(depths.iter().copied()).enumerate();
    let previous = pairs.map(|(index, (line, depth))| {
        if line.kind == LineKind::Blank {
            return None;
        }
        last.resize(depth + 1, None);
        line.marker?;
        last[depth].replace(index)
    });
    previous.collect()
}

fn new_tokens(
    lines: &[Line],
    items: &[Option<Item>],
    depths: &[usize],
    moved: &Moved,
    shift: Shift,
) -> Vec<String> {
    let old_depths: Vec<usize> = lines.iter().map(|line| line.nesting.len()).collect();
    let before = siblings(lines, &old_depths);
    let after = siblings(lines, depths);
    let number = |index: usize| items[index].as_ref().and_then(|item| item.number);
    let mut tokens: Vec<String> = items
        .iter()
        .map(|item| item.as_ref().map_or_else(String::new, |item| item.token.clone()))
        .collect();
    let mut numbers: Vec<Option<(u64, char)>> = (0..lines.len()).map(number).collect();
    let is_top = |index: usize| {
        (moved.first..moved.end).contains(&index) && is_item(&lines[index], moved.depth) && index >= moved.top
    };
    for index in 0..lines.len() {
        if items[index].is_none() {
            continue;
        }
        let previous = after[index];
        if is_top(index)
            && let Some(previous) = previous
            && (shift == Shift::Out || !is_top(previous))
        {
            match numbers[previous] {
                None => {
                    numbers[index] = None;
                    tokens[index] = tokens[previous].clone();
                }
                Some((_, sign)) => {
                    numbers[index] = Some((numbers[index].map_or(0, |(number, _)| number), sign))
                }
            }
        }
        let Some((own, sign)) = numbers[index] else {
            continue;
        };
        let old =
            before[index].and_then(|old| Some((old, number(old).filter(|(_, other)| *other == sign)?.0)));
        let is_changed = is_top(index) || previous != before[index];
        let is_above_changed = previous.is_some_and(|previous| numbers[previous] != number(previous));
        let is_falling = old.is_some_and(|(_, number)| number > own);
        if !is_changed && !is_above_changed || is_falling && !is_top(index) {
            continue;
        }
        let gap = old.map(|(_, number)| own.saturating_sub(number));
        let same = previous
            .and_then(|previous| Some((previous, numbers[previous].filter(|(_, other)| *other == sign)?.0)));
        let wanted = match same {
            None if previous.is_some() || !is_changed => own,
            None => 1,
            Some((previous, last)) => {
                let next = (previous + 1..lines.len()).find(|&next| before[next] == Some(previous));
                let is_uniform =
                    next.is_some_and(|next| number(next) == number(previous) && number(next).is_some());
                match gap {
                    _ if is_top(index) => last + u64::from(!is_uniform),
                    Some(0) => last,
                    Some(1) => last + 1,
                    _ => own.max(last + 1),
                }
            }
        };
        numbers[index] = Some((wanted, sign));
        if number(index) != numbers[index] {
            tokens[index] = format!("{wanted}{sign}");
        }
    }
    tokens
}

#[allow(clippy::too_many_arguments)]
fn rebuilt(
    lines: &[Line],
    items: &[Option<Item>],
    depths: &[usize],
    tokens: &[String],
    text: &[u16],
    moved: &Moved,
    lead: &str,
    shift: Shift,
) -> String {
    let old_lead = items[moved.top].as_ref().map_or("", |item| item.lead.as_str());
    let common = old_lead
        .bytes()
        .zip(lead.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let mut result = String::new();
    let mut parents: Vec<Option<Parent>> = Vec::new();
    let mut extra = 0;
    for (index, line) in lines.iter().enumerate() {
        let source = String::from_utf16_lossy(&text[line.range.clone()]);
        if source.trim().is_empty() && line.marker.is_none() {
            result.push_str(&source);
            continue;
        }
        let depth = depths[index];
        let blanks = source.len() - source.trim_start_matches([' ', '\t', '>']).len();
        let (mut prefix, rest) = (source[..blanks].to_owned(), &source[blanks..]);
        if (moved.first..moved.end).contains(&index) && blanks >= common {
            let old = prefix[common..].bytes().zip(old_lead[common..].bytes());
            let removed = old.take_while(|(now, lead)| now == lead || *now == b' ').count();
            prefix.replace_range(common..common + removed, &lead[common..]);
        }
        parents.resize(depth + 1, None);
        let inside = match line.marker {
            Some(_) => depth,
            None => depth + 1,
        };
        let above = &parents[..inside.min(parents.len())];
        let is_adopted = index >= moved.end && above.iter().flatten().any(|parent| parent.is_moved);
        if is_adopted && extra > 0 && prefix.len() >= old_lead.len() && !prefix.contains('\t') {
            prefix.insert_str(old_lead.len(), &" ".repeat(extra));
        }
        for parent in above.iter().rev().flatten() {
            let has_tab = prefix.get(parent.lead..).is_none_or(|inner| inner.contains('\t'));
            if has_tab || parent.content > prefix.len() || parent.is_moved && index >= moved.end {
                continue;
            }
            if parent.wanted > parent.content {
                prefix.insert_str(parent.content, &" ".repeat(parent.wanted - parent.content));
            } else {
                let start = prefix[..parent.content].trim_end_matches(' ').len();
                prefix.replace_range(start.max(parent.wanted)..parent.content, "");
            }
        }
        result.push_str(&prefix);
        let Some(item) = &items[index] else {
            result.push_str(rest);
            continue;
        };
        let after = rest.strip_prefix(item.token.as_str()).unwrap_or(rest);
        result.push_str(&tokens[index]);
        result.push_str(after);
        let content = prefix.len() + item.width;
        let wanted = content + tokens[index].len() - item.token.len();
        let is_moved = shift == Shift::Out && (moved.first..moved.end).contains(&index);
        if is_moved && line.nesting.len() == moved.depth {
            extra = wanted.saturating_sub(old_lead.len());
        }
        parents[depth] = Some(Parent {
            lead: prefix.len(),
            content,
            wanted,
            is_moved,
        });
    }
    result
}

fn has_structure(before: &[Line], after: &[Line], depths: &[usize]) -> bool {
    let is_task = |line: &Line| match line.marker.map(|marker| marker.kind) {
        Some(MarkerKind::Task(checked)) => Some(checked),
        _ => None,
    };
    let is_same = |((old, new), depth): ((&Line, &Line), &usize)| {
        old.kind == LineKind::Blank && new.kind == LineKind::Blank
            || old.kind == new.kind
                && old.marker.is_some() == new.marker.is_some()
                && is_task(old) == is_task(new)
                && new.nesting.len() == *depth
    };
    before.len() == after.len() && before.iter().zip(after).zip(depths).all(is_same)
}

fn has_same_text(before: &[Line], old: &[u16], after: &[Line], new: &[u16]) -> bool {
    let pairs = before
        .iter()
        .zip(after)
        .filter(|(line, _)| line.kind != LineKind::Blank);
    let mut texts = pairs.map(|(before, after)| {
        let old = &old[before.prefix.end..before.range.end];
        (old, &new[after.prefix.end..after.range.end])
    });
    texts.all(|(old, new)| old == new)
}

fn difference(old: &[u16], after: &str, caret: usize) -> Edit {
    let new: Vec<u16> = after.encode_utf16().collect();
    let head = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let limit = old.len().min(new.len()) - head;
    let pairs = old.iter().rev().zip(new.iter().rev());
    let tail = pairs.take(limit).take_while(|(a, b)| a == b).count();
    Edit {
        range: head..old.len() - tail,
        text: String::from_utf16_lossy(&new[head..new.len() - tail]),
        caret,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::markdown::parse;

    fn run(source: &str, direction: Shift) -> Option<String> {
        let places: Vec<usize> = source
            .match_indices('^')
            .enumerate()
            .map(|(order, (byte, _))| source[..byte].encode_utf16().count() - order)
            .collect();
        let plain = source.replace('^', "");
        let mut units: Vec<u16> = plain.encode_utf16().collect();
        let selection = places[0]..*places.last().unwrap();
        let (edit, moved) = shift(&parse(&plain), &units, &selection, direction)?;
        units.splice(edit.range, edit.text.encode_utf16());
        units.insert(moved.end, u16::from(b'^'));
        if places.len() > 1 {
            units.insert(moved.start, u16::from(b'^'));
        }
        Some(String::from_utf16(&units).unwrap())
    }

    fn check(direction: Shift, cases: &[(&str, &str)]) {
        for (before, after) in cases {
            assert_eq!(run(before, direction).as_deref(), Some(*after), "{before:?}");
        }
    }

    #[test]
    fn nests_an_item_under_the_one_above() {
        check(
            Shift::In,
            &[
                ("- a\n- б^в\n- c", "- a\n  - б^в\n- c"),
                ("- a\n- ^", "- a\n  - ^"),
                ("- [x] a\n- [ ] b^", "- [x] a\n  - [ ] b^"),
                ("- a\n  - b\n- c^", "- a\n  - b\n  - c^"),
                ("- a\n    - b\n- c\n- d^", "- a\n    - b\n- c\n    - d^"),
                ("- a\n\t- b\n- c\n- d^", "- a\n\t- b\n- c\n\t- d^"),
                (
                    "- a\n- b^\n  more\n  - x\n- c",
                    "- a\n  - b^\n    more\n    - x\n- c",
                ),
                ("> - a\n> - b^", "> - a\n>   - b^"),
                ("- a\r\n- b^\r\n", "- a\r\n  - b^\r\n"),
                ("- a\n\n- b^\n", "- a\n\n  - b^\n"),
                ("- a\n- ^b\n- c^\n- d", "- a\n  - ^b\n  - c^\n- d"),
                ("9. a\n10. b^\n\t- c", "9. a\n\t1. b^\n\t\t- c"),
                (
                    "- a\n- b^\n  ```\n  x\n\n   y\n  ```",
                    "- a\n  - b^\n    ```\n    x\n\n     y\n    ```",
                ),
                ("-\ta\n-\tb^", "-\ta\n\t-\tb^"),
                ("1.\ta\n2.\tb^", "1.\ta\n\t1.\tb^"),
                ("1. a\n- b^", "1. a\n   - b^"),
                ("- a\n* b^", "- a\n  * b^"),
                (">- a\n>- b^", ">- a\n>   - b^"),
                ("- a\n  1. x\n- b^", "- a\n  1. x\n  2. b^"),
                ("9. a\n10. b^\n    - x\n11. c", "9. a\n   1. b^\n      - x\n10. c"),
                ("1. ^a\n- b\n- c^", "1. ^a\n- b\n- c^"),
            ],
        );
    }

    #[test]
    fn brings_an_item_back() {
        check(
            Shift::Out,
            &[
                ("- a\n  - b^\n- c", "- a\n- b^\n- c"),
                ("- a\n  - b^\n  - c", "- a\n- b^\n  - c"),
                ("- a\n\t- b^", "- a\n- b^"),
                ("- a\n  - b^\n    - x\n    more", "- a\n- b^\n  - x\n  more"),
                ("> - a\n>   - b^", "> - a\n> - b^"),
            ],
        );
    }

    #[test]
    fn numbers_follow() {
        check(
            Shift::In,
            &[
                ("1. a\n2. b^\n3. c", "1. a\n   1. b^\n2. c"),
                ("1. a\n   1. x\n2. b^\n3. c", "1. a\n   1. x\n   2. b^\n2. c"),
                ("1. a\n1. b^\n1. c", "1. a\n   1. b^\n1. c"),
                ("1. a\n2. b^\n7. c", "1. a\n   1. b^\n7. c"),
                ("3. a\n2. b\n1. c\n\n- x\n- y^", "3. a\n2. b\n1. c\n\n- x\n  - y^"),
                ("1. a\n5. b\n6. c\n\n- x\n- y^", "1. a\n5. b\n6. c\n\n- x\n  - y^"),
            ],
        );
        check(
            Shift::Out,
            &[
                ("1. a\n   1. b^\n2. c", "1. a\n2. b^\n3. c"),
                ("1. a\n   1. b^\n   2. x\n2. c", "1. a\n2. b^\n   1. x\n3. c"),
                ("1. a\n   - x^\n2. b", "1. a\n2. x^\n3. b"),
                ("1. a\n   1. b^\n1. c\n1. d", "1. a\n1. b^\n1. c\n1. d"),
                (
                    "8. a\n9. b\n   - c^\n   - d\n     - e",
                    "8. a\n9. b\n10. c^\n    - d\n      - e",
                ),
                ("8. a\n   1. x^\n9. b\n   - c", "8. a\n9. x^\n10. b\n    - c"),
                ("- a\n  1. x^\n  2. y", "- a\n- x^\n  1. y"),
                ("1. a\n   - x^\n   - y", "1. a\n2. x^\n   - y"),
                ("- a\n  - [ ] x^", "- a\n- [ ] x^"),
            ],
        );
    }

    #[test]
    fn tab_and_back_is_the_same_text() {
        for source in [
            "- a\n- b^\n- c",
            "1. a\n2. b^\n3. c",
            "1. a\n1. b^\n1. c",
            "9. a\n10. b^\n    more\n11. c\n    - x",
            "- a\n  - x\n- b^\n  - y",
            "> 1. a\n> 2. b^\n> 3. c",
            "- [ ] a\n- [x] b^",
        ] {
            let inside = run(source, Shift::In).unwrap();
            assert_ne!(inside, source);
            assert_eq!(run(&inside, Shift::Out).as_deref(), Some(source), "{inside:?}");
        }
    }

    #[test]
    fn code_inside_keeps_its_spaces() {
        let source = "- a\n\t1. b^\n\t\t```\n\t\tif x:\n\t\t  deep\n\t\t```";
        let result = run(source, Shift::Out).unwrap();
        assert!(result.contains("  deep"), "{result:?}");
        assert!(result == source || result.starts_with("- a\n- b"), "{result:?}");
    }

    #[test]
    fn long_lists_are_quick() {
        let source = "- a\n".repeat(20_000);
        let units: Vec<u16> = source.encode_utf16().collect();
        let blocks = parse(&source);
        let started = std::time::Instant::now();
        assert!(shift(&blocks, &units, &(79_998..79_998), Shift::In).is_some());
        assert!(started.elapsed().as_millis() < 2_000, "{:?}", started.elapsed());
    }

    #[test]
    fn does_nothing_when_there_is_nowhere_to_go() {
        for source in ["- a^\n- b", "- a\n  - b^", "# x\n\n- a^"] {
            assert_eq!(run(source, Shift::In).as_deref(), Some(source), "{source:?}");
        }
        for source in ["- a^\n- b", "- a\n- b^"] {
            assert_eq!(run(source, Shift::Out).as_deref(), Some(source), "{source:?}");
        }
        assert_eq!(run("text^", Shift::In), None);
        assert_eq!(run("> quote^", Shift::In), None);
    }

    #[test]
    fn random_lists_keep_their_words() {
        let mut seed: u64 = 0x2545_F491_4F6C_DD1D;
        let mut below = |limit: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % limit as u64) as usize
        };
        let leads = ["", "", "  ", "   ", "    ", "\t", "      ", "> "];
        let markers = ["- ", "- ", "1. ", "2. ", "10. ", "* ", "- [ ] ", "", "- > "];
        let words = ["a", "кот", "👋", "**b**", "", "`c`"];
        for _ in 0..6_000 {
            let line = |below: &mut dyn FnMut(usize) -> usize| {
                let lead = leads[below(leads.len())];
                let marker = markers[below(markers.len())];
                format!("{lead}{marker}{}", words[below(words.len())])
            };
            let count = 1 + below(7);
            let lines: Vec<String> = (0..count).map(|_| line(&mut below)).collect();
            let source = lines.join(["\n", "\r\n", "\n\n"][below(3)]);
            let units: Vec<u16> = source.encode_utf16().collect();
            let blocks = parse(&source);
            let all = blocks
                .iter()
                .flat_map(|block| block.lines.iter().map(move |line| block.start + line.prefix.end));
            let places: Vec<usize> = all.collect();
            let Some(&caret) = places.get(below(places.len().max(1))) else {
                continue;
            };
            for direction in [Shift::In, Shift::Out] {
                let Some((edit, moved)) = shift(&blocks, &units, &(caret..caret), direction) else {
                    continue;
                };
                let mut result = units.clone();
                result.splice(edit.range, edit.text.encode_utf16());
                assert!(moved.end <= result.len());
                let plain = |units: &[u16]| {
                    let text = String::from_utf16(units).unwrap();
                    text.replace(|ch: char| ch.is_ascii_digit() || " \t.-*".contains(ch), "")
                };
                assert_eq!(
                    plain(&result),
                    plain(&units),
                    "{source:?} {caret} {direction:?} {:?}",
                    String::from_utf16_lossy(&result)
                );
            }
        }
    }
}
