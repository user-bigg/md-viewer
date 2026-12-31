use std::{
    cell::{OnceCell, RefCell},
    collections::HashMap,
    ops::Range,
    ptr::{NonNull, null_mut},
    rc::Rc,
    slice,
};

use block2::RcBlock;

use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, Message, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, Bool, NSObject},
};
use objc2_app_kit::{
    NSAttributedStringNSExtendedStringDrawing, NSBezierPath, NSColor, NSCompositingOperation, NSFont,
    NSFontAttributeName, NSFontWeightRegular, NSForegroundColorAttributeName, NSGraphicsContext, NSImage,
    NSImageSymbolConfiguration, NSLayoutManager, NSLineCapStyle, NSLineJoinStyle, NSStringDrawing,
    NSStringDrawingOptions, NSTextContainer, NSTextContentStorage, NSTextElement, NSTextElementProvider,
    NSTextLayoutFragment, NSTextLayoutManagerSegmentOptions, NSTextLayoutManagerSegmentType,
    NSTextLineFragment, NSTextParagraph, NSTextRange, NSTextSelectionDataSource, NSTextStorage,
    NSTextStorageObserving,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::CGContext;
use objc2_foundation::{
    NSArray, NSAttributedString, NSDictionary, NSMutableAttributedString, NSRange, NSString, ns_string,
};

use super::{
    colors,
    content::is_search_lost,
    editor::{Editor, FormNote, meets},
    images::Picture,
    layout::{edge, has_right_to_left},
    tables::DrawnRow,
    theme,
};
use crate::core::{
    lines::{LineKind, MarkerKind, Nesting},
    specials,
    style::Look,
    table::RowKind,
};

pub struct Details {
    pub look: Look,

    pub image: Option<(Rc<Picture>, CGSize)>,
    pub row: Option<Rc<DrawnRow>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "MDVDecoration"]
    #[ivars = Details]
    pub struct Decoration;
);

impl Decoration {
    pub fn new(details: Details) -> Retained<Self> {
        let this = Self::alloc().set_ivars(details);
        unsafe { msg_send![super(this), init] }
    }

    pub fn details(&self) -> &Details {
        self.ivars()
    }
}

pub fn decoration_key() -> &'static NSString {
    ns_string!("MDVDecoration")
}

pub fn link_key() -> &'static NSString {
    ns_string!("MDVLink")
}

pub fn special_key() -> &'static NSString {
    ns_string!("MDVSpecial")
}

pub fn inline_code_key() -> &'static NSString {
    ns_string!("MDVInlineCode")
}

define_class!(
    #[unsafe(super(NSTextLayoutFragment))]
    #[name = "MDVFragment"]
    #[ivars = OnceCell<Option<Retained<Decoration>>>]
    pub struct Fragment;

    impl Fragment {
        #[unsafe(method_id(rangeInElement))]
        fn range_in_element(&self) -> Retained<NSTextRange> {
            let end = match is_search_lost() {
                true => self.textLayoutManager().map(|manager| manager.documentRange().endLocation()),
                false => None,
            };
            match end {
                Some(end) => NSTextRange::initWithLocation(NSTextRange::alloc(), &end),
                None => unsafe { msg_send![super(self), rangeInElement] },
            }
        }

        #[unsafe(method(renderingSurfaceBounds))]
        fn rendering_surface_bounds(&self) -> CGRect {
            let bounds: CGRect = unsafe { msg_send![super(self), renderingSurfaceBounds] };
            let frame = self.layoutFragmentFrame();
            if self.decoration().is_none() {
                return bounds;
            }
            let width = theme::GUTTER * 2.0 + self.column();
            let left = bounds.origin.x.min(-frame.origin.x);
            let top = bounds.origin.y.min(-theme::MARK_ROOM);
            let right = (bounds.origin.x + bounds.size.width).max(width - frame.origin.x);
            let bottom = (bounds.origin.y + bounds.size.height).max(frame.size.height + theme::MARK_ROOM);
            rect(left, top, right - left, bottom - top)
        }

        #[unsafe(method(drawAtPoint:inContext:))]
        fn draw(&self, point: CGPoint, context: &CGContext) {
            if let Some(decoration) = self.decoration() {
                NSGraphicsContext::saveGraphicsState_class();
                let graphics = NSGraphicsContext::graphicsContextWithCGContext_flipped(context, true);
                NSGraphicsContext::setCurrentContext(Some(&graphics));
                self.decorate(decoration.details(), point, CGContext::clip_bounding_box(Some(context)));
                self.draw_restore(point);
                self.draw_marks(decoration.details(), point);
                self.draw_waiting(point);
                self.draw_differences(point);
                self.draw_matches(point);
                NSGraphicsContext::restoreGraphicsState_class();
            }
            let _: () = unsafe { msg_send![super(self), drawAtPoint: point, inContext: context] };
        }
    }
);

impl Fragment {
    pub fn lines(&self) -> Option<Retained<NSArray<NSTextLineFragment>>> {
        let lines: Option<Retained<NSArray<NSTextLineFragment>>> =
            unsafe { msg_send![self, textLineFragments] };
        lines.filter(|lines| !lines.is_empty())
    }

    fn column(&self) -> f64 {
        let container = self
            .textLayoutManager()
            .and_then(|manager| manager.textContainer());
        container.map_or(0.0, |container| {
            (container.size().width - theme::GUTTER * 2.0).max(0.0)
        })
    }

