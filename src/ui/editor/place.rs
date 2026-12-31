use std::ops::Range;

use objc2::{AnyThread, DefinedClass, rc::Retained};
use objc2_app_kit::{NSTextInputClient, NSTextRange, NSTextSelectionDataSource};
use objc2_foundation::{NSEdgeInsets, NSInteger, NSPoint, NSRange, NSRect};

use super::{Anchor, Editor, Mark, Place, ScrollHandler};
use crate::core::markdown;
use crate::ui::{fragment::Fragment, theme};

const RESTORE_ATTEMPTS: usize = 6;
pub(super) const LINE_EDGE: f64 = 2.0;

impl Editor {
    pub(super) fn scroll_to_top(&self) {
        if let Some(scroll) = self.enclosingScrollView() {
            let clip = scroll.contentView();
            clip.scrollToPoint(NSPoint::ZERO);
            scroll.reflectScrolledClipView(&clip);
        }
    }

    pub fn place(&self) -> Place {
        Place {
            top: self.anchor(),
            selection: self.selectedRange(),
            is_editing: self.isEditable(),
        }
    }

    pub fn come_back(&self, place: &Place) {
        self.go_to(&Place {
            is_editing: self.isEditable(),
            ..*place
        });
    }

    pub fn go_to(&self, place: &Place) {
        let length = self.string().length();
        let start = place.selection.location.min(length);
        let end = place.selection.end().min(length);
        self.setEditable(place.is_editing && !self.is_reading());
        self.setSelectedRange(NSRange::new(start, end - start));
        if !self.isEditable() {
            self.move_caret(None);
        }
        if let Some(mut top) = place.top {
            top.location = top.location.min(length as NSInteger);
            self.restore(&top);
        }
    }

    pub fn show_found(&self, range: NSRange) {
        self.move_caret(Some(range.location));
        self.scrollRangeToVisible(range);
    }

    pub fn reveal(&self, place: Range<usize>) {
        let range = self.show_place(place, 0.0);
        self.ivars().shown_place.take();
        self.setSelectedRange(range);
        self.move_caret(Some(range.location));
        self.showFindIndicatorForRange(range);
    }

    pub fn show_place(&self, place: Range<usize>, covered: f64) -> NSRange {
        let length = self.string().length();
        let range = NSRange::new(
            place.start.min(length),
            place.len().min(length - place.start.min(length)),
        );
        self.setSelectedRange(NSRange::new(range.location, 0));
        self.move_caret(Some(range.location));
        *self.ivars().shown_place.borrow_mut() = Some(range.location..range.end());
        self.bring_shown(range.location, covered / self.zoom());
        self.redraw();
        range
    }

    fn bring_shown(&self, location: usize, covered: f64) {
        let (Some(scroll), Some(manager)) = (self.enclosingScrollView(), self.textLayoutManager()) else {
            return;
        };
        manager.textViewportLayoutController().layoutViewport();
        let Some((fragment, found)) = self.shown_bounds() else {
            return;
        };
        let seen = scroll.contentView().bounds();
        let top = found.origin.y - seen.origin.y;
        if top >= covered && top + found.size.height + theme::VERTICAL_INSET <= seen.size.height {
            return;
        }
        let wanted = (seen.size.height * theme::FOUND_SHARE)
            .max(covered)
            .min((seen.size.height - found.size.height).max(0.0));
        self.restore(&Anchor {
            location: location as NSInteger,
            offset: found.origin.y - fragment.layoutFragmentFrame().origin.y - wanted,
            image_height: None,
        });
    }

    pub fn go_to_section(&self, name: &str) -> bool {
        let is_top = name.is_empty() || name.eq_ignore_ascii_case("top");
        let place = markdown::find_section(&self.string().to_string(), name);
        let Some(place) = place.or(is_top.then_some(0)) else {
            return false;
        };
        self.setSelectedRange(NSRange::new(place, 0));
        let above = match place {
            0 => 0.0,
            _ => self.textContainerOrigin().y - theme::SECTION_GAP,
        };
        self.restore(&Anchor {
            location: place as NSInteger,
            offset: above,
            image_height: None,
        });
        true
    }

    pub fn shown_frame(&self) -> Option<NSRect> {
        self.shown_bounds().map(|(_, frame)| frame)
    }

