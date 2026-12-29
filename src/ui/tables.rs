use std::{
    cell::RefCell,
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    ops::Range,
    rc::Rc,
};

use objc2::{AnyThread, rc::Retained, runtime::AnyObject};
use objc2_app_kit::{
    NSAttributedStringNSExtendedStringDrawing, NSAttributedStringNSStringDrawing,
    NSBackgroundColorAttributeName, NSColor, NSForegroundColorAttributeName, NSMutableParagraphStyle,
    NSParagraphStyleAttributeName, NSStringDrawingOptions, NSTextAlignment,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSAttributedString, NSMutableAttributedString, NSRange, NSSize, NSString};

use super::{styler::Styler, theme};
use crate::core::{
    markdown::Block,
    specials,
    style::{LiveCell, Style, StyledLine, TableMode, Visibility},
    table::{self, Alignment, Row, RowKind},
};

const MAX_MEASURED: usize = 20_000;
const MAX_DRAWN: usize = 4_096;
const PLACEHOLDER: &str = "\u{A0}";

type Pieces = Vec<(Style, String)>;
type MeasuredCell = (Range<usize>, Pieces, f64);

#[derive(Default)]
pub struct Tables {
    widths: RefCell<HashMap<u64, f64>>,
    drawn: RefCell<HashMap<u64, Rc<DrawnRow>>>,
}

pub struct DrawnRow {
    pub height: f64,
    pub cells: Vec<DrawnCell>,
}

pub struct DrawnCell {
    pub text: Retained<NSAttributedString>,
    pub bounds: CGRect,
    pub caret: usize,
    pieces: Vec<(Range<usize>, Range<usize>)>,
}

impl DrawnCell {
    pub fn badges(&self) -> Vec<Range<usize>> {
        let badges = self.pieces.iter().filter(|(from, to)| from.len() != to.len());
        badges.map(|(_, to)| to.clone()).collect()
    }

    pub fn source_at(&self, drawn: usize) -> usize {
        let piece = self.pieces.iter().find(|(_, to)| drawn <= to.end);
        piece.map_or(self.caret, |(from, to)| {
            let inside = drawn.saturating_sub(to.start);
            if from.len() == to.len() {
                from.start + inside
            } else if inside * 2 < to.len() {
                from.start
            } else {
                from.end
            }
        })
    }

    pub fn drawn_range(&self, source: &Range<usize>) -> Option<Range<usize>> {
        let mut parts = self.pieces.iter().filter_map(|(from, to)| {
            let (start, end) = (source.start.max(from.start), source.end.min(from.end));
            let is_same = from.len() == to.len();
            (start < end).then(|| match is_same {
                true => to.start + start - from.start..to.start + end - from.start,
                false => to.clone(),
            })
        });
        let first = parts.next()?;
        Some(first.start..parts.next_back().map_or(first.end, |last| last.end))
    }
}

struct Grid {
    widths: Vec<f64>,
    cells: Vec<Vec<MeasuredCell>>,
}

impl Grid {
    fn total(&self) -> f64 {
        total(&self.widths)
    }
}

fn column_ends(widths: &[f64]) -> Vec<f64> {
    let mut end = -theme::TABLE_GAP;
    let ends = widths.iter().map(|width| {
        end += theme::TABLE_GAP + width;
        end
    });
    ends.collect()
}

fn total(widths: &[f64]) -> f64 {
    widths.iter().sum::<f64>() + theme::TABLE_GAP * (widths.len().max(1) - 1) as f64
}

impl Tables {
    pub fn drawn(&self, key: u64) -> Option<Rc<DrawnRow>> {
        self.drawn.borrow().get(&key).cloned()
    }

    pub fn trim_drawn(&self) {
        let mut drawn = self.drawn.borrow_mut();
        if drawn.len() > MAX_DRAWN {
            drawn.clear();
        }
    }

