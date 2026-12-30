use std::{cell::RefCell, collections::HashMap, ops::Range, path::Path};

use objc2::{AnyThread, rc::Retained, runtime::AnyObject};
use objc2_app_kit::{
    NSColor, NSFont, NSFontAttributeName, NSFontDescriptorSymbolicTraits, NSFontWeightRegular,
    NSFontWeightSemibold, NSForegroundColorAttributeName, NSKernAttributeName, NSMutableParagraphStyle,
    NSParagraphStyleAttributeName, NSStrikethroughStyleAttributeName, NSStringDrawing, NSTextAlignment,
    NSTextStorage, NSTextTab, NSUnderlineColorAttributeName, NSUnderlineStyleAttributeName,
    NSWritingDirection,
};
use objc2_foundation::{NSArray, NSDictionary, NSMutableDictionary, NSNumber, NSRange, NSString};

use super::{
    colors,
    fragment::{
        Decoration, Details, decoration_key, inline_code_key, link_key, special_key, special_label,
        special_width,
    },
    images::Images,
    tables::{self, Tables},
    theme,
};
use crate::core::{
    lines::{LineKind, MarkerKind, Nesting},
    markdown::Block,
    style::{self, Face, Look, Style, StyledLine, TableMode, Visibility},
    table::RowKind,
};

pub type Attributes = NSDictionary<NSString, AnyObject>;

const NARROWEST_LETTER: f64 = 4.0;
const WIDEST_LETTER: f64 = 24.0;
const SHORTEST_SAMPLE: usize = 200;
const USUAL_SAMPLE: &str =
    "A comfortable line is long enough to keep the thought and short enough to find the next one";
const MAX_LOOKS: usize = 4_096;

#[derive(Default)]
pub struct Styler {
    column: f64,
    images: Images,
    styles: RefCell<HashMap<Style, Retained<Attributes>>>,
    looks: HashMap<Look, LookAttributes>,
    tables: Tables,
}

struct LookAttributes {
    paragraph: Retained<Attributes>,
    runs: HashMap<Style, Retained<Attributes>>,
}

impl Styler {
    pub fn set_folder(&mut self, folder: &Path) {
        self.images = Images::new(folder);
        self.looks.clear();
    }

    pub fn set_column(&mut self, column: f64) -> f64 {
        std::mem::replace(&mut self.column, column)
    }

    pub fn refit(&mut self, line: &StyledLine, old_column: f64) -> bool {
        let LineKind::Image(source) = &line.look.kind else {
            return false;
        };
        let indent = theme::indent(&line.look.nesting);
        let changed = self
            .images
            .get(source)
            .is_some_and(|picture| picture.fit(old_column - indent) != picture.fit(self.column - indent));
        if changed {
            self.looks.remove(&line.look);
        }
        changed
    }

    pub fn style(&self, block: &Block, caret: Option<usize>) -> Vec<StyledLine> {
        let mut lines = style::style(block, caret, &|source| self.images.get(source).is_some());
        if block.lines.iter().any(|line| line.row.is_some()) {
            self.tables.arrange(self, block, &mut lines, caret);
        }
        for (line, source) in lines.iter_mut().zip(&block.lines) {
            if let Some(marks) = quote_marks(&line.look) {
                let start = source.prefix_text.len() - line.look.hanging.len();
                let kerns = marks.kerns.into_iter();
                line.kerns
                    .extend(kerns.map(|(index, width)| (start + index, width)));
            }
            if let Some(marker) = source.marker {
                let space = marker.lead + line.look.hanging.len();
                let room = room_after_number(&line.look);
                if room > 0.0 && source.prefix_text[..space].ends_with(' ') {
                    line.kerns.push((space - 1, room));
                }
            }
        }
        lines
    }

    pub fn picture_height(&self, source: &str, width: f64) -> Option<f64> {
        self.images.get(source).map(|picture| picture.fit(width).height)
    }

