use std::{cell::Cell, ops::ControlFlow, ptr::NonNull};

use block2::RcBlock;
use objc2::{AnyThread, DefinedClass, runtime::Bool};
use objc2_app_kit::{
    NSTextLayoutFragment, NSTextLayoutFragmentEnumerationOptions, NSTextRange, NSTextSelectionDataSource,
};
use objc2_foundation::NSInteger;

use super::{Anchor, Editor, State};
use crate::core::{
    gauge::{self, Gauge},
    lines::{Line, LineKind},
    style::Face,
    table::RowKind,
};
use crate::ui::{scroll::Scroll, theme};

const LETTER_SHARE: f64 = 0.48;

impl Editor {
    pub(in crate::ui) fn show_share(&self) {
        let scroll = self
            .enclosingScrollView()
            .and_then(|scroll| scroll.downcast::<Scroll>().ok());
        let Some(scroll) = scroll else {
            return;
        };
        if let (Some(bar), Some((share, seen))) = (scroll.bar(), self.shown_share()) {
            bar.show(share, seen);
        }
    }

    fn shown_share(&self) -> Option<(f64, f64)> {
        let bounds = self.enclosingScrollView()?.contentView().bounds();
        let inset = self.textContainerOrigin().y;
        let (top, height) = (bounds.origin.y, bounds.size.height);
        let first = self.laid_out_at(top - inset)?;
        let last = self.laid_out_at(top + height - inset)?;
        self.with_gauge(|gauge| {
            let whole = gauge.total() + inset * 2.0;
            let above = top.clamp(0.0, inset) + gauge.height_at(first.0, first.1);
            let is_end = top + height >= self.frame().size.height - 1.0;
            let below = match is_end {
                true => 0.0,
                false => gauge.total() - gauge.height_at(last.0, last.1) + inset,
            };
            let hidden = above + below;
            let share = if hidden > 0.0 { above / hidden } else { 0.0 };
            (share, (height / whole.max(1.0)).min(1.0))
        })
    }

