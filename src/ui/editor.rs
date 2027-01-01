use std::{
    cell::{Cell, OnceCell, RefCell},
    ffi::c_void,
    ops::Range,
    path::{Path, PathBuf},
    ptr::NonNull,
    rc::Rc,
};

use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, NSObjectProtocol, ProtocolObject, Sel},
    sel,
};
use objc2_app_kit::{
    NSApplication, NSAutoresizingMaskOptions, NSColor, NSDragOperation, NSEvent, NSEventModifierFlags,
    NSEventType, NSMenuItem, NSPasteboard, NSPasteboardTypeString, NSScrollView, NSTextContainer,
    NSTextContentManagerDelegate, NSTextContentStorage, NSTextContentStorageDelegate, NSTextDelegate,
    NSTextElement, NSTextFinderAction, NSTextInputClient, NSTextLayoutFragment, NSTextLayoutManager,
    NSTextLayoutManagerDelegate, NSTextLocation, NSTextParagraph, NSTextStorage, NSTextStorageDelegate,
    NSTextStorageEditActions, NSTextStorageObserving, NSTextView, NSTextViewDelegate,
    NSTextViewportLayoutController, NSToolTipTag, NSView, NSWindowDidBecomeKeyNotification,
    NSWindowDidChangeOcclusionStateNotification, NSWindowDidResignKeyNotification, NSWorkspace,
};
use objc2_foundation::{
    NSArray, NSAttributedString, NSCopying, NSInteger, NSNotFound, NSNotification, NSNotificationCenter,
    NSNumber, NSPoint, NSRange, NSRect, NSSize, NSString, NSURL, NSUndoManager,
    NSUndoManagerDidRedoChangeNotification, NSUndoManagerDidUndoChangeNotification,
};

use super::{
    content::Content,
    drops,
    film::Film,
    finder::Finder,
    fragment::{self, Fragment},
    images::Picture,
    layout::Layout,
    scroll::Scroll,
    styler::Styler,
    theme,
};
use crate::core::{
    cells,
    formats::Format,
    gauge::Gauge,
    indent::Shift,
    keys::Key,
    links,
    markdown::Block,
    settings::{Action, Shortcut},
    table::Direction,
};

mod caret;
mod edits;
mod films;
mod form;
mod gauge;
mod grid;
mod hints;
mod mouse;
mod place;
mod restyle;
mod width;

use restyle::block_at;

type FilesHandler = Box<dyn Fn(Vec<PathBuf>)>;
type PressHandler = Box<dyn Fn(&Editor)>;
type LinkHandler = Box<dyn Fn(&str)>;
type ScrollHandler = Rc<dyn Fn()>;
type FormHandler = Box<dyn Fn(FormEvent) -> Option<String>>;

#[derive(Clone)]
pub struct FormNote {
    pub cell: Range<usize>,
    pub text: String,
    pub is_refusal: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    pub range: Range<usize>,
    pub is_gone: bool,
}

pub enum FormEvent {
    Toggled(String),
    Pressed(Action, Option<Shortcut>),
    MadeDefault,
}

#[derive(Default)]
pub struct Ivars {
    state: RefCell<State>,
    stale: Cell<bool>,
    changed: Cell<Option<(usize, usize)>>,
    boms: Cell<usize>,
    focused: Cell<bool>,
    pointer: Cell<Pointer>,
    resize_anchor: Cell<Option<Anchor>>,
    is_pulled: Cell<bool>,
    far_tables: RefCell<Option<FarTables>>,
    text_mark: Cell<u64>,
    on_edited: OnceCell<Box<dyn Fn()>>,
    on_link: OnceCell<LinkHandler>,
    finder: OnceCell<Retained<Finder>>,
    content: OnceCell<Retained<Content>>,
    gauge: RefCell<Option<((u64, f64), Gauge)>>,
    films: RefCell<Vec<(Rc<Picture>, Film)>>,
    is_seeking_films: Cell<bool>,
    hints: RefCell<Vec<NSToolTipTag>>,
    hinted: RefCell<Vec<(NSRect, String)>>,
    selects_drawn: Cell<bool>,
    is_dragging: Cell<bool>,
    is_form: Cell<bool>,
    is_reading: Cell<bool>,
    is_covered: Cell<bool>,
    format: Cell<Format>,
    marks: RefCell<Vec<Mark>>,
    differences: RefCell<Vec<Range<usize>>>,
    is_past_side: Cell<bool>,
    on_scroll: RefCell<Option<ScrollHandler>>,
    on_files: OnceCell<FilesHandler>,
    shown_place: RefCell<Option<Range<usize>>>,
    was_editable: Cell<bool>,
    on_press: OnceCell<PressHandler>,
    is_marking: Cell<bool>,
    column_width: Cell<Option<f64>>,
    on_column: OnceCell<Box<dyn Fn(f64)>>,
    letter_width: Cell<Option<(u64, f64)>>,
    taken_key: Cell<Option<u16>>,
    waiting: RefCell<Option<(Action, Range<usize>)>>,
    on_form: OnceCell<FormHandler>,
    form_note: RefCell<Option<FormNote>>,
    undo: OnceCell<Retained<NSUndoManager>>,
}