    pub fn column(&self) -> f64 {
        self.column
    }

    pub fn attributes(&self, style: Style) -> Retained<Attributes> {
        cached(&self.styles, style)
    }

    pub fn finish(&mut self) {
        self.tables.trim_drawn();
        if self.looks.len() > MAX_LOOKS {
            self.looks.clear();
        }
    }

    pub fn apply(&mut self, storage: &NSTextStorage, line: &StyledLine) {
        let start = line.start;
        self.prepare(&line.look);
        let styles = &self.styles;
        if let Some(LookAttributes { paragraph, runs }) = self.looks.get_mut(&line.look) {
            for (range, style) in &line.runs {
                let attributes = runs
                    .entry(*style)
                    .or_insert_with(|| merged(&cached(styles, *style), paragraph));
                let set = |attributes: &Attributes, range: Range<usize>| {
                    let range = NSRange::new(start + range.start, range.len());
                    if range.length > 0 {
                        unsafe { storage.setAttributes_range(Some(attributes), range) };
                    }
                };
                let mut place = range.start;
                let kerns = line.kerns.iter().filter(|(index, _)| range.contains(index));
                for (index, width) in kerns {
                    set(attributes, place..*index);
                    set(&with_kern(attributes, *width), *index..index + 1);
                    place = index + 1;
                }
                set(attributes, place..range.end);
            }
        }
        for (range, target) in &line.links {
            let range = NSRange::new(start + range.start, range.len());
            unsafe { storage.addAttribute_value_range(link_key(), &NSString::from_str(target), range) };
        }
    }

    fn prepare(&mut self, look: &Look) {
        if !self.looks.contains_key(look) {
            let image = match &look.kind {
                LineKind::Image(source) => self.images.get(source),
                _ => None,
            };
            let width = self.column - theme::indent(&look.nesting);
            let image = image.map(|image| {
                let size = image.fit(width);
                (image, size)
            });
            let row = look
                .table
                .filter(|table| table.mode == TableMode::Drawn)
                .and_then(|table| self.tables.drawn(table.key));
            let details = Details {
                look: look.clone(),
                image,
                row,
            };
            let attributes = LookAttributes {
                paragraph: look_attributes(details),
                runs: HashMap::new(),
            };
            self.looks.insert(look.clone(), attributes);
        }
    }

    pub fn typing_attributes() -> Retained<Attributes> {
        let paragraph = NSMutableParagraphStyle::new();
        let height = theme::line_height(&LineKind::Text);
        paragraph.setMinimumLineHeight(height);
        paragraph.setMaximumLineHeight(height);
        paragraph.setTailIndent(-theme::GUTTER);
        paragraph.setFirstLineHeadIndent(theme::GUTTER);
        paragraph.setHeadIndent(theme::GUTTER);
        let font = font(Style::default());
        let color = NSColor::labelColor();
        let keys = unsafe {
            [
                NSFontAttributeName,
                NSForegroundColorAttributeName,
                NSParagraphStyleAttributeName,
            ]
        };
        let values: [&AnyObject; 3] = [font.as_ref(), color.as_ref(), paragraph.as_ref()];
        NSDictionary::from_slices(&keys, &values)
    }
}

fn cached(styles: &RefCell<HashMap<Style, Retained<Attributes>>>, style: Style) -> Retained<Attributes> {
    let mut styles = styles.borrow_mut();
    styles
        .entry(style)
        .or_insert_with(|| style_attributes(style))
        .clone()
}

fn merged(style: &Attributes, paragraph: &Attributes) -> Retained<Attributes> {
    let all = NSMutableDictionary::dictionaryWithDictionary(style);
    all.addEntriesFromDictionary(paragraph);
    Retained::into_super(all)
}

