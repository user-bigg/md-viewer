use std::ops::Range;

use objc2::{DefinedClass, msg_send, rc::Retained};
use objc2_app_kit::{NSBeep, NSEvent, NSEventModifierFlags};
use objc2_foundation::{NSPoint, NSRange, NSRect, NSString};

use super::{Editor, FormEvent, FormNote, mouse::contains};
use crate::core::settings::{self, Action, Shortcut};
use crate::ui::{fragment::Fragment, theme};

const WAITING_NOTE: &str = "Press new keys, ⌫ to turn off, Esc to cancel";

impl Editor {
    pub fn set_form(&self, is_form: bool) {
        self.ivars().is_form.set(is_form);
        self.setAllowsUndo(!is_form);
        self.ivars().waiting.take();
        self.ivars().form_note.take();
        if is_form {
            self.setEditable(false);
        }
    }

    pub fn on_form(&self, call: impl Fn(FormEvent) -> Option<String> + 'static) {
        let _ = self.ivars().on_form.set(Box::new(call));
    }

    fn tell_form(&self, event: FormEvent) -> Option<String> {
        self.ivars().on_form.get().and_then(|call| call(event))
    }

    pub fn form_note(&self) -> Option<FormNote> {
        self.ivars().form_note.borrow().clone()
    }

    fn refuse(&self, cell: Range<usize>, text: String) {
        self.ivars().form_note.replace(Some(FormNote {
            cell,
            text,
            is_refusal: true,
        }));
        self.redraw();
        NSBeep();
    }

    pub fn waiting_cell(&self) -> Option<Range<usize>> {
        self.ivars()
            .waiting
            .borrow()
            .as_ref()
            .map(|(_, cell)| cell.clone())
    }

    pub(super) fn shortcut_at(&self, point: NSPoint) -> Option<(Action, Range<usize>)> {
        let hit = self.hit(point).filter(|_| self.ivars().is_form.get())?;
        let column = hit.point.x - theme::GUTTER;
        let width = f64::from(hit.decoration.details().look.table?.width);
        if !(-theme::TABLE_GAP..width + theme::TABLE_GAP).contains(&column) {
            return None;
        }
        let range = self.with_block(hit.location, |block, local| {
            let line = block.lines.iter().find(|line| line.range.contains(&local))?;
            Some(NSRange::new(block.start + line.range.start, line.range.len()))
        })?;
        let line = self.text(range);
        let (action, keys) = settings::shortcut_cell(&line)?;
        let place = |byte: usize| range.location + line[..byte].encode_utf16().count();
        Some((action, place(keys.start)..place(keys.end)))
    }

    pub fn usual_shortcut(&self, start: usize) -> Option<(Action, Shortcut, Range<usize>)> {
        if !self.ivars().is_form.get() || self.ivars().stale.get() {
            return None;
        }
        let range = self.with_block(start, |block, local| {
            let line = block.lines.iter().find(|line| line.range.contains(&local))?;
            let is_row = line.row.is_some();
            is_row.then(|| NSRange::new(block.start + line.range.start, line.range.len()))
        })?;
        let line = self.text(range);
        let (action, usual) = settings::usual_shortcut(&line)?;
        let (_, keys) = settings::shortcut_cell(&line)?;
        let place = |byte: usize| range.location + line[..byte].encode_utf16().count();
        Some((action, usual, place(keys.start)..place(keys.end)))
    }

    pub(super) fn restore_at(&self, point: NSPoint) -> Option<(Action, Shortcut, Range<usize>)> {
        let hit = self.hit(point)?;
        let usual = self.usual_shortcut(hit.location)?;
        let origin = self.textContainerOrigin();
        let place = NSPoint::new(point.x - origin.x, point.y - origin.y);
        let fragment = self.fragment_at(place)?;
        let line = fragment.downcast::<Fragment>().ok()?;
        let bounds = self.restore_area(&line)?;
        contains(bounds, point).then_some(usual)
    }

    pub(super) fn restore_area(&self, line: &Fragment) -> Option<NSRect> {
        let mut bounds = line.restore_bounds()?;
        let (origin, frame) = (self.textContainerOrigin(), line.layoutFragmentFrame());
        bounds.origin.x += origin.x + frame.origin.x;
        bounds.origin.y += origin.y + frame.origin.y;
        Some(bounds)
    }

