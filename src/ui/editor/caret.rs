use objc2::runtime::ProtocolObject;
use objc2_app_kit::{
    NSSelectionAffinity, NSTextInputClient, NSTextInsertionIndicator, NSTextLocation,
    NSTextSelectionDataSource,
};
use objc2_foundation::{NSInteger, NSPoint, NSRect, NSSize, NSUInteger};

use super::Editor;
use crate::core::{lines::LineKind, style::Face};
use crate::ui::{
    fragment::Fragment,
    layout::{edge, has_right_to_left},
    styler,
};

const HIDDEN_CARET: f64 = -1000.0;

impl Editor {
    pub(super) fn fit_caret(&self) {
        for view in self.subviews() {
            if let Ok(caret) = view.downcast::<NSTextInsertionIndicator>() {
                let frame = caret.frame();
                let place = self.caret_place(frame);
                let fitted = self.fitted_caret(place).unwrap_or(place);
                if fitted != frame {
                    caret.setFrame(fitted);
                }
            }
        }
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
                Some((frame, line, index))
            });
        let Some((frame, line, index)) = line else {
            return caret;
        };
        let origin = self.textContainerOrigin();
        let bounds = line.typographicBounds();
        let x = if has_right_to_left(&line.attributedString().string()) {
            caret.origin.x
        } else {
            origin.x + frame.origin.x + bounds.origin.x + edge(&line, index)
        };
        let y = origin.y + frame.origin.y + bounds.origin.y;
        NSRect::new(
            NSPoint::new(x, y),
            NSSize::new(caret.size.width, bounds.size.height),
        )
    }

    pub fn fitted_caret(&self, caret: NSRect) -> Option<NSRect> {
        let origin = self.textContainerOrigin();
        let middle = caret.origin.y + caret.size.height / 2.0 - origin.y;
        let point = NSPoint::new(caret.origin.x - origin.x, middle);
        let fragment = self.textLayoutManager()?.textLayoutFragmentForPosition(point)?;
        let top = fragment.layoutFragmentFrame().origin.y;
        let fragment = fragment.downcast::<Fragment>().ok()?;
        let lines = fragment.lines()?;
        let line = lines
            .iter()
            .filter(|line| top + line.typographicBounds().origin.y <= middle)
            .last()?;
        let is_extra = line.characterRange().length == 0;
        let decoration = fragment.decoration();
        let in_gap = !is_extra
            && decoration.as_ref().is_some_and(|decoration| {
                let look = &decoration.details().look;
                look.kind == LineKind::Blank && !look.revealed
            });
        let face = match decoration {
            Some(decoration) if !is_extra => decoration.details().look.face(),
            _ => Face::Body,
        };
        let (ascender, descender) = styler::font_metrics(face);
        let baseline = origin.y + top + line.typographicBounds().origin.y + line.glyphOrigin().y;
        let line_top = origin.y + top + line.typographicBounds().origin.y;
        let y = if in_gap { line_top } else { baseline - ascender }.round();
        let height = (ascender - descender).round();
        Some(NSRect::new(
            NSPoint::new(caret.origin.x, y),
            NSSize::new(caret.size.width, height),
        ))
    }
}
