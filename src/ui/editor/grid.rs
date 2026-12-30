use std::ops::Range;

use objc2::{DefinedClass, msg_send, sel};
use objc2_app_kit::NSTextInputClient;
use objc2_foundation::{NSRange, NSString};

use super::{Editor, restyle::block_at};
use crate::core::{
    cells::{self, CopiedCells},
    keys::{self, Edit},
    markdown::Block,
    style::TableLook,
    table::{self, Direction, RowKind},
    table_keys,
};

impl Editor {
    fn selected_cell(&self) -> Option<NSRange> {
        let selection = self.selectedRange();
        self.with_block(selection.location, |block, caret| {
            let row = block.lines[table::row_at(&block.lines, caret)?].row.as_ref()?;
            let cell = &row.cells[table::column_at(row, caret)];
            let is_inside = cell.raw.start <= caret && caret + selection.length <= cell.raw.end;
            let shown = cell.shown(Some(caret));
            is_inside.then(|| NSRange::new(block.start + shown.start, shown.len()))
        })
    }

    pub(super) fn delete_word_in_cell(&self, command: &str) -> bool {
        let extend = match command {
            "deleteWordBackward:" => sel!(moveWordBackwardAndModifySelection:),
            "deleteWordForward:" => sel!(moveWordForwardAndModifySelection:),
            _ => return false,
        };
        let caret = self.selectedRange();
        let Some(cell) = self
            .selected_cell()
            .filter(|_| caret.length == 0 && self.isEditable())
        else {
            return false;
        };
        let _: () = unsafe { msg_send![super(self), doCommandBySelector: extend] };
        let word = self.selectedRange();
        let start = word.location.max(cell.location);
        let end = word.end().min(cell.end()).max(start);
        unsafe { self.insertText_replacementRange(&NSString::new(), NSRange::new(start, end - start)) };
        self.setSelectedRange(NSRange::new(start, 0));
        true
    }

    pub fn text_for_cell(&self, range: NSRange, text: &str) -> Option<String> {
        self.with_block(range.location, |block, start| {
            table_keys::text_for_cell(&block.lines, &(start..start + range.length), text)
        })
    }

    fn cell_edit(&self, range: NSRange, text: &str) -> Option<Edit> {
        self.restyle_changes();
        let edit = self.with_block(range.location, |block, start| {
            let mut edit = table_keys::keep_pipes(&block.lines, &(start..start + range.length), text)?;
            edit.range = block.start + edit.range.start..block.start + edit.range.end;
            edit.caret += block.start;
            Some(edit)
        });
        edit.filter(|_| self.isEditable())
    }

    pub(super) fn keep_pipes(&self, range: NSRange, text: &str) -> bool {
        let edit = self.cell_edit(range, text);
        edit.map(|edit| self.apply_edit(edit)).is_some()
    }

    pub(super) fn cuts_escape(&self) -> bool {
        let selection = self.selectedRange();
        selection.length > 0 && self.cell_edit(selection, "").is_some()
    }

    pub(super) fn cut_from_cell(&self) -> bool {
        self.cuts_escape() && self.keep_pipes(self.selectedRange(), "")
    }

    pub(super) fn leave_escape(&self) {
        let selection = self.selectedRange();
        if selection.length > 0 {
            self.cut_from_cell();
        } else if let Some(edit) = self.cell_edit(selection, "") {
            self.setSelectedRange(NSRange::new(edit.caret, 0));
        }
    }

    pub(super) fn selects_cells(&self, keeps_rows: bool) -> bool {
        self.restyle_changes();
        let selection = self.selectedRange();
        let rows = self.with_block(selection.location, |block, start| {
            table_keys::selected_rows(&block.lines, &(start..start + selection.length), keeps_rows)
        });
        let is_free = selection.length > 0 && self.isEditable() && !self.hasMarkedText();
        is_free && (rows.is_some() || self.edit_across_tables().is_some())
    }