    fn text(&self) -> Option<Retained<NSAttributedString>> {
        let paragraph = self.textElement()?.downcast::<NSTextParagraph>().ok()?;
        is_in_text(&paragraph).then(|| paragraph.attributedString())
    }

    pub fn new(element: &NSTextElement, range: Option<&NSTextRange>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(OnceCell::new());
        unsafe { msg_send![super(this), initWithTextElement: element, range: range] }
    }

    pub fn decoration(&self) -> Option<Retained<Decoration>> {
        self.ivars().get_or_init(|| self.find_decoration()).clone()
    }

    fn find_decoration(&self) -> Option<Retained<Decoration>> {
        let text = self.text().filter(|text| text.length() > 0)?;
        let value =
            unsafe { text.attribute_atIndex_effectiveRange(decoration_key(), 0, std::ptr::null_mut()) };
        value?.downcast().ok()
    }

    fn draw_marks(&self, details: &Details, point: CGPoint) {
        let Some((editor, start)) = self.editor_and_start() else {
            return;
        };
        let marks = editor.marks_in(start, self.text().map_or(0, |text| text.length()));
        let lines = self.lines().filter(|_| !marks.is_empty());
        let Some(lines) = lines else {
            return;
        };
        let last = lines
            .iter()
            .filter(|line| line.characterRange().length > 0)
            .last();
        let Some(first) = lines.firstObject() else {
            return;
        };
        let last = last.unwrap_or_else(|| first.clone());
        let hidden = -editor.frame().origin.x;
        let seen = theme::GUTTER - hidden - theme::MARK_WIDTH;
        let column = point.x - self.layoutFragmentFrame().origin.x + theme::GUTTER;
        let left = column - theme::MARK_PLACE.min(seen);
        let top = point.y + first.typographicBounds().origin.y;
        let last = last.typographicBounds();
        let bottom = point.y + last.origin.y + last.size.height;
        match editor.is_past_side() {
            true => colors::lost().setFill(),
            false => colors::changed().setFill(),
        }
        for mark in marks {
            let place = match mark.is_gone {
                true if mark.range.start == start => rect(
                    left,
                    top - theme::MARK_WIDTH - 2.0,
                    theme::MARK_GONE,
                    theme::MARK_WIDTH,
                ),
                true => rect(left, bottom + 2.0, theme::MARK_GONE, theme::MARK_WIDTH),
                false if details.look.kind == LineKind::Blank => continue,
                false => {
                    let height = (bottom - top - theme::MARK_EDGE * 2.0).max(theme::MARK_WIDTH);
                    rect(left, top + theme::MARK_EDGE, theme::MARK_WIDTH, height)
                }
            };
            NSBezierPath::fillRect(place);
        }
    }

    fn is_all_code(&self) -> bool {
        self.editor_and_start()
            .is_some_and(|(editor, _)| editor.is_all_code())
    }

    fn decorate(&self, details: &Details, point: CGPoint, clip: CGRect) {
        let frame = self.layoutFragmentFrame();
        let Some(lines) = self.lines() else {
            return;
        };
        let (Some(first), Some(last)) = (lines.firstObject(), lines.lastObject()) else {
            return;
        };
        let look = &details.look;
        let column = point.x - frame.origin.x + theme::GUTTER;
        let left = column + theme::indent(&look.nesting);
        let right = column + self.column();
        let baseline = first.typographicBounds().origin.y + letters_bottom(&first, &look.kind);
        let first = first.typographicBounds();
        let last = last.typographicBounds();
        let mut top = point.y + first.origin.y;
        let mut bottom = point.y + last.origin.y + last.size.height;
        let middle = point.y + baseline - theme::text_middle(&look.kind);
        if look.kind == LineKind::Code && look.first {
            top -= theme::INDENTED_CARD_PADDING;
        }
        if look.kind == LineKind::Code && look.last {
            bottom += theme::INDENTED_CARD_PADDING;
        }

        draw_quote_bars(look, column, top, point.y..point.y + frame.size.height);
        match look.kind {
            LineKind::Code | LineKind::Fence if self.is_all_code() => {}
            LineKind::Code | LineKind::Fence => draw_card(look, rect(left, top, right - left, bottom - top)),
            LineKind::Underline if !look.revealed => {
                NSColor::separatorColor().setFill();
                NSBezierPath::fillRect(rect(left, middle_of(top, bottom), right - left, 1.0));
            }
            LineKind::Rule if !look.revealed => {
                NSColor::separatorColor().setFill();
                NSBezierPath::fillRect(rect(left, middle.floor(), right - left, 1.0));
            }
            _ => {}
        }
        if let Some(table) = look.table {
            let width = f64::from(table.width);
            if table.kind == RowKind::Delimiter {
                NSColor::tertiaryLabelColor().setFill();
                NSBezierPath::fillRect(rect(left, top, width, theme::TABLE_RULE));
            } else if table.kind == RowKind::Body && !look.last {
                let below = match (table.live, &details.row) {
                    (Some(cell), _) => {
                        let empty = cell.row_lines - cell.lines;
                        theme::TABLE_BELOW + f64::from(empty) * theme::TABLE_LINE
                    }
                    (None, Some(_)) => 0.0,
                    (None, None) => theme::TABLE_BELOW,
                };
                NSColor::separatorColor().setFill();
                let y = bottom + below - theme::TABLE_RULE;
                NSBezierPath::fillRect(rect(left, y, width, theme::TABLE_RULE));
            }
        }
        let live = look.table.and_then(|table| table.live);
        let above = if live.is_some() { theme::TABLE_ABOVE } else { 0.0 };
        let found = details
            .row
            .as_ref()
            .and_then(|_| self.matches())
            .unwrap_or_default();
        let (different, is_past) = details
            .row
            .as_ref()
            .and_then(|_| self.differences())
            .unwrap_or_default();
        let cells = details.row.iter().flat_map(|row| row.cells.iter().enumerate());
        let selected = details.row.as_ref().and_then(|_| self.selection());
        for (_, cell) in cells.filter(|(column, _)| live.is_none_or(|live| live.column != *column)) {
            let mut bounds = cell.bounds;
            bounds.origin.x += left;
            bounds.origin.y += top - above + theme::TABLE_DRAWN_SHIFT;
            if let Some((range, is_active)) = &selected
                && let Some(range) = cell.drawn_range(range)
            {
                colors::selection(*is_active).setFill();
                for part in parts_in_cell(&cell.text, bounds, slice::from_ref(&range)) {
                    NSBezierPath::fillRect(part.frame);
                }
            }
            let other = different.iter().filter_map(|range| cell.drawn_range(range));
            draw_differences_in_cell(&cell.text, bounds, other, is_past);
            let drawn = found
                .iter()
                .filter_map(|(range, is_current)| Some((cell.drawn_range(range)?, *is_current)));
            draw_matches_in_cell(&cell.text, bounds, &drawn.collect::<Vec<_>>());
            let options = NSStringDrawingOptions::UsesLineFragmentOrigin;
            cell.text.drawWithRect_options_context(bounds, options, None);
        }
        if let Some((picture, size)) = &details.image {
            let y = if look.revealed {
                bottom + theme::IMAGE_GAP
            } else {
                top
            };
            let bounds = CGRect::new(CGPoint::new(left, y), *size);
            if let Some(image) = picture.image(
                self.editor_and_start().map_or(1.0, |(editor, _)| editor.zoom()),
                *size,
            ) {
                draw_image(&image, bounds);
            } else {
                NSColor::quaternarySystemFillColor().setFill();
                rounded(bounds, theme::IMAGE_RADIUS).fill();
            }
        }
        match look.marker {
            Some(MarkerKind::Bullet) => {
                let size = theme::BULLET_SIZE;
                let text = column + theme::marker_indent(&look.nesting);
                let bounds = rect(text - theme::BULLET_OFFSET, middle - size / 2.0, size, size);
                NSColor::secondaryLabelColor().setFill();
                rounded(bounds, size / 2.0).fill();
            }
            Some(MarkerKind::Task(checked)) => draw_checkbox(left, middle, checked),
            _ => {}
        }
        self.draw_inline_code(point, theme::text_middle(&look.kind));
        self.draw_specials(point, clip);
    }

