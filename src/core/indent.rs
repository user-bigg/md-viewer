use std::ops::Range;

use super::{
    highlight,
    keys::Edit,
    lines::{Line, LineKind},
    markdown::Block,
};

const TAB_COLUMNS: usize = 4;
const WIDTHS: [usize; 4] = [2, 4, 8, 3];
const WIDEST: usize = 8;
const MOST_LINES: usize = 10_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Indent {
    Tab,
    Spaces(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shift {
    In,
    Out,
}

struct Code {
    outer: Range<usize>,
    lines: Vec<CodeLine>,
    info: String,
}

struct CodeLine {
    start: usize,
    content: Range<usize>,
}

pub fn shift(
    blocks: &[Block],
    text: &[u16],
    selection: &Range<usize>,
    shift: Shift,
) -> Option<(Edit, Range<usize>)> {
    let regions = regions(blocks, text);
    let index = regions
        .iter()
        .position(|code| code.outer.start <= selection.start && selection.end <= code.outer.end)?;
    let code = &regions[index];
    let is_touched = |line: &&CodeLine| {
        let ends_before = line.start > selection.start && selection.end <= line.content.start;
        let is_after = selection.start > line.content.end;
        !is_after && line.start <= selection.end && (selection.is_empty() || !ends_before)
    };
    let touched: Vec<Range<usize>> = code
        .lines
        .iter()
        .filter(is_touched)
        .map(|line| line.content.clone())
        .collect();
    let first = touched.first()?.clone();
    let indent = indent_of(&regions, index, text);
    if selection.is_empty() && shift == Shift::In {
        let caret = selection.start.max(first.start);
        let edit = insertion(caret, step_in(columns(&text[first.start..caret]), indent));
        let caret = edit.caret..edit.caret;
        return Some((edit, caret));
    }

    let leading = |line: &Range<usize>| &text[line.start..line.start + blanks(&text[line.clone()])];
    let shallowest = touched
        .iter()
        .filter(|line| selection.is_empty() || blanks(&text[(*line).clone()]) < line.len())
        .map(|line| columns(leading(line)))
        .min()
        .unwrap_or(0);
    let added = match shift {
        Shift::In => step_in(shallowest, indent),
        Shift::Out => String::new(),
    };
    let step = match shift {
        Shift::In => 0,
        Shift::Out => step_out(shallowest, indent),
    };
    let mut result = String::new();
    let mut position = first.start;
    let mut moved = selection.clone();
    for line in &touched {
        let blanks = leading(line);
        let is_blank = blanks.len() == line.len();
        let added = if is_blank { "" } else { &added };
        let spaces = blanks.iter().take_while(|unit| **unit == u16::from(b' ')).count();
        let removed = match blanks.first() {
            _ if step == 0 => 0,
            Some(&unit) if unit == u16::from(b'\t') => 1,
            _ => spaces.min(step),
        };
        result.push_str(&String::from_utf16_lossy(&text[position..line.start]));
        result.push_str(added);
        position = line.start + removed;
        let place = |old: usize, new: usize| match old > line.start {
            true => new + added.len() - removed.min(old - line.start),
            false => new,
        };
        moved = place(selection.start, moved.start)..place(selection.end, moved.end);
    }
    let is_same = result == String::from_utf16_lossy(&text[first.start..position]);
    let edit = Edit {
        range: first.start..if is_same { first.start } else { position },
        text: if is_same { String::new() } else { result },
        caret: moved.end,
    };
    Some((edit, moved))
}

fn insertion(place: usize, text: String) -> Edit {
    Edit {
        range: place..place,
        caret: place + text.len(),
        text,
    }
}

fn step_in(column: usize, indent: Indent) -> String {
    match indent {
        Indent::Tab => "\t".to_owned(),
        Indent::Spaces(width) => " ".repeat(width - column % width),
    }
}

fn step_out(column: usize, indent: Indent) -> usize {
    let width = match indent {
        Indent::Tab => TAB_COLUMNS,
        Indent::Spaces(width) => width,
    };
    match column % width {
        0 => width.min(column),
        extra => extra,
    }
}

fn regions(blocks: &[Block], text: &[u16]) -> Vec<Code> {
    let mut regions: Vec<Code> = Vec::new();
    let mut is_open = false;
    let mut open_nesting = None;
    let lines = blocks
        .iter()
        .flat_map(|block| block.lines.iter().map(|line| (block.start, line)));
    for (start, line) in lines {
        let end = start + line.range.end;
        let content = content(text, start, line);
        let code_line = CodeLine {
            start: start + line.range.start,
            content: content.clone(),
        };
        let mut open = |info: String| {
            regions.push(Code {
                outer: code_line.start..end,
                lines: Vec::new(),
                info,
            });
        };
        match line.kind {
            LineKind::Fence if line.first => {
                let fence = String::from_utf16_lossy(&text[content]);
                open(fence.trim_start_matches(['`', '~']).trim().to_owned());
                is_open = true;
                open_nesting = Some(&line.nesting);
                continue;
            }
            LineKind::Fence => {
                if let Some(code) = regions.last_mut() {
                    code.outer.end = content.end;
                }
                is_open = false;
                open_nesting = None;
                continue;
            }
            LineKind::Code => {
                if !is_open {
                    open(String::new());
                }
                is_open = open_nesting.is_some() || !line.last;
            }
            LineKind::Blank if open_nesting == Some(&line.nesting) => {}
            _ => {
                is_open = false;
                open_nesting = None;
                continue;
            }
        }
        if let Some(code) = regions.last_mut() {
            code.outer.end = end;
            code.lines.push(code_line);
        }
    }
    let ends_line = text
        .last()
        .is_none_or(|unit| matches!(*unit, 0x0A | 0x0D | 0x2029));
    if ends_line
        && open_nesting.is_some_and(Vec::is_empty)
        && let Some(code) = regions.last_mut()
    {
        let end = text.len();
        code.outer.end = end;
        code.lines.push(CodeLine {
            start: end,
            content: end..end,
        });
    }
    regions
}

fn content(text: &[u16], start: usize, line: &Line) -> Range<usize> {
    let from = start + line.prefix.end;
    let units = &text[from..start + line.range.end];
    let is_break = |unit: &&u16| matches!(**unit, 0x0A | 0x0D | 0x2029);
    let breaks = units.iter().rev().take_while(is_break).count();
    from..from + units.len() - breaks
}

fn indent_of(regions: &[Code], index: usize, text: &[u16]) -> Indent {
    let own = &regions[index];
    let language = highlight::language(&own.info);
    let is_same = |other: &&Code| match language {
        Some(_) => highlight::language(&other.info) == language,
        None => other.info.eq_ignore_ascii_case(&own.info),
    };
    let others = regions.iter().filter(is_same);
    let usual = usual(language);
    guess(std::iter::once(own), text, usual)
        .or_else(|| guess(others, text, usual))
        .unwrap_or(usual)
}

fn usual(language: Option<usize>) -> Indent {
    match language.map(highlight::name) {
        Some("go" | "makefile") => Indent::Tab,
        Some(
            "javascript" | "typescript" | "json" | "yaml" | "html" | "css" | "scss" | "ruby" | "dart" | "lua"
            | "elixir" | "scala" | "graphql" | "protobuf" | "r" | "haskell",
        ) => Indent::Spaces(2),
        _ => Indent::Spaces(TAB_COLUMNS),
    }
}

fn guess<'a>(regions: impl Iterator<Item = &'a Code>, text: &[u16], usual: Indent) -> Option<Indent> {
    let (mut tabbed, mut spaced) = (0, 0);
    let mut scores = [0usize; WIDEST + 1];
    for code in regions {
        let mut previous: &[u16] = &[];
        let mut is_aligned = false;
        for line in code.lines.iter().take(MOST_LINES) {
            let units = &text[line.content.clone()];
            let blanks = &units[..blanks(units)];
            if blanks.len() == units.len() {
                continue;
            }
            if blanks.contains(&u16::from(b'\t')) {
                tabbed += 1;
            } else if blanks.len() > 1 {
                spaced += 1;
            }
            let last = units.iter().rev().find(|unit| !matches!(**unit, 0x20 | 0x09));
            let ends_with_comma = last == Some(&u16::from(b','));
            let step = blanks.len().saturating_sub(previous.len());
            if is_aligned && step > 0 {
                is_aligned = ends_with_comma;
                continue;
            }
            is_aligned = ends_with_comma;
            let has_tabs = blanks.contains(&u16::from(b'\t')) || previous.contains(&u16::from(b'\t'));
            if !has_tabs && step <= WIDEST {
                scores[step] += 1;
            }
            previous = blanks;
        }
    }
    if tabbed > spaced || tabbed > 0 && usual == Indent::Tab {
        return Some(Indent::Tab);
    }
    scores[0] = 0;
    let mut best = 0;
    for width in WIDTHS {
        let is_likely = matches!(width, 2 | 4) || scores[width] > 1;
        if is_likely && scores[width] > scores[best] {
            best = width;
        }
    }
    if best == 4 && scores[2] * 3 >= scores[4] * 2 {
        best = 2;
    }
    (best > 0).then_some(Indent::Spaces(best))
}

fn blanks(units: &[u16]) -> usize {
    units
        .iter()
        .take_while(|unit| matches!(**unit, 0x20 | 0x09))
        .count()
}

fn columns(units: &[u16]) -> usize {
    units.iter().fold(0, |column, unit| match unit {
        0x09 => (column / TAB_COLUMNS + 1) * TAB_COLUMNS,
        _ => column + 1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{languages::LANGUAGES, markdown::parse};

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

    fn tab(source: &str, expected: &str) {
        assert_eq!(run(source, Shift::In).as_deref(), Some(expected), "{source:?}");
    }

    fn back(source: &str, expected: &str) {
        assert_eq!(run(source, Shift::Out).as_deref(), Some(expected), "{source:?}");
    }

    #[test]
    fn follows_the_block() {
        tab(
            "```rust\nfn a() {\n  b\n^\n}\n```",
            "```rust\nfn a() {\n  b\n  ^\n}\n```",
        );
        tab("```js\na {\n    b\n^\n}\n```", "```js\na {\n    b\n    ^\n}\n```");
        tab("```py\na:\n\tb\n^\n```", "```py\na:\n\tb\n\t^\n```");
        tab(
            "```yaml\na:\n  b:\n    c: 1\n  d: 2\n^\n```",
            "```yaml\na:\n  b:\n    c: 1\n  d: 2\n  ^\n```",
        );
        tab(
            "```py\nf(a,\n  b)\nif c:\n    d\n^\n```",
            "```py\nf(a,\n  b)\nif c:\n    d\n    ^\n```",
        );
    }

    #[test]
    fn asks_other_blocks_and_then_the_language() {
        tab(
            "```js\na {\n    b\n}\n```\n\n```javascript\n^\n```",
            "```js\na {\n    b\n}\n```\n\n```javascript\n    ^\n```",
        );
        tab(
            "```py\na:\n  b\n```\n\n```js\n^\n```",
            "```py\na:\n  b\n```\n\n```js\n  ^\n```",
        );
        tab("```go\n^\n```", "```go\n\t^\n```");
        tab("```python\n^\n```", "```python\n    ^\n```");
        tab("```\n^\n```", "```\n    ^\n```");
        for name in ["go", "makefile", "yaml", "html", "css"] {
            let index = highlight::language(name);
            assert_ne!(usual(index), Indent::Spaces(4), "{name}");
        }
        assert!(LANGUAGES.iter().all(|language| !language.names.is_empty()));
    }

    #[test]
    fn goes_to_the_next_step() {
        tab("```py\n   ^x\n```", "```py\n    ^x\n```");
        tab("```py\nab^\n```", "```py\nab  ^\n```");
        back("```py\n      x^\n```", "```py\n    x^\n```");
        back("```py\n    x^\n```", "```py\nx^\n```");
        back("```py\n^x\n```", "```py\n^x\n```");
        back("```go\n\t\tx^\n```", "```go\n\tx^\n```");
    }

    #[test]
    fn moves_every_selected_line() {
        tab(
            "```py\n^кот\n\n  b\nc^\nd\n```",
            "```py\n^  кот\n\n    b\n  c^\nd\n```",
        );
        tab("```py\n^a\n^b\n```", "```py\n^    a\n^b\n```");
        back("```py\n    ^a\n  b^\nc\n```", "```py\n  ^a\nb^\nc\n```");
    }

    #[test]
    fn works_in_a_block_that_is_not_closed_yet() {
        tab("```py\n^", "```py\n    ^");
        tab("```py\ndef f():\n^", "```py\ndef f():\n    ^");
        tab("```js\na {\n  ^", "```js\na {\n    ^");
        tab("```js\n\n^\n\n", "```js\n\n  ^\n\n");
        assert_eq!(run("```js\na\n```\n^", Shift::In), None);
        assert_eq!(run("> ```js\n> a\n\n^", Shift::In), None);
    }

    #[test]
    fn keeps_the_shape_of_a_selection() {
        let yaml = "```yaml\na:\n    b:\n        c:\n^            - x: 1\n              y: 2^\n```";
        let moved = "```yaml\na:\n    b:\n        c:\n^                - x: 1\n                  y: 2^\n```";
        tab(yaml, moved);
        back(moved, yaml);
        tab(
            "```c\n^/**\n * x\n */^\n```",
            "```c\n^    /**\n     * x\n     */^\n```",
        );
        back(
            "```c\n^    /**\n     * x\n     */^\n```",
            "```c\n^/**\n * x\n */^\n```",
        );
        back("```py\n^a:\n    b^\n```", "```py\n^a:\n    b^\n```");
        tab("^```py\na\nb\n```^\n", "^```py\n    a\n    b\n```^\n");
        assert_eq!(run("^x\n\n```py\na^\n```", Shift::In), None);
    }

    #[test]
    fn aligned_code_does_not_change_the_step() {
        tab(
            "```js\nfunction f(a,\n           b) {\n    c;\n^\n}\n```",
            "```js\nfunction f(a,\n           b) {\n    c;\n    ^\n}\n```",
        );
        tab(
            "```c\nint f(int a,\n      int b) {\n  c;\n^\n}\n```",
            "```c\nint f(int a,\n      int b) {\n  c;\n  ^\n}\n```",
        );
        tab(
            "```html\n<img a\n     b>\n<img a\n     b>\n^\n```",
            "```html\n<img a\n     b>\n<img a\n     b>\n  ^\n```",
        );
        tab(
            "```make\na:\n\tb\n    c\n^\n```",
            "```make\na:\n\tb\n    c\n\t^\n```",
        );
    }

    #[test]
    fn keeps_quotes_and_lists() {
        tab("> ```py\n> ^\n> ```", "> ```py\n>     ^\n> ```");
        tab("- ```py\n  ^a\n  b^\n  ```", "- ```py\n  ^    a\n      b^\n  ```");
        back("> ```py\n>     a^\n> ```", "> ```py\n> a^\n> ```");
    }

    #[test]
    fn leaves_other_text_alone() {
        for source in ["a^b", "- a^", "```py^\na\n```", "^a\n\n```\nb^\n```"] {
            assert_eq!(run(source, Shift::In), None, "{source:?}");
        }
        assert!(run("    code^", Shift::In).is_some());
    }

    #[test]
    fn random_code_keeps_its_text() {
        let mut seed: u64 = 0x2545_F491_4F6C_DD1D;
        let mut below = |limit: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % limit as u64) as usize
        };
        let pieces = [
            "```py\n", "```\n", "~~~go\n", "> ", "- ", "  ", "    ", "\t", "a", "кот", "👋", "\u{200b}", ",",
            "\n", "\r\n", "\n\n", "x: 1\n", " * y\n",
        ];
        let visible = |text: &str| text.replace([' ', '\t'], "");
        for _ in 0..6_000 {
            let source: String = (0..below(24)).map(|_| pieces[below(pieces.len())]).collect();
            let units: Vec<u16> = source.encode_utf16().collect();
            let is_inside = |place: usize| {
                units
                    .get(place)
                    .is_some_and(|unit| (0xDC00..0xE000).contains(unit))
            };
            let ends = [below(units.len() + 1), below(units.len() + 1)];
            let ends = ends.map(|place| place - usize::from(is_inside(place)));
            let selection = ends[0].min(ends[1])..ends[0].max(ends[1]);
            let blocks = parse(&source);
            for direction in [Shift::In, Shift::Out] {
                let Some((edit, moved)) = shift(&blocks, &units, &selection, direction) else {
                    continue;
                };
                let mut result = units.clone();
                result.splice(edit.range.clone(), edit.text.encode_utf16());
                let text = String::from_utf16(&result).unwrap();
                assert_eq!(visible(&text), visible(&source), "{selection:?}");
                assert!(
                    moved.start <= moved.end && moved.end <= result.len(),
                    "{source:?}"
                );
                match direction {
                    Shift::In => assert!(result.len() >= units.len()),
                    Shift::Out => assert!(result.len() <= units.len()),
                }
            }
        }
    }
}
