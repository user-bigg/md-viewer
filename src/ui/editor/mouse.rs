use std::ops::Range;

use objc2::{DefinedClass, MainThreadOnly, msg_send, rc::Retained};
use objc2_app_kit::{
    NSApplication, NSCursor, NSEvent, NSEventMask, NSEventModifierFlags, NSEventType, NSTextInputClient,
    NSTextLayoutFragment, NSTextSelectionDataSource,
};
use objc2_foundation::{NSInteger, NSPoint, NSRange, NSRect, NSUInteger};

use super::{Editor, Pointer, place::LINE_EDGE, restyle::block_at};
use crate::core::{
    lines::{LineKind, MarkerKind},
    settings::MAKE_DEFAULT,
    table::{self, Direction, RowKind},
};
use crate::ui::{
    fragment::{self, Decoration, Fragment},
    ruler,
    scroll::Scroll,
    strip::Strip,
    tables::DrawnCell,
    theme,
};

const SCROLL_PERIOD: f64 = 0.05;

pub(super) struct Hit {
    pub(super) decoration: Retained<Decoration>,
    pub(super) drawn_top: f64,
    pub(super) location: usize,
    pub(super) point: NSPoint,
}

impl Hit {
    fn is_checkbox(&self) -> bool {
        let look = &self.decoration.details().look;
        let left = theme::GUTTER + theme::indent(&look.nesting);
        let box_x = left - theme::CHECKBOX_OFFSET - 4.0..left - 2.0;
        let top = theme::gap(look.gap);
        let box_y = top..top + theme::line_height(&look.kind);
        matches!(look.marker, Some(MarkerKind::Task(_)))
            && box_x.contains(&self.point.x)
            && box_y.contains(&self.point.y)
    }

    fn is_image(&self) -> bool {
        let details = self.decoration.details();
        let is_source = details.look.revealed && self.point.y < theme::line_height(&LineKind::Text);
        details.image.is_some() && !is_source
    }
}

impl Editor {
    pub(super) fn update_pointer(&self, event: &NSEvent) -> bool {
        let location = match self.window() {
            Some(window) if event.r#type() == NSEventType::FlagsChanged => {
                window.mouseLocationOutsideOfEventStream()
            }
            _ => event.locationInWindow(),
        };
        let scroll = self.enclosingScrollView();
        let scroll = scroll.and_then(|scroll| scroll.downcast::<Scroll>().ok());
        if scroll.is_some_and(|scroll| scroll.ruler().is_some_and(|ruler| ruler.covers_mouse(location))) {
            self.ivars().pointer.set(Pointer::Arrow);
            ruler::cursor().set();
            return true;
        }
        if self.is_under_other_view(location) {
            self.ivars().pointer.set(Pointer::Arrow);
            return true;
        }
        let point = self.convertPoint_fromView(location, None);
        let is_inside = contains(self.visibleRect(), point);
        let is_command = event.modifierFlags().contains(NSEventModifierFlags::Command);
        let opens_links = is_command || self.is_reading();
        let link = self.link_at(point).filter(|_| opens_links && is_inside);
        let hit = self.hit(point).filter(|_| is_inside && !self.is_reading());
        let is_choice = is_inside
            && (self.shortcut_at(point).is_some()
                || self.restore_at(point).is_some()
                || self.is_offer_at(point));
        let pointer = if link.is_some() || is_choice {
            Pointer::Hand
        } else if hit.is_some_and(|hit| hit.is_checkbox() || hit.is_image()) {
            Pointer::Arrow
        } else {
            Pointer::Text
        };