fn with_kern(attributes: &Attributes, width: f64) -> Retained<Attributes> {
    let all = NSMutableDictionary::dictionaryWithDictionary(attributes);
    let width = NSNumber::new_f64(width);
    all.insert(unsafe { NSKernAttributeName }, &*width);
    Retained::into_super(all)
}

pub fn font_metrics(face: Face) -> (f64, f64) {
    let font = font(Style {
        face,
        ..Style::default()
    });
    (font.ascender(), font.descender())
}

pub fn letter_width(text: &str, is_code: bool) -> f64 {
    let sample = if text.chars().count() < SHORTEST_SAMPLE {
        USUAL_SAMPLE
    } else {
        text
    };
    let face = if is_code { Face::Code } else { Face::Body };
    let font = font(Style {
        face,
        ..Style::default()
    });
    let attributes: Retained<Attributes> =
        NSDictionary::from_slices(&[unsafe { NSFontAttributeName }], &[font.as_ref()]);
    let average = |sample: &str| {
        let width = unsafe { NSString::from_str(sample).sizeWithAttributes(Some(&attributes)) }.width;
        width / sample.chars().count() as f64
    };
    let width = average(sample);
    match (NARROWEST_LETTER..WIDEST_LETTER).contains(&width) {
        true => width,
        false => average(USUAL_SAMPLE),
    }
}

fn style_attributes(style: Style) -> Retained<Attributes> {
    let font = font(style);
    let color = match style.visibility {
        Visibility::Hidden => NSColor::clearColor(),
        Visibility::Pale => NSColor::tertiaryLabelColor(),
        Visibility::Normal if let Some(token) = style.token => colors::token(token),
        Visibility::Normal if style.link => colors::link(),
        Visibility::Normal if matches!(style.face, Face::Heading(5..)) => NSColor::secondaryLabelColor(),
        Visibility::Normal => NSColor::labelColor(),
    };
    let one = NSNumber::new_isize(1);
    let underline = colors::link().colorWithAlphaComponent(theme::LINK_LINE_ALPHA);
    let padding = NSNumber::new_f64(theme::INLINE_CODE_PADDING);
    let special = style.special.map(|ch| {
        let label = special_label(ch);
        let width = NSNumber::new_f64(special_width(&label) / ch.len_utf16() as f64);
        (label, width)
    });
    let mut keys = unsafe { vec![NSFontAttributeName, NSForegroundColorAttributeName] };
    let mut values: Vec<&AnyObject> = vec![font.as_ref(), color.as_ref()];
    if let Some((label, width)) = &special {
        keys.extend([special_key(), unsafe { NSKernAttributeName }]);
        values.extend([label.as_ref() as &AnyObject, width.as_ref()]);
    }
    if style.link && style.visibility == Visibility::Normal {
        keys.extend(unsafe { [NSUnderlineStyleAttributeName, NSUnderlineColorAttributeName] });
        values.extend([one.as_ref() as &AnyObject, underline.as_ref()]);
    }
    if style.strikethrough {
        keys.push(unsafe { NSStrikethroughStyleAttributeName });
        values.push(one.as_ref());
    }
    if style.inline_code && (style.visibility == Visibility::Normal || style.is_escape) {
        keys.push(inline_code_key());
        values.push(one.as_ref());
    }
    if style.code_edge && style.visibility == Visibility::Hidden {
        keys.push(unsafe { NSKernAttributeName });
        values.push(padding.as_ref());
    }
    NSDictionary::from_slices(&keys, &values)
}