    pub(in crate::ui) fn shown_bounds(&self) -> Option<(Retained<Fragment>, NSRect)> {
        let shown = self.shown_place()?;
        let manager = self.textLayoutManager()?;
        let document = manager.documentRange().location();
        let location = manager.locationFromLocation_withOffset(&document, shown.start as NSInteger)?;
        let range = NSTextRange::initWithLocation(NSTextRange::alloc(), &location);
        manager.ensureLayoutForRange(&range);
        let fragment = manager.textLayoutFragmentForLocation(&location)?;
        let fragment = fragment.downcast::<Fragment>().ok()?;
        let mut bounds = fragment.match_bounds();
        let (origin, place) = (self.textContainerOrigin(), fragment.layoutFragmentFrame().origin);
        bounds.origin.x += origin.x + place.x;
        bounds.origin.y += origin.y + place.y;
        Some((fragment, bounds))
    }

    pub fn shown_place(&self) -> Option<Range<usize>> {
        self.ivars().shown_place.borrow().clone()
    }

    pub fn set_marks(&self, marks: Vec<Mark>) {
        if self.ivars().marks.replace(marks) != *self.ivars().marks.borrow() {
            self.redraw();
        }
    }

    pub fn marks_in(&self, start: usize, length: usize) -> Vec<Mark> {
        let end = start + length;
        let is_last = end >= self.string().length();
        let marks = self.ivars().marks.borrow();
        let is_here = |mark: &&Mark| match mark.is_gone {
            true => mark.range.start == start || is_last && mark.range.start >= end,
            false => mark.range.start < end && mark.range.end > start,
        };
        marks.iter().filter(is_here).cloned().collect()
    }

    pub fn set_differences(&self, ranges: Vec<Range<usize>>, is_past_side: bool) {
        let was_past_side = self.ivars().is_past_side.replace(is_past_side);
        let before = self.ivars().differences.replace(ranges);
        if before != *self.ivars().differences.borrow() || was_past_side != is_past_side {
            self.redraw();
        }
    }

    pub fn is_past_side(&self) -> bool {
        self.ivars().is_past_side.get()
    }

    pub fn differences_in(&self, start: usize, length: usize) -> Vec<Range<usize>> {
        let ranges = self.ivars().differences.borrow();
        let first = ranges.partition_point(|range| range.end <= start);
        ranges[first..]
            .iter()
            .take_while(|range| range.start < start + length)
            .map(|range| range.start.saturating_sub(start)..(range.end - start).min(length))
            .collect()
    }

    pub fn on_scroll(&self, call: Option<ScrollHandler>) {
        self.ivars().on_scroll.replace(call);
    }

    pub fn tell_scroll(&self) {
        let call = self.ivars().on_scroll.borrow().clone();
        if let Some(call) = call {
            call();
        }
    }

    pub fn top_line(&self) -> Option<(usize, f64)> {
        let anchor = self.anchor()?;
        Some((anchor.location.max(0) as usize, anchor.offset))
    }

    pub fn set_top_line(&self, place: usize, offset: f64) {
        self.restore(&Anchor {
            location: place.min(self.string().length()) as NSInteger,
            offset,
            image_height: None,
        });
    }

    pub fn first_shown(&self) -> usize {
        self.shown_range().map_or(0, |range| range.location)
    }

    pub fn bring(&self, place: usize, below: f64) {
        let place = place.min(self.string().length());
        if place == 0 {
            self.scroll_to_top();
            return;
        }
        self.restore(&Anchor {
            location: place as NSInteger,
            offset: self.textContainerOrigin().y - below / self.zoom(),
            image_height: None,
        });
    }

    pub fn bring_exactly(&self, place: usize, below: f64) {
        self.set_top_line(place, self.textContainerOrigin().y - below / self.zoom());
    }

    pub fn distance_from_top(&self, place: usize) -> Option<f64> {
        let line = Anchor {
            location: place.min(self.string().length()) as NSInteger,
            offset: self.textContainerOrigin().y,
            image_height: None,
        };
        let top = self.enclosingScrollView()?.contentView().bounds().origin.y;
        Some((self.line_top(&line)? - top) * self.zoom())
    }

    pub fn make_room_below(&self, room: f64) {
        if let Some(scroll) = self.enclosingScrollView() {
            scroll.setContentInsets(NSEdgeInsets {
                bottom: room,
                ..scroll.contentInsets()
            });
        }
    }

    pub fn forget_shown(&self) {
        if self.ivars().shown_place.take().is_some() {
            self.redraw();
        }
    }

    pub(super) fn scroll_to_line_above(&self, location: usize) {
        let Some(scroll) = self.enclosingScrollView() else {
            return;
        };
        let top = scroll.contentView().bounds().origin.y;
        let line = Anchor {
            location: location as NSInteger,
            offset: self.textContainerOrigin().y - theme::REVEAL_MARGIN,
            image_height: None,
        };
        if self.line_top(&line).is_some_and(|line_top| line_top < top) {
            self.restore(&line);
        }
    }