#[derive(Default)]
struct State {
    blocks: Vec<Block>,
    caret: Option<usize>,
    newline: &'static str,
    styler: Styler,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Pointer {
    #[default]
    Text,
    Arrow,
    Hand,
}

#[derive(Clone, Copy)]
pub struct Place {
    top: Option<Anchor>,
    selection: NSRange,
    is_editing: bool,
}

#[derive(Clone, Copy)]
struct Anchor {
    location: NSInteger,
    offset: f64,
    image_height: Option<f64>,
}

struct FarTables {
    column: f64,
    near: Range<usize>,
}

const CELLS_TYPE: &str = "md-viewer.table-cells";
const BOM: &str = "\u{feff}";

define_class!(
    #[unsafe(super(NSTextView))]
    #[thread_kind = MainThreadOnly]
    #[name = "MDVEditor"]
    #[ivars = Ivars]
    pub struct Editor;

    unsafe impl NSObjectProtocol for Editor {}

    impl Editor {
        #[unsafe(method(viewportBoundsForTextViewportLayoutController:))]
        fn viewport_bounds(&self, controller: &NSTextViewportLayoutController) -> NSRect {
            let mut bounds: NSRect =
                unsafe { msg_send![super(self), viewportBoundsForTextViewportLayoutController: controller] };
            bounds.origin.y -= theme::OVERDRAW;
            bounds.size.height += theme::OVERDRAW * 2.0;
            bounds
        }

        #[unsafe(method(viewDidEndLiveResize))]
        fn view_did_end_live_resize(&self) {
            let controller = self
                .textLayoutManager()
                .map(|manager| manager.textViewportLayoutController());
            let range = controller.and_then(|controller| controller.viewportRange());
            let anchor = self.resize_anchor();
            let _: () = unsafe { msg_send![super(self), viewDidEndLiveResize] };
            drop(range);
            if let Some(anchor) = anchor {
                self.restore(&anchor);
            }
            let _: () = unsafe {
                msg_send![self, performSelector: sel!(finishResize), withObject: None::<&AnyObject>, afterDelay: 0.0f64]
            };
        }

        #[unsafe(method(viewWillStartLiveResize))]
        fn view_will_start_live_resize(&self) {
            self.ivars().resize_anchor.set(self.anchor());
            let _: () = unsafe { msg_send![super(self), viewWillStartLiveResize] };
        }

        #[unsafe(method(finishResize))]
        fn finish_resize(&self) {
            if !self.inLiveResize()
                && let Some(anchor) = self.ivars().resize_anchor.take()
            {
                self.fit_far_tables();
                self.restore(&anchor);
            }
        }

        #[unsafe(method(refresh))]
        fn refresh(&self) {
            self.restyle_changes();
        }

        #[unsafe(method(viewDidMoveToWindow))]
        fn moved_to_window(&self) {
            let _: () = unsafe { msg_send![super(self), viewDidMoveToWindow] };
            self.ivars().films.take();
            if self.window().is_some() {
                self.prepare_hints_later();
            }
        }

        #[unsafe(method(visibilityChanged:))]
        fn visibility_changed(&self, _notification: &NSNotification) {
            if self.window().is_some() {
                self.prepare_hints_later();
            }
        }

        #[unsafe(method(runFilms))]
        fn run_films_now(&self) {
            self.ivars().is_seeking_films.set(false);
            if !self.ivars().stale.get() {
                self.run_films();
            }
        }

        #[unsafe(method(prepareHints))]
        fn prepare_hints_now(&self) {
            self.prepare_hints();
        }

        #[unsafe(method(activityChanged:))]
        fn activity_changed(&self, _notification: &NSNotification) {
            if self.ivars().selects_drawn.get() {
                self.redraw();
            }
        }

        #[unsafe(method_id(undoManager))]
        fn undo_manager(&self) -> Option<Retained<NSUndoManager>> {
            self.ivars().undo.get().filter(|_| !self.ivars().is_form.get() && !self.ivars().is_reading.get()).cloned()
        }

        #[unsafe(method(undo:))]
        fn undo(&self, _sender: Option<&AnyObject>) {
            self.finish_input();
            if let Some(undo) = self.undoManager().filter(|undo| undo.canUndo()) {
                undo.undo();
            }
        }

        #[unsafe(method(redo:))]
        fn redo(&self, _sender: Option<&AnyObject>) {
            self.finish_input();
            if let Some(undo) = self.undoManager().filter(|undo| undo.canRedo()) {
                undo.redo();
            }
        }

        #[unsafe(method(validateMenuItem:))]
        fn validate_menu_item(&self, item: &NSMenuItem) -> bool {
            match self.may_undo(item) {
                Some(is_possible) => is_possible,
                None if item.action() == Some(sel!(cut:)) && self.line_to_cut().is_some() => true,
                None => unsafe { msg_send![super(self), validateMenuItem: item] },
            }
        }

        #[unsafe(method(restoreBoms:))]
        fn restore_boms(&self, boms: &NSNumber) {
            self.remember_boms(self.ivars().boms.replace(boms.as_usize()));
        }

        #[unsafe(method(undoFinished:))]
        fn undo_finished(&self, _notification: &NSNotification) {
            self.restyle_changes();
        }

        #[unsafe(method(becomeFirstResponder))]
        fn become_first_responder(&self) -> bool {
            let accepted: bool = unsafe { msg_send![super(self), becomeFirstResponder] };
            self.ivars().focused.set(accepted);
            accepted
        }

        #[unsafe(method(resignFirstResponder))]
        fn resign_first_responder(&self) -> bool {
            self.finish_input();
            let accepted: bool = unsafe { msg_send![super(self), resignFirstResponder] };
            if accepted {
                self.ivars().focused.set(false);
                self.wait_for_keys(None);
                self.move_caret(None);
                if self.ivars().selects_drawn.get() {
                    self.redraw();
                }
            }
            accepted
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            self.with_closed_prefixes(|| self.press_mouse(event));
        }

        #[unsafe(method(setEditable:))]
        fn allow_edits(&self, is_wanted: bool) {
            let is_allowed = is_wanted && !self.is_covered() && !self.is_reading();
            let _: () = unsafe { msg_send![super(self), setEditable: is_allowed] };
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, event: &NSEvent) {
            self.tell_press();
            let _: () = unsafe { msg_send![super(self), rightMouseDown: event] };
        }

        #[unsafe(method(draggingEntered:))]
        fn dragging_entered(&self, info: &AnyObject) -> NSDragOperation {
            match drops::files_in(info) {
                None => unsafe { msg_send![super(self), draggingEntered: info] },
                Some(files) => drops::answer(&files),
            }
        }

        #[unsafe(method(draggingUpdated:))]
        fn dragging_updated(&self, info: &AnyObject) -> NSDragOperation {
            match drops::files_in(info) {
                None => unsafe { msg_send![super(self), draggingUpdated: info] },
                Some(files) => drops::answer(&files),
            }
        }

        #[unsafe(method(performDragOperation:))]
        fn perform_drag(&self, info: &AnyObject) -> bool {
            self.open_files_in(info) || {
                self.tell_press();
                unsafe { msg_send![super(self), performDragOperation: info] }
            }
        }

        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, event: &NSEvent) -> bool {
            self.take_keys(event) || unsafe { msg_send![super(self), performKeyEquivalent: event] }
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            if !self.take_keys(event) {
                let _: () = unsafe { msg_send![super(self), keyDown: event] };
            }
        }

        #[unsafe(method(insertNewline:))]
        fn insert_newline(&self, sender: Option<&AnyObject>) {
            let shift = NSApplication::sharedApplication(self.mtm())
                .currentEvent()
                .is_some_and(|event| {
                    event.r#type() == NSEventType::KeyDown
                        && event.modifierFlags().contains(NSEventModifierFlags::Shift)
                });
            let key = if shift { Key::ShiftEnter } else { Key::Enter };
            if !self.press(key) && !self.insert_own_newline() {
                let _: () = unsafe { msg_send![super(self), insertNewline: sender] };
            }
        }

        #[unsafe(method(insertLineBreak:))]
        fn insert_line_break(&self, sender: Option<&AnyObject>) {
            if !self.press(Key::ShiftEnter) && !self.insert_own_newline() {
                let _: () = unsafe { msg_send![super(self), insertNewline: sender] };
            }
        }

        #[unsafe(method(cut:))]
        fn cut(&self, sender: Option<&AnyObject>) {
            if let Some(line) = self.line_to_cut() {
                self.setSelectedRange(line);
            }
            if self.selects_cells(false) {
                unsafe { self.copy(sender) };
                self.clear_selected_cells(false);
            } else if self.cuts_escape() {
                unsafe { self.copy(sender) };
                self.cut_from_cell();
            } else {
                let _: () = unsafe { msg_send![super(self), cut: sender] };
            }
        }

        #[unsafe(method(insertNewlineIgnoringFieldEditor:))]
        fn insert_plain_newline(&self, sender: Option<&AnyObject>) {
            let _: () = unsafe { msg_send![self, insertNewline: sender] };
        }

        #[unsafe(method(insertTabIgnoringFieldEditor:))]
        fn insert_plain_tab(&self, sender: Option<&AnyObject>) {
            let _: () = unsafe { msg_send![self, insertTab: sender] };
        }

        #[unsafe(method(writeSelectionToPasteboard:types:))]
        fn write_pasteboard(&self, pasteboard: &NSPasteboard, types: &NSArray<NSString>) -> bool {
            let is_written: bool =
                unsafe { msg_send![super(self), writeSelectionToPasteboard: pasteboard, types: types] };
            if is_written && let Some(cells) = self.with_selected_cells(cells::copy) {
                let kind = NSString::from_str(CELLS_TYPE);
                unsafe { pasteboard.addTypes_owner(&NSArray::from_slice(&[&*kind]), None) };
                pasteboard.setString_forType(&NSString::from_str(&cells.encode()), &kind);
            }
            is_written
        }

        #[unsafe(method(readSelectionFromPasteboard:type:))]
        fn read_pasteboard(&self, pasteboard: &NSPasteboard, kind: &NSString) -> bool {
            let text = pasteboard.stringForType(unsafe { NSPasteboardTypeString });
            if text.as_deref().is_some_and(|text| !starts_row(text)) {
                self.start_paragraph_below_table();
            }
            let cells = pasteboard.stringForType(&NSString::from_str(CELLS_TYPE));
            cells.is_some_and(|cells| self.paste_cells(&cells.to_string()))
                || text.is_some_and(|text| self.paste_into_table(&text.to_string()))
                || unsafe { msg_send![super(self), readSelectionFromPasteboard: pasteboard, type: kind] }
        }

        #[unsafe(method(performTextFinderAction:))]
        fn perform_finder_action(&self, sender: Option<&AnyObject>) {
            let (Some(finder), Some(sender)) = (self.finder(), sender) else {
                return;
            };
            let tag: NSInteger = unsafe { msg_send![sender, tag] };
            finder.perform(NSTextFinderAction(tag));
        }

        #[unsafe(method(insertTab:))]
        fn insert_tab(&self, sender: Option<&AnyObject>) {
            if !self.shift_code(Shift::In) && !self.press(Key::Tab) && !self.shift_item(Shift::In) {
                let _: () = unsafe { msg_send![super(self), insertTab: sender] };
            }
        }

        #[unsafe(method(insertBacktab:))]
        fn insert_backtab(&self, sender: Option<&AnyObject>) {
            if !self.shift_code(Shift::Out) && !self.press(Key::BackTab) && !self.shift_item(Shift::Out) {
                let _: () = unsafe { msg_send![super(self), insertBacktab: sender] };
            }
        }

        #[unsafe(method(deleteForward:))]
        fn delete_forward(&self, sender: Option<&AnyObject>) {
            if !self.press(Key::Delete) && !self.cut_from_cell() {
                let _: () = unsafe { msg_send![super(self), deleteForward: sender] };
            }
        }

        #[unsafe(method(insertText:replacementRange:))]
        fn insert_text(&self, text: &AnyObject, range: NSRange) {
            let before = self.selectedRange();
            let is_typed = range == before || range.location == NSNotFound as usize;
            let plain = match text.downcast_ref::<NSAttributedString>() {
                Some(text) => text.string(),
                None => text.downcast_ref::<NSString>().map(NSString::copy).unwrap_or_default(),
            };
            if is_typed {
                self.clear_selected_cells(true);
                if !starts_row(&plain) {
                    self.start_paragraph_below_table();
                }
            }
            self.settle_in_cell();
            let plain = text_in(&plain, NSRange::new(0, plain.length()));
            let is_taken = match plain.as_str() {
                "|" => self.press(Key::Pipe),
                "\\" => self.press(Key::Backslash),
                _ => is_typed && !self.hasMarkedText() && breaks_row(&plain) && self.paste_into_table(&plain),
            };
            if !is_taken {
                let range = if is_typed && !self.hasMarkedText() {
                    self.selectedRange()
                } else {
                    range
                };
                let is_known = range.location != NSNotFound as usize && !self.hasMarkedText();
                if is_known && self.keep_pipes(range, &plain) {
                    return;
                }
                let _: () = unsafe { msg_send![super(self), insertText: text, replacementRange: range] };
            }
        }

        #[unsafe(method(setMarkedText:selectedRange:replacementRange:))]
        fn set_marked_text(&self, text: &AnyObject, selected: NSRange, range: NSRange) {
            if !self.hasMarkedText() && (range.location == NSNotFound as usize || range == self.selectedRange()) {
                self.clear_selected_cells(true);
                self.start_paragraph_below_table();
                self.settle_in_cell();
                self.leave_escape();
            }
            let _: () = unsafe {
                msg_send![super(self), setMarkedText: text, selectedRange: selected, replacementRange: range]
            };
        }

        #[unsafe(method(doCommandBySelector:))]
        fn do_command(&self, command: Sel) {
            let name = command.name().to_string_lossy();
            if self.is_reading()
                && let Some(scroll) = self.enclosingScrollView()
            {
                match name.as_ref() {
                    "moveUp:" => return unsafe { msg_send![&*scroll, scrollLineUp: None::<&AnyObject>] },
                    "moveDown:" => return unsafe { msg_send![&*scroll, scrollLineDown: None::<&AnyObject>] },
                    _ => {}
                }
            }
            if name == "transpose:"
                && (self.is_at_cell_edge(Direction::Back) || self.is_at_cell_edge(Direction::Forward))
            {
                return;
            }
            let key = match name.as_ref() {
                name if name.starts_with("delete") && self.selects_cells(false) => Some(Key::Backspace),
                "deleteToBeginningOfLine:" | "deleteToBeginningOfParagraph:" => Some(Key::ClearBefore),
                "deleteToEndOfLine:" | "deleteToEndOfParagraph:" => Some(Key::ClearAfter),
                "deleteWordBackward:" if self.is_at_cell_edge(Direction::Back) => Some(Key::Backspace),
                "deleteWordForward:" if self.is_at_cell_edge(Direction::Forward) => Some(Key::Delete),
                _ => None,
            };
            if name == "deleteWordBackward:" && self.is_below_table() {
                let _: () = unsafe { msg_send![self, deleteBackward: None::<&AnyObject>] };
                return;
            }
            let is_done = key.is_some_and(|key| self.press(key))
                || name == "deleteWordBackward:" && self.delete_badge()
                || self.delete_word_in_cell(&name);
            if is_done {
                return;
            }
            let before = self.drawn_place();
            let run = || {
                let _: () = unsafe { msg_send![super(self), doCommandBySelector: command] };
            };
            match name.as_ref() {
                "moveUp:" | "moveDown:" => self.with_closed_prefixes(run),
                _ => run(),
            }
            if !name.starts_with("move") || name.contains("ModifySelection") {
                return;
            }
            if matches!(name.as_ref(), "moveUp:" | "moveDown:") && self.is_on_table_rule() {
                let _: () = unsafe { msg_send![super(self), doCommandBySelector: command] };
            }
            if let Some((row, column)) = before
                && matches!(name.as_ref(), "moveUp:" | "moveDown:")
                && self.keep_column(row, column)
            {
                return;
            }
            self.leave_table_syntax(match name.as_ref() {
                "moveRight:" | "moveForward:" | "moveWordRight:" | "moveWordForward:" => Direction::Forward,
                "moveLeft:" | "moveBackward:" | "moveWordLeft:" | "moveWordBackward:" => Direction::Back,
                _ => Direction::Nearest,
            });
        }

        #[unsafe(method(deleteBackward:))]
        fn delete_backward(&self, sender: Option<&AnyObject>) {
            if !self.press(Key::Backspace) && !self.cut_from_cell() && !self.join_paragraphs() && !self.delete_badge() {
                let _: () = unsafe { msg_send![super(self), deleteBackward: sender] };
            }
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            if !self.update_pointer(event) {
                let _: () = unsafe { msg_send![super(self), mouseMoved: event] };
            }
        }

        #[unsafe(method(flagsChanged:))]
        fn flags_changed(&self, event: &NSEvent) {
            let _: () = unsafe { msg_send![super(self), flagsChanged: event] };
            self.update_pointer(event);
        }

        #[unsafe(method(cursorUpdate:))]
        fn cursor_update(&self, event: &NSEvent) {
            if !self.update_pointer(event) {
                let _: () = unsafe { msg_send![super(self), cursorUpdate: event] };
            }
        }

        #[unsafe(method_id(view:stringForToolTip:point:userData:))]
        fn hint(
            &self,
            _view: &NSView,
            tag: NSToolTipTag,
            _point: NSPoint,
            _data: *mut c_void,
        ) -> Retained<NSString> {
            NSString::from_str(&self.hint_of(tag).unwrap_or_default())
        }

        #[unsafe(method(updateInsertionPointStateAndRestartTimer:))]
        fn update_insertion_point(&self, restart: bool) {
            let _: () =
                unsafe { msg_send![super(self), updateInsertionPointStateAndRestartTimer: restart] };
            self.fit_caret();
        }

        #[unsafe(method(layout))]
        fn layout(&self) {
            let _: () = unsafe { msg_send![super(self), layout] };
            self.stretch_layers();
            self.fit_caret();
            self.show_share();
        }
    }