fn look_attributes(details: Details) -> Retained<Attributes> {
    let look = &details.look;
    let mut height = theme::line_height_of(look);
    let mut space_after = 0.0;
    if let Some((_, size)) = &details.image {
        if look.revealed {
            space_after = size.height + theme::IMAGE_GAP;
        } else {
            height = size.height;
        }
    }
    let is_card = matches!(look.kind, LineKind::Code | LineKind::Fence);
    let card = if is_card { theme::CARD_PADDING } else { 0.0 };
    let left = theme::GUTTER + theme::indent(&look.nesting) + card;

    let paragraph = NSMutableParagraphStyle::new();
    paragraph.setMinimumLineHeight(height);
    paragraph.setMaximumLineHeight(height);
    paragraph.setHeadIndent(left);
    let hanging = left - room_after_number(look) - text_width(&look.hanging, look);
    let marks = quote_marks(look);
    let first = marks
        .as_ref()
        .map_or(hanging, |marks| theme::GUTTER + marks.start);
    paragraph.setFirstLineHeadIndent(first.max(0.0));
    paragraph.setTailIndent(-theme::GUTTER - card);
    set_tabs(&paragraph, look, left);
    let mut space_before = theme::gap(look.gap);
    if let Some(table) = look.table {
        if table.kind == RowKind::Delimiter {
            height = theme::TABLE_RULE;
        } else if let (Some(row), None) = (&details.row, table.live) {
            height = row.height;
        } else {
            space_before += theme::TABLE_ABOVE;
            space_after = theme::TABLE_BELOW;
        }
        paragraph.setMinimumLineHeight(height);
        paragraph.setMaximumLineHeight(height);
        paragraph.setBaseWritingDirection(NSWritingDirection::LeftToRight);
        let first = marks.map_or(left + f64::from(table.indent) / 4.0, |marks| {
            theme::GUTTER + marks.start
        });
        paragraph.setFirstLineHeadIndent(first);
        if let Some(cell) = table.live {
            space_after += f64::from(cell.row_lines - cell.lines) * theme::TABLE_LINE;
            paragraph.setFirstLineHeadIndent(left + f64::from(cell.left));
            paragraph.setHeadIndent(left + f64::from(cell.left));
            paragraph.setTailIndent(left + f64::from(cell.right) + 1.0);
            paragraph.setAlignment(tables::text_alignment(cell.alignment));
        }
    }
    if look.kind == LineKind::Code && look.first {
        space_before += theme::INDENTED_CARD_PADDING;
    }
    if look.kind == LineKind::Code && look.last {
        space_after += theme::INDENTED_CARD_PADDING;
    }
    paragraph.setParagraphSpacingBefore(space_before);
    paragraph.setParagraphSpacing(space_after);

    let decoration = Decoration::new(details);
    let keys = unsafe { [NSParagraphStyleAttributeName, decoration_key()] };
    let values: [&AnyObject; 2] = [paragraph.as_ref(), decoration.as_ref()];
    NSDictionary::from_slices(&keys, &values)
}

fn set_tabs(paragraph: &NSMutableParagraphStyle, look: &Look, left: f64) {
    let is_code = matches!(look.face(), Face::Code | Face::Fence);
    let interval = if is_code {
        font(Style {
            face: Face::Code,
            ..Style::default()
        })
        .maximumAdvancement()
        .width
            * 4.0
    } else {
        theme::TAB_WIDTH
    };
    let first = paragraph.firstLineHeadIndent();
    let before = (1..=look.tabs_before).map(|index| first + index as f64 * theme::HIDDEN_TAB_WIDTH);
    let after = (0..look.tabs_after).map(|index| left + index as f64 * theme::HIDDEN_TAB_WIDTH);
    let content = (1..=theme::TAB_STOPS).map(|index| left + f64::from(index) * interval);
    let stops: Vec<_> = before
        .chain(after)
        .chain(content)
        .map(|location| unsafe {
            NSTextTab::initWithTextAlignment_location_options(
                NSTextTab::alloc(),
                NSTextAlignment::Natural,
                location,
                &NSDictionary::new(),
            )
        })
        .collect();
    paragraph.setTabStops(Some(&NSArray::from_retained_slice(&stops)));
    paragraph.setDefaultTabInterval(interval);
}

