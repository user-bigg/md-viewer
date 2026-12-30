use std::{
    cell::{Cell, OnceCell, RefCell},
    ffi::c_void,
    ops::Range,
    path::{Path, PathBuf},
    ptr::NonNull,
};

use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, NSObjectProtocol, ProtocolObject, Sel},
    sel,
};
use objc2_app_kit::{
    NSApplication, NSAutoresizingMaskOptions, NSColor, NSDragOperation, NSEvent, NSEventModifierFlags,
    NSEventType, NSPasteboard, NSPasteboardTypeString, NSScrollView, NSTextContainer,
    NSTextContentManagerDelegate, NSTextContentStorage, NSTextContentStorageDelegate, NSTextDelegate,
    NSTextElement, NSTextFinderAction, NSTextInputClient, NSTextLayoutFragment, NSTextLayoutManager,
    NSTextLayoutManagerDelegate, NSTextLocation, NSTextParagraph, NSTextStorage, NSTextStorageDelegate,
    NSTextStorageEditActions, NSTextStorageObserving, NSTextView, NSTextViewDelegate,
    NSTextViewportLayoutController, NSToolTipTag, NSView, NSWindowDidBecomeKeyNotification,
    NSWindowDidResignKeyNotification, NSWorkspace,
};
use objc2_foundation::{
    NSArray, NSAttributedString, NSCopying, NSInteger, NSNotFound, NSNotification, NSNotificationCenter,
    NSPoint, NSRange, NSRect, NSSize, NSString, NSURL, NSUndoManager, NSUndoManagerDidRedoChangeNotification,
    NSUndoManagerDidUndoChangeNotification,
};

use super::{
    drops,
    finder::Finder,
    fragment::{self, Fragment},
    layout::Layout,
    scroll::Scroll,
    styler::Styler,
    theme,
};
use crate::core::{
    cells::{self, CopiedCells},
    files,
    formats::Format,
    indent::{self, Shift},
    keys::{self, Edit, Key},
    lines::{self, MarkerKind},
    links,
    markdown::{self, Block},
    nest, offsets,
    settings::{Action, Shortcut},
    style::{StyledLine, TableLook},
    table::{self, Direction, RowKind},
    table_keys,
};

mod caret;
mod form;
mod hints;
mod mouse;
mod place;
mod width;