    fn for_each_run(
        &self,
        key: &NSString,
        mut draw: impl FnMut(&AnyObject, &NSTextLineFragment, Range<usize>),
    ) {
        let (Some(text), Some(lines)) = (self.text(), self.lines()) else {
            return;
        };
        let lines: Vec<_> = lines.iter().map(|line| (line.characterRange(), line)).collect();
        let mut position = 0;
        while position < text.length() {
            let mut run = NSRange::new(0, 0);
            let rest = NSRange::new(position, text.length() - position);
            let value = unsafe {
                text.attribute_atIndex_longestEffectiveRange_inRange(key, position, &mut run, rest)
            };
            position = run.end().max(position + 1);
            let Some(value) = value else {
                continue;
            };
            let first = lines.partition_point(|(range, _)| range.end() <= run.location);
            let touched = lines[first..]
                .iter()
                .take_while(|(range, _)| range.location < run.end());
            for (range, line) in touched {
                let start = run.location.max(range.location);
                let end = run.end().min(range.end());
                if start < end {
                    draw(&value, line, start..end);
                }
            }
        }
    }

    pub fn link_at(&self, point: CGPoint) -> Option<(Range<usize>, String)> {
        let mut found = None;
        self.for_each_run(link_key(), |target, line, range| {
            let bounds = line.typographicBounds();
            let from = bounds.origin.x + edge(line, range.start);
            let to = bounds.origin.x + edge(line, range.end);
            let is_hit = (from..to).contains(&point.x)
                && (bounds.origin.y..bounds.origin.y + bounds.size.height).contains(&point.y);
            if is_hit && let Some(target) = target.downcast_ref::<NSString>() {
                found = Some((range, target.to_string()));
            }
        });
        found
    }

    fn draw_inline_code(&self, point: CGPoint, middle: f64) {
        NSColor::quaternarySystemFillColor().setFill();
        self.for_each_run(inline_code_key(), |_, line, range| {
            let from = edge(line, range.start);
            let to = edge(line, range.end);
            let padding = theme::INLINE_CODE_PADDING;
            let height = theme::INLINE_CODE_HEIGHT;
            let x = point.x + line.typographicBounds().origin.x + from - padding;
            let y = baseline(line, point) - middle - height / 2.0;
            let bounds = rect(x, y, to - from + padding * 2.0, height);
            rounded(bounds, theme::INLINE_CODE_RADIUS).fill();
        });
    }

    fn editor_and_start(&self) -> Option<(Retained<Editor>, usize)> {
        let manager = self.textLayoutManager()?;
        let view = manager.textContainer()?.textView(MainThreadMarker::new()?)?;
        let editor = view.downcast::<Editor>().ok()?;
        let document = manager.documentRange().location();
        let start = manager.offsetFromLocation_toLocation(&document, &self.rangeInElement().location());
        Some((editor, usize::try_from(start).ok()?))
    }