    unsafe impl NSTextDelegate for Editor {
        #[unsafe(method(textDidChange:))]
        fn text_did_change(&self, _notification: &NSNotification) {
            self.restyle_changes();
        }
    }

    unsafe impl NSTextStorageDelegate for Editor {
        #[unsafe(method(textStorage:didProcessEditing:range:changeInLength:))]
        fn did_process_editing(
            &self,
            _storage: &NSTextStorage,
            mask: NSTextStorageEditActions,
            range: NSRange,
            delta: NSInteger,
        ) {
            if mask.contains(NSTextStorageEditActions::EditedCharacters) {
                self.ivars().stale.set(true);
                if let Some(finder) = self.finder() {
                    finder.text_changes();
                }
                let changed = &self.ivars().changed;
                let moved = |place: usize| {
                    if place > range.location {
                        place.saturating_add_signed(delta).max(range.location)
                    } else {
                        place
                    }
                };
                let before = changed.get().map(|(start, end)| (moved(start), moved(end)));
                let (start, end) = before.unwrap_or((range.location, range.end()));
                changed.set(Some((start.min(range.location), end.max(range.end()))));
            }
        }
    }

    unsafe impl NSTextContentManagerDelegate for Editor {}

    unsafe impl NSTextContentStorageDelegate for Editor {
        #[unsafe(method_id(textContentStorage:textParagraphWithRange:))]
        fn paragraph(&self, content: &NSTextContentStorage, range: NSRange) -> Option<Retained<NSTextParagraph>> {
            content
                .textStorage()
                .and_then(|storage| fragment::with_visible_specials(&storage, range))
        }
    }