    pub fn arrange(&self, styler: &Styler, block: &Block, lines: &mut [StyledLine], caret: Option<usize>) {
        let mut start = 0;
        while start < lines.len() {
            if block.lines[start].row.is_none() {
                start += 1;
                continue;
            }
            let end = table::bounds(&block.lines, start).end.max(start + 1);
            let rows: Vec<&Row> = block.lines[start..end]
                .iter()
                .filter_map(|line| line.row.as_deref())
                .collect();
            let available = styler.column() - theme::indent(&lines[start].look.nesting) - 1.0;
            let grid = self.measure(styler, &rows, &lines[start..end], caret);
            let has_right_to_left = rows.iter().any(|row| row.text.iter().any(is_right_to_left));
            if grid.total() <= available && !has_right_to_left {
                place(&grid, &rows, &mut lines[start..end]);
            } else {
                self.draw(styler, &grid, &rows, &mut lines[start..end], available, caret);
            }
            start = end;
        }
    }

    fn measure(&self, styler: &Styler, rows: &[&Row], lines: &[StyledLine], caret: Option<usize>) -> Grid {
        let mut widths: Vec<f64> = Vec::new();
        let mut cells = Vec::with_capacity(rows.len());
        for (row, line) in rows.iter().zip(lines) {
            let mut measured = Vec::new();
            if row.kind != RowKind::Delimiter {
                for (column, cell) in row.cells.iter().enumerate() {
                    let shown = cell.shown(caret);
                    let range = shown.start - line.start..shown.end - line.start;
                    let pieces = pieces(row, line, &range);
                    let width = self.width(styler, &pieces);
                    if widths.len() <= column {
                        widths.push(theme::TABLE_MIN_COLUMN);
                    }
                    widths[column] = widths[column].max(width.ceil());
                    measured.push((range, pieces, width));
                }
            }
            cells.push(measured);
        }
        Grid { widths, cells }
    }

    fn width(&self, styler: &Styler, pieces: &Pieces) -> f64 {
        if pieces.is_empty() {
            return 0.0;
        }
        let key = hash(pieces);
        if let Some(&width) = self.widths.borrow().get(&key) {
            return width;
        }
        let width = attributed(styler, pieces, false).size().width;
        let mut widths = self.widths.borrow_mut();
        if widths.len() > MAX_MEASURED {
            widths.clear();
        }
        widths.insert(key, width);
        width
    }

    fn draw(
        &self,
        styler: &Styler,
        grid: &Grid,
        rows: &[&Row],
        lines: &mut [StyledLine],
        available: f64,
        caret: Option<usize>,
    ) {
        let widths = self.shrink(styler, grid, available);
        let width = total(&widths);
        let ends_of_columns = column_ends(&widths);
        for ((row, line), cells) in rows.iter().zip(lines).zip(&grid.cells) {
            let hidden = Style {
                visibility: Visibility::Hidden,
                ..Style::default()
            };
            let texts: Vec<&Pieces> = cells.iter().map(|(_, pieces, _)| pieces).collect();
            let bits: Vec<u64> = widths.iter().map(|width| width.to_bits()).collect();
            let ends: Vec<usize> = cells.iter().map(|(range, ..)| range.end).collect();
            let key = hash(&(&texts, bits, ends, &row.alignments, line.fingerprint));
            let live = caret
                .filter(|&caret| row.kind != RowKind::Delimiter && is_on_line(row, line, caret))
                .map(|caret| table::column_at(row, caret));
            let live_range = live.map_or(0..0, |column| cells[column].0.clone());
            for (range, style) in &mut line.runs {
                if range.start < live_range.start || range.end > live_range.end {
                    *style = hidden;
                }
            }
            line.links
                .retain(|(range, _)| live_range.start <= range.start && range.end <= live_range.end);
            let Some(look) = &mut line.look.table else {
                continue;
            };
            line.column_ends.clone_from(&ends_of_columns);
            look.mode = TableMode::Drawn;
            look.width = width as u32;
            look.key = key;
            if row.kind == RowKind::Delimiter {
                continue;
            }
            let drawn = self.drawn(key).unwrap_or_else(|| {
                let drawn = Rc::new(draw_row(styler, row, cells, &widths));
                self.drawn.borrow_mut().insert(key, drawn.clone());
                drawn
            });
            let lines_in = |height: f64| (height / theme::TABLE_LINE) as u32;
            look.live = live.map(|column| {
                let bounds = drawn.cells[column].bounds;
                LiveCell {
                    column,
                    left: bounds.origin.x as u32,
                    right: (bounds.origin.x + bounds.size.width) as u32,
                    lines: lines_in(bounds.size.height),
                    row_lines: lines_in(drawn.height - theme::TABLE_ABOVE - theme::TABLE_BELOW),
                    alignment: alignment(row, column),
                }
            });
        }
    }

