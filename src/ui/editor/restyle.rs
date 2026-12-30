use std::ops::Range;

use objc2::{DefinedClass, msg_send, runtime::AnyObject, sel};
use objc2_app_kit::NSTextInputClient;
use objc2_foundation::{NSInteger, NSRange};

use super::{BOM, Editor, State};
use crate::core::{
    files, lines,
    markdown::{self, Block},
    style::StyledLine,
};
use crate::ui::styler::Styler;

pub(super) const LARGE_CUT: NSInteger = 2_000;

impl Editor {
    pub(super) fn follow_selection(&self) {
        if self.ivars().is_dragging.get() {
            return;
        }
        let selection = self.selectedRange();
        if self.is_editing() && selection.length == 0 {
            self.move_caret(Some(selection.location));
        } else {
            self.restyle_changes();
        }
    }

    pub(super) fn restyle_changes(&self) {
        if self.hasMarkedText() || !self.ivars().stale.get() {
            return;
        }
        let Ok(mut state) = self.ivars().state.try_borrow_mut() else {
            self.refresh_later();
            return;
        };
        self.fit_far_tables_in(&mut state);
        self.ivars().stale.set(false);
        let text = self.text(NSRange::new(0, self.string().length()));
        let bom = BOM.repeat(self.ivars().boms.get());
        let mark = files::fingerprint(&format!("{bom}{text}"));
        let is_marked = self.ivars().text_mark.replace(mark) == mark;
        let blocks = markdown::parse_as(&text, self.ivars().format.get());
        state.newline = lines::newline_of(&text);
        let is_editing = self.is_editing();
        let caret = if is_editing {
            Some(self.selectedRange().end())
        } else {
            state.caret
        };

        let (unchanged, tail) = shared_blocks(&state.blocks, &blocks);
        let old_caret = state.caret.and_then(|caret| block_at(&state.blocks, caret));
        let new_caret = caret.and_then(|caret| block_at(&blocks, caret));
        let touched = [
            old_caret.map(|index| (index, state.blocks.len())),
            new_caret.map(|index| (index, blocks.len())),
        ];
        let (mut head, mut rest) = (unchanged, tail);
        let changed = self.ivars().changed.take();
        let edited = changed.map_or([None, None], |(start, end)| {
            [start, end].map(|place| Some((block_at(&blocks, place)?, blocks.len())))
        });
        for (index, len) in touched.into_iter().chain(edited).flatten() {
            head = head.min(index);
            rest = rest.min(len - index - 1);
        }
        let old_range = head..state.blocks.len() - rest;
        let new_range = head..blocks.len() - rest;

        let end = |blocks: &[Block]| blocks.last().map_or(0, |block| block.start + block.len);
        let is_shorter = end(&blocks) + LARGE_CUT.unsigned_abs() < end(&state.blocks);
        let old = state.style_all(old_range);
        state.blocks = blocks;
        state.caret = caret;
        state.edited |= is_editing;
        let new = state.style_all(new_range);
        let prefix = old.iter().zip(&new).take_while(|(a, b)| a.looks_like(b)).count();
        let limit = old.len().min(new.len()) - prefix;
        let suffix = old
            .iter()
            .rev()
            .zip(new.iter().rev())
            .take(limit)
            .take_while(|(a, b)| a.looks_like(b))
            .count();
        let is_edited = |line: &StyledLine| {
            changed.is_some_and(|(start, end)| line.start <= end && start <= line.start + line.len)
        };
        let first = new.iter().position(is_edited).unwrap_or(prefix).min(prefix);
        let last = new.iter().rposition(is_edited).map_or(0, |index| index + 1);
        let last = last.max(new.len() - suffix);
        self.apply(&mut state, &new[first..last]);
        drop(state);
        if is_shorter && let Some(layout) = self.own_layout() {
            layout.distrust_heights();
        }
        self.settle();
        if !is_marked && let Some(call) = self.ivars().on_edited.get() {
            call();
        }
    }

    pub(super) fn move_caret(&self, caret: Option<usize>) {
        if self.hasMarkedText() {
            return;
        }
        self.restyle_changes();
        let Ok(mut state) = self.ivars().state.try_borrow_mut() else {
            self.refresh_later();
            return;
        };
        if state.caret == caret {
            return;
        }
        let mut touched: Vec<usize> = [state.caret, caret]
            .into_iter()
            .flatten()
            .filter_map(|caret| block_at(&state.blocks, caret))
            .collect();
        touched.dedup();
        let style = |state: &State| -> Vec<StyledLine> {
            touched
                .iter()
                .flat_map(|&index| state.style(&state.blocks[index]))
                .collect()
        };
        let old = style(&state);
        state.caret = caret;
        state.edited = false;
        let new: Vec<StyledLine> = style(&state)
            .into_iter()
            .zip(&old)
            .filter(|(new, old)| !new.looks_like(old))
            .map(|(new, _)| new)
            .collect();
        self.apply(&mut state, &new);
        drop(state);
        self.settle();
    }

    pub(super) fn refresh_later(&self) {
        let _: () = unsafe {
            msg_send![self, performSelector: sel!(refresh), withObject: None::<&AnyObject>, afterDelay: 0.0f64]
        };
    }

    fn settle(&self) {
        self.style_empty_last_line();
        self.resize_column(self.column());
    }

    fn style_empty_last_line(&self) {
        let text = self.string();
        let length = text.length();
        let is_empty = length == 0 || matches!(text.characterAtIndex(length - 1), 0x0A | 0x0D | 0x2029);
        if is_empty && (!self.isEditable() || self.selectedRange().location == length) {
            unsafe { self.setTypingAttributes(&Styler::typing_attributes()) };
        }
    }

    fn apply(&self, state: &mut State, lines: &[StyledLine]) {
        if lines.is_empty() {
            return;
        }
        let anchor = self.anchor();
        self.set_styles(state, lines);
        if let Some(anchor) = anchor {
            self.restore(&anchor);
        }
    }

    pub(super) fn set_styles(&self, state: &mut State, lines: &[StyledLine]) {
        let Some(storage) = (unsafe { self.textStorage() }).filter(|_| !lines.is_empty()) else {
            return;
        };
        storage.beginEditing();
        for line in lines {
            state.styler.apply(&storage, line);
        }
        storage.endEditing();
        self.prepare_hints_later();
        state.styler.finish();
    }
}

impl State {
    pub(super) fn style(&self, block: &Block) -> Vec<StyledLine> {
        let local = self
            .caret
            .and_then(|caret| caret.checked_sub(block.start))
            .filter(|&caret| caret <= block.len);
        let mut lines = self.styler.style(block, local, self.edited);
        for line in &mut lines {
            line.start += block.start;
        }
        lines
    }

    fn style_all(&self, blocks: Range<usize>) -> Vec<StyledLine> {
        self.blocks[blocks]
            .iter()
            .flat_map(|block| self.style(block))
            .collect()
    }
}

fn shared_blocks(old: &[Block], new: &[Block]) -> (usize, usize) {
    let same = |(a, b): &(&Block, &Block)| {
        a.fingerprint == b.fingerprint && a.spans == b.spans && a.lines == b.lines
    };
    let prefix = old.iter().zip(new).take_while(same).count();
    let limit = old.len().min(new.len()) - prefix;
    let suffix = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take(limit)
        .take_while(same)
        .count();
    (prefix, suffix)
}

pub(super) fn block_at(blocks: &[Block], position: usize) -> Option<usize> {
    blocks
        .partition_point(|block| block.start <= position)
        .checked_sub(1)
}
