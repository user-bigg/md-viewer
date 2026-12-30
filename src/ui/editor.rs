use std::{
    cell::{Cell, OnceCell, RefCell},
    ffi::c_void,
    ops::Range,
    path::{Path, PathBuf},
    ptr::{NonNull, null_mut},
};

use block2::RcBlock;
use objc2::{
    AnyThread, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject, Bool, NSObjectProtocol, ProtocolObject, Sel},
    sel,
};
use objc2_app_kit::{
    NSApplication, NSAutoresizingMaskOptions, NSBeep, NSColor, NSCursor, NSDragOperation, NSEvent,
    NSEventMask, NSEventModifierFlags, NSEventType, NSPasteboard, NSPasteboardTypeString, NSScrollView,
    NSSelectionAffinity, NSTextContainer, NSTextContentManagerDelegate, NSTextContentStorage,
    NSTextContentStorageDelegate, NSTextDelegate, NSTextElement, NSTextFinderAction, NSTextInputClient,
    NSTextInsertionIndicator, NSTextLayoutFragment, NSTextLayoutFragmentEnumerationOptions,
    NSTextLayoutManager, NSTextLayoutManagerDelegate, NSTextLocation, NSTextParagraph, NSTextRange,
    NSTextSelectionDataSource, NSTextStorage, NSTextStorageDelegate, NSTextStorageEditActions,
    NSTextStorageObserving, NSTextView, NSTextViewDelegate, NSTextViewportLayoutController, NSToolTipTag,
    NSView, NSWindowDidBecomeKeyNotification, NSWindowDidResignKeyNotification, NSWorkspace,
};
use objc2_foundation::{
    NSArray, NSAttributedString, NSCopying, NSEdgeInsets, NSInteger, NSNotFound, NSNotification,
    NSNotificationCenter, NSPoint, NSRange, NSRect, NSSize, NSString, NSUInteger, NSURL, NSUndoManager,
    NSUndoManagerDidRedoChangeNotification, NSUndoManagerDidUndoChangeNotification,
};

use super::{
    drops,
    finder::Finder,
    fragment::{self, Decoration, Fragment},
    layout::{Layout, edge, has_right_to_left},
    ruler,
    scroll::Scroll,
    styler::{self, Styler},
    tables::DrawnCell,
    theme,
};
use crate::core::{
    cells::{self, CopiedCells},
    files,
    formats::Format,
    indent::{self, Shift},
    keys::{self, Edit, Key},
    lines::{self, LineKind, MarkerKind},
    links,
    markdown::{self, Block, SpanKind},
    nest, offsets,
    settings::{self, Action, Shortcut},
    style::{Face, StyledLine, TableLook},
    table::{self, Direction, RowKind},
    table_keys,
};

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

struct Hit {
    decoration: Retained<Decoration>,
    drawn_top: f64,
    location: usize,
    point: NSPoint,
}

impl Hit {
    fn is_checkbox(&self) -> bool {
        let look = &self.decoration.details().look;
        let left = theme::GUTTER + theme::indent(&look.nesting);
        let box_x = left - theme::CHECKBOX_OFFSET - 4.0..left - 2.0;
        let top = theme::gap(look.gap);
        let box_y = top..top + theme::line_height(&look.kind);
        matches!(look.marker, Some(MarkerKind::Task(_)))
            && box_x.contains(&self.point.x)
            && box_y.contains(&self.point.y)
    }

    fn is_image(&self) -> bool {
        let details = self.decoration.details();
        let is_source = details.look.revealed && self.point.y < theme::line_height(&LineKind::Text);
        details.image.is_some() && !is_source
    }
}

