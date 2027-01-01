use std::ops::Range;

use objc2::{DefinedClass, msg_send, sel};
use objc2_app_kit::NSTextInputClient;
use objc2_foundation::{NSInteger, NSNumber, NSRange, NSString};

use super::{Anchor, BOM, Editor, Place, restyle::block_at};
use crate::core::{
    formats::Format,
    indent::{self, Shift},
    keys::{self, Edit, Key},
    lines::MarkerKind,
    markdown::Block,
    nest, offsets,
};

type ShiftLines = fn(&[Block], &[u16], &Range<usize>, Shift) -> Option<(Edit, Range<usize>)>;

impl Editor {
    pub fn replace_all(&self, source: &str) {
        self.replace_with(source, false);
    }

    pub fn replace_with_undo(&self, source: &str) {
        self.replace_with(source, true);
    }

    fn replace_with(&self, source: &str, can_undo: bool) {
        self.wait_for_keys(None);
        self.finish_input();
        let text = source.trim_start_matches(BOM);
        let boms = self.ivars().boms.replace((source.len() - text.len()) / BOM.len());
        let new: Vec<u16> = text.encode_utf16().collect();
        let old: Vec<u16> = self
            .text(NSRange::new(0, self.string().length()))
            .encode_utf16()
            .collect();
        let (start, tail) = offsets::same_ends(&old, &new);
        let place = self.place();
        let moved = |location: usize| {
            if location >= old.len() - tail {
                location + new.len() - old.len()
            } else {
                location.min(start.max(location.min(new.len() - tail)))
            }
        };
        let inserted = String::from_utf16_lossy(&new[start..new.len() - tail]);
        let range = NSRange::new(start, old.len() - tail - start);
        let can_undo = can_undo && self.change_with_undo(range, &inserted, boms);
        if !can_undo && let Some(storage) = unsafe { self.textStorage() } {
            storage.replaceCharactersInRange_withString(range, &NSString::from_str(&inserted));
        }
        self.ivars().stale.set(true);
        self.restyle_changes();
        if let Some(undo) = self.ivars().undo.get().filter(|_| !can_undo) {
            undo.removeAllActions();
        }
        let selection = moved(place.selection.location)..moved(place.selection.end());
        self.go_to(&Place {
            top: place.top.map(|top| Anchor {
                location: moved(top.location as usize) as NSInteger,
                ..top
            }),
            selection: NSRange::new(
                selection.start,
                selection.end.max(selection.start) - selection.start,
            ),
            ..place
        });
    }

    fn change_with_undo(&self, range: NSRange, text: &str, boms: usize) -> bool {
        let is_reading = self.ivars().is_reading.replace(false);
        self.breakUndoCoalescing();
        let is_changed = self.change_text(range, text);
        if is_changed && boms != self.ivars().boms.get() {
            self.remember_boms(boms);
        }
        self.breakUndoCoalescing();
        self.ivars().is_reading.set(is_reading);
        is_changed
    }

    pub(super) fn remember_boms(&self, boms: usize) {
        if let Some(undo) = self.ivars().undo.get() {
            let boms = NSNumber::new_usize(boms);
            unsafe { undo.registerUndoWithTarget_selector_object(self, sel!(restoreBoms:), Some(&boms)) };
        }
    }

    pub(super) fn insert_own_newline(&self) -> bool {
        let newline = self.ivars().state.borrow().newline;
        let is_own = !newline.is_empty() && newline != "\n" && self.isEditable();
        if is_own {
            unsafe {
                self.insertText_replacementRange(&NSString::from_str(newline), self.selectedRange());
            }
        }
        is_own
    }

    pub fn change_to(&self, source: &str) -> bool {
        self.finish_input();
        let new: Vec<u16> = source.trim_start_matches(BOM).encode_utf16().collect();
        self.change_part(0, self.string().length(), &new)
    }

    pub(super) fn change_part(&self, start: usize, length: usize, new: &[u16]) -> bool {
        let old: Vec<u16> = self.text(NSRange::new(start, length)).encode_utf16().collect();
        let (head, tail) = offsets::same_ends(&old, new);
        if head + tail == old.len() && old.len() == new.len() {
            return true;
        }
        let range = NSRange::new(start + head, old.len() - tail - head);
        let text = String::from_utf16_lossy(&new[head..new.len() - tail]);
        self.change_text(range, &text)
    }