    unsafe impl NSTextLayoutManagerDelegate for Editor {
        #[unsafe(method_id(textLayoutManager:textLayoutFragmentForLocation:inTextElement:))]
        fn fragment(
            &self,
            _manager: &NSTextLayoutManager,
            _location: &ProtocolObject<dyn NSTextLocation>,
            element: &NSTextElement,
        ) -> Retained<NSTextLayoutFragment> {
            let range = element.elementRange();
            Fragment::new(element, range.as_deref()).into_super()
        }
    }

    unsafe impl NSTextViewDelegate for Editor {
        #[unsafe(method(textViewDidChangeSelection:))]
        fn text_view_did_change_selection(&self, _notification: &NSNotification) {
            if self.ivars().stale.get() {
                self.refresh_later();
            } else {
                self.follow_selection();
            }
            let selects_drawn = self.selects_table();
            if self.ivars().selects_drawn.replace(selects_drawn) || selects_drawn {
                self.redraw();
            }
        }
    }
);

impl Editor {
    pub fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        let content = Content::new();
        let layout = Layout::new();
        let size = NSSize::new(frame.size.width, f64::MAX);
        let container = NSTextContainer::initWithSize(NSTextContainer::alloc(), size);
        layout.setTextContainer(Some(&container));
        content.addTextLayoutManager(&layout);
        let ivars = Ivars::default();
        let _ = ivars.content.set(content);
        let _ = ivars.undo.set(NSUndoManager::new(mtm));
        let this = Self::alloc(mtm).set_ivars(ivars);
        let editor: Retained<Self> =
            unsafe { msg_send![super(this), initWithFrame: frame, textContainer: &*container] };
        editor.setRichText(false);
        editor.setAllowsUndo(true);
        editor.setVerticallyResizable(true);
        editor.setHorizontallyResizable(false);
        editor.setMinSize(NSSize::new(0.0, frame.size.height));
        editor.setMaxSize(NSSize::new(f64::MAX, f64::MAX));
        editor.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        editor.setBackgroundColor(&NSColor::textBackgroundColor());
        editor.setAutomaticQuoteSubstitutionEnabled(false);
        editor.setAutomaticDashSubstitutionEnabled(false);
        editor.setAutomaticTextReplacementEnabled(false);
        editor.setAutomaticSpellingCorrectionEnabled(false);
        editor.setSmartInsertDeleteEnabled(false);
        if let Some(container) = unsafe { editor.textContainer() } {
            container.setLineFragmentPadding(0.0);
            container.setWidthTracksTextView(false);
        }
        if let Some(manager) = editor.textLayoutManager() {
            manager.setDelegate(Some(ProtocolObject::from_ref(&*editor)));
        }
        if let Some(storage) = unsafe { editor.textStorage() } {
            storage.setDelegate(Some(ProtocolObject::from_ref(&*editor)));
        }
        if let Some(content) = editor.textContentStorage() {
            unsafe { content.setDelegate(Some(ProtocolObject::from_ref(&*editor))) };
        }
        editor.setDelegate(Some(ProtocolObject::from_ref(&*editor)));
        let _ = editor.ivars().finder.set(Finder::new(mtm, &editor));
        editor.setFrame(frame);
        let center = NSNotificationCenter::defaultCenter();
        for name in unsafe {
            [
                NSUndoManagerDidUndoChangeNotification,
                NSUndoManagerDidRedoChangeNotification,
            ]
        } {
            unsafe {
                let undo = editor.ivars().undo.get();
                let undo = undo.map(|undo| -> &AnyObject { undo.as_ref() });
                center.addObserver_selector_name_object(&editor, sel!(undoFinished:), Some(name), undo);
            }
        }
        for name in unsafe { [NSWindowDidBecomeKeyNotification, NSWindowDidResignKeyNotification] } {
            unsafe {
                center.addObserver_selector_name_object(&editor, sel!(activityChanged:), Some(name), None);
            }
        }
        unsafe {
            center.addObserver_selector_name_object(
                &editor,
                sel!(visibilityChanged:),
                Some(NSWindowDidChangeOcclusionStateNotification),
                None,
            );
        }
        editor
    }

    pub fn in_scroll_view(&self, mtm: MainThreadMarker, frame: NSRect) -> Retained<NSScrollView> {
        let scroll = Scroll::new(mtm, frame);
        scroll.setAutomaticallyAdjustsContentInsets(false);
        scroll.setHasVerticalScroller(true);
        scroll.setAutohidesScrollers(true);
        scroll.setMinMagnification(theme::ZOOMS[0]);
        scroll.setMaxMagnification(theme::ZOOMS[theme::ZOOMS.len() - 1]);
        scroll.setDocumentView(Some(self));
        if let Some(finder) = self.finder() {
            finder.set_container(&scroll);
        }
        self.fit_width();
        scroll.into_super()
    }

    pub fn load(&self, source: &str, folder: &Path) {
        self.ivars().waiting.take();
        self.ivars().is_reading.set(false);
        {
            let mut state = self.ivars().state.borrow_mut();
            state.blocks.clear();
            state.caret = None;
            state.styler.set_folder(folder);
            self.ivars().far_tables.take();
        }
        let text = source.trim_start_matches(BOM);
        self.ivars().boms.set((source.len() - text.len()) / BOM.len());
        self.setEditable(false);
        self.setString(&NSString::from_str(text));
        self.setSelectedRange(NSRange::new(0, 0));
        if let Some(undo) = self.ivars().undo.get() {
            undo.removeAllActions();
        }
        self.ivars().stale.set(true);
        self.scroll_to_top();
        self.restyle_changes();
        self.scroll_to_top();
    }

    pub fn set_folder(&self, folder: &Path) {
        {
            let mut state = self.ivars().state.borrow_mut();
            state.styler.set_folder(folder);
            self.ivars().far_tables.take();
            state.blocks.clear();
        }
        self.ivars().stale.set(true);
        self.resize(|| self.restyle_changes());
    }

    pub fn on_edited(&self, call: impl Fn() + 'static) {
        let _ = self.ivars().on_edited.set(Box::new(call));
    }

    pub fn on_link(&self, call: impl Fn(&str) + 'static) {
        let _ = self.ivars().on_link.set(Box::new(call));
    }

    pub fn text_mark(&self) -> u64 {
        self.ivars().text_mark.get()
    }

    fn may_undo(&self, item: &NSMenuItem) -> Option<bool> {
        let is_undo = item.action() == Some(sel!(undo:));
        if !is_undo && item.action() != Some(sel!(redo:)) {
            return None;
        }
        let Some(undo) = self.undoManager() else {
            return Some(false);
        };
        let (title, is_possible) = match is_undo {
            true => (undo.undoMenuItemTitle(), undo.canUndo() || self.hasMarkedText()),
            false => (undo.redoMenuItemTitle(), undo.canRedo()),
        };
        item.setTitle(&title);
        Some(is_possible)
    }

    pub fn finish_input(&self) {
        self.end_composition();
        self.restyle_changes();
    }

    fn end_composition(&self) {
        if self.hasMarkedText() {
            self.unmarkText();
            if let Some(context) = self.inputContext() {
                context.discardMarkedText();
            }
            self.ivars().stale.set(true);
        }
    }

    pub fn finder(&self) -> Option<&Finder> {
        self.ivars().finder.get().map(|finder| &**finder)
    }

    pub fn redraw(&self) {
        redraw_all(self);
    }

    pub fn open_target(&self, target: &str) {
        if links::is_openable(target) {
            open_in_browser(target);
        } else if let Some(open) = self.ivars().on_link.get() {
            open(target);
        }
    }

    pub fn source(&self) -> String {
        let bom = BOM.repeat(self.ivars().boms.get());
        format!("{bom}{}", self.text(NSRange::new(0, self.string().length())))
    }

    fn text(&self, range: NSRange) -> String {
        text_in(&self.string(), range)
    }

    pub fn is_reading(&self) -> bool {
        self.ivars().is_reading.get()
    }

    pub fn set_reading(&self, is_reading: bool) {
        self.finish_input();
        let ivars = self.ivars();
        if ivars.is_reading.replace(is_reading) == is_reading {
            return;
        }
        if is_reading {
            ivars.was_editable.set(self.isEditable());
            self.setEditable(false);
            self.move_caret(None);
        } else {
            self.setEditable(ivars.was_editable.get());
            self.follow_selection();
        }
    }

    pub fn on_press(&self, call: impl Fn(&Editor) + 'static) {
        let _ = self.ivars().on_press.set(Box::new(call));
    }

    fn with_block<T>(&self, location: usize, find: impl FnOnce(&Block, usize) -> Option<T>) -> Option<T> {
        if self.hasMarkedText() {
            return None;
        }
        let state = self.ivars().state.try_borrow().ok()?;
        let block = &state.blocks[block_at(&state.blocks, location)?];
        find(block, location - block.start)
    }

    pub fn is_active(&self) -> bool {
        self.ivars().focused.get() && self.window().is_some_and(|window| window.isKeyWindow())
    }

    fn is_editing(&self) -> bool {
        self.ivars().focused.get() && self.isEditable() && !self.ivars().is_marking.get()
    }

    pub fn set_format(&self, format: Format) {
        self.ivars().format.set(format);
    }

    pub fn is_all_code(&self) -> bool {
        matches!(self.ivars().format.get(), Format::Code(_))
    }

    pub fn set_covered(&self, is_covered: bool) {
        self.ivars().is_covered.set(is_covered);
    }

    pub fn is_covered(&self) -> bool {
        self.ivars().is_covered.get()
    }

    pub fn on_files(&self, call: impl Fn(Vec<PathBuf>) + 'static) {
        let _ = self.ivars().on_files.set(Box::new(call));
    }

    fn open_files_in(&self, info: &AnyObject) -> bool {
        let Some(files) = drops::files_in(info) else {
            return false;
        };
        if let Some(call) = self.ivars().on_files.get() {
            call(files);
        }
        true
    }

    pub fn tell_press(&self) {
        if let Some(call) = self.ivars().on_press.get() {
            call(self);
        }
    }

    fn own_layout(&self) -> Option<Retained<Layout>> {
        self.textLayoutManager()?.downcast::<Layout>().ok()
    }
}