    fn selection(&self) -> Option<(Range<usize>, bool)> {
        let (editor, start) = self.editor_and_start()?;
        let selection = editor.selectedRange();
        let range = selection.location.saturating_sub(start)..selection.end().saturating_sub(start);
        (selection.length > 0 && !range.is_empty()).then(|| (range, editor.is_active()))
    }

    pub fn drawn_top(&self) -> f64 {
        let first = self.lines().and_then(|lines| lines.firstObject());
        let look = self
            .decoration()
            .and_then(|decoration| decoration.details().look.table);
        let above = match look.and_then(|table| table.live) {
            Some(_) => theme::TABLE_ABOVE,
            None => 0.0,
        };
        first.map_or(0.0, |line| line.typographicBounds().origin.y) - above + theme::TABLE_DRAWN_SHIFT
    }

    fn matches(&self) -> Option<Vec<(Range<usize>, bool)>> {
        let (editor, start) = self.editor_and_start()?;
        let length = self.text()?.length();
        let shown = editor.shown_place();
        let shown = shown.filter(|shown| shown.start < start + length && shown.end > start);
        let mut matches = match shown {
            Some(shown) => vec![(shown, true)],
            None => editor.finder()?.matches_in(start..start + length),
        };
        for (range, _) in &mut matches {
            *range = range.start.saturating_sub(start)..(range.end - start).min(length);
        }
        Some(matches)
    }

    fn segments(&self, range: Range<usize>) -> Option<Vec<(f64, f64)>> {
        let manager = self.textLayoutManager()?;
        let start = self.rangeInElement().location();
        let place = |offset: usize| manager.locationFromLocation_withOffset(&start, offset as isize);
        let range = NSTextRange::initWithLocation_endLocation(
            NSTextRange::alloc(),
            &*place(range.start)?,
            Some(&*place(range.end)?),
        )?;
        let segments = RefCell::new(Vec::new());
        let collect = RcBlock::new(
            |_: *mut NSTextRange, frame: CGRect, _: f64, _: NonNull<NSTextContainer>| {
                segments.borrow_mut().push((frame.origin.x, frame.size.width));
                Bool::YES
            },
        );
        manager.enumerateTextSegmentsInRange_type_options_usingBlock(
            &range,
            NSTextLayoutManagerSegmentType::Standard,
            NSTextLayoutManagerSegmentOptions::RangeNotRequired,
            &collect,
        );
        drop(collect);
        let left = self.layoutFragmentFrame().origin.x;
        Some(
            segments
                .take()
                .into_iter()
                .map(|(x, width)| (x - left, width))
                .collect(),
        )
    }

    pub fn restore_bounds(&self) -> Option<CGRect> {
        let decoration = self.decoration()?;
        let look = &decoration.details().look;
        let line = self.lines()?.firstObject()?;
        let size = theme::RESTORE_SIZE;
        let left = theme::GUTTER + theme::indent(&look.nesting) + f64::from(look.table?.width);
        let x = left + theme::RESTORE_GAP - self.layoutFragmentFrame().origin.x;
        let y = baseline(&line, CGPoint::ZERO) - theme::text_middle(&LineKind::Text) - size / 2.0;
        Some(rect(x, y, size, size))
    }

    fn draw_restore(&self, point: CGPoint) {
        let Some((editor, start)) = self.editor_and_start() else {
            return;
        };
        let length = self.text().map_or(0, |text| text.length());
        let note = editor.form_note();
        if let Some(note) = note.filter(|note| (start..start + length).contains(&note.cell.start)) {
            self.draw_note(&note, point);
            return;
        }
        let bounds = self
            .restore_bounds()
            .filter(|_| editor.usual_shortcut(start).is_some());
        let Some(mut bounds) = bounds else {
            return;
        };
        bounds.origin.x += point.x;
        bounds.origin.y += point.y;
        NSColor::quaternarySystemFillColor().setFill();
        rounded(bounds, theme::MATCH_RADIUS + 2.0).fill();
        let inset = (theme::RESTORE_SIZE - theme::RESTORE_ICON) / 2.0;
        let icon = rect(
            bounds.origin.x + inset,
            bounds.origin.y + inset,
            theme::RESTORE_ICON,
            theme::RESTORE_ICON,
        );
        let color = NSColor::labelColor();
        draw_symbol(ns_string!("arrow.counterclockwise"), &[color], icon);
    }

    fn draw_note(&self, note: &FormNote, point: CGPoint) {
        let Some(bounds) = self.restore_bounds() else {
            return;
        };
        let color = match note.is_refusal {
            true => NSColor::systemOrangeColor(),
            false => NSColor::secondaryLabelColor(),
        };
        let font = NSFont::systemFontOfSize(theme::NOTE_SIZE);
        let keys = unsafe { [NSFontAttributeName, NSForegroundColorAttributeName] };
        let values: [&AnyObject; 2] = [font.as_ref(), color.as_ref()];
        let attributes = NSDictionary::from_slices(&keys, &values);
        let text = NSString::from_str(&note.text);
        let height = unsafe { text.sizeWithAttributes(Some(&attributes)) }.height;
        let x = point.x + bounds.origin.x;
        let y = point.y + bounds.origin.y + (bounds.size.height - height) / 2.0;
        unsafe { text.drawAtPoint_withAttributes(CGPoint::new(x, y), Some(&attributes)) };
    }