fn font(style: Style) -> Retained<NSFont> {
    let is_code = style.inline_code || matches!(style.face, Face::Code | Face::Fence);
    let size = match style.visibility {
        Visibility::Hidden => theme::HIDDEN_SIZE,
        _ if style.inline_code => theme::font_size(style.face) * 0.875,
        _ => theme::font_size(style.face),
    };
    let weight = unsafe {
        if style.bold || matches!(style.face, Face::Heading(_)) {
            NSFontWeightSemibold
        } else {
            NSFontWeightRegular
        }
    };
    let font = if is_code {
        NSFont::monospacedSystemFontOfSize_weight(size, weight)
    } else {
        NSFont::systemFontOfSize_weight(size, weight)
    };
    if !style.italic {
        return font;
    }
    let descriptor = font.fontDescriptor();
    let traits = descriptor.symbolicTraits() | NSFontDescriptorSymbolicTraits::TraitItalic;
    NSFont::fontWithDescriptor_size(&descriptor.fontDescriptorWithSymbolicTraits(traits), size)
        .unwrap_or(font)
}

struct QuoteMarks {
    start: f64,
    kerns: Vec<(usize, f64)>,
}

fn quote_marks(look: &Look) -> Option<QuoteMarks> {
    let text = &look.hanging;
    let mut marks = text.match_indices('>').map(|(index, _)| index).peekable();
    let first = *marks.peek()?;
    let is_card = matches!(look.kind, LineKind::Code | LineKind::Fence);
    let inset = match look.table {
        Some(table) if table.live.is_some() => return None,
        Some(table) => f64::from(table.indent) / 4.0,
        None if is_card => theme::CARD_PADDING,
        None => 0.0,
    };
    let quotes = look.nesting.iter().enumerate();
    let mut bars = quotes
        .filter(|(_, nesting)| **nesting == Nesting::Quote)
        .map(|(index, _)| theme::indent(&look.nesting[..index]) + theme::QUOTE_MARK_OFFSET);
    let mut position = bars.next()?;
    let mut start = position;
    let mut kerns = Vec::new();
    if first > 0 {
        start -= theme::QUOTE_MARK_OFFSET + text_width(&text[..first], look);
        kerns.push((first - 1, theme::QUOTE_MARK_OFFSET));
    }
    while let Some(mark) = marks.next() {
        let (end, target) = match marks.peek() {
            Some(&next) => (next, bars.next()?),
            None => {
                let rest = text[mark + 1..].trim_start_matches(' ');
                let target = theme::indent(&look.nesting) + inset - text_width(rest, look);
                (text.len() - rest.len(), target)
            }
        };
        let spare = target - position - text_width(&text[mark..end], look);
        let is_last = marks.peek().is_none();
        if is_last && spare < 0.0 {
            start += spare;
        } else {
            kerns.push((end - 1, spare));
        }
        position = target;
    }
    Some(QuoteMarks { start, kerns })
}

fn room_after_number(look: &Look) -> f64 {
    let quotes = theme::indent(&look.nesting) - theme::marker_indent(&look.nesting);
    let is_card = matches!(look.kind, LineKind::Code | LineKind::Fence);
    match look.marker {
        Some(MarkerKind::Number) if look.table.is_none() && quotes > 0.0 => {
            quotes + if is_card { theme::CARD_PADDING } else { 0.0 }
        }
        _ => 0.0,
    }
}

fn text_width(text: &str, look: &Look) -> f64 {
    if text.is_empty() {
        return 0.0;
    }
    let face = match look.kind {
        LineKind::Heading(level) if look.nesting.is_empty() => Face::Heading(level),
        _ => Face::Body,
    };
    let font = font(Style {
        face,
        ..Style::default()
    });
    let attributes: Retained<Attributes> =
        NSDictionary::from_slices(&[unsafe { NSFontAttributeName }], &[font.as_ref()]);
    unsafe { NSString::from_str(text).sizeWithAttributes(Some(&attributes)) }.width
}