    fn change_text(&self, range: NSRange, text: &str) -> bool {
        let text = NSString::from_str(text);
        let (editable, selection) = (self.isEditable(), self.selectedRange());
        self.ivars().is_marking.set(!editable);
        self.setEditable(true);
        let allowed = self.shouldChangeTextInRange_replacementString(range, Some(&text));
        if allowed {
            if let Some(storage) = unsafe { self.textStorage() } {
                storage.replaceCharactersInRange_withString(range, &text);
            }
            self.didChangeText();
        }
        self.setEditable(editable);
        if !editable && selection.end() <= self.string().length() {
            self.setSelectedRange(selection);
        }
        self.ivars().is_marking.set(false);
        allowed
    }

    pub fn toggle_task(&self, location: usize) -> bool {
        self.finish_input();
        let mark = {
            let state = self.ivars().state.borrow();
            let Some(index) = block_at(&state.blocks, location) else {
                return false;
            };
            let block = &state.blocks[index];
            let local = location - block.start;
            block
                .lines
                .iter()
                .find(|line| line.range.contains(&local))
                .and_then(|line| {
                    let marker = line.marker?;
                    let MarkerKind::Task(checked) = marker.kind else {
                        return None;
                    };
                    let bracket = line.prefix_text.rfind('[')? + 1;
                    Some((block.start + line.prefix.start + bracket, checked))
                })
        };
        let Some((position, checked)) = mark else {
            return false;
        };
        let range = NSRange::new(position, 1);
        if !matches!(self.text(range).as_str(), " " | "x" | "X") {
            return false;
        }
        if self.ivars().is_form.get()
            && let Some(is_changed) = self.choose_theme_at(position)
        {
            return is_changed;
        }
        self.change_text(range, if checked { " " } else { "x" })
    }

    pub(super) fn press(&self, key: Key) -> bool {
        if self.ivars().format.get() != Format::Markdown {
            return false;
        }
        if matches!(key, Key::Enter | Key::ShiftEnter)
            && self.selectedRange().length > 0
            && self.edit_selection(|block, text, selection, newline| {
                keys::break_code(block, text, &selection, newline)
            })
        {
            return true;
        }
        let mut is_replacing = false;
        if matches!(
            key,
            Key::Backspace | Key::Delete | Key::ClearBefore | Key::ClearAfter
        ) {
            if self.clear_selected_cells(false) {
                return true;
            }
        } else {
            let is_kept = !matches!(key, Key::Pipe | Key::Backslash);
            is_replacing = !is_kept && self.selectedRange().length > 0;
            self.drop_selection_in_cell(is_kept);
        }
        if !is_replacing {
            self.settle_in_cell();
        }
        self.edit_block(|block, text, caret, newline| keys::edit(block, text, caret, key, newline))
    }

    pub(super) fn edit_block(&self, change: impl Fn(&Block, &[u16], usize, &str) -> Option<Edit>) -> bool {
        self.selectedRange().length == 0
            && self.edit_selection(|block, text, selection, newline| {
                change(block, text, selection.start, newline)
            })
    }

    pub(super) fn edit_selection(
        &self,
        change: impl Fn(&Block, &[u16], Range<usize>, &str) -> Option<Edit>,
    ) -> bool {
        self.restyle_changes();
        let selection = self.selectedRange();
        if !self.isEditable() || self.hasMarkedText() || self.ivars().format.get() != Format::Markdown {
            return false;
        }
        let edit = {
            let state = self.ivars().state.borrow();
            let Some(index) = block_at(&state.blocks, selection.location) else {
                return false;
            };
            let block = &state.blocks[index];
            let range = NSRange::new(block.start, block.len);
            let text: Vec<u16> = self.text(range).encode_utf16().collect();
            let caret = selection.location - block.start;
            let selected = caret..caret + selection.length;
            change(block, &text, selected, state.newline).map(|edit| Edit {
                range: block.start + edit.range.start..block.start + edit.range.end,
                text: edit.text,
                caret: block.start + edit.caret,
            })
        };
        edit.map(|edit| self.apply_edit(edit)).is_some()
    }