pub(super) fn meets(a: NSRect, b: NSRect) -> bool {
    a.origin.x < b.origin.x + b.size.width
        && b.origin.x < a.origin.x + a.size.width
        && a.origin.y < b.origin.y + b.size.height
        && b.origin.y < a.origin.y + a.size.height
}

fn text_in(text: &NSString, range: NSRange) -> String {
    let mut units = vec![0u16; range.length];
    if let Some(buffer) = NonNull::new(units.as_mut_ptr()) {
        unsafe { text.getCharacters_range(buffer, range) };
    }
    String::from_utf16_lossy(&units)
}

fn breaks_row(text: &str) -> bool {
    text.len() > 1 && text.contains(['|', '\n', '\r'])
}

fn starts_row(text: &NSString) -> bool {
    if text.length() == 0 {
        return true;
    }
    let units = (0..text.length()).map(|index| text.characterAtIndex(index));
    let mut visible = units.skip_while(|unit| matches!(unit, 0x09 | 0x20));
    match visible.next() {
        Some(0x7C) => true,
        Some(0x0A | 0x0D) => visible.all(|unit| matches!(unit, 0x0A | 0x0D)),
        _ => false,
    }
}

fn open_in_browser(target: &str) {
    if let Some(url) = NSURL::URLWithString(&NSString::from_str(target)) {
        NSWorkspace::sharedWorkspace().openURL(&url);
    }
}

fn redraw_all(view: &NSView) {
    view.setNeedsDisplay(true);
    for child in view.subviews() {
        redraw_all(&child);
    }
}
