use std::ops::Range;

use objc2::DefinedClass;
use objc2_foundation::{NSPoint, NSRange, NSSize};

use super::{Anchor, Editor, FarTables, State};
use crate::core::{lines::LineKind, markdown::Block, style::StyledLine};
use crate::ui::{styler, theme};

const NEAR_TEXT: usize = 12_000;
const LETTERS_MEASURED: usize = 4_000;

impl Editor {
    pub(super) fn resize_column(&self, column: f64) {
        if self.ivars().stale.get() {
            return;
        }
        let Ok(mut state) = self.ivars().state.try_borrow_mut() else {
            return;
        };
        if state.styler.column() == column.max(0.0) {
            return;
        }
        let column = column.max(0.0);
        let near = self.near_text();
        if near.is_none() {
            self.fit_far_tables_in(&mut state);
        }
        let old = state.styler.set_column(column);
        let has_image = |block: &&Block| {
            let mut lines = block.lines.iter();
            lines.any(|line| matches!(line.kind, LineKind::Image(_)))
        };
        let mut images: Vec<StyledLine> = state
            .blocks
            .iter()
            .filter(has_image)
            .flat_map(|block| state.style(block))
            .collect();
        images.retain(|line| state.styler.refit(line, old));
        let whole = 0..usize::MAX;
        let inside = near.as_ref().unwrap_or(&whole);
        self.set_styles(&mut state, &images);
        let tables = state.refitted_tables(old, inside, None);
        self.set_styles(&mut state, &tables);
        if let Some(near) = near {
            let mut far = self.ivars().far_tables.borrow_mut();
            far.get_or_insert(FarTables { column: old, near });
        }
    }

    fn near_text(&self) -> Option<Range<usize>> {
        if let Some(far) = &*self.ivars().far_tables.borrow() {
            return Some(far.near.clone());
        }
        let is_moving = self.ivars().is_pulled.get() || self.ivars().resize_anchor.get().is_some();
        let top = self.resize_anchor().filter(|_| is_moving)?.location as usize;
        Some(top.saturating_sub(NEAR_TEXT)..top + NEAR_TEXT)
    }

    pub(super) fn fit_far_tables_in(&self, state: &mut State) {
        if let Some(FarTables { column, near }) = self.ivars().far_tables.take() {
            let lines = state.refitted_tables(column, &(0..usize::MAX), Some(&near));
            self.set_styles(state, &lines);
        }
    }

    pub(super) fn fit_far_tables(&self) {
        if !self.ivars().stale.get()
            && let Ok(mut state) = self.ivars().state.try_borrow_mut()
        {
            self.fit_far_tables_in(&mut state);
        }
    }

    pub fn start_pull(&self) {
        self.ivars().is_pulled.set(true);
    }

    pub fn finish_pull(&self) {
        if self.ivars().is_pulled.replace(false) && self.ivars().resize_anchor.get().is_none() {
            let anchor = self.anchor();
            self.fit_far_tables();
            if let Some(anchor) = anchor {
                self.restore(&anchor);
            }
        }
        self.keep_column_width();
    }

    pub fn resize(&self, change: impl FnOnce()) {
        let anchor = self.resize_anchor();
        change();
        self.fit_width();
        if let Some(anchor) = anchor {
            self.restore(&anchor);
        }
        self.stretch_layers();
    }

    pub(super) fn stretch_layers(&self) {
        let size = self.frame().size;
        for view in self.subviews() {
            let is_layer = view.class().name().to_bytes().starts_with(b"_NSText");
            let frame = view.frame();
            if is_layer && frame.origin.y == 0.0 && frame.size.height < size.height {
                view.setFrameSize(NSSize::new(frame.size.width, size.height));
            }
        }
    }

    pub(super) fn resize_anchor(&self) -> Option<Anchor> {
        self.ivars().resize_anchor.get().or_else(|| self.anchor())
    }

    pub fn zoom(&self) -> f64 {
        self.enclosingScrollView()
            .map_or(1.0, |scroll| scroll.magnification())
    }

    pub fn set_zoom(&self, zoom: f64) {
        let Some(scroll) = self.enclosingScrollView() else {
            return;
        };
        let anchor = self.anchor();
        scroll.setMagnification(zoom);
        self.fit_width();
        if let Some(anchor) = anchor {
            self.restore(&anchor);
        }
    }