    fn shrink(&self, styler: &Styler, grid: &Grid, available: f64) -> Vec<f64> {
        let mut wanted_widths = vec![theme::TABLE_MIN_COLUMN; grid.widths.len()];
        for row in &grid.cells {
            for (column, (_, pieces, _)) in row.iter().enumerate() {
                let plain: Pieces = pieces
                    .iter()
                    .filter(|(style, _)| style.visibility != Visibility::Pale)
                    .cloned()
                    .collect();
                wanted_widths[column] = wanted_widths[column].max(self.width(styler, &plain).ceil());
            }
        }
        let count = grid.widths.len();
        let room = available - theme::TABLE_GAP * (count.max(1) - 1) as f64;
        let mut smallest = vec![theme::TABLE_MIN_COLUMN; count];
        for row in &grid.cells {
            for (column, (_, pieces, _)) in row.iter().enumerate() {
                let mut word = 0.0;
                for (style, text) in pieces {
                    if let Some(ch) = style.special {
                        let label = vec![(Style::default(), special_text(ch))];
                        let badge = vec![(*style, text.clone())];
                        word += self.width(styler, &label).max(self.width(styler, &badge));
                    } else if style.visibility == Visibility::Normal {
                        for (index, part) in text.split(char::is_whitespace).enumerate() {
                            if index > 0 {
                                smallest[column] = smallest[column].max(f64::ceil(word) + 1.0);
                                word = 0.0;
                            }
                            word += self.width(styler, &vec![(*style, part.to_owned())]);
                        }
                    }
                }
                smallest[column] = smallest[column].max(f64::ceil(word) + 1.0);
            }
        }
        let fair = room / count.max(1) as f64;
        let mut least: f64 = smallest.iter().sum();
        if least > room {
            for width in &mut smallest {
                *width = width.min(fair.max(theme::TABLE_MIN_COLUMN));
            }
            least = smallest.iter().sum();
        }
        let wanted: f64 = wanted_widths
            .iter()
            .zip(&smallest)
            .map(|(all, min)| (all - min).max(0.0))
            .sum();
        let share = ((room - least) / wanted.max(1.0)).clamp(0.0, 1.0);
        let widths = wanted_widths.iter().zip(&smallest);
        widths
            .map(|(all, min)| (min + (all - min).max(0.0) * share).floor())
            .collect()
    }
}

fn places(start: usize, pieces: &Pieces) -> Vec<(Range<usize>, Range<usize>)> {
    let (mut source, mut drawn) = (start, 0);
    let place = |(style, text): &(Style, String)| {
        let length = text.encode_utf16().count();
        let shown = style
            .special
            .map_or(length, |ch| special_text(ch).encode_utf16().count());
        let place = (source..source + length, drawn..drawn + shown);
        (source, drawn) = (place.0.end, place.1.end);
        place
    };
    pieces.iter().map(place).collect()
}

fn special_text(ch: char) -> String {
    format!("⚠\u{FE0E}{}", specials::label(ch))
}

pub fn is_right_to_left(unit: &u16) -> bool {
    matches!(unit, 0x590..=0x8FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFC)
}

fn draw_row(styler: &Styler, row: &Row, cells: &[MeasuredCell], widths: &[f64]) -> DrawnRow {
    let mut x = 0.0;
    let mut height = theme::TABLE_LINE;
    let mut drawn = Vec::with_capacity(cells.len());
    for (column, (range, pieces, _)) in cells.iter().enumerate() {
        let text = attributed(styler, pieces, true);
        set_paragraph(&text, alignment(row, column));
        let limit = NSSize::new(widths[column], f64::MAX);
        let options = NSStringDrawingOptions::UsesLineFragmentOrigin;
        let size = text
            .boundingRectWithSize_options_context(limit, options, None)
            .size;
        let cell_height = (size.height / theme::TABLE_LINE).ceil().max(1.0) * theme::TABLE_LINE;
        height = height.max(cell_height);
        drawn.push(DrawnCell {
            text: Retained::into_super(text),
            bounds: CGRect::new(
                CGPoint::new(x, theme::TABLE_ABOVE),
                CGSize::new(widths[column], cell_height),
            ),
            caret: range.end,
            pieces: places(range.start, pieces),
        });
        x += widths[column] + theme::TABLE_GAP;
    }
    DrawnRow {
        height: height + theme::TABLE_ABOVE + theme::TABLE_BELOW,
        cells: drawn,
    }
}