    fn edit_across_tables(&self) -> Option<Edit> {
        if self.ivars().stale.get() {
            return None;
        }
        let selection = self.selectedRange();
        let state = self.ivars().state.try_borrow().ok()?;
        let ends = [selection.location, selection.end()];
        let touches_table = |&place: &usize| {
            block_at(&state.blocks, place).is_some_and(|index| {
                let block = &state.blocks[index];
                table::row_at(&block.lines, place - block.start).is_some()
            })
        };
        if !ends.iter().any(touches_table) {
            return None;
        }
        let text: Vec<u16> = self
            .text(NSRange::new(0, selection.end()))
            .encode_utf16()
            .collect();
        table_keys::clear_across(&state.blocks, &text, selection.location..selection.end())
    }

    pub(super) fn clear_selected_cells(&self, keeps_rows: bool) -> bool {
        if !self.selects_cells(keeps_rows) {
            return false;
        }
        if let Some(edit) = self.edit_across_tables() {
            self.apply_edit(edit);
            return true;
        }
        self.edit_selection(|block, text, selection, _| {
            table_keys::clear_cells(&block.lines, text, selection, keeps_rows)
        })
    }

    pub(super) fn drop_selection_in_cell(&self, is_kept: bool) {
        if self.selects_cells(true) {
            if is_kept && self.edit_across_tables().is_none() {
                self.setSelectedRange(NSRange::new(self.selectedRange().end() - 1, 0));
            } else {
                self.clear_selected_cells(true);
                self.settle_in_cell();
            }
            return;
        }
        let selection = self.selectedRange();
        if selection.length == 0
            || !self.isEditable()
            || self.hasMarkedText()
            || self.selected_cell().is_none()
        {
            return;
        }
        if is_kept {
            self.setSelectedRange(NSRange::new(selection.end(), 0));
        } else {
            unsafe { self.insertText_replacementRange(&NSString::new(), selection) };
        }
    }

    pub(super) fn with_selected_cells<T>(
        &self,
        read: impl FnOnce(&Block, &[u16], &Range<usize>) -> Option<T>,
    ) -> Option<T> {
        self.restyle_changes();
        if self.ivars().stale.get() {
            return None;
        }
        let selection = self.selectedRange();
        self.with_block(selection.location, |block, start| {
            let text = self.text(NSRange::new(block.start, block.len));
            let text: Vec<u16> = text.encode_utf16().collect();
            read(block, &text, &(start..start + selection.length))
        })
    }

    pub(super) fn paste_cells(&self, copied: &str) -> bool {
        let Some(copied) = CopiedCells::decode(copied).filter(|_| self.isEditable()) else {
            return false;
        };
        if self.selectedRange().length == 0 {
            self.settle_in_cell();
        }
        self.edit_selection(|block, text, selection, newline| {
            cells::paste(block, text, &selection, &copied, newline)
        })
    }

    pub fn paste_into_table(&self, pasted: &str) -> bool {
        if self.selectedRange().length > 0 {
            self.drop_selection_in_cell(false);
        } else {
            self.settle_in_cell();
        }
        self.edit_block(|block, text, caret, newline| keys::paste(block, text, caret, pasted, newline))
    }

    pub(super) fn settle_in_cell(&self) {
        self.restyle_changes();
        let selection = self.selectedRange();
        if !self.is_editing() || selection.length > 0 || self.hasMarkedText() || self.is_below_table() {
            return;
        }
        let place = self.with_block(selection.location, |block, caret| {
            Some(block.start + table::settled_caret(&block.lines, caret)?)
        });
        if let Some(place) = place {
            self.setSelectedRange(NSRange::new(place, 0));
        }
    }

    pub(super) fn is_at_cell_edge(&self, direction: Direction) -> bool {
        let selection = self.selectedRange();
        let is_edge = self.with_block(selection.location, |block, caret| {
            let row = block.lines[table::row_at(&block.lines, caret)?].row.as_ref()?;
            let cell = &row.cells[table::column_at(row, caret)];
            Some(match direction {
                Direction::Back => caret <= cell.content.start,
                _ => caret >= cell.content.end,
            })
        });
        selection.length == 0 && is_edge == Some(true)
    }

