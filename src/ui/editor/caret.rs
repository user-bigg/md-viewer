use objc2::runtime::ProtocolObject;
use objc2_app_kit::{
    NSSelectionAffinity, NSTextInputClient, NSTextInsertionIndicator, NSTextLineFragment, NSTextLocation,
    NSTextSelectionDataSource,
};
use objc2_foundation::{NSArray, NSInteger, NSPoint, NSRect, NSSize, NSUInteger};

use super::Editor;
use crate::core::{lines::LineKind, style::Face};
use crate::ui::{
    fragment::{Fragment, letters_bottom},
    layout::{edge, has_right_to_left},
    styler, theme,
};

const HIDDEN_CARET: f64 = -1000.0;

impl Editor {
    pub(super) fn fit_caret(&self) {
        for view in self.subviews() {
            if let Ok(caret) = view.downcast::<NSTextInsertionIndicator>() {
                let frame = caret.frame();
                let fitted = self.caret_frame(frame);
                if fitted != frame {
                    caret.setFrame(fitted);
                }
            }
        }
    }

    pub fn caret_frame(&self, caret: NSRect) -> NSRect {
        let place = self.caret_place(caret);
        self.fitted_caret(place).unwrap_or(place)
    }

    fn caret_place(&self, caret: NSRect) -> NSRect {
        let hidden = NSRect::new(NSPoint::new(caret.origin.x, HIDDEN_CARET), caret.size);
        let Some(manager) = self.textLayoutManager() else {
            return caret;
        };
        let document = manager.documentRange().location();
        let offset = |location: &ProtocolObject<dyn NSTextLocation>| {
            manager.offsetFromLocation_toLocation(&document, location) as NSUInteger
        };
        let caret_offset = self.selectedRange().location;
        let Some(visible) = manager.textViewportLayoutController().viewportRange() else {
            return hidden;
        };
        if !(offset(&visible.location())..=offset(&visible.endLocation())).contains(&caret_offset) {
            return hidden;
        }
        let is_last = caret_offset == self.string().length() && caret_offset > 0;
        let inside = if is_last { caret_offset - 1 } else { caret_offset };
        let line = manager
            .locationFromLocation_withOffset(&document, inside as NSInteger)
            .and_then(|location| manager.textLayoutFragmentForLocation(&location))
            .and_then(|fragment| {
                let start = offset(&fragment.rangeInElement().location());
                let frame = fragment.layoutFragmentFrame();
                let lines = fragment.downcast::<Fragment>().ok()?.lines()?;
                let index = caret_offset - start;
                let is_upstream = self.selectionAffinity() == NSSelectionAffinity::Upstream;
                let line = lines
                    .iter()
                    .filter(|line| {
                        let first = line.characterRange().location;
                        first < index || first == index && (!is_upstream || index == 0)
                    })
                    .last()?;
                let top = line_top(&lines, &line);
                Some((frame, line, index, top))
            });
        let Some((frame, line, index, top)) = line else {
            return caret;
        };
        let origin = self.textContainerOrigin();
        let bounds = line.typographicBounds();
        let x = if has_right_to_left(&line.attributedString().string()) {
            caret.origin.x
        } else {
            origin.x + frame.origin.x + bounds.origin.x + edge(&line, index)
        };
        let y = origin.y + frame.origin.y + top;
        NSRect::new(
            NSPoint::new(x, y),
            NSSize::new(caret.size.width, bounds.size.height),
        )
    }

    fn has_room_below(&self, gap: &Fragment) -> bool {
        let frame = gap.layoutFragmentFrame();
        let below = NSPoint::new(frame.origin.x, frame.origin.y + frame.size.height + 1.0);
        let is_last = gap.lines().is_some_and(|lines| lines.len() > 1);
        let next = self
            .textLayoutManager()
            .and_then(|manager| manager.textLayoutFragmentForPosition(below));
        let next = next.and_then(|next| next.downcast::<Fragment>().ok());
        let decoration = next.and_then(|next| next.decoration());
        is_last || decoration.is_some_and(|next| next.details().look.kind == LineKind::Blank)
    }

    pub fn fitted_caret(&self, caret: NSRect) -> Option<NSRect> {
        let origin = self.textContainerOrigin();
        if self.string().length() == 0 {
            let (ascender, descender) = styler::font_metrics(Face::Body);
            return Some(NSRect::new(
                NSPoint::new(
                    caret.origin.x,
                    (origin.y + theme::TEXT_BASELINE - ascender).round(),
                ),
                NSSize::new(caret.size.width, (ascender - descender).round()),
            ));
        }
        let middle = caret.origin.y + caret.size.height / 2.0 - origin.y;
        let point = NSPoint::new(caret.origin.x - origin.x, middle);
        let fragment = self.textLayoutManager()?.textLayoutFragmentForPosition(point)?;
        let top = fragment.layoutFragmentFrame().origin.y;
        let fragment = fragment.downcast::<Fragment>().ok()?;
        let lines = fragment.lines()?;
        let line = lines
            .iter()
            .filter(|line| top + line_top(&lines, line) <= middle)
            .last()?;
        let is_extra = line.characterRange().length == 0;
        let decoration = fragment.decoration();
        let is_gap = !is_extra
            && decoration.as_ref().is_some_and(|decoration| {
                let look = &decoration.details().look;
                look.kind == LineKind::Blank && !look.is_open
            });
        let is_tight = is_gap && !self.has_room_below(&fragment);
        let bottom = match &decoration {
            Some(decoration) if !is_extra => letters_bottom(&line, &decoration.details().look.kind),
            _ => line.glyphOrigin().y,
        };
        let face = match decoration {
            Some(decoration) if !is_extra => decoration.details().look.face(),
            _ => Face::Body,
        };
        let (ascender, descender) = styler::font_metrics(face);
        let line_top = origin.y + top + line_top(&lines, &line);
        let letters = match is_gap {
            true => theme::line_height(&LineKind::Text) - theme::line_height(&LineKind::Blank),
            false => 0.0,
        };
        let baseline = line_top + bottom + letters;
        let y = if is_tight { line_top } else { baseline - ascender }.round();
        let height = (ascender - descender).round();
        Some(NSRect::new(
            NSPoint::new(caret.origin.x, y),
            NSSize::new(caret.size.width, height),
        ))
    }
}

fn line_top(lines: &NSArray<NSTextLineFragment>, line: &NSTextLineFragment) -> f64 {
    let own = line.typographicBounds().origin.y;
    if line.characterRange().length > 0 {
        return own;
    }
    let above = lines.iter().map(|line| line.typographicBounds());
    let above = above.filter(|above| above.origin.y < own).last();
    above.map_or(own, |above| above.origin.y + above.size.height)
}