fn place(grid: &Grid, rows: &[&Row], lines: &mut [StyledLine]) {
    let ends = column_ends(&grid.widths);
    for ((row, line), cells) in rows.iter().zip(lines).zip(&grid.cells) {
        let Some(look) = &mut line.look.table else {
            continue;
        };
        line.column_ends.clone_from(&ends);
        look.width = grid.total() as u32;
        let mut column_start = 0.0;
        let mut position = 0.0;
        for (column, (range, _, width)) in cells.iter().enumerate() {
            let spare = grid.widths[column] - width;
            let start = column_start
                + match alignment(row, column) {
                    Alignment::Left => 0.0,
                    Alignment::Center => (spare / 2.0).floor(),
                    Alignment::Right => spare,
                };
            if column == 0 {
                look.indent = (start * 4.0).round() as u32;
            } else {
                line.kerns.push((range.start - 1, start - position));
            }
            position = start + width;
            column_start += grid.widths[column] + theme::TABLE_GAP;
        }
    }
}

fn alignment(row: &Row, column: usize) -> Alignment {
    row.alignments.get(column).copied().unwrap_or(Alignment::Left)
}

fn pieces(row: &Row, line: &StyledLine, cell: &Range<usize>) -> Pieces {
    line.runs
        .iter()
        .filter_map(|(range, style)| {
            let start = range.start.max(cell.start);
            let end = range.end.min(cell.end).min(row.text.len());
            (start < end).then(|| {
                let units = &row.text[start..end];
                (*style, String::from_utf16_lossy(units))
            })
        })
        .collect()
}

fn attributed(styler: &Styler, pieces: &Pieces, for_drawing: bool) -> Retained<NSMutableAttributedString> {
    let result = NSMutableAttributedString::new();
    for (style, text) in pieces {
        let (style, text) = match style.special {
            Some(ch) if for_drawing => (Style::default(), special_text(ch)),
            Some(ch) => (*style, PLACEHOLDER.repeat(ch.len_utf16())),
            None => (*style, text.replace('\t', PLACEHOLDER)),
        };
        let attributes = styler.attributes(style);
        let piece = unsafe {
            NSAttributedString::initWithString_attributes(
                NSAttributedString::alloc(),
                &NSString::from_str(&text),
                Some(&attributes),
            )
        };
        let start = result.length();
        result.appendAttributedString(&piece);
        let range = NSRange::new(start, piece.length());
        if for_drawing && style.inline_code && style.visibility == Visibility::Normal {
            let color = NSColor::quaternarySystemFillColor();
            unsafe { result.addAttribute_value_range(NSBackgroundColorAttributeName, &color, range) };
        }
        if for_drawing && text.starts_with('⚠') {
            let color = NSColor::systemOrangeColor();
            unsafe { result.addAttribute_value_range(NSForegroundColorAttributeName, &color, range) };
        }
    }
    result
}

fn is_on_line(row: &Row, line: &StyledLine, caret: usize) -> bool {
    (line.start..=line.start + row.text.len()).contains(&caret)
}

pub fn text_alignment(alignment: Alignment) -> NSTextAlignment {
    match alignment {
        Alignment::Left => NSTextAlignment::Left,
        Alignment::Center => NSTextAlignment::Center,
        Alignment::Right => NSTextAlignment::Right,
    }
}

fn set_paragraph(text: &NSMutableAttributedString, alignment: Alignment) {
    let paragraph = NSMutableParagraphStyle::new();
    paragraph.setMinimumLineHeight(theme::TABLE_LINE);
    paragraph.setMaximumLineHeight(theme::TABLE_LINE);
    paragraph.setAlignment(text_alignment(alignment));
    let range = NSRange::new(0, text.length());
    let paragraph: &AnyObject = paragraph.as_ref();
    unsafe { text.addAttribute_value_range(NSParagraphStyleAttributeName, paragraph, range) };
}

fn hash(value: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}
