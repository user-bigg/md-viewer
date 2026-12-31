use std::{
    cell::RefCell,
    ptr::{NonNull, null_mut},
};

use block2::RcBlock;
use objc2::{
    ClassType, DefinedClass, msg_send,
    runtime::{AnyClass, AnyObject, Bool},
    sel,
};
use objc2_app_kit::{
    NSTextLayoutFragment, NSTextLayoutFragmentEnumerationOptions, NSTextSelectionDataSource, NSToolTipTag,
};
use objc2_foundation::{NSPoint, NSRange, NSRect};

use super::{Editor, meets};
use crate::core::markdown::{self, SpanKind};
use crate::ui::{
    fragment::{self, Fragment},
    theme,
};

const BADGE_HINT: &str = "Invisible character";
const HINT_DELAY: f64 = 0.1;

impl Editor {
    pub fn prepare_hints_later(&self) {
        let none = None::<&AnyObject>;
        unsafe {
            let class: &AnyClass = Self::class();
            let _: () = msg_send![
                class,
                cancelPreviousPerformRequestsWithTarget: self,
                selector: sel!(prepareHints),
                object: none
            ];
            let _: () = msg_send![self, performSelector: sel!(prepareHints), withObject: none, afterDelay: HINT_DELAY];
        }
    }

    pub fn hint_of(&self, tag: NSToolTipTag) -> Option<String> {
        let index = self.ivars().hints.borrow().iter().position(|hint| *hint == tag)?;
        self.ivars()
            .hinted
            .borrow()
            .get(index)
            .map(|(_, text)| text.clone())
    }

    pub fn hinted_areas(&self) -> Vec<(NSRect, String)> {
        self.ivars().hinted.borrow().clone()
    }

    pub(super) fn prepare_hints(&self) {
        if self.ivars().stale.get() {
            return;
        }
        self.run_films();
        let badges = self.shown_hints();
        if *self.ivars().hinted.borrow() == badges {
            return;
        }
        for tag in self.ivars().hints.take() {
            self.removeToolTip(tag);
        }
        let add = |(bounds, _): &(NSRect, String)| unsafe {
            self.addToolTipRect_owner_userData(*bounds, self, null_mut())
        };
        let tags = badges.iter().map(add).collect();
        self.ivars().hints.replace(tags);
        self.ivars().hinted.replace(badges);
    }

    fn image_hint(&self, line: &Fragment, start: usize) -> Option<(NSRect, String)> {
        let bounds = self.image_area(line)?;
        let source = self.with_block(start, |block, local| {
            let line = block.lines.iter().find(|line| line.range.contains(&local))?;
            let mut spans = block.spans.iter();
            let image =
                spans.find(|span| span.kind == SpanKind::Image && line.range.contains(&span.range.start))?;
            Some(NSRange::new(
                block.start + image.content.start,
                image.content.len(),
            ))
        })?;
        let text = markdown::plain_description(&self.text(source));
        (!text.trim().is_empty()).then_some((bounds, text))
    }

    pub(super) fn image_area(&self, line: &Fragment) -> Option<NSRect> {
        let bounds = line.image_bounds()?;
        let decoration = line.decoration()?;
        let origin = self.textContainerOrigin();
        let x = origin.x + theme::GUTTER + theme::indent(&decoration.details().look.nesting);
        let y = origin.y + line.layoutFragmentFrame().origin.y + bounds.origin.y;
        Some(NSRect::new(NSPoint::new(x, y), bounds.size))
    }

    fn shown_hints(&self) -> Vec<(NSRect, String)> {
        let mut badges = Vec::new();
        self.for_each_shown(0.0, |line, start| {
            let marks = self.badges_in(line).into_iter();
            badges.extend(marks.map(|bounds| (bounds, BADGE_HINT.to_owned())));
            badges.extend(self.image_hint(line, start));
            let usual = self.usual_shortcut(start);
            let area = usual.and_then(|usual| Some((self.restore_area(line)?, usual.1)));
            badges.extend(area.map(|(bounds, usual)| (bounds, format!("Restore {usual}"))));
        });
        let visible = self.visibleRect();
        badges.retain(|(bounds, _)| meets(*bounds, visible));
        badges
    }

    pub(super) fn for_each_shown(&self, margin: f64, call: impl FnMut(&Fragment, usize)) {
        let Some(manager) = self.textLayoutManager() else {
            return;
        };
        let Some(shown) = manager.textViewportLayoutController().viewportRange() else {
            return;
        };
        let bottom = {
            let visible = self.visibleRect();
            visible.origin.y + visible.size.height + margin - self.textContainerOrigin().y
        };
        let call = RefCell::new(call);
        let visit = RcBlock::new(|fragment: NonNull<NSTextLayoutFragment>| {
            let fragment = unsafe { fragment.as_ref() };
            if fragment.layoutFragmentFrame().origin.y > bottom {
                return Bool::NO;
            }
            if let Some(line) = fragment.downcast_ref::<Fragment>() {
                let start = manager.offsetFromLocation_toLocation(
                    &manager.documentRange().location(),
                    &line.rangeInElement().location(),
                );
                (*call.borrow_mut())(line, start as usize);
            }
            Bool::YES
        });
        let options = NSTextLayoutFragmentEnumerationOptions::empty();
        manager.enumerateTextLayoutFragmentsFromLocation_options_usingBlock(
            Some(&shown.location()),
            options,
            &visit,
        );
    }

    fn badges_in(&self, line: &Fragment) -> Vec<NSRect> {
        let Some(decoration) = line.decoration().filter(|line| line.details().look.has_specials) else {
            return Vec::new();
        };
        let origin = self.textContainerOrigin();
        let frame = line.layoutFragmentFrame();
        let moved = |bounds: NSRect, x: f64| {
            let y = origin.y + frame.origin.y + bounds.origin.y;
            NSRect::new(NSPoint::new(origin.x + x + bounds.origin.x, y), bounds.size)
        };
        let badges = line.badges().into_iter();
        let mut badges: Vec<_> = badges.map(|badge| moved(badge.bounds, frame.origin.x)).collect();
        let details = decoration.details();
        let live = details.look.table.and_then(|table| table.live);
        let left = theme::GUTTER + theme::indent(&details.look.nesting);
        let top = line.drawn_top();
        for (column, cell) in details.row.iter().flat_map(|row| row.cells.iter().enumerate()) {
            if live.is_some_and(|live| live.column == column) {
                continue;
            }
            for mut part in fragment::parts_in_cell(&cell.text, cell.bounds, &cell.badges()) {
                part.frame.origin.y += top;
                badges.push(moved(part.frame, left));
            }
        }
        badges
    }
}