    pub(super) fn shift_code(&self, direction: Shift) -> bool {
        self.shift_with(indent::shift, direction)
    }

    fn shift_with(&self, shift: ShiftLines, direction: Shift) -> bool {
        self.restyle_changes();
        if !self.isEditable() || self.hasMarkedText() || self.ivars().format.get() != Format::Markdown {
            return false;
        }
        let selection = self.selectedRange();
        let text = self.text(NSRange::new(0, self.string().length()));
        let text: Vec<u16> = text.encode_utf16().collect();
        let range = selection.location..selection.end();
        let shifted = shift(&self.ivars().state.borrow().blocks, &text, &range, direction);
        self.apply_shift(shifted)
    }

    pub(super) fn shift_item(&self, direction: Shift) -> bool {
        self.shift_with(nest::shift, direction)
    }

    fn apply_shift(&self, shifted: Option<(Edit, Range<usize>)>) -> bool {
        let Some((edit, selection)) = shifted else {
            return false;
        };
        let is_caret = selection.is_empty();
        self.replace(edit);
        self.setSelectedRange(selection.into());
        if is_caret {
            self.scrollRangeToVisible(self.selectedRange());
        }
        true
    }

    pub(super) fn apply_edit(&self, edit: Edit) {
        let caret = edit.caret;
        self.replace(edit);
        self.scrollRangeToVisible(NSRange::new(caret, 0));
    }

    pub(super) fn replace(&self, edit: Edit) {
        let Edit { range, text, caret } = edit;
        let range = NSRange::from(range);
        let selection = self.selectedRange();
        if selection.length > 0 {
            self.setSelectedRange(NSRange::new(selection.location, 0));
        }
        if range.length > 0 || !text.is_empty() {
            self.breakUndoCoalescing();
            let text = NSString::from_str(&text);
            let _: () = unsafe { msg_send![super(self), insertText: &*text, replacementRange: range] };
            self.breakUndoCoalescing();
        }
        self.setSelectedRange(NSRange::new(caret, 0));
    }

    pub(super) fn line_to_cut(&self) -> Option<NSRange> {
        let caret = self.selectedRange();
        if caret.length > 0 || !self.isEditable() || self.hasMarkedText() {
            return None;
        }
        let line = self.string().paragraphRangeForRange(caret);
        (line.length > 0).then_some(line)
    }

    pub(super) fn join_paragraphs(&self) -> bool {
        self.restyle_changes();
        let caret = self.selectedRange();
        let is_free = self.isEditable() && !self.hasMarkedText() && !self.ivars().stale.get();
        if caret.length > 0 || !is_free || self.ivars().format.get() != Format::Markdown {
            return false;
        }
        let string = self.string();
        let is_line_start =
            caret.location > 0 && matches!(string.characterAtIndex(caret.location - 1), 0x0A | 0x0D | 0x2029);
        if !is_line_start {
            return false;
        }
        let text = self.text(NSRange::new(0, caret.location));
        let text: Vec<u16> = text.encode_utf16().collect();
        let edit = keys::join_paragraphs(&self.ivars().state.borrow().blocks, &text);
        edit.map(|edit| self.apply_edit(edit)).is_some()
    }

    pub(super) fn delete_badge(&self) -> bool {
        let caret = self.selectedRange();
        if caret.length > 0 || !self.isEditable() || self.hasMarkedText() {
            return false;
        }
        let badge = self.with_block(caret.location, |block, caret| {
            let line = block.lines.iter().find(|line| line.range.end >= caret)?;
            let mut badges = line.specials.iter().map(|(badge, _)| badge);
            let badge = badges.find(|badge| line.range.start + badge.end == caret)?;
            Some(block.start + caret - badge.len()..block.start + caret)
        });
        let Some(range) = badge else {
            return false;
        };
        let caret = range.start;
        let text = String::new();
        self.apply_edit(Edit { range, text, caret });
        true
    }
}