    fn draw_waiting(&self, point: CGPoint) {
        let Some((editor, start)) = self.editor_and_start() else {
            return;
        };
        let (Some(cell), Some(lines), Some(text)) = (editor.waiting_cell(), self.lines(), self.text()) else {
            return;
        };
        if cell.start < start || cell.end > start + text.length() {
            return;
        }
        let (first, last) = (cell.start - start, cell.end - start);
        let mut lines = lines.iter();
        let Some(line) = lines.find(|line| line.characterRange().end() >= last) else {
            return;
        };
        let from = edge(&line, first);
        let padding = theme::WAITING_PADDING;
        let width = (edge(&line, last) - from).max(theme::WAITING_WIDTH) + padding * 2.0;
        let height = theme::WAITING_HEIGHT;
        let x = point.x + line.typographicBounds().origin.x + from - padding;
        let y = baseline(&line, point) - theme::text_middle(&LineKind::Text) - height / 2.0;
        let shape = rounded(rect(x, y, width, height), theme::MATCH_RADIUS);
        let accent = NSColor::controlAccentColor();
        accent.colorWithAlphaComponent(theme::WAITING_TINT).setFill();
        shape.fill();
        accent.setStroke();
        shape.stroke();
        let ticks = usize::from(last > first + 1);
        let caret = point.x + line.typographicBounds().origin.x + edge(&line, last - ticks);
        accent.setFill();
        let caret = rect(caret + 1.0, y + 5.0, theme::WAITING_CARET, height - 10.0);
        rounded(caret, theme::WAITING_CARET / 2.0).fill();
    }

    pub fn match_bounds(&self) -> CGRect {
        let mut whole: Option<CGRect> = None;
        self.for_each_match(CGPoint::ZERO, |text, index, x, width, baseline, _| {
            if let Some(part) = match_frame(text, index, x, width, baseline) {
                whole = Some(whole.map_or(part, |whole| joined(whole, part)));
            }
        });
        whole.unwrap_or_else(|| {
            let size = self.layoutFragmentFrame().size;
            rect(theme::GUTTER, 0.0, self.column(), size.height)
        })
    }

    fn differences(&self) -> Option<(Vec<Range<usize>>, bool)> {
        let (editor, start) = self.editor_and_start()?;
        let ranges = editor.differences_in(start, self.text()?.length());
        Some((ranges, editor.is_past_side()))
    }

    fn draw_differences(&self, point: CGPoint) {
        if let Some((ranges, is_past)) = self.differences() {
            let ranges = ranges.into_iter().map(|range| (range, is_past)).collect();
            self.for_each_part(point, ranges, draw_difference);
        }
    }

    fn draw_matches(&self, point: CGPoint) {
        self.for_each_match(point, draw_match);
    }

    fn for_each_match(
        &self,
        point: CGPoint,
        call: impl FnMut(&NSAttributedString, usize, f64, f64, f64, bool),
    ) {
        if let Some(matches) = self.matches() {
            self.for_each_part(point, matches, call);
        }
    }

    fn for_each_part(
        &self,
        point: CGPoint,
        matches: Vec<(Range<usize>, bool)>,
        mut call: impl FnMut(&NSAttributedString, usize, f64, f64, f64, bool),
    ) {
        if matches.is_empty() {
            return;
        }
        let (Some(text), Some(lines)) = (self.text(), self.lines()) else {
            return;
        };
        let has_right_to_left = has_right_to_left(&text.string());
        for (range, is_current) in matches {
            for line in &lines {
                let whole = line.characterRange();
                let (first, last) = (range.start.max(whole.location), range.end.min(whole.end()));
                if first >= last {
                    continue;
                }
                let from = edge(&line, first);
                let width = edge(&line, last) - from;
                let origin = line.typographicBounds().origin.x;
                let parts = match has_right_to_left {
                    true => self.segments(first..last).unwrap_or_default(),
                    false => vec![(origin + from, width)],
                };
                for (x, width) in parts.into_iter().filter(|(_, width)| *width >= 1.0) {
                    call(
                        &text,
                        first,
                        point.x + x,
                        width,
                        baseline(&line, point),
                        is_current,
                    );
                }
            }
        }
    }

    pub fn image_bounds(&self) -> Option<CGRect> {
        let decoration = self.decoration()?;
        let details = decoration.details();
        let (_, size) = details.image.as_ref()?;
        let lines = self.lines()?;
        let (first, last) = (
            lines.firstObject()?.typographicBounds(),
            lines.lastObject()?.typographicBounds(),
        );
        let y = match details.look.revealed {
            true => last.origin.y + last.size.height + theme::IMAGE_GAP,
            false => first.origin.y,
        };
        Some(rect(0.0, y, size.width, size.height))
    }

    pub fn badges(&self) -> Vec<Badge> {
        let middle = self.decoration().map_or(0.0, |decoration| {
            theme::text_middle(&decoration.details().look.kind)
        });
        let mut badges = Vec::new();
        self.for_each_run(special_key(), |label, line, range| {
            let Some(label) = label.downcast_ref::<NSString>() else {
                return;
            };
            let units = if label.length() > BASIC_LABEL_LEN { 2 } else { 1 };
            let left = line.typographicBounds().origin.x + edge(line, range.start) + theme::SPECIAL_MARGIN;
            let height = theme::SPECIAL_HEIGHT;
            let y = baseline(line, CGPoint::ZERO) - middle - height / 2.0;
            let width = special_width(label);
            for index in 0..range.len() / units {
                let x = left + width * index as f64;
                badges.push(Badge {
                    bounds: rect(x, y, width - theme::SPECIAL_MARGIN * 2.0, height),
                    label: label.retain(),
                });
            }
        });
        badges
    }