type FilesHandler = Box<dyn Fn(Vec<PathBuf>)>;
type PressHandler = Box<dyn Fn(&Editor)>;
type LinkHandler = Box<dyn Fn(&str)>;
type ShiftLines = fn(&[Block], &[u16], &Range<usize>, Shift) -> Option<(Edit, Range<usize>)>;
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
    content: OnceCell<Retained<NSTextContentStorage>>,
    hints: RefCell<Vec<NSToolTipTag>>,
    hinted: RefCell<Vec<(NSRect, String)>>,
    selects_drawn: Cell<bool>,
    is_dragging: Cell<bool>,
    is_form: Cell<bool>,
    is_reading: Cell<bool>,
    is_covered: Cell<bool>,
    format: Cell<Format>,
    marks: RefCell<Vec<Mark>>,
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
    edited: bool,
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
const LARGE_CUT: NSInteger = 2_000;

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
            if self.selects_cells(false) {
                unsafe { self.copy(sender) };
                self.clear_selected_cells(false);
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
            if !self.press(Key::Delete) {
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
                let _: () = unsafe { msg_send![super(self), insertText: text, replacementRange: range] };
            }
        }

        #[unsafe(method(setMarkedText:selectedRange:replacementRange:))]
        fn set_marked_text(&self, text: &AnyObject, selected: NSRange, range: NSRange) {
            if !self.hasMarkedText() && (range.location == NSNotFound as usize || range == self.selectedRange()) {
                self.clear_selected_cells(true);
                self.start_paragraph_below_table();
                self.settle_in_cell();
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
            if !self.press(Key::Backspace) && !self.delete_badge() {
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
                if delta < -LARGE_CUT
                    && let Some(layout) = self.own_layout()
                {
                    layout.distrust_heights();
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
        let content = NSTextContentStorage::new();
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
            state.edited = false;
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

    pub fn finish_input(&self) {
        if self.hasMarkedText() {
            self.unmarkText();
            self.ivars().stale.set(true);
        }
        self.restyle_changes();
    }

    pub fn finder(&self) -> Option<&Finder> {
        self.ivars().finder.get().map(|finder| &**finder)
    }

    pub fn redraw(&self) {
        redraw_all(self);
    }

    pub fn replace_all(&self, source: &str) {
        self.wait_for_keys(None);
        self.finish_input();
        let text = source.trim_start_matches(BOM);
        self.ivars().boms.set((source.len() - text.len()) / BOM.len());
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
        if let Some(storage) = unsafe { self.textStorage() } {
            let inserted = String::from_utf16_lossy(&new[start..new.len() - tail]);
            let range = NSRange::new(start, old.len() - tail - start);
            storage.replaceCharactersInRange_withString(range, &NSString::from_str(&inserted));
        }
        self.ivars().stale.set(true);
        self.restyle_changes();
        if let Some(undo) = self.ivars().undo.get() {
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

    fn insert_own_newline(&self) -> bool {
        let newline = self.ivars().state.borrow().newline;
        let is_own = !newline.is_empty() && newline != "\n" && self.isEditable();
        if is_own {
            unsafe {
                self.insertText_replacementRange(&NSString::from_str(newline), self.selectedRange());
            }
        }
        is_own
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

    pub fn change_to(&self, source: &str) -> bool {
        self.finish_input();
        let new: Vec<u16> = source.trim_start_matches(BOM).encode_utf16().collect();
        self.change_part(0, self.string().length(), &new)
    }

    fn change_part(&self, start: usize, length: usize, new: &[u16]) -> bool {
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
        if self.hasMarkedText() {
            self.unmarkText();
            self.ivars().stale.set(true);
        }
        self.restyle_changes();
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

    fn delete_word_in_cell(&self, command: &str) -> bool {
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

    fn selects_cells(&self, keeps_rows: bool) -> bool {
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

    fn clear_selected_cells(&self, keeps_rows: bool) -> bool {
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

    fn drop_selection_in_cell(&self, is_kept: bool) {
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

    fn press(&self, key: Key) -> bool {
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

    fn with_selected_cells<T>(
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

    fn paste_cells(&self, copied: &str) -> bool {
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

    fn settle_in_cell(&self) {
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

    fn with_block<T>(&self, location: usize, find: impl FnOnce(&Block, usize) -> Option<T>) -> Option<T> {
        if self.hasMarkedText() {
            return None;
        }
        let state = self.ivars().state.try_borrow().ok()?;
        let block = &state.blocks[block_at(&state.blocks, location)?];
        find(block, location - block.start)
    }

    fn is_at_cell_edge(&self, direction: Direction) -> bool {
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

    fn drawn_place(&self) -> Option<(usize, usize)> {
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

    fn keep_column(&self, row: usize, column: usize) -> bool {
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

    fn edit_block(&self, change: impl Fn(&Block, &[u16], usize, &str) -> Option<Edit>) -> bool {
        self.selectedRange().length == 0
            && self.edit_selection(|block, text, selection, newline| {
                change(block, text, selection.start, newline)
            })
    }

    fn edit_selection(&self, change: impl Fn(&Block, &[u16], Range<usize>, &str) -> Option<Edit>) -> bool {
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

    fn shift_code(&self, direction: Shift) -> bool {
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

    fn shift_item(&self, direction: Shift) -> bool {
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

    fn apply_edit(&self, edit: Edit) {
        let caret = edit.caret;
        self.replace(edit);
        self.scrollRangeToVisible(NSRange::new(caret, 0));
    }

    fn replace(&self, edit: Edit) {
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

    pub fn is_active(&self) -> bool {
        self.ivars().focused.get() && self.window().is_some_and(|window| window.isKeyWindow())
    }

    fn selects_table(&self) -> bool {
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

    fn is_below_table(&self) -> bool {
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

    fn start_paragraph_below_table(&self) {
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

    fn delete_badge(&self) -> bool {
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

    fn is_on_table_rule(&self) -> bool {
        self.table_look()
            .is_some_and(|(look, ..)| look.kind == RowKind::Delimiter)
    }

    fn leave_table_syntax(&self, direction: Direction) {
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

    fn follow_selection(&self) {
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

    fn restyle_changes(&self) {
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

    fn move_caret(&self, caret: Option<usize>) {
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

    fn refresh_later(&self) {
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

    fn set_styles(&self, state: &mut State, lines: &[StyledLine]) {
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
    fn style(&self, block: &Block) -> Vec<StyledLine> {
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

fn block_at(blocks: &[Block], position: usize) -> Option<usize> {
    blocks
        .partition_point(|block| block.start <= position)
        .checked_sub(1)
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

fn redraw_all(view: &NSView) {
    view.setNeedsDisplay(true);
    for child in view.subviews() {
        redraw_all(&child);
    }
}