    pub(super) fn fit_width(&self) {
        if let Some(scroll) = self.enclosingScrollView() {
            let width = scroll.contentView().bounds().size.width;
            let missing = (theme::NARROW_COLUMN + theme::GUTTER * 2.0 - width) / 2.0;
            let hidden = missing.clamp(0.0, theme::GUTTER - theme::NARROW_GUTTER);
            let width = width + hidden * 2.0;
            let frame = self.frame();
            if (frame.origin.x + hidden).abs() > 0.01 {
                self.setFrameOrigin(NSPoint::new(-hidden, frame.origin.y));
            }
            if (frame.size.width - width).abs() > 0.01 {
                self.setFrameSize(NSSize::new(width, frame.size.height));
            }
        }
        let width = self.frame().size.width;
        let side = ((width - self.column_width()) / 2.0 - theme::GUTTER).max(0.0);
        let inset = NSSize::new(side.floor(), theme::VERTICAL_INSET);
        if self.textContainerInset() != inset {
            self.setTextContainerInset(inset);
        }
        if let Some(container) = unsafe { self.textContainer() } {
            let widest = self.column_width() + theme::GUTTER * 2.0;
            let size = NSSize::new((width - inset.width * 2.0).clamp(1.0, widest), f64::MAX);
            if container.size().width != size.width {
                container.setSize(size);
            }
        }
        self.resize_column(self.column());
        self.prepare_hints_later();
    }

    fn column_width(&self) -> f64 {
        self.ivars().column_width.get().unwrap_or(theme::COLUMN_WIDTH)
    }

    pub fn set_column_width(&self, width: f64) {
        let page = self.frame().size.width;
        let side = ((page - width) / 2.0).round();
        let is_exact = width == theme::COLUMN_WIDTH || width >= theme::FULL_COLUMN;
        let width = match is_exact {
            true => width,
            false => (page - side * 2.0).max(theme::NARROW_COLUMN),
        };
        if self.column_width() != width {
            self.resize(|| self.ivars().column_width.set(Some(width)));
        }
    }

    pub fn is_column_full(&self) -> bool {
        self.column_width() >= theme::FULL_COLUMN
    }

    pub fn widest_column(&self) -> f64 {
        self.frame().size.width - theme::GUTTER * 2.0
    }

    pub fn on_column_change(&self, call: impl Fn(f64) + 'static) {
        let _ = self.ivars().on_column.set(Box::new(call));
    }

    pub fn keep_column_width(&self) {
        if let Some(call) = self.ivars().on_column.get() {
            call(self.column_width());
        }
    }

    pub fn letter_width(&self) -> f64 {
        let mark = self.text_mark();
        if let Some((known, width)) = self.ivars().letter_width.get()
            && known == mark
        {
            return width;
        }
        let length = self.string().length().min(LETTERS_MEASURED);
        let sample = self.text(NSRange::new(0, length));
        let words: String = sample.split_whitespace().collect::<Vec<_>>().join(" ");
        let width = styler::letter_width(&words, self.is_all_code());
        self.ivars().letter_width.set(Some((mark, width)));
        width
    }

    pub fn column(&self) -> f64 {
        let container = unsafe { self.textContainer() };
        container.map_or(0.0, |container| container.size().width - theme::GUTTER * 2.0)
    }
}

impl State {
    fn refitted_tables(
        &mut self,
        old_column: f64,
        inside: &Range<usize>,
        except: Option<&Range<usize>>,
    ) -> Vec<StyledLine> {
        let column = self.styler.column();
        let is_wanted = |block: &&Block| {
            block.start < inside.end
                && inside.start <= block.start + block.len
                && block.lines.iter().any(|line| line.row.is_some())
        };
        let touches = |range: &Range<usize>, line: &StyledLine| {
            line.start < range.end && range.start <= line.start + line.len
        };
        let tables: Vec<usize> = (0..self.blocks.len())
            .filter(|&index| is_wanted(&&self.blocks[index]))
            .collect();
        let style = |state: &Self| -> Vec<StyledLine> {
            let blocks = tables.iter().map(|&index| &state.blocks[index]);
            blocks.flat_map(|block| state.style(block)).collect()
        };
        self.styler.set_column(old_column);
        let before = style(self);
        self.styler.set_column(column);
        let changed = style(self).into_iter().zip(&before);
        changed
            .filter(|(new, old)| !new.looks_like(old))
            .map(|(new, _)| new)
            .filter(|line| touches(inside, line) && !except.is_some_and(|range| touches(range, line)))
            .collect()
    }
}