    fn draw_specials(&self, point: CGPoint, clip: CGRect) {
        let attributes = special_attributes();
        for Badge { bounds, label, .. } in self.badges() {
            let place = CGPoint::new(point.x + bounds.origin.x, point.y + bounds.origin.y);
            if !meets(CGRect::new(place, bounds.size), clip) {
                continue;
            }
            let size = unsafe { label.sizeWithAttributes(Some(&attributes)) };
            let (x, y) = (point.x + bounds.origin.x, point.y + bounds.origin.y);
            let (width, height) = (bounds.size.width, bounds.size.height);
            NSColor::systemYellowColor()
                .colorWithAlphaComponent(theme::SPECIAL_TINT)
                .setFill();
            rounded(rect(x, y, width, height), theme::INLINE_CODE_RADIUS).fill();
            let icon = theme::SPECIAL_ICON;
            let left = x + theme::SPECIAL_PADDING;
            draw_warning(rect(left, y + (height - icon) / 2.0, icon, icon));
            let left = left + icon + theme::SPECIAL_GAP;
            let text = CGPoint::new(left, y + (height - size.height) / 2.0);
            unsafe { label.drawAtPoint_withAttributes(text, Some(&attributes)) };
        }
    }
}

pub struct Badge {
    pub bounds: CGRect,
    label: Retained<NSString>,
}

const BASIC_LABEL_LEN: usize = 6;
const PLACEHOLDER: &str = "\u{A0}";

fn is_in_text(paragraph: &NSTextParagraph) -> bool {
    let content = paragraph.textContentManager();
    let content = content.and_then(|content| content.downcast::<NSTextContentStorage>().ok());
    let (Some(content), Some(range)) = (content, paragraph.elementRange()) else {
        return true;
    };
    let start = content.documentRange().location();
    let end = content.offsetFromLocation_toLocation(&start, &range.endLocation());
    let length = content.textStorage().map_or(0, |storage| storage.length());
    usize::try_from(end).is_ok_and(|end| end <= length)
}

pub fn with_visible_specials(storage: &NSTextStorage, range: NSRange) -> Option<Retained<NSTextParagraph>> {
    if range.length == 0 || range.end() > storage.length() {
        return None;
    }
    let decoration = unsafe {
        storage.attribute_atIndex_effectiveRange(decoration_key(), range.location, std::ptr::null_mut())
    };
    let decoration = decoration?.downcast::<Decoration>().ok()?;
    let look = &decoration.details().look;
    let source = storage.attributedSubstringFromRange(range);
    let tab = ns_string!("\t");
    let has_tabs = look.table.is_some() && source.string().containsString(tab);
    if !look.has_specials && !has_tabs {
        return None;
    }
    let text = NSMutableAttributedString::from_attributed_nsstring(&source);
    if has_tabs {
        for index in (0..text.length()).filter(|&index| source.string().characterAtIndex(index) == 0x09) {
            text.replaceCharactersInRange_withString(
                NSRange::new(index, 1),
                &NSString::from_str(PLACEHOLDER),
            );
        }
    }
    let mut position = 0;
    while position < text.length() {
        let mut run = NSRange::new(0, 0);
        let special = unsafe { text.attribute_atIndex_effectiveRange(special_key(), position, &mut run) };
        if special.is_some() {
            let blank = NSString::from_str(&PLACEHOLDER.repeat(run.length));
            text.replaceCharactersInRange_withString(run, &blank);
        }
        position = run.end().max(position + 1);
    }
    let paragraph = NSTextParagraph::initWithAttributedString(NSTextParagraph::alloc(), Some(&text));
    Some(paragraph)
}

fn draw_warning(bounds: CGRect) {
    let mark = NSColor::blackColor().colorWithAlphaComponent(0.8);
    let colors = [mark, NSColor::systemYellowColor()];
    draw_symbol(ns_string!("exclamationmark.triangle.fill"), &colors, bounds);
}

fn draw_symbol(name: &NSString, colors: &[Retained<NSColor>], bounds: CGRect) {
    let Some(symbol) = NSImage::imageWithSystemSymbolName_accessibilityDescription(name, None) else {
        return;
    };
    let colors = NSArray::from_retained_slice(colors);
    let palette = NSImageSymbolConfiguration::configurationWithPaletteColors(&colors);
    let size = NSImageSymbolConfiguration::configurationWithPointSize_weight(bounds.size.height, unsafe {
        NSFontWeightRegular
    });
    let configuration = size.configurationByApplyingConfiguration(&palette);
    let Some(symbol) = symbol.imageWithSymbolConfiguration(&configuration) else {
        return;
    };
    draw_fitted(&symbol, bounds);
}

fn draw_fitted(symbol: &NSImage, bounds: CGRect) {
    let natural = symbol.size();
    let scale = (bounds.size.width / natural.width).min(bounds.size.height / natural.height);
    let (width, height) = (natural.width * scale, natural.height * scale);
    let x = bounds.origin.x + (bounds.size.width - width) / 2.0;
    let y = bounds.origin.y + (bounds.size.height - height) / 2.0;
    draw_scaled(symbol, rect(x, y, width, height));
}

fn special_attributes() -> Retained<NSDictionary<NSString, AnyObject>> {
    let font = NSFont::monospacedSystemFontOfSize_weight(theme::SPECIAL_SIZE, unsafe { NSFontWeightRegular });
    let color = NSColor::secondaryLabelColor();
    let keys = unsafe { [NSFontAttributeName, NSForegroundColorAttributeName] };
    let values: [&AnyObject; 2] = [font.as_ref(), color.as_ref()];
    NSDictionary::from_slices(&keys, &values)
}