    pub(super) fn is_offer_at(&self, point: NSPoint) -> bool {
        let link = self.link_at(point);
        self.ivars().is_form.get() && link.is_some_and(|(_, target)| target == settings::MAKE_DEFAULT)
    }

    pub(super) fn wait_for_keys(&self, target: Option<(Action, Range<usize>)>) {
        let note = target.as_ref().map(|(_, cell)| FormNote {
            cell: cell.clone(),
            text: WAITING_NOTE.to_owned(),
            is_refusal: false,
        });
        let had_note = self.ivars().form_note.replace(note).is_some();
        let before = self.ivars().waiting.replace(target);
        if before.is_none() && !had_note && self.waiting_cell().is_none() {
            return;
        }
        let cell = self.waiting_cell().filter(|cell| !cell.is_empty());
        self.move_caret(cell.map(|cell| cell.start + 1));
        self.redraw();
    }

    pub(super) fn press_form(&self, event: &NSEvent, point: NSPoint) {
        let before = self.source();
        let target = self.shortcut_at(point);
        if target.is_some() && event.clickCount() > 1 {
            return;
        }
        self.wait_for_keys(None);
        if self.is_offer_at(point) {
            if event.clickCount() == 1 {
                self.tell_form(FormEvent::MadeDefault);
            }
            return;
        }
        if let Some((action, usual, cell)) = self.restore_at(point) {
            if let Some(refusal) = self.tell_form(FormEvent::Pressed(action, Some(usual))) {
                self.refuse(cell, refusal);
            }
            return;
        }
        if let Some(target) = target {
            if let Some(window) = self.window() {
                window.makeFirstResponder(Some(self));
            }
            self.setSelectedRange(NSRange::new(target.1.start, 0));
            self.wait_for_keys(Some(target));
        } else if self.toggle_task_at(point) {
            self.tell_form(FormEvent::Toggled(before));
        } else {
            let _: () = unsafe { msg_send![super(self), mouseDown: event] };
        }
    }

    pub(super) fn take_keys(&self, event: &NSEvent) -> bool {
        let code = event.keyCode();
        if event.isARepeat() && self.ivars().taken_key.get() == Some(code) {
            return true;
        }
        self.ivars().taken_key.set(None);
        let Some((action, cell)) = self.ivars().waiting.borrow().clone() else {
            return false;
        };
        let flags = event.modifierFlags();
        let has = |flag: NSEventModifierFlags| flags.contains(flag);
        let first = |text: Option<Retained<NSString>>| text?.to_string().to_lowercase().chars().next();
        let plain = first(event.charactersIgnoringModifiers());
        let latin = first(event.charactersByApplyingModifiers(NSEventModifierFlags::Command));
        let special = plain.filter(|key| ('\u{F700}'..='\u{F8FF}').contains(key));
        let Some(key) = special.or(latin).or(plain) else {
            return true;
        };
        let shortcut = Shortcut {
            key: match key {
                '\u{7F}' => '\u{8}',
                '\u{3}' => '\r',
                key => key,
            },
            has_command: has(NSEventModifierFlags::Command),
            has_control: has(NSEventModifierFlags::Control),
            has_option: has(NSEventModifierFlags::Option),
            has_shift: has(NSEventModifierFlags::Shift),
        }
        .normalized();
        let refusal = match shortcut.key {
            '\u{1B}' if !shortcut.is_usable() => None,
            '\u{8}' if !shortcut.is_usable() => self.tell_form(FormEvent::Pressed(action, None)),
            _ => self.tell_form(FormEvent::Pressed(action, Some(shortcut))),
        };
        if let Some(refusal) = refusal {
            self.refuse(cell, refusal);
        } else {
            self.ivars().taken_key.set(Some(code));
            self.wait_for_keys(None);
        }
        true
    }

    pub(super) fn choose_theme_at(&self, position: usize) -> Option<bool> {
        let (start, length) = self.with_block(position, |block, _| Some((block.start, block.len)))?;
        let before = self.text(NSRange::new(start, position - start)).len();
        let list = self.text(NSRange::new(start, length));
        let chosen: Vec<u16> = settings::with_choice(&list, before)?.encode_utf16().collect();
        Some(self.change_part(start, length, &chosen))
    }
}