        let previous = self.ivars().pointer.replace(pointer);
        match pointer {
            Pointer::Hand => NSCursor::pointingHandCursor().set(),
            Pointer::Arrow => NSCursor::arrowCursor().set(),
            Pointer::Text if previous != Pointer::Text && is_inside => NSCursor::IBeamCursor().set(),
            Pointer::Text => {}
        }
        pointer != Pointer::Text
    }

    fn is_under_other_view(&self, location: NSPoint) -> bool {
        let page = self.window().and_then(|window| window.contentView());
        let top = page.and_then(|page| page.hitTest(location));
        top.is_some_and(|top| top.downcast_ref::<Strip>().is_some())
    }

    pub fn link_at(&self, point: NSPoint) -> Option<(NSRange, String)> {
        let origin = self.textContainerOrigin();
        let point = NSPoint::new(point.x - origin.x, point.y - origin.y);
        let manager = self.textLayoutManager()?;
        let fragment = self.fragment_at(point)?;
        let frame = fragment.layoutFragmentFrame();
        let start = fragment.rangeInElement().location();
        let document = manager.documentRange().location();
        let start = manager.offsetFromLocation_toLocation(&document, &start) as NSUInteger;
        let local = NSPoint::new(point.x - frame.origin.x, point.y - frame.origin.y);
        let (range, target) = fragment.downcast::<Fragment>().ok()?.link_at(local)?;
        let is_idle = target == MAKE_DEFAULT && !self.ivars().is_form.get();
        (!is_idle).then(|| (NSRange::new(start + range.start, range.len()), target))
    }

    fn drawn_offset(&self, point: NSPoint) -> Option<usize> {
        let hit = self.hit(point)?;
        let details = hit.decoration.details();
        let row = details.row.as_ref()?;
        let x = hit.point.x - theme::GUTTER - theme::indent(&details.look.nesting);
        let is_near =
            |cell: &DrawnCell| x < cell.bounds.origin.x + cell.bounds.size.width + theme::TABLE_GAP / 2.0;
        let column = row.cells.iter().position(is_near).unwrap_or(row.cells.len() - 1);
        let live = details.look.table.and_then(|table| table.live);
        if live.is_some_and(|live| live.column == column) {
            return None;
        }
        let cell = &row.cells[column];
        let place = NSPoint::new(x, hit.point.y - hit.drawn_top);
        let index = fragment::index_in_cell(&cell.text, cell.bounds, place);
        Some(hit.location + cell.source_at(index))
    }

    fn inside_live_cell(&self, point: NSPoint) -> Option<NSPoint> {
        let hit = self.hit(point)?;
        let details = hit.decoration.details();
        let live = details.look.table?.live?;
        let bounds = details.row.as_ref()?.cells[live.column].bounds;
        let origin = self.textContainerOrigin();
        let left = origin.x + theme::GUTTER + theme::indent(&details.look.nesting) + bounds.origin.x;
        let top = point.y - hit.point.y + hit.drawn_top + bounds.origin.y;
        Some(NSPoint::new(
            point.x.clamp(left, left + bounds.size.width),
            point
                .y
                .clamp(top + LINE_EDGE, top + bounds.size.height - LINE_EDGE),
        ))
    }

    fn offset_at(&self, point: NSPoint) -> usize {
        self.drawn_offset(point).unwrap_or_else(|| {
            let point = self.inside_live_cell(point).unwrap_or(point);
            let offset = self.characterIndexForInsertionAtPoint(point);
            match self.cell_at(point) {
                Some(cell) => offset.clamp(cell.start, cell.end),
                None => self.past_closed_prefix(offset),
            }
        })
    }

    fn past_closed_prefix(&self, offset: usize) -> usize {
        let caret = self.ivars().state.try_borrow().ok().and_then(|state| state.caret);
        let start = self.with_block(offset, |block, local| {
            let mut lines = block.lines.iter();
            let line = lines.find(|line| line.prefix.contains(&local))?;
            let is_open = caret
                .and_then(|caret| caret.checked_sub(block.start))
                .is_some_and(|caret| line.prefix.contains(&caret));
            (!is_open).then_some(block.start + line.prefix.end)
        });
        start.unwrap_or(offset)
    }

    fn drag_from_drawn_cell(&self, event: &NSEvent) -> bool {
        let place = |event: &NSEvent| self.convertPoint_fromView(event.locationInWindow(), None);
        let is_drawn = |hit: Hit| hit.decoration.details().row.is_some();
        let Some(window) = self
            .window()
            .filter(|_| self.hit(place(event)).is_some_and(is_drawn))
        else {
            return false;
        };
        let start = self.offset_at(place(event));
        self.setEditable(true);
        window.makeFirstResponder(Some(self));
        self.ivars().is_dragging.set(true);
        let mask = NSEventMask::LeftMouseDragged | NSEventMask::LeftMouseUp | NSEventMask::Periodic;
        let mut last: Option<Retained<NSEvent>> = None;
        NSEvent::startPeriodicEventsAfterDelay_withPeriod(SCROLL_PERIOD, SCROLL_PERIOD);
        while let Some(next) = window.nextEventMatchingMask(mask) {
            match next.r#type() {
                NSEventType::LeftMouseUp => break,
                NSEventType::LeftMouseDragged => last = Some(next),
                _ if last.as_ref().is_none_or(|last| !self.autoscroll(last)) => continue,
                _ => {}
            }
            if let Some(last) = &last {
                self.select_between(start, self.offset_at(place(last)));
            }
        }
        NSEvent::stopPeriodicEvents();
        self.ivars().is_dragging.set(false);
        if last.is_none() || self.selectedRange().length == 0 {
            self.start_editing_at(start);
        } else {
            self.follow_selection();
        }
        true
    }

    fn end_in_drawn_cell(&self, start: usize) -> bool {
        let place = self.released_mouse().filter(|_| self.selectedRange().length > 0);
        let end = place.and_then(|place| self.drawn_offset(place));
        if let Some(end) = end {
            self.select_between(start, end);
        }
        end.is_some()
    }

    fn select_between(&self, start: usize, end: usize) {
        let range = NSRange::from(start.min(end)..start.max(end));
        if self.selectedRange() != range {
            self.setSelectedRange(range);
        }
    }

    pub(super) fn toggle_task_at(&self, point: NSPoint) -> bool {
        self.hit(point)
            .is_some_and(|hit| hit.is_checkbox() && self.toggle_task(hit.location))
    }

    fn cell_at(&self, point: NSPoint) -> Option<Range<usize>> {
        let hit = self.hit(point)?;
        let state = self.ivars().state.try_borrow().ok()?;
        let block = &state.blocks[block_at(&state.blocks, hit.location)?];
        let index = table::row_at(&block.lines, hit.location - block.start)?;
        let row = block.lines[index].row.as_ref()?;
        let styled = state.style(block);
        let x = hit.point.x - theme::GUTTER - theme::indent(&styled[index].look.nesting);
        let ends = &styled[index].column_ends;
        let column = ends.iter().position(|end| x < end + theme::TABLE_GAP / 2.0);
        let last = row.cells.len().checked_sub(1)?;
        let cell = &row.cells[column.unwrap_or(last).min(last)];
        (row.kind != RowKind::Delimiter)
            .then(|| block.start + cell.content.start..block.start + cell.content.end)
    }

    fn stay_in_cell(&self, cell: &Range<usize>, clicks: NSInteger) {
        let selection = self.selectedRange();
        let (mut start, mut end) = (selection.location, selection.end());
        if selection.length > 0 && clicks == 1 {
            let Some(last) = self.released_mouse().and_then(|place| self.cell_at(place)) else {
                return;
            };
            start = start.max(cell.start.min(last.start));
            end = end.min(cell.end.max(last.end)).max(start);
        }
        let is_before = end < cell.start || start < end && end == cell.start;
        let is_after = start > cell.end || start < end && start == cell.end;
        if (is_before || is_after) && (start == end || clicks > 1) {
            start = if is_before { cell.start } else { cell.end };
            end = start;
        }
        if (start, end) != (selection.location, selection.end()) {
            self.setSelectedRange(NSRange::new(start, end - start));
        }
    }

    fn released_mouse(&self) -> Option<NSPoint> {
        let event = NSApplication::sharedApplication(self.mtm()).currentEvent()?;
        let is_release = event.r#type() == NSEventType::LeftMouseUp;
        is_release.then(|| self.convertPoint_fromView(event.locationInWindow(), None))
    }

    fn start_editing_at(&self, location: usize) {
        self.setEditable(true);
        if let Some(window) = self.window() {
            window.makeFirstResponder(Some(self));
        }
        self.move_caret(Some(location));
        self.setSelectedRange(NSRange::new(location, 0));
    }

    fn click_image(&self, point: NSPoint, clicks: NSInteger) -> bool {
        let Some(hit) = self.hit(point).filter(Hit::is_image) else {
            return false;
        };
        if clicks == 2 {
            self.start_editing_at(hit.location);
            self.scroll_to_line_above(hit.location);
        }
        true
    }

    pub(super) fn fragment_at(&self, point: NSPoint) -> Option<Retained<NSTextLayoutFragment>> {
        if self.hasMarkedText() || self.ivars().stale.get() {
            return None;
        }
        self.textLayoutManager()?.textLayoutFragmentForPosition(point)
    }

    pub(super) fn hit(&self, point: NSPoint) -> Option<Hit> {
        let origin = self.textContainerOrigin();
        let point = NSPoint::new(point.x - origin.x, point.y - origin.y);
        let manager = self.textLayoutManager()?;
        let fragment = self.fragment_at(point)?;
        let start = fragment.rangeInElement().location();
        let document = manager.documentRange().location();
        let location = manager.offsetFromLocation_toLocation(&document, &start);
        let frame = fragment.layoutFragmentFrame();
        let line = fragment.downcast::<Fragment>().ok()?;
        let decoration = line.decoration()?;
        let lines = line.lines()?;
        let extra = lines.iter().find(|line| line.characterRange().length == 0);
        let bottom = extra.map_or(frame.size.height, |line| line.typographicBounds().origin.y);
        if point.y >= frame.origin.y + bottom {
            return None;
        }
        Some(Hit {
            decoration,
            drawn_top: line.drawn_top(),
            location: location as NSUInteger,
            point: NSPoint::new(point.x, point.y - frame.origin.y),
        })
    }

    pub(super) fn press_mouse(&self, event: &NSEvent) {
        self.tell_press();
        self.finish_input();
        let point = self.convertPoint_fromView(event.locationInWindow(), None);
        if event.modifierFlags().contains(NSEventModifierFlags::Command)
            && let Some((_, target)) = self.link_at(point)
            && target != MAKE_DEFAULT
        {
            self.open_target(&target);
            return;
        }
        if self.ivars().is_form.get() {
            self.press_form(event, point);
            return;
        }
        if self.is_reading() {
            let _: () = unsafe { msg_send![super(self), mouseDown: event] };
            let is_plain = event.clickCount() == 1 && self.selectedRange().length == 0;
            if let Some((_, target)) = self.link_at(point).filter(|_| is_plain) {
                self.open_target(&target);
            }
            return;
        }
        let plain = !event.modifierFlags().intersects(NSEventModifierFlags::Shift);
        if !plain
            && self.isEditable()
            && let Some(end) = self.drawn_offset(point)
        {
            let selection = self.selectedRange();
            let is_before = end < selection.location;
            self.select_between(
                if is_before {
                    selection.end()
                } else {
                    selection.location
                },
                end,
            );
            return;
        }
        if plain
            && event.clickCount() > 1
            && let Some(place) = self.drawn_offset(point)
        {
            self.start_editing_at(place);
        }
        if plain && (self.toggle_task_at(point) || self.click_image(point, event.clickCount())) {
            return;
        }
        self.setEditable(true);
        if plain && event.clickCount() == 1 && self.drag_from_drawn_cell(event) {
            return;
        }
        let cell = self.cell_at(point).filter(|_| plain);
        let start = self.offset_at(point);
        let _: () = unsafe { msg_send![super(self), mouseDown: event] };
        self.follow_selection();
        if plain && event.clickCount() == 1 && self.end_in_drawn_cell(start) {
            return;
        }
        if let Some(cell) = cell {
            self.stay_in_cell(&cell, event.clickCount());
        }
        self.leave_table_syntax(Direction::Nearest);
    }

    pub(super) fn with_closed_prefixes(&self, act: impl FnOnce()) {
        let layout = self.own_layout();
        let before = layout.as_ref().map(|layout| layout.close_prefixes(true));
        act();
        if let (Some(layout), Some(before)) = (layout, before) {
            layout.close_prefixes(before);
        }
    }
}

pub(super) fn contains(bounds: NSRect, point: NSPoint) -> bool {
    let (min, size) = (bounds.origin, bounds.size);
    (min.x..min.x + size.width).contains(&point.x) && (min.y..min.y + size.height).contains(&point.y)
}