pub fn special_label(ch: char) -> Retained<NSString> {
    NSString::from_str(&specials::label(ch))
}

pub fn special_width(label: &NSString) -> f64 {
    thread_local! {
        static WIDTHS: RefCell<HashMap<String, f64>> = RefCell::default();
    }
    let width = || unsafe { label.sizeWithAttributes(Some(&special_attributes())) }.width;
    WIDTHS.with_borrow_mut(|widths| *widths.entry(label.to_string()).or_insert_with(width))
        + theme::SPECIAL_ICON
        + theme::SPECIAL_GAP
        + (theme::SPECIAL_PADDING + theme::SPECIAL_MARGIN) * 2.0
}

fn draw_match(text: &NSAttributedString, index: usize, x: f64, width: f64, baseline: f64, is_current: bool) {
    if let Some(bounds) = match_frame(text, index, x, width, baseline) {
        colors::found(is_current).setFill();
        rounded(bounds, theme::MATCH_RADIUS).fill();
    }
}

fn draw_difference(
    text: &NSAttributedString,
    index: usize,
    x: f64,
    width: f64,
    baseline: f64,
    is_past: bool,
) {
    let index = first_visible(text, index).unwrap_or(index);
    if let Some(bounds) = match_frame(text, index, x, width, baseline) {
        colors::difference(is_past).setFill();
        rounded(bounds, theme::MATCH_RADIUS).fill();
    }
}

fn first_visible(text: &NSAttributedString, index: usize) -> Option<usize> {
    let mut place = index;
    while place < text.length() {
        let mut run = NSRange::new(place, 0);
        let font = unsafe { text.attribute_atIndex_effectiveRange(NSFontAttributeName, place, &raw mut run) };
        let font = font.and_then(|font| font.downcast::<NSFont>().ok());
        if font.is_some_and(|font| font.pointSize() >= 1.0) {
            return Some(place);
        }
        place = run.end().max(place + 1);
    }
    None
}

fn draw_differences_in_cell(
    text: &NSAttributedString,
    bounds: CGRect,
    ranges: impl Iterator<Item = Range<usize>>,
    is_past: bool,
) {
    for range in ranges {
        for part in parts_in_cell(text, bounds, slice::from_ref(&range)) {
            if part.frame.size.width >= 1.0 {
                let (x, width) = (part.frame.origin.x, part.frame.size.width);
                draw_difference(text, range.start, x, width, part.baseline, is_past);
            }
        }
    }
}

fn joined(a: CGRect, b: CGRect) -> CGRect {
    let left = a.origin.x.min(b.origin.x);
    let top = a.origin.y.min(b.origin.y);
    let right = (a.origin.x + a.size.width).max(b.origin.x + b.size.width);
    let bottom = (a.origin.y + a.size.height).max(b.origin.y + b.size.height);
    rect(left, top, right - left, bottom - top)
}

fn match_frame(text: &NSAttributedString, index: usize, x: f64, width: f64, baseline: f64) -> Option<CGRect> {
    let font = unsafe { text.attribute_atIndex_effectiveRange(NSFontAttributeName, index, null_mut()) };
    let font = font?.downcast::<NSFont>().ok()?;
    let padding = theme::MATCH_PADDING;
    let height = font.ascender() - font.descender();
    Some(rect(
        x - padding,
        baseline - font.ascender(),
        width + padding * 2.0,
        height,
    ))
}

fn draw_matches_in_cell(text: &NSAttributedString, bounds: CGRect, found: &[(Range<usize>, bool)]) {
    for (range, is_current) in found {
        for part in parts_in_cell(text, bounds, slice::from_ref(range)) {
            if part.frame.size.width >= 1.0 {
                let (x, width) = (part.frame.origin.x, part.frame.size.width);
                draw_match(text, range.start, x, width, part.baseline, *is_current);
            }
        }
    }
}

struct CellLayout {
    _storage: Retained<NSTextStorage>,
    manager: Retained<NSLayoutManager>,
    container: Retained<NSTextContainer>,
}

impl CellLayout {
    fn new(text: &NSAttributedString, width: f64) -> Self {
        let storage = NSTextStorage::new();
        storage.setAttributedString(text);
        let manager = NSLayoutManager::new();
        let size = CGSize::new(width, f64::MAX);
        let container = NSTextContainer::initWithSize(NSTextContainer::alloc(), size);
        container.setLineFragmentPadding(0.0);
        manager.addTextContainer(&container);
        storage.addLayoutManager(&manager);
        Self {
            _storage: storage,
            manager,
            container,
        }
    }
}

pub fn index_in_cell(text: &NSAttributedString, bounds: CGRect, point: CGPoint) -> usize {
    if text.length() == 0 {
        return 0;
    }
    let layout = CellLayout::new(text, bounds.size.width);
    let point = CGPoint::new(point.x - bounds.origin.x, point.y - bounds.origin.y);
    let mut share = 0.0;
    let index = unsafe {
        layout
            .manager
            .characterIndexForPoint_inTextContainer_fractionOfDistanceBetweenInsertionPoints(
                point,
                &layout.container,
                &mut share,
            )
    };
    if index >= text.length() {
        return text.length();
    }
    let letter = text.string().rangeOfComposedCharacterSequenceAtIndex(index);
    if share > 0.5 {
        letter.end()
    } else {
        letter.location
    }
}

pub struct CellPart {
    pub frame: CGRect,
    baseline: f64,
}