    fn line_top(&self, anchor: &Anchor) -> Option<f64> {
        let manager = self.textLayoutManager()?;
        let document = manager.documentRange().location();
        let location = manager.locationFromLocation_withOffset(&document, anchor.location)?;
        let fragment = manager.textLayoutFragmentForLocation(&location)?;
        Some(fragment.layoutFragmentFrame().origin.y + anchor.offset)
    }

    pub(super) fn anchor(&self) -> Option<Anchor> {
        let scroll = self.enclosingScrollView()?;
        let top = scroll.contentView().bounds().origin.y;
        let origin = self.textContainerOrigin();
        let manager = self.textLayoutManager()?;
        let point = NSPoint::new(origin.x + theme::GUTTER, (top - origin.y).max(0.0));
        let fragment = manager.textLayoutFragmentForPosition(point)?;
        let start = fragment.rangeInElement().location();
        let document = manager.documentRange().location();
        let frame = fragment.layoutFragmentFrame();
        let decoration = fragment
            .downcast::<Fragment>()
            .ok()
            .and_then(|fragment| fragment.decoration());
        let is_image = decoration.is_some_and(|decoration| decoration.details().image.is_some());
        Some(Anchor {
            location: manager.offsetFromLocation_toLocation(&document, &start),
            offset: top - frame.origin.y,
            image_height: is_image.then_some(frame.size.height),
        })
    }

    pub fn shown_range(&self) -> Option<NSRange> {
        let manager = self.textLayoutManager()?;
        let bounds = self.enclosingScrollView()?.contentView().bounds();
        let top = (bounds.origin.y - self.textContainerOrigin().y).max(0.0);
        let document = manager.documentRange().location();
        let line_at = |y: f64| {
            let line = manager.textLayoutFragmentForPosition(NSPoint::new(theme::GUTTER, y))?;
            let range = line.rangeInElement();
            let start = manager.offsetFromLocation_toLocation(&document, &range.location());
            let end = manager.offsetFromLocation_toLocation(&document, &range.endLocation());
            let above = y - line.layoutFragmentFrame().origin.y;
            let lines = line.downcast::<Fragment>().ok().and_then(|line| line.lines());
            let whole = lines.and_then(|lines| {
                let mut lines = lines.iter();
                let line = lines.find(|line| line.typographicBounds().origin.y >= above - 0.5)?;
                Some(start as usize + line.characterRange().location)
            });
            Some((whole.unwrap_or(end as usize), end as usize))
        };
        let (start, _) = line_at(top)?;
        let covered = self.enclosingScrollView()?.contentInsets().bottom / self.zoom();
        let last = line_at(top + (bounds.size.height - covered).max(0.0));
        let end = last.map(|(_, end)| end).filter(|end| *end >= start);
        let end = end.unwrap_or(self.string().length());
        Some(NSRange::new(start, end.saturating_sub(start)))
    }

    pub(super) fn restore(&self, anchor: &Anchor) {
        let (Some(scroll), Some(manager)) = (self.enclosingScrollView(), self.textLayoutManager()) else {
            return;
        };
        let document = manager.documentRange().location();
        let Some(location) = manager.locationFromLocation_withOffset(&document, anchor.location) else {
            return;
        };
        let clip = scroll.contentView();
        for attempt in 0..RESTORE_ATTEMPTS {
            let range = NSTextRange::initWithLocation(NSTextRange::alloc(), &location);
            manager.ensureLayoutForRange(&range);
            let Some(fragment) = manager.textLayoutFragmentForLocation(&location) else {
                return;
            };
            let frame = fragment.layoutFragmentFrame();
            let inset = self.textContainerOrigin().y;
            let inside = anchor.offset - inset;
            let offset = match anchor.image_height {
                Some(height) if inside > 0.0 => inset + inside * frame.size.height / height,
                _ if inside < frame.size.height => anchor.offset,
                _ => inset + (frame.size.height - LINE_EDGE).max(0.0),
            };
            let highest = -scroll.contentInsets().top / self.zoom();
            let top = (frame.origin.y + offset).max(highest);
            let bounds = clip.bounds();
            let is_in_place = (top - bounds.origin.y).abs() < 0.5;
            if is_in_place && attempt > 0 {
                break;
            }
            if !is_in_place {
                clip.scrollToPoint(NSPoint::new(bounds.origin.x, top));
                scroll.reflectScrolledClipView(&clip);
            }
            manager.textViewportLayoutController().layoutViewport();
        }
        let bounds = clip.bounds();
        let last = clip.constrainBoundsRect(bounds).origin.y;
        if bounds.origin.y > last {
            clip.scrollToPoint(NSPoint::new(bounds.origin.x, last));
            scroll.reflectScrolledClipView(&clip);
            manager.textViewportLayoutController().layoutViewport();
        }
        self.fit_caret();
    }
}