    fn laid_out_at(&self, y: f64) -> Option<(usize, f64)> {
        let manager = self.textLayoutManager()?;
        let seen = manager.textViewportLayoutController().viewportRange()?;
        let document = manager.documentRange().location();
        let end = manager.offsetFromLocation_toLocation(&document, &seen.endLocation());
        let is_whole = usize::try_from(end).is_ok_and(|end| end >= self.string().length());
        let found = Cell::new(None);
        let look = |fragment: &NSTextLayoutFragment| {
            let frame = fragment.layoutFragmentFrame();
            let place =
                manager.offsetFromLocation_toLocation(&document, &fragment.rangeInElement().location());
            let inside = (y - frame.origin.y) / frame.size.height.max(1.0);
            let is_first = found.get().is_none();
            if place >= end {
                if !is_whole {
                    found.set(None);
                }
                return ControlFlow::Break(());
            }
            if inside < 0.0 && is_first && place > 0 {
                return ControlFlow::Break(());
            }
            if inside >= 0.0 || is_first {
                found.set(Some((
                    usize::try_from(place).unwrap_or(0),
                    inside.clamp(0.0, 1.0),
                )));
            }
            if inside < 1.0 && found.get().is_some() {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        let block = RcBlock::new(|fragment: NonNull<NSTextLayoutFragment>| {
            Bool::new(look(unsafe { fragment.as_ref() }).is_continue())
        });
        manager.enumerateTextLayoutFragmentsFromLocation_options_usingBlock(
            Some(&seen.location()),
            NSTextLayoutFragmentEnumerationOptions::empty(),
            &block,
        );
        found.get()
    }

    pub fn go_to_share(&self, share: f64) {
        let Some(scroll) = self.enclosingScrollView() else {
            return;
        };
        let inset = self.textContainerOrigin().y;
        let height = scroll.contentView().bounds().size.height;
        let place = self.with_gauge(|gauge| {
            if share >= 1.0 {
                return Some(gauge.place_at(gauge.total()));
            }
            let above = share * (gauge.total() + inset * 2.0 - height).max(0.0);
            (above > inset).then(|| gauge.place_at(above - inset))
        });
        match place.flatten() {
            None => self.scroll_to_top(),
            Some((line, inside)) => self.bring_inside(line, inside),
        }
    }

    fn bring_inside(&self, line: usize, share: f64) {
        let Some(height) = self.height_of_line(line) else {
            return;
        };
        self.restore(&Anchor {
            location: line as NSInteger,
            offset: self.textContainerOrigin().y + height * share,
            image_height: None,
        });
    }

    fn height_of_line(&self, line: usize) -> Option<f64> {
        let manager = self.textLayoutManager()?;
        let document = manager.documentRange().location();
        let location = manager.locationFromLocation_withOffset(&document, line as NSInteger)?;
        let range = NSTextRange::initWithLocation(NSTextRange::alloc(), &location);
        manager.ensureLayoutForRange(&range);
        let fragment = manager.textLayoutFragmentForLocation(&location)?;
        Some(fragment.layoutFragmentFrame().size.height)
    }

    fn with_gauge<T>(&self, read: impl FnOnce(&Gauge) -> T) -> Option<T> {
        let state = self.ivars().state.try_borrow().ok()?;
        let key = (self.text_mark(), state.styler.column());
        let mut known = self.ivars().gauge.borrow_mut();
        if known.as_ref().is_none_or(|(known, _)| *known != key) {
            *known = Some((key, state.gauge()));
        }
        known.as_ref().map(|(_, gauge)| read(gauge))
    }
}

impl State {
    fn gauge(&self) -> Gauge {
        let mut gauge = Gauge::default();
        for block in &self.blocks {
            let is_fenced = block.lines.iter().any(|line| line.kind == LineKind::Fence);
            let mut hidden = vec![0; block.lines.len()];
            for span in &block.spans {
                let line = block
                    .lines
                    .partition_point(|line| line.range.start <= span.range.start);
                hidden[line.max(1) - 1] += span.range.len().saturating_sub(span.content.len());
            }
            for (line, hidden) in block.lines.iter().zip(hidden) {
                gauge.add(
                    block.start + line.range.start,
                    self.usual_height(line, hidden, is_fenced),
                );
            }
        }
        gauge
    }

    fn usual_height(&self, line: &Line, hidden: usize, is_fenced: bool) -> f64 {
        let room = self.styler.column() - theme::indent(&line.nesting);
        let above = theme::gap(line.gap);
        let height = match line.is_open {
            true => theme::line_height(&LineKind::Text),
            false => theme::line_height(&line.kind),
        };
        let letters = (line.range.end - line.prefix.end).saturating_sub(hidden + 1);
        let is_row = |kind: RowKind| line.row.as_ref().is_some_and(|row| row.kind == kind);
        if is_row(RowKind::Delimiter) {
            return theme::TABLE_RULE;
        }
        match &line.kind {
            LineKind::Image(source) => {
                let picture = self.styler.picture_height(source, room);
                above + picture.unwrap_or(height)
            }
            LineKind::Blank | LineKind::Fence | LineKind::Rule | LineKind::Underline => above + height,
            LineKind::Table => {
                let padding = theme::TABLE_ABOVE + theme::TABLE_BELOW;
                above + padding + height * gauge::rows(letters, height * LETTER_SHARE * 0.66, room)
            }
            LineKind::Code => {
                let edges = [line.first, line.last].into_iter().filter(|edge| *edge).count();
                let edge = if is_fenced {
                    0.0
                } else {
                    theme::INDENTED_CARD_PADDING
                };
                let card = theme::CARD_PADDING * 2.0;
                above + edge * edges as f64 + height * gauge::rows(letters, 8.5, room - card)
            }
            kind => {
                let face = match kind {
                    LineKind::Heading(level) => Face::Heading(*level),
                    _ => Face::Body,
                };
                let letter = theme::font_size(face) * LETTER_SHARE;
                above + height * gauge::rows(letters, letter, room)
            }
        }
    }
}