    pub(super) fn drawn_place(&self) -> Option<(usize, usize)> {
        let (look, ..) = self.table_look()?;
        look.live?;
        self.row_and_column()
    }

    fn row_and_column(&self) -> Option<(usize, usize)> {
        self.with_block(self.selectedRange().location, |block, caret| {
            let index = table::row_at(&block.lines, caret)?;
            let column = table::column_at(block.lines[index].row.as_ref()?, caret);
            Some((block.start + block.lines[index].range.start, column))
        })
    }

    pub(super) fn keep_column(&self, row: usize, column: usize) -> bool {
        if self.row_and_column().is_none_or(|(now, _)| now == row) {
            return false;
        }
        let place = self.with_block(self.selectedRange().location, |block, caret| {
            let row = block.lines[table::row_at(&block.lines, caret)?].row.as_ref()?;
            let cell = row.cells.get(column).filter(|_| row.kind != RowKind::Delimiter)?;
            Some(block.start + cell.content.end)
        });
        if let Some(place) = place {
            self.setSelectedRange(NSRange::new(place, 0));
        }
        place.is_some()
    }

    pub(super) fn selects_table(&self) -> bool {
        let selection = self.selectedRange();
        let Ok(state) = self.ivars().state.try_borrow() else {
            return selection.length > 0;
        };
        let first = block_at(&state.blocks, selection.location).unwrap_or(0);
        let mut blocks = state.blocks[first.min(state.blocks.len())..]
            .iter()
            .take_while(|block| block.start < selection.end());
        selection.length > 0 && blocks.any(|block| block.lines.iter().any(|line| line.row.is_some()))
    }

    pub(super) fn is_below_table(&self) -> bool {
        let caret = self.selectedRange();
        let text = self.string();
        let is_last = caret.length == 0 && caret.location == text.length() && caret.location > 0;
        let ends_line = |unit: u16| matches!(unit, 0x0A | 0x0D | 0x2029);
        is_last
            && ends_line(text.characterAtIndex(caret.location - 1))
            && self
                .with_block(caret.location, |block, caret| table::row_at(&block.lines, caret))
                .is_some()
    }

    pub(super) fn start_paragraph_below_table(&self) {
        self.restyle_changes();
        if !self.isEditable() || self.hasMarkedText() || !self.is_below_table() {
            return;
        }
        let end = self.selectedRange().location;
        let text = self.ivars().state.borrow().newline.to_owned();
        let caret = end + text.encode_utf16().count();
        self.apply_edit(Edit {
            range: end..end,
            text,
            caret,
        });
    }

    fn table_look(&self) -> Option<(TableLook, usize, usize)> {
        if self.ivars().stale.get() {
            return None;
        }
        let caret = self.selectedRange();
        let state = self.ivars().state.try_borrow().ok()?;
        let block = &state.blocks[block_at(&state.blocks, caret.location)?];
        let index = table::row_at(&block.lines, caret.location - block.start)?;
        let look = state.style(block).get(index)?.look.table?;
        (caret.length == 0).then_some((look, block.start, caret.location))
    }

    pub(super) fn is_on_table_rule(&self) -> bool {
        self.table_look()
            .is_some_and(|(look, ..)| look.kind == RowKind::Delimiter)
    }

    pub(super) fn leave_table_syntax(&self, direction: Direction) {
        let Some((_, start, caret)) = self
            .table_look()
            .filter(|_| self.is_editing() && !self.is_below_table())
        else {
            return;
        };
        let place = {
            let state = self.ivars().state.borrow();
            block_at(&state.blocks, caret)
                .and_then(|index| table::legal_caret(&state.blocks[index].lines, caret - start, direction))
        };
        if let Some(place) = place {
            self.setSelectedRange(NSRange::new(start + place, 0));
        }
    }
}