pub fn parts_in_cell(text: &NSAttributedString, bounds: CGRect, ranges: &[Range<usize>]) -> Vec<CellPart> {
    let mut parts = Vec::new();
    if ranges.is_empty() {
        return parts;
    }
    let layout = CellLayout::new(text, bounds.size.width);
    let (manager, container) = (&layout.manager, &layout.container);
    for range in ranges {
        let glyphs = unsafe {
            manager.glyphRangeForCharacterRange_actualCharacterRange(range.clone().into(), null_mut())
        };
        let mut glyph = glyphs.location;
        while glyph < glyphs.end() {
            let mut line = NSRange::new(0, 0);
            let frame = unsafe { manager.lineFragmentRectForGlyphAtIndex_effectiveRange(glyph, &mut line) };
            let part = NSRange::new(glyph, glyphs.end().min(line.end()).max(glyph + 1) - glyph);
            let mut place = manager.boundingRectForGlyphRange_inTextContainer(part, container);
            let baseline = bounds.origin.y + frame.origin.y + manager.locationForGlyphAtIndex(glyph).y;
            place.origin.x += bounds.origin.x;
            place.origin.y += bounds.origin.y;
            parts.push(CellPart {
                frame: place,
                baseline,
            });
            glyph = part.end();
        }
    }
    parts
}

pub fn letters_bottom(line: &NSTextLineFragment, kind: &LineKind) -> f64 {
    let own = line.glyphOrigin().y;
    let height = line.typographicBounds().size.height;
    match kind {
        LineKind::Text | LineKind::Blank | LineKind::Code => own.min(height - theme::TEXT_DESCENT),
        LineKind::Table if height == theme::TABLE_LINE => own.min(height - theme::TEXT_DESCENT),
        _ => own,
    }
}

fn baseline(line: &NSTextLineFragment, point: CGPoint) -> f64 {
    point.y + line.typographicBounds().origin.y + line.glyphOrigin().y
}

fn draw_quote_bars(look: &Look, column: f64, letters: f64, line: Range<f64>) {
    NSColor::tertiaryLabelColor().setFill();
    for (index, nesting) in look.nesting.iter().enumerate() {
        if *nesting != Nesting::Quote {
            continue;
        }
        let x = column + theme::indent(&look.nesting[..index]);
        let radius = theme::QUOTE_BAR / 2.0;
        let mut end = line.end;
        NSGraphicsContext::saveGraphicsState_class();
        NSBezierPath::clipRect(rect(x, line.start, theme::QUOTE_BAR, line.end - line.start));
        let start = if index < look.joined_above {
            line.start - theme::QUOTE_BAR
        } else {
            letters + theme::QUOTE_BAR_INSET
        };
        if index < look.joined_below {
            end += theme::QUOTE_BAR;
        }
        rounded(rect(x, start, theme::QUOTE_BAR, end - start), radius).fill();
        NSGraphicsContext::restoreGraphicsState_class();
    }
}

fn draw_card(look: &Look, bounds: CGRect) {
    let radius = theme::CARD_RADIUS;
    let mut shape = bounds;
    if !look.first {
        shape.origin.y -= radius;
        shape.size.height += radius;
    }
    if !look.last {
        shape.size.height += radius;
    }
    NSGraphicsContext::saveGraphicsState_class();
    NSBezierPath::clipRect(bounds);
    NSColor::quaternarySystemFillColor().setFill();
    rounded(shape, radius).fill();
    NSGraphicsContext::restoreGraphicsState_class();
}

fn draw_image(image: &NSImage, bounds: CGRect) {
    NSGraphicsContext::saveGraphicsState_class();
    rounded(bounds, theme::IMAGE_RADIUS).addClip();
    draw_scaled(image, bounds);
    NSGraphicsContext::restoreGraphicsState_class();
}

pub fn draw_scaled(image: &NSImage, bounds: CGRect) {
    unsafe {
        image.drawInRect_fromRect_operation_fraction_respectFlipped_hints(
            bounds,
            CGRect::ZERO,
            NSCompositingOperation::SourceOver,
            1.0,
            true,
            None,
        )
    };
}

fn draw_checkbox(left: f64, middle: f64, checked: bool) {
    let size = theme::CHECKBOX_SIZE;
    let x = left - theme::CHECKBOX_OFFSET;
    let y = middle - size / 2.0;
    if !checked {
        NSColor::tertiaryLabelColor().setStroke();
        rounded(rect(x + 0.5, y + 0.5, size - 1.0, size - 1.0), 3.5).stroke();
        return;
    }
    NSColor::controlAccentColor().setFill();
    rounded(rect(x, y, size, size), 4.0).fill();
    let check = NSBezierPath::bezierPath();
    check.moveToPoint(CGPoint::new(x + 3.5, y + 7.5));
    check.lineToPoint(CGPoint::new(x + 6.0, y + 10.0));
    check.lineToPoint(CGPoint::new(x + 10.5, y + 4.5));
    check.setLineWidth(1.5);
    check.setLineCapStyle(NSLineCapStyle::Round);
    check.setLineJoinStyle(NSLineJoinStyle::Round);
    NSColor::whiteColor().setStroke();
    check.stroke();
}

fn middle_of(top: f64, bottom: f64) -> f64 {
    ((top + bottom) / 2.0).floor()
}

fn rounded(bounds: CGRect, radius: f64) -> Retained<NSBezierPath> {
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(bounds, radius, radius)
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> CGRect {
    CGRect::new(CGPoint::new(x, y), CGSize::new(width, height))
}