const CELLS_TYPE: &str = "md-viewer.table-cells";
const WAITING_NOTE: &str = "Press new keys, ⌫ to turn off, Esc to cancel";
const LETTERS_MEASURED: usize = 4_000;
const BADGE_HINT: &str = "Invisible character";
const HINT_DELAY: f64 = 0.1;
const SCROLL_PERIOD: f64 = 0.05;
const BOM: &str = "\u{feff}";
const NEAR_TEXT: usize = 12_000;
const LARGE_CUT: NSInteger = 2_000;
const HIDDEN_CARET: f64 = -1000.0;
const RESTORE_ATTEMPTS: usize = 6;
const LINE_EDGE: f64 = 2.0;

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

    fn scroll_to_top(&self) {
        if let Some(scroll) = self.enclosingScrollView() {
            let clip = scroll.contentView();
            clip.scrollToPoint(NSPoint::ZERO);
            scroll.reflectScrolledClipView(&clip);
        }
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

    pub fn place(&self) -> Place {
        Place {
            top: self.anchor(),
            selection: self.selectedRange(),
            is_editing: self.isEditable(),
        }
    }

    pub fn go_to(&self, place: &Place) {
        let length = self.string().length();
        let start = place.selection.location.min(length);
        let end = place.selection.end().min(length);
        self.setEditable(place.is_editing && !self.is_reading());
        self.setSelectedRange(NSRange::new(start, end - start));
        if !self.isEditable() {
            self.move_caret(None);
        }
        if let Some(mut top) = place.top {
            top.location = top.location.min(length as NSInteger);
            self.restore(&top);
        }
    }

    pub fn finder(&self) -> Option<&Finder> {
        self.ivars().finder.get().map(|finder| &**finder)
    }

    pub fn show_found(&self, range: NSRange) {
        self.move_caret(Some(range.location));
        self.scrollRangeToVisible(range);
    }

    pub fn redraw(&self) {
        redraw_all(self);
    }

    pub fn reveal(&self, place: Range<usize>) {
        let range = self.show_place(place, 0.0);
        self.ivars().shown_place.take();
        self.setSelectedRange(range);
        self.move_caret(Some(range.location));
        self.showFindIndicatorForRange(range);
    }

    pub fn show_place(&self, place: Range<usize>, covered: f64) -> NSRange {
        let length = self.string().length();
        let range = NSRange::new(
            place.start.min(length),
            place.len().min(length - place.start.min(length)),
        );
        self.setSelectedRange(NSRange::new(range.location, 0));
        self.move_caret(Some(range.location));
        *self.ivars().shown_place.borrow_mut() = Some(range.location..range.end());
        self.bring_shown(range.location, covered / self.zoom());
        self.redraw();
        range
    }

    fn bring_shown(&self, location: usize, covered: f64) {
        let (Some(scroll), Some(manager)) = (self.enclosingScrollView(), self.textLayoutManager()) else {
            return;
        };
        manager.textViewportLayoutController().layoutViewport();
        let Some((fragment, found)) = self.shown_bounds() else {
            return;
        };
        let seen = scroll.contentView().bounds();
        let top = found.origin.y - seen.origin.y;
        if top >= covered && top + found.size.height + theme::VERTICAL_INSET <= seen.size.height {
            return;
        }
        let wanted = (seen.size.height * theme::FOUND_SHARE)
            .max(covered)
            .min((seen.size.height - found.size.height).max(0.0));
        self.restore(&Anchor {
            location: location as NSInteger,
            offset: found.origin.y - fragment.layoutFragmentFrame().origin.y - wanted,
            image_height: None,
        });
    }

    pub fn go_to_section(&self, name: &str) -> bool {
        let is_top = name.is_empty() || name.eq_ignore_ascii_case("top");
        let place = markdown::find_section(&self.string().to_string(), name);
        let Some(place) = place.or(is_top.then_some(0)) else {
            return false;
        };
        self.setSelectedRange(NSRange::new(place, 0));
        let above = match place {
            0 => 0.0,
            _ => self.textContainerOrigin().y - theme::SECTION_GAP,
        };
        self.restore(&Anchor {
            location: place as NSInteger,
            offset: above,
            image_height: None,
        });
        true
    }

    pub fn shown_frame(&self) -> Option<NSRect> {
        self.shown_bounds().map(|(_, frame)| frame)
    }

    pub(super) fn shown_bounds(&self) -> Option<(Retained<Fragment>, NSRect)> {
        let shown = self.shown_place()?;
        let manager = self.textLayoutManager()?;
        let document = manager.documentRange().location();
        let location = manager.locationFromLocation_withOffset(&document, shown.start as NSInteger)?;
        let range = NSTextRange::initWithLocation(NSTextRange::alloc(), &location);
        manager.ensureLayoutForRange(&range);
        let fragment = manager.textLayoutFragmentForLocation(&location)?;
        let fragment = fragment.downcast::<Fragment>().ok()?;
        let mut bounds = fragment.match_bounds();
        let (origin, place) = (self.textContainerOrigin(), fragment.layoutFragmentFrame().origin);
        bounds.origin.x += origin.x + place.x;
        bounds.origin.y += origin.y + place.y;
        Some((fragment, bounds))
    }

    pub fn shown_place(&self) -> Option<Range<usize>> {
        self.ivars().shown_place.borrow().clone()
    }

    pub fn set_marks(&self, marks: Vec<Mark>) {
        if self.ivars().marks.replace(marks) != *self.ivars().marks.borrow() {
            self.redraw();
        }
    }

    pub fn marks_in(&self, start: usize, length: usize) -> Vec<Mark> {
        let end = start + length;
        let is_last = end >= self.string().length();
        let marks = self.ivars().marks.borrow();
        let is_here = |mark: &&Mark| match mark.is_gone {
            true => mark.range.start == start || is_last && mark.range.start >= end,
            false => mark.range.start < end && mark.range.end > start,
        };
        marks.iter().filter(is_here).cloned().collect()
    }

    pub fn first_shown(&self) -> usize {
        self.shown_range().map_or(0, |range| range.location)
    }

    pub fn bring(&self, place: usize, below: f64) {
        let place = place.min(self.string().length());
        if place == 0 {
            self.scroll_to_top();
            return;
        }
        self.restore(&Anchor {
            location: place as NSInteger,
            offset: self.textContainerOrigin().y - below / self.zoom(),
            image_height: None,
        });
    }

    pub fn make_room_below(&self, room: f64) {
        if let Some(scroll) = self.enclosingScrollView() {
            scroll.setContentInsets(NSEdgeInsets {
                bottom: room,
                ..scroll.contentInsets()
            });
        }
    }

    pub fn forget_shown(&self) {
        if self.ivars().shown_place.take().is_some() {
            self.redraw();
        }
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

    fn shortcut_at(&self, point: NSPoint) -> Option<(Action, Range<usize>)> {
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

    fn restore_at(&self, point: NSPoint) -> Option<(Action, Shortcut, Range<usize>)> {
        let hit = self.hit(point)?;
        let usual = self.usual_shortcut(hit.location)?;
        let origin = self.textContainerOrigin();
        let place = NSPoint::new(point.x - origin.x, point.y - origin.y);
        let fragment = self.fragment_at(place)?;
        let line = fragment.downcast::<Fragment>().ok()?;
        let bounds = self.restore_area(&line)?;
        contains(bounds, point).then_some(usual)
    }

    fn restore_area(&self, line: &Fragment) -> Option<NSRect> {
        let mut bounds = line.restore_bounds()?;
        let (origin, frame) = (self.textContainerOrigin(), line.layoutFragmentFrame());
        bounds.origin.x += origin.x + frame.origin.x;
        bounds.origin.y += origin.y + frame.origin.y;
        Some(bounds)
    }

    fn wait_for_keys(&self, target: Option<(Action, Range<usize>)>) {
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

    fn press_form(&self, event: &NSEvent, point: NSPoint) {
        let before = self.source();
        let target = self.shortcut_at(point);
        if target.is_some() && event.clickCount() > 1 {
            return;
        }
        self.wait_for_keys(None);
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

    fn take_keys(&self, event: &NSEvent) -> bool {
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

    fn choose_theme_at(&self, position: usize) -> Option<bool> {
        let (start, length) = self.with_block(position, |block, _| Some((block.start, block.len)))?;
        let before = self.text(NSRange::new(start, position - start)).len();
        let list = self.text(NSRange::new(start, length));
        let chosen: Vec<u16> = settings::with_choice(&list, before)?.encode_utf16().collect();
        Some(self.change_part(start, length, &chosen))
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

    fn update_pointer(&self, event: &NSEvent) -> bool {
        let location = match self.window() {
            Some(window) if event.r#type() == NSEventType::FlagsChanged => {
                window.mouseLocationOutsideOfEventStream()
            }
            _ => event.locationInWindow(),
        };
        let scroll = self.enclosingScrollView();
        let scroll = scroll.and_then(|scroll| scroll.downcast::<Scroll>().ok());
        if scroll.is_some_and(|scroll| scroll.ruler().is_some_and(|ruler| ruler.covers_mouse(location))) {
            self.ivars().pointer.set(Pointer::Arrow);
            ruler::cursor().set();
            return true;
        }
        let point = self.convertPoint_fromView(location, None);
        let is_inside = contains(self.visibleRect(), point);
        let is_command = event.modifierFlags().contains(NSEventModifierFlags::Command);
        let opens_links = is_command || self.is_reading();
        let link = self.link_at(point).filter(|_| opens_links && is_inside);
        let hit = self.hit(point).filter(|_| is_inside && !self.is_reading());
        let is_choice = is_inside && (self.shortcut_at(point).is_some() || self.restore_at(point).is_some());
        let pointer = if link.is_some() || is_choice {
            Pointer::Hand
        } else if hit.is_some_and(|hit| hit.is_checkbox() || hit.is_image()) {
            Pointer::Arrow
        } else {
            Pointer::Text
        };

        let previous = self.ivars().pointer.replace(pointer);
        match pointer {
            Pointer::Hand => NSCursor::pointingHandCursor().set(),
            Pointer::Arrow => NSCursor::arrowCursor().set(),
            Pointer::Text if previous != Pointer::Text && is_inside => NSCursor::IBeamCursor().set(),
            Pointer::Text => {}
        }
        pointer != Pointer::Text
    }

    pub fn link_at(&self, point: NSPoint) -> Option<(NSRange, String)> {
        let origin = self.textContainerOrigin();
        let point = NSPoint::new(point.x - origin.x, point.y - origin.y);
        let manager = self.textLayoutManager()?;
        let fragment = self.fragment_at(point)?;
        let frame = fragment.layoutFragmentFrame();
        let start = fragment.rangeInElement().location();
        let document = manager.documentRange().location();
        let start = manager.offsetFromLocation_toLocation(&document, &start) as NSUInteger;
        let local = NSPoint::new(point.x - frame.origin.x, point.y - frame.origin.y);
        let (range, target) = fragment.downcast::<Fragment>().ok()?.link_at(local)?;
        Some((NSRange::new(start + range.start, range.len()), target))
    }

    pub fn prepare_hints_later(&self) {
        let none = None::<&AnyObject>;
        unsafe {
            let class: &AnyClass = Self::class();
            let _: () = msg_send![
                class,
                cancelPreviousPerformRequestsWithTarget: self,
                selector: sel!(prepareHints),
                object: none
            ];
            let _: () = msg_send![self, performSelector: sel!(prepareHints), withObject: none, afterDelay: HINT_DELAY];
        }
    }

    pub fn hint_of(&self, tag: NSToolTipTag) -> Option<String> {
        let index = self.ivars().hints.borrow().iter().position(|hint| *hint == tag)?;
        self.ivars()
            .hinted
            .borrow()
            .get(index)
            .map(|(_, text)| text.clone())
    }

    pub fn hinted_areas(&self) -> Vec<(NSRect, String)> {
        self.ivars().hinted.borrow().clone()
    }

    fn prepare_hints(&self) {
        if self.ivars().stale.get() {
            return;
        }
        let badges = self.shown_hints();
        if *self.ivars().hinted.borrow() == badges {
            return;
        }
        for tag in self.ivars().hints.take() {
            self.removeToolTip(tag);
        }
        let add = |(bounds, _): &(NSRect, String)| unsafe {
            self.addToolTipRect_owner_userData(*bounds, self, null_mut())
        };
        let tags = badges.iter().map(add).collect();
        self.ivars().hints.replace(tags);
        self.ivars().hinted.replace(badges);
    }

    fn image_hint(&self, line: &Fragment, start: usize) -> Option<(NSRect, String)> {
        let bounds = line.image_bounds()?;
        let source = self.with_block(start, |block, local| {
            let line = block.lines.iter().find(|line| line.range.contains(&local))?;
            let mut spans = block.spans.iter();
            let image =
                spans.find(|span| span.kind == SpanKind::Image && line.range.contains(&span.range.start))?;
            Some(NSRange::new(
                block.start + image.content.start,
                image.content.len(),
            ))
        })?;
        let text = markdown::plain_description(&self.text(source));
        let decoration = line.decoration()?;
        let origin = self.textContainerOrigin();
        let x = origin.x + theme::GUTTER + theme::indent(&decoration.details().look.nesting);
        let y = origin.y + line.layoutFragmentFrame().origin.y + bounds.origin.y;
        let bounds = NSRect::new(NSPoint::new(x, y), bounds.size);
        (!text.trim().is_empty()).then_some((bounds, text))
    }

    fn shown_hints(&self) -> Vec<(NSRect, String)> {
        let badges = RefCell::new(Vec::new());
        let Some(manager) = self.textLayoutManager() else {
            return Vec::new();
        };
        let Some(shown) = manager.textViewportLayoutController().viewportRange() else {
            return Vec::new();
        };
        let bottom = {
            let visible = self.visibleRect();
            visible.origin.y + visible.size.height - self.textContainerOrigin().y
        };
        let collect = RcBlock::new(|fragment: NonNull<NSTextLayoutFragment>| {
            let fragment = unsafe { fragment.as_ref() };
            if fragment.layoutFragmentFrame().origin.y > bottom {
                return Bool::NO;
            }
            if let Some(line) = fragment.downcast_ref::<Fragment>() {
                let marks = self.badges_in(line).into_iter();
                let mut badges = badges.borrow_mut();
                badges.extend(marks.map(|bounds| (bounds, BADGE_HINT.to_owned())));
                let start = manager.offsetFromLocation_toLocation(
                    &manager.documentRange().location(),
                    &line.rangeInElement().location(),
                );
                badges.extend(self.image_hint(line, start as usize));
                let usual = self.usual_shortcut(start as usize);
                let area = usual.and_then(|usual| Some((self.restore_area(line)?, usual.1)));
                badges.extend(area.map(|(bounds, usual)| (bounds, format!("Restore {usual}"))));
            }
            Bool::YES
        });
        let options = NSTextLayoutFragmentEnumerationOptions::empty();
        manager.enumerateTextLayoutFragmentsFromLocation_options_usingBlock(
            Some(&shown.location()),
            options,
            &collect,
        );
        drop(collect);
        let visible = self.visibleRect();
        let mut badges = badges.into_inner();
        badges.retain(|(bounds, _)| meets(*bounds, visible));
        badges
    }

    fn badges_in(&self, line: &Fragment) -> Vec<NSRect> {
        let Some(decoration) = line.decoration().filter(|line| line.details().look.has_specials) else {
            return Vec::new();
        };
        let origin = self.textContainerOrigin();
        let frame = line.layoutFragmentFrame();
        let moved = |bounds: NSRect, x: f64| {
            let y = origin.y + frame.origin.y + bounds.origin.y;
            NSRect::new(NSPoint::new(origin.x + x + bounds.origin.x, y), bounds.size)
        };
        let badges = line.badges().into_iter();
        let mut badges: Vec<_> = badges.map(|badge| moved(badge.bounds, frame.origin.x)).collect();
        let details = decoration.details();
        let live = details.look.table.and_then(|table| table.live);
        let left = theme::GUTTER + theme::indent(&details.look.nesting);
        let top = line.drawn_top();
        for (column, cell) in details.row.iter().flat_map(|row| row.cells.iter().enumerate()) {
            if live.is_some_and(|live| live.column == column) {
                continue;
            }
            for mut part in fragment::parts_in_cell(&cell.text, cell.bounds, &cell.badges()) {
                part.frame.origin.y += top;
                badges.push(moved(part.frame, left));
            }
        }
        badges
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

    fn drawn_offset(&self, point: NSPoint) -> Option<usize> {
        let hit = self.hit(point)?;
        let details = hit.decoration.details();
        let row = details.row.as_ref()?;
        let x = hit.point.x - theme::GUTTER - theme::indent(&details.look.nesting);
        let is_near =
            |cell: &DrawnCell| x < cell.bounds.origin.x + cell.bounds.size.width + theme::TABLE_GAP / 2.0;
        let column = row.cells.iter().position(is_near).unwrap_or(row.cells.len() - 1);
        let live = details.look.table.and_then(|table| table.live);
        if live.is_some_and(|live| live.column == column) {
            return None;
        }
        let cell = &row.cells[column];
        let place = NSPoint::new(x, hit.point.y - hit.drawn_top);
        let index = fragment::index_in_cell(&cell.text, cell.bounds, place);
        Some(hit.location + cell.source_at(index))
    }

    fn inside_live_cell(&self, point: NSPoint) -> Option<NSPoint> {
        let hit = self.hit(point)?;
        let details = hit.decoration.details();
        let live = details.look.table?.live?;
        let bounds = details.row.as_ref()?.cells[live.column].bounds;
        let origin = self.textContainerOrigin();
        let left = origin.x + theme::GUTTER + theme::indent(&details.look.nesting) + bounds.origin.x;
        let top = point.y - hit.point.y + hit.drawn_top + bounds.origin.y;
        Some(NSPoint::new(
            point.x.clamp(left, left + bounds.size.width),
            point
                .y
                .clamp(top + LINE_EDGE, top + bounds.size.height - LINE_EDGE),
        ))
    }

    fn offset_at(&self, point: NSPoint) -> usize {
        self.drawn_offset(point).unwrap_or_else(|| {
            let point = self.inside_live_cell(point).unwrap_or(point);
            let offset = self.characterIndexForInsertionAtPoint(point);
            match self.cell_at(point) {
                Some(cell) => offset.clamp(cell.start, cell.end),
                None => self.past_closed_prefix(offset),
            }
        })
    }

    fn past_closed_prefix(&self, offset: usize) -> usize {
        let caret = self.ivars().state.try_borrow().ok().and_then(|state| state.caret);
        let start = self.with_block(offset, |block, local| {
            let mut lines = block.lines.iter();
            let line = lines.find(|line| line.prefix.contains(&local))?;
            let is_open = caret
                .and_then(|caret| caret.checked_sub(block.start))
                .is_some_and(|caret| line.prefix.contains(&caret));
            (!is_open).then_some(block.start + line.prefix.end)
        });
        start.unwrap_or(offset)
    }

    fn drag_from_drawn_cell(&self, event: &NSEvent) -> bool {
        let place = |event: &NSEvent| self.convertPoint_fromView(event.locationInWindow(), None);
        let is_drawn = |hit: Hit| hit.decoration.details().row.is_some();
        let Some(window) = self
            .window()
            .filter(|_| self.hit(place(event)).is_some_and(is_drawn))
        else {
            return false;
        };
        let start = self.offset_at(place(event));
        self.setEditable(true);
        window.makeFirstResponder(Some(self));
        self.ivars().is_dragging.set(true);
        let mask = NSEventMask::LeftMouseDragged | NSEventMask::LeftMouseUp | NSEventMask::Periodic;
        let mut last: Option<Retained<NSEvent>> = None;
        NSEvent::startPeriodicEventsAfterDelay_withPeriod(SCROLL_PERIOD, SCROLL_PERIOD);
        while let Some(next) = window.nextEventMatchingMask(mask) {
            match next.r#type() {
                NSEventType::LeftMouseUp => break,
                NSEventType::LeftMouseDragged => last = Some(next),
                _ if last.as_ref().is_none_or(|last| !self.autoscroll(last)) => continue,
                _ => {}
            }
            if let Some(last) = &last {
                self.select_between(start, self.offset_at(place(last)));
            }
        }
        NSEvent::stopPeriodicEvents();
        self.ivars().is_dragging.set(false);
        if last.is_none() || self.selectedRange().length == 0 {
            self.start_editing_at(start);
        } else {
            self.follow_selection();
        }
        true
    }

    fn end_in_drawn_cell(&self, start: usize) -> bool {
        let place = self.released_mouse().filter(|_| self.selectedRange().length > 0);
        let end = place.and_then(|place| self.drawn_offset(place));
        if let Some(end) = end {
            self.select_between(start, end);
        }
        end.is_some()
    }

    fn select_between(&self, start: usize, end: usize) {
        let range = NSRange::from(start.min(end)..start.max(end));
        if self.selectedRange() != range {
            self.setSelectedRange(range);
        }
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

    fn toggle_task_at(&self, point: NSPoint) -> bool {
        self.hit(point)
            .is_some_and(|hit| hit.is_checkbox() && self.toggle_task(hit.location))
    }

    fn cell_at(&self, point: NSPoint) -> Option<Range<usize>> {
        let hit = self.hit(point)?;
        let state = self.ivars().state.try_borrow().ok()?;
        let block = &state.blocks[block_at(&state.blocks, hit.location)?];
        let index = table::row_at(&block.lines, hit.location - block.start)?;
        let row = block.lines[index].row.as_ref()?;
        let styled = state.style(block);
        let x = hit.point.x - theme::GUTTER - theme::indent(&styled[index].look.nesting);
        let ends = &styled[index].column_ends;
        let column = ends.iter().position(|end| x < end + theme::TABLE_GAP / 2.0);
        let last = row.cells.len().checked_sub(1)?;
        let cell = &row.cells[column.unwrap_or(last).min(last)];
        (row.kind != RowKind::Delimiter)
            .then(|| block.start + cell.content.start..block.start + cell.content.end)
    }

    fn stay_in_cell(&self, cell: &Range<usize>, clicks: NSInteger) {
        let selection = self.selectedRange();
        let (mut start, mut end) = (selection.location, selection.end());
        if selection.length > 0 && clicks == 1 {
            let Some(last) = self.released_mouse().and_then(|place| self.cell_at(place)) else {
                return;
            };
            start = start.max(cell.start.min(last.start));
            end = end.min(cell.end.max(last.end)).max(start);
        }
        let is_before = end < cell.start || start < end && end == cell.start;
        let is_after = start > cell.end || start < end && start == cell.end;
        if (is_before || is_after) && (start == end || clicks > 1) {
            start = if is_before { cell.start } else { cell.end };
            end = start;
        }
        if (start, end) != (selection.location, selection.end()) {
            self.setSelectedRange(NSRange::new(start, end - start));
        }
    }

    fn released_mouse(&self) -> Option<NSPoint> {
        let event = NSApplication::sharedApplication(self.mtm()).currentEvent()?;
        let is_release = event.r#type() == NSEventType::LeftMouseUp;
        is_release.then(|| self.convertPoint_fromView(event.locationInWindow(), None))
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

    fn start_editing_at(&self, location: usize) {
        self.setEditable(true);
        if let Some(window) = self.window() {
            window.makeFirstResponder(Some(self));
        }
        self.move_caret(Some(location));
        self.setSelectedRange(NSRange::new(location, 0));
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

    fn click_image(&self, point: NSPoint, clicks: NSInteger) -> bool {
        let Some(hit) = self.hit(point).filter(Hit::is_image) else {
            return false;
        };
        if clicks == 2 {
            self.start_editing_at(hit.location);
            self.scroll_to_line_above(hit.location);
        }
        true
    }

    fn fragment_at(&self, point: NSPoint) -> Option<Retained<NSTextLayoutFragment>> {
        if self.hasMarkedText() || self.ivars().stale.get() {
            return None;
        }
        self.textLayoutManager()?.textLayoutFragmentForPosition(point)
    }

    fn hit(&self, point: NSPoint) -> Option<Hit> {
        let origin = self.textContainerOrigin();
        let point = NSPoint::new(point.x - origin.x, point.y - origin.y);
        let manager = self.textLayoutManager()?;
        let fragment = self.fragment_at(point)?;
        let start = fragment.rangeInElement().location();
        let document = manager.documentRange().location();
        let location = manager.offsetFromLocation_toLocation(&document, &start);
        let frame = fragment.layoutFragmentFrame();
        let line = fragment.downcast::<Fragment>().ok()?;
        let decoration = line.decoration()?;
        let lines = line.lines()?;
        let extra = lines.iter().find(|line| line.characterRange().length == 0);
        let bottom = extra.map_or(frame.size.height, |line| line.typographicBounds().origin.y);
        if point.y >= frame.origin.y + bottom {
            return None;
        }
        Some(Hit {
            decoration,
            drawn_top: line.drawn_top(),
            location: location as NSUInteger,
            point: NSPoint::new(point.x, point.y - frame.origin.y),
        })
    }

    fn is_editing(&self) -> bool {
        self.ivars().focused.get() && self.isEditable() && !self.ivars().is_marking.get()
    }

    fn fit_caret(&self) {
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

    fn scroll_to_line_above(&self, location: usize) {
        let Some(scroll) = self.enclosingScrollView() else {
            return;
        };
        let top = scroll.contentView().bounds().origin.y;
        let line = Anchor {
            location: location as NSInteger,
            offset: self.textContainerOrigin().y - theme::REVEAL_MARGIN,
            image_height: None,
        };
        if self.line_top(&line).is_some_and(|line_top| line_top < top) {
            self.restore(&line);
        }
    }

    fn line_top(&self, anchor: &Anchor) -> Option<f64> {
        let manager = self.textLayoutManager()?;
        let document = manager.documentRange().location();
        let location = manager.locationFromLocation_withOffset(&document, anchor.location)?;
        let fragment = manager.textLayoutFragmentForLocation(&location)?;
        Some(fragment.layoutFragmentFrame().origin.y + anchor.offset)
    }

    fn anchor(&self) -> Option<Anchor> {
        let scroll = self.enclosingScrollView()?;
        let top = scroll.contentView().bounds().origin.y;
        let origin = self.textContainerOrigin();
        let manager = self.textLayoutManager()?;
        let point = NSPoint::new(origin.x + theme::GUTTER, (top - origin.y).max(0.0));
        let fragment = manager.textLayoutFragmentForPosition(point)?;
        let start = fragment.rangeInElement().location();
        let document = manager.documentRange().location();
        let frame = fragment.layoutFragmentFrame();
        let decoration = fragment
            .downcast::<Fragment>()
            .ok()
            .and_then(|fragment| fragment.decoration());
        let is_image = decoration.is_some_and(|decoration| decoration.details().image.is_some());
        Some(Anchor {
            location: manager.offsetFromLocation_toLocation(&document, &start),
            offset: top - frame.origin.y,
            image_height: is_image.then_some(frame.size.height),
        })
    }

    pub fn shown_range(&self) -> Option<NSRange> {
        let manager = self.textLayoutManager()?;
        let bounds = self.enclosingScrollView()?.contentView().bounds();
        let top = (bounds.origin.y - self.textContainerOrigin().y).max(0.0);
        let document = manager.documentRange().location();
        let line_at = |y: f64| {
            let line = manager.textLayoutFragmentForPosition(NSPoint::new(theme::GUTTER, y))?;
            let range = line.rangeInElement();
            let start = manager.offsetFromLocation_toLocation(&document, &range.location());
            let end = manager.offsetFromLocation_toLocation(&document, &range.endLocation());
            let above = y - line.layoutFragmentFrame().origin.y;
            let lines = line.downcast::<Fragment>().ok().and_then(|line| line.lines());
            let whole = lines.and_then(|lines| {
                let mut lines = lines.iter();
                let line = lines.find(|line| line.typographicBounds().origin.y >= above - 0.5)?;
                Some(start as usize + line.characterRange().location)
            });
            Some((whole.unwrap_or(end as usize), end as usize))
        };
        let (start, _) = line_at(top)?;
        let covered = self.enclosingScrollView()?.contentInsets().bottom / self.zoom();
        let end = line_at(top + (bounds.size.height - covered).max(0.0))
            .map_or(self.string().length(), |(_, end)| end);
        Some(NSRange::new(start, end.saturating_sub(start)))
    }

    fn restore(&self, anchor: &Anchor) {
        let (Some(scroll), Some(manager)) = (self.enclosingScrollView(), self.textLayoutManager()) else {
            return;
        };
        let document = manager.documentRange().location();
        let Some(location) = manager.locationFromLocation_withOffset(&document, anchor.location) else {
            return;
        };
        let clip = scroll.contentView();
        for attempt in 0..RESTORE_ATTEMPTS {
            let range = NSTextRange::initWithLocation(NSTextRange::alloc(), &location);
            manager.ensureLayoutForRange(&range);
            let Some(fragment) = manager.textLayoutFragmentForLocation(&location) else {
                return;
            };
            let frame = fragment.layoutFragmentFrame();
            let inset = self.textContainerOrigin().y;
            let inside = anchor.offset - inset;
            let offset = match anchor.image_height {
                Some(height) if inside > 0.0 => inset + inside * frame.size.height / height,
                _ if inside < frame.size.height => anchor.offset,
                _ => inset + (frame.size.height - LINE_EDGE).max(0.0),
            };
            let highest = -scroll.contentInsets().top / self.zoom();
            let top = (frame.origin.y + offset).max(highest);
            let bounds = clip.bounds();
            let is_in_place = (top - bounds.origin.y).abs() < 0.5;
            if is_in_place && attempt > 0 {
                break;
            }
            if !is_in_place {
                clip.scrollToPoint(NSPoint::new(bounds.origin.x, top));
                scroll.reflectScrolledClipView(&clip);
            }
            manager.textViewportLayoutController().layoutViewport();
        }
        let bounds = clip.bounds();
        let last = clip.constrainBoundsRect(bounds).origin.y;
        if bounds.origin.y > last {
            clip.scrollToPoint(NSPoint::new(bounds.origin.x, last));
            scroll.reflectScrolledClipView(&clip);
            manager.textViewportLayoutController().layoutViewport();
        }
        self.fit_caret();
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

    fn press_mouse(&self, event: &NSEvent) {
        self.tell_press();
        self.finish_input();
        let point = self.convertPoint_fromView(event.locationInWindow(), None);
        if event.modifierFlags().contains(NSEventModifierFlags::Command)
            && let Some((_, target)) = self.link_at(point)
        {
            self.open_target(&target);
            return;
        }
        if self.ivars().is_form.get() {
            self.press_form(event, point);
            return;
        }
        if self.is_reading() {
            let _: () = unsafe { msg_send![super(self), mouseDown: event] };
            let is_plain = event.clickCount() == 1 && self.selectedRange().length == 0;
            if let Some((_, target)) = self.link_at(point).filter(|_| is_plain) {
                self.open_target(&target);
            }
            return;
        }
        let plain = !event.modifierFlags().intersects(NSEventModifierFlags::Shift);
        if !plain
            && self.isEditable()
            && let Some(end) = self.drawn_offset(point)
        {
            let selection = self.selectedRange();
            let is_before = end < selection.location;
            self.select_between(
                if is_before {
                    selection.end()
                } else {
                    selection.location
                },
                end,
            );
            return;
        }
        if plain
            && event.clickCount() > 1
            && let Some(place) = self.drawn_offset(point)
        {
            self.start_editing_at(place);
        }
        if plain && (self.toggle_task_at(point) || self.click_image(point, event.clickCount())) {
            return;
        }
        self.setEditable(true);
        if plain && event.clickCount() == 1 && self.drag_from_drawn_cell(event) {
            return;
        }
        let cell = self.cell_at(point).filter(|_| plain);
        let start = self.offset_at(point);
        let _: () = unsafe { msg_send![super(self), mouseDown: event] };
        self.follow_selection();
        if plain && event.clickCount() == 1 && self.end_in_drawn_cell(start) {
            return;
        }
        if let Some(cell) = cell {
            self.stay_in_cell(&cell, event.clickCount());
        }
        self.leave_table_syntax(Direction::Nearest);
    }

    fn own_layout(&self) -> Option<Retained<Layout>> {
        self.textLayoutManager()?.downcast::<Layout>().ok()
    }

    fn with_closed_prefixes(&self, act: impl FnOnce()) {
        let layout = self.own_layout();
        let before = layout.as_ref().map(|layout| layout.close_prefixes(true));
        act();
        if let (Some(layout), Some(before)) = (layout, before) {
            layout.close_prefixes(before);
        }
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

    fn resize_column(&self, column: f64) {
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

    fn fit_far_tables_in(&self, state: &mut State) {
        if let Some(FarTables { column, near }) = self.ivars().far_tables.take() {
            let lines = state.refitted_tables(column, &(0..usize::MAX), Some(&near));
            self.set_styles(state, &lines);
        }
    }

    fn fit_far_tables(&self) {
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

    pub fn resize(&self, change: impl FnOnce()) {
        let anchor = self.resize_anchor();
        change();
        self.fit_width();
        if let Some(anchor) = anchor {
            self.restore(&anchor);
        }
        self.stretch_layers();
    }

    fn stretch_layers(&self) {
        let size = self.frame().size;
        for view in self.subviews() {
            let is_layer = view.class().name().to_bytes().starts_with(b"_NSText");
            let frame = view.frame();
            if is_layer && frame.origin.y == 0.0 && frame.size.height < size.height {
                view.setFrameSize(NSSize::new(frame.size.width, size.height));
            }
        }
    }

    fn resize_anchor(&self) -> Option<Anchor> {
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

    fn fit_width(&self) {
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

fn contains(bounds: NSRect, point: NSPoint) -> bool {
    let (min, size) = (bounds.origin, bounds.size);
    (min.x..min.x + size.width).contains(&point.x) && (min.y..min.y + size.height).contains(&point.y)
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
