use std::{
    cell::{Cell, OnceCell, RefCell},
    ops::Range,
    path::PathBuf,
};

use objc2::{
    ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject, NSObject, NSObjectProtocol, ProtocolObject, Sel},
    sel,
};
use objc2_app_kit::{
    NSApplication, NSAttributedStringNSStringDrawing, NSAutoresizingMaskOptions, NSBox, NSColor, NSControl,
    NSControlTextEditingDelegate, NSDragOperation, NSEventType, NSFocusRingType, NSFont, NSFontAttributeName,
    NSFontWeightSemibold, NSForegroundColorAttributeName, NSLineBreakMode, NSMutableParagraphStyle,
    NSParagraphStyleAttributeName, NSPasteboardTypeFileURL, NSScrollView, NSTableCellView, NSTableColumn,
    NSTableRowView, NSTableView, NSTableViewDataSource, NSTableViewDelegate, NSTableViewStyle, NSTextField,
    NSTextFieldDelegate, NSTextInputClient, NSTextView, NSUserInterfaceItemIdentification, NSView, NSWindow,
    NSWindowDelegate,
};
use objc2_foundation::{
    NSArray, NSIndexSet, NSInteger, NSMutableAttributedString, NSNotification, NSPoint, NSRange, NSRect,
    NSSize, NSString, ns_string,
};

use super::{
    drops,
    editor::Editor,
    glimpse::Glimpse,
    panel::{self, Panel},
    rows::QuietRow,
    theme,
};
use crate::core::{
    paths,
    search::{Found, Kind},
    specials,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Names,
    Contents,
    Open,
    Save,
    Rename,
}

impl Mode {
    fn takes_paths(self) -> bool {
        matches!(self, Self::Open | Self::Save)
    }

    fn takes_text(self) -> bool {
        matches!(self, Self::Save | Self::Rename)
    }
}

type QueryHandler = Box<dyn Fn(Mode, &str)>;
type ChoiceHandler = Box<dyn Fn(&Found)>;
type PreviewHandler = Box<dyn Fn(Option<&Found>, f64)>;
type TextHandler = Box<dyn Fn(&str) -> Result<(), String>>;
type DropHandler = Box<dyn Fn(&[PathBuf])>;

pub struct Ivars {
    panel: Retained<Panel>,
    inside: Retained<NSView>,
    glimpse: RefCell<Option<Retained<Glimpse>>>,
    field: Retained<NSTextField>,
    line: Retained<NSBox>,
    scroll: Retained<NSScrollView>,
    table: Retained<NSTableView>,
    mode: Cell<Mode>,
    found: RefCell<Vec<Found>>,
    shown_for: RefCell<String>,
    ghost: Retained<NSTextField>,
    note: RefCell<Option<String>>,
    waiting: Cell<Option<Sel>>,
    saved_name: RefCell<String>,
    on_text: OnceCell<TextHandler>,
    on_drop: OnceCell<DropHandler>,
    on_query: OnceCell<QueryHandler>,
    on_choice: OnceCell<ChoiceHandler>,
    on_preview: OnceCell<PreviewHandler>,
    on_close: OnceCell<Box<dyn Fn(bool)>>,
    is_on_page: OnceCell<Box<dyn Fn(NSPoint) -> bool>>,
    has_stepped: Cell<bool>,
    previewed: RefCell<Option<Found>>,
    bottom: Cell<f64>,
    previewed_at: Cell<f64>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MDVPalette"]
    #[ivars = Ivars]
    pub struct Palette;

    unsafe impl NSObjectProtocol for Palette {}

    unsafe impl NSWindowDelegate for Palette {
        #[unsafe(method(windowDidResignKey:))]
        fn did_resign_key(&self, _notification: &NSNotification) {
            let is_shown = self.ivars().previewed.borrow().is_some();
            if self.is_open() && is_shown && self.is_page_clicked() {
                self.choose(self.ivars().table.selectedRow());
                return;
            }
            match self.mode() {
                Mode::Names | Mode::Contents => self.close(),
                Mode::Open | Mode::Rename => self.look_away_soon(),
                Mode::Save => {}
            }
        }
    }

    unsafe impl NSTextFieldDelegate for Palette {}

    unsafe impl NSControlTextEditingDelegate for Palette {
        #[unsafe(method(controlTextDidChange:))]
        fn text_did_change(&self, _notification: &NSNotification) {
            self.ivars().has_stepped.set(false);
            self.ivars().waiting.set(None);
            self.tint();
            self.ask();
        }

        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn do_command(&self, _control: &NSControl, _text: &NSTextView, command: Sel) -> bool {
            self.run(command)
        }
    }

    unsafe impl NSTableViewDataSource for Palette {
        #[unsafe(method(numberOfRowsInTableView:))]
        fn number_of_rows(&self, _table: &NSTableView) -> NSInteger {
            let count = self.ivars().found.borrow().len();
            if count == 0 && self.ivars().note.borrow().is_some() { 1 } else { count as NSInteger }
        }
    }

    unsafe impl NSTableViewDelegate for Palette {
        #[unsafe(method_id(tableView:viewForTableColumn:row:))]
        fn view_for_row(
            &self,
            table: &NSTableView,
            _column: Option<&NSTableColumn>,
            row: NSInteger,
        ) -> Option<Retained<NSView>> {
            self.row_view(table, row)
        }

        #[unsafe(method_id(tableView:rowViewForRow:))]
        fn row(&self, _table: &NSTableView, _row: NSInteger) -> Option<Retained<NSTableRowView>> {
            Some(QuietRow::create(self.mtm()))
        }

        #[unsafe(method(tableView:shouldSelectRow:))]
        fn should_select(&self, _table: &NSTableView, row: NSInteger) -> bool {
            self.found_at(row).is_some_and(|found| found.kind != Kind::Nothing)
        }
    }

    impl Palette {
        #[unsafe(method(preview))]
        fn preview_now(&self) {
            self.preview();
        }

        #[unsafe(method(clicked:))]
        fn clicked(&self, _sender: Option<&AnyObject>) {
            self.choose(self.ivars().table.clickedRow());
        }

        #[unsafe(method(lookAway))]
        fn look_away(&self) {
            let app = NSApplication::sharedApplication(self.mtm());
            if self.is_open() && !self.ivars().panel.isKeyWindow() && app.isActive() {
                self.close();
            }
        }

        #[unsafe(method(draggingEntered:))]
        fn dragging_entered(&self, info: &AnyObject) -> NSDragOperation {
            let files = drops::files_in(info).filter(|_| self.ivars().on_drop.get().is_some());
            drops::answer(&files.unwrap_or_default())
        }

        #[unsafe(method(performDragOperation:))]
        fn perform_drag(&self, info: &AnyObject) -> bool {
            self.drop_files(&drops::files_in(info).unwrap_or_default())
        }
    }
);

impl Palette {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let frame = NSRect::new(
            NSPoint::ZERO,
            NSSize::new(theme::PALETTE_WIDTH, theme::PALETTE_FIELD),
        );
        let (panel, inside) = Panel::create(mtm);
        let field = NSTextField::initWithFrame(NSTextField::alloc(mtm), frame);
        field.setBezeled(false);
        field.setDrawsBackground(false);
        field.setFocusRingType(NSFocusRingType::None);
        field.setFont(Some(&NSFont::systemFontOfSize(theme::PALETTE_QUERY_FONT)));
        field.setUsesSingleLineMode(true);
        if let Some(cell) = field.cell() {
            cell.setScrollable(true);
        }

        let ghost = NSTextField::labelWithString(ns_string!(""), mtm);
        ghost.setFont(Some(&NSFont::systemFontOfSize(theme::PALETTE_QUERY_FONT)));
        ghost.setTextColor(Some(&NSColor::tertiaryLabelColor()));
        ghost.setHidden(true);

        let line = panel::separator(mtm);

        let table = NSTableView::initWithFrame(NSTableView::alloc(mtm), frame);
        let column = NSTableColumn::initWithIdentifier(NSTableColumn::alloc(mtm), ns_string!("found"));
        column.setWidth(theme::PALETTE_WIDTH);
        table.addTableColumn(&column);
        table.setHeaderView(None);
        table.setStyle(NSTableViewStyle::Inset);
        table.setBackgroundColor(&NSColor::clearColor());
        table.setIntercellSpacing(NSSize::ZERO);
        table.setRefusesFirstResponder(true);

        let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), frame);
        scroll.setDrawsBackground(false);
        scroll.setHasVerticalScroller(true);
        scroll.setAutohidesScrollers(true);
        scroll.setDocumentView(Some(&table));
        inside.addSubview(&ghost);
        inside.addSubview(&field);
        panel.registerForDraggedTypes(&NSArray::from_slice(&[unsafe { NSPasteboardTypeFileURL }]));
        inside.addSubview(&line);
        inside.addSubview(&scroll);

        let this = Self::alloc(mtm).set_ivars(Ivars {
            panel,
            inside,
            glimpse: RefCell::default(),
            field,
            line,
            scroll,
            table,
            mode: Cell::new(Mode::Names),
            found: RefCell::default(),
            shown_for: RefCell::default(),
            ghost,
            note: RefCell::default(),
            waiting: Cell::new(None),
            saved_name: RefCell::default(),
            on_text: OnceCell::new(),
            on_drop: OnceCell::new(),
            on_query: OnceCell::new(),
            on_choice: OnceCell::new(),
            on_preview: OnceCell::new(),
            on_close: OnceCell::new(),
            is_on_page: OnceCell::new(),
            has_stepped: Cell::new(false),
            previewed: RefCell::default(),
            bottom: Cell::new(0.0),
            previewed_at: Cell::new(0.0),
        });
        let palette: Retained<Self> = unsafe { msg_send![super(this), init] };
        let ivars = palette.ivars();
        unsafe {
            ivars.field.setDelegate(Some(ProtocolObject::from_ref(&*palette)));
            ivars
                .table
                .setDataSource(Some(ProtocolObject::from_ref(&*palette)));
            ivars.table.setDelegate(Some(ProtocolObject::from_ref(&*palette)));
            ivars.table.setTarget(Some(&palette));
            ivars.table.setAction(Some(sel!(clicked:)));
        }
        ivars.panel.setDelegate(Some(ProtocolObject::from_ref(&*palette)));
        palette
    }

    pub fn on_query(&self, call: impl Fn(Mode, &str) + 'static) {
        let _ = self.ivars().on_query.set(Box::new(call));
    }

    pub fn on_choice(&self, call: impl Fn(&Found) + 'static) {
        let _ = self.ivars().on_choice.set(Box::new(call));
    }

    pub fn on_preview(&self, call: impl Fn(Option<&Found>, f64) + 'static) {
        let _ = self.ivars().on_preview.set(Box::new(call));
    }

    pub fn on_close(&self, call: impl Fn(bool) + 'static) {
        let _ = self.ivars().on_close.set(Box::new(call));
    }

    pub fn on_text(&self, call: impl Fn(&str) -> Result<(), String> + 'static) {
        let _ = self.ivars().on_text.set(Box::new(call));
    }

    pub fn on_drop(&self, call: impl Fn(&[PathBuf]) + 'static) {
        let _ = self.ivars().on_drop.set(Box::new(call));
    }

    pub fn drop_files(&self, files: &[PathBuf]) -> bool {
        let Some(call) = self.ivars().on_drop.get().filter(|_| !files.is_empty()) else {
            return false;
        };
        self.close();
        call(files);
        true
    }

    fn look_away_soon(&self) {
        let none = None::<&AnyObject>;
        let _: () =
            unsafe { msg_send![self, performSelector: sel!(lookAway), withObject: none, afterDelay: 0.0f64] };
    }

    pub fn set_page(&self, contains: impl Fn(NSPoint) -> bool + 'static) {
        let _ = self.ivars().is_on_page.set(Box::new(contains));
    }

    fn is_page_clicked(&self) -> bool {
        let event = NSApplication::sharedApplication(self.mtm()).currentEvent();
        let parent = self
            .ivars()
            .panel
            .parentWindow()
            .map(|parent| parent.windowNumber());
        event.is_some_and(|event| {
            event.r#type() == NSEventType::LeftMouseDown
                && Some(event.windowNumber()) == parent
                && self
                    .ivars()
                    .is_on_page
                    .get()
                    .is_some_and(|contains| contains(event.locationInWindow()))
        })
    }

    fn preview_soon(&self) {
        self.forget_plan();
        let none = None::<&AnyObject>;
        let _: () = unsafe {
            msg_send![self, performSelector: sel!(preview), withObject: none, afterDelay: theme::PREVIEW_DELAY]
        };
    }

    fn forget_plan(&self) {
        let class: &AnyClass = NSObject::class();
        let none = None::<&AnyObject>;
        let _: () = unsafe {
            msg_send![class, cancelPreviousPerformRequestsWithTarget: self, selector: sel!(preview), object: none]
        };
    }

    fn preview(&self) {
        let ivars = self.ivars();
        if !self.is_open() {
            return;
        }
        let is_wanted = ivars.has_stepped.get() || !self.query().trim().is_empty();
        let row = usize::try_from(ivars.table.selectedRow())
            .ok()
            .filter(|_| is_wanted);
        let found = row.and_then(|row| ivars.found.borrow().get(row).cloned());
        let found = found.filter(|found| found.kind == Kind::File);
        let bottom = ivars.bottom.get();
        let is_in_place = ivars.previewed_at.replace(bottom) == bottom;
        if *ivars.previewed.borrow() == found && is_in_place {
            return;
        }
        ivars.previewed.borrow_mut().clone_from(&found);
        self.end_glimpse();
        if let Some(call) = ivars.on_preview.get() {
            call(found.as_ref(), bottom);
        }
    }

    pub fn show_glimpse(&self, editor: &Editor) {
        self.end_glimpse();
        let glimpse = Glimpse::show(self.mtm(), editor, &self.ivars().inside);
        *self.ivars().glimpse.borrow_mut() = glimpse;
    }

    pub fn has_glimpse(&self) -> bool {
        let glimpse = self.ivars().glimpse.borrow();
        glimpse
            .as_ref()
            .is_some_and(|glimpse| !glimpse.isHidden() && glimpse.alphaValue() > 0.0)
    }

    fn end_glimpse(&self) {
        if let Some(glimpse) = self.ivars().glimpse.take() {
            glimpse.end();
        }
    }

    pub fn is_open(&self) -> bool {
        self.ivars().panel.isVisible()
    }

    pub fn mode(&self) -> Mode {
        self.ivars().mode.get()
    }

    pub fn query(&self) -> String {
        self.ivars().field.stringValue().to_string()
    }

    pub fn window(&self) -> &NSWindow {
        &self.ivars().panel
    }

    pub fn type_query(&self, query: &str) {
        self.ivars().field.setStringValue(&NSString::from_str(query));
        self.tint();
        self.ask();
    }

    pub fn open(&self, mode: Mode, parent: &NSWindow) {
        if self.is_open() && self.mode() == mode {
            self.close();
            return;
        }
        self.open_with(mode, Some(parent), "");
    }

    pub fn open_with(&self, mode: Mode, parent: Option<&NSWindow>, text: &str) {
        let ivars = self.ivars();
        ivars.mode.set(mode);
        ivars.waiting.set(None);
        *ivars.saved_name.borrow_mut() = paths::split(text).1.to_owned();
        ivars.has_stepped.set(false);
        let hint = match mode {
            Mode::Names => ns_string!("Go to file"),
            Mode::Contents => ns_string!("Search in all files"),
            Mode::Open => ns_string!("Open a file or type a path"),
            Mode::Save => ns_string!("Where to save"),
            Mode::Rename => ns_string!("New name"),
        };
        ivars.field.setPlaceholderString(Some(hint));
        let name = if mode == Mode::Save {
            ns_string!("Save")
        } else {
            hint
        };
        ivars.panel.setTitle(name);
        ivars.field.setStringValue(&NSString::from_str(text));
        self.show_rows(Vec::new(), None);
        self.ask();
        ivars.panel.show_over(parent);
        self.place();
        if ivars.panel.parentWindow().is_none() {
            ivars.panel.center();
        }
        ivars.panel.makeKeyAndOrderFront(None);
        ivars.panel.makeFirstResponder(Some(&ivars.field));
        if let Some(text) = ivars
            .field
            .currentEditor()
            .and_then(|text| text.downcast::<NSTextView>().ok())
        {
            text.setInsertionPointColor(Some(&NSColor::labelColor()));
            text.unregisterDraggedTypes();
        }
        self.select_name();
        self.tint();
    }

    fn text_view(&self) -> Option<Retained<NSTextView>> {
        self.ivars().field.currentEditor()?.downcast::<NSTextView>().ok()
    }

    fn name_range(&self) -> (Range<usize>, usize) {
        let query = self.query();
        let start = query.len() - paths::split(&query).1.len();
        let stem = query[start..].rfind('.').filter(|dot| *dot > 0);
        let length = |part: &str| part.encode_utf16().count();
        let end = stem.map_or(query.len(), |dot| start + dot);
        (length(&query[..start])..length(&query[..end]), length(&query))
    }

    fn select_name(&self) {
        if let Some(text) = self.text_view().filter(|_| self.mode().takes_text()) {
            text.setSelectedRange(self.name_range().0.into());
        }
    }

    fn tint(&self) {
        let Some(text) = self.text_view().filter(|_| self.mode().takes_text()) else {
            return;
        };
        let (name, end) = self.name_range();
        if text.hasMarkedText() || text.string().length() != end {
            return;
        }
        if let Some(storage) = unsafe { text.textStorage() } {
            let key = unsafe { NSForegroundColorAttributeName };
            let (strong, pale) = (NSColor::labelColor(), NSColor::secondaryLabelColor());
            unsafe {
                storage.addAttribute_value_range(key, &strong, NSRange::new(0, name.end));
                storage.addAttribute_value_range(key, &pale, NSRange::new(name.end, end - name.end));
            }
        }
    }

    pub fn close(&self) {
        self.close_with(false);
    }

    fn close_with(&self, is_chosen: bool) {
        let panel = &self.ivars().panel;
        if !panel.isVisible() {
            return;
        }
        panel.hide();
        self.forget_plan();
        self.end_glimpse();
        self.ivars().previewed.take();
        if let Some(call) = self.ivars().on_close.get() {
            call(is_chosen);
        }
    }

    fn row_view(&self, table: &NSTableView, row: NSInteger) -> Option<Retained<NSView>> {
        let cell = unsafe { table.makeViewWithIdentifier_owner(ns_string!("found"), None) }
            .and_then(|view| view.downcast::<NSTableCellView>().ok())
            .unwrap_or_else(|| cell(self.mtm()));
        let field = unsafe { cell.textField() }?;
        let found = self.ivars().found.borrow();
        let text = match found.get(row as usize) {
            Some(found) => label(found),
            None => {
                let text = NSMutableAttributedString::new();
                let note = self.ivars().note.borrow();
                let note = note.as_deref().unwrap_or_default();
                append(&text, note, &[], theme::PALETTE_FONT, true);
                text
            }
        };
        field.setAttributedStringValue(&text);
        let height = text.size().height.ceil();
        let row_height = self.row_height();
        let y = ((row_height - height) / 2.0).round();
        let width = cell.frame().size.width - theme::PALETTE_PADDING * 2.0;
        field.setFrame(NSRect::new(
            NSPoint::new(theme::PALETTE_PADDING, y),
            NSSize::new(width, height),
        ));
        Some(Retained::into_super(cell))
    }

    fn run(&self, command: Sel) -> bool {
        let page = self.most_rows() as NSInteger - 1;
        if command == sel!(moveDown:) {
            self.step(1);
        } else if command == sel!(moveUp:) {
            self.step(-1);
        } else if command == sel!(scrollPageDown:) || command == sel!(pageDown:) {
            self.step(page);
        } else if command == sel!(scrollPageUp:) || command == sel!(pageUp:) {
            self.step(-page);
        } else if command == sel!(insertNewline:) {
            self.confirm();
        } else if command == sel!(insertTab:) && self.mode().takes_paths() {
            match self.is_up_to_date() {
                true => self.complete(self.ivars().table.selectedRow().max(0)),
                false => self.ivars().waiting.set(Some(command)),
            }
        } else if command == sel!(cancelOperation:) {
            self.close();
        } else {
            return false;
        }
        true
    }

    pub fn found(&self) -> Vec<Found> {
        self.ivars().found.borrow().clone()
    }

    fn ask(&self) {
        if let Some(call) = self.ivars().on_query.get() {
            call(self.mode(), &self.query());
        }
    }

    pub fn show_found(&self, found: Vec<Found>) {
        let is_nothing = found.is_empty() && !self.query().trim().is_empty();
        self.show_rows(found, is_nothing.then(|| "Nothing found".to_owned()));
    }

    pub fn note(&self) -> Option<String> {
        self.ivars().note.borrow().clone()
    }

    pub fn show_note(&self, note: &str) {
        self.show_rows(Vec::new(), Some(note.to_owned()));
    }

    fn show_rows(&self, found: Vec<Found>, note: Option<String>) {
        let ivars = self.ivars();
        *ivars.note.borrow_mut() = note;
        let is_empty = found.is_empty();
        let is_same_query = ivars.shown_for.replace(self.query()) == self.query();
        let chosen = usize::try_from(ivars.table.selectedRow())
            .ok()
            .filter(|&row| is_same_query && row > 0)
            .and_then(|row| ivars.found.borrow().get(row).cloned());
        let row = chosen.and_then(|chosen| found.iter().position(|new| *new == chosen));
        let row = row.unwrap_or(0);
        *ivars.found.borrow_mut() = found;
        self.end_glimpse();
        ivars.table.setRowHeight(self.row_height());
        ivars.table.reloadData();
        let is_nothing = self.found_at(0).is_some_and(|found| found.kind == Kind::Nothing);
        if is_nothing || self.mode() == Mode::Save && !(ivars.has_stepped.get() && is_same_query) {
            unsafe { ivars.table.deselectAll(None) };
        } else if !is_empty {
            let first = NSIndexSet::indexSetWithIndex(row);
            ivars.table.selectRowIndexes_byExtendingSelection(&first, false);
            ivars.table.scrollRowToVisible(row as NSInteger);
        }
        self.place();
        self.show_ghost();
        self.preview_soon();
        if let Some(command) = ivars.waiting.take() {
            self.run(command);
        }
    }

    fn row_height(&self) -> f64 {
        match self.mode() {
            Mode::Contents => theme::PALETTE_TEXT_ROW,
            _ => theme::PALETTE_NAME_ROW,
        }
    }

    fn most_rows(&self) -> usize {
        let parent = self.ivars().panel.parentWindow();
        let window = parent.map_or(f64::MAX, |parent| parent.frame().size.height);
        let around = theme::PALETTE_TOP + theme::PALETTE_FIELD + theme::PALETTE_LIST_EDGE * 2.0;
        let rows = (window * theme::PALETTE_SHARE - around) / self.row_height();
        (rows as usize).clamp(theme::PALETTE_FEWEST, theme::PALETTE_ROWS)
    }

    fn place(&self) {
        let ivars = self.ivars();
        let rows = ivars
            .found
            .borrow()
            .len()
            .max(usize::from(ivars.note.borrow().is_some()));
        let shown = rows.min(self.most_rows()) as f64;
        let list = if rows == 0 {
            0.0
        } else {
            shown * self.row_height() + theme::PALETTE_LIST_EDGE * 2.0
        };
        let height = theme::PALETTE_FIELD + list;
        let width = theme::PALETTE_WIDTH;
        let padding = theme::PALETTE_PADDING + 8.0;
        let text = ivars.field.intrinsicContentSize().height;
        let y = height - theme::PALETTE_FIELD + ((theme::PALETTE_FIELD - text) / 2.0).round();
        let field = NSRect::new(NSPoint::new(padding, y), NSSize::new(width - padding * 2.0, text));
        ivars.field.setFrame(field);
        ivars.line.setHidden(rows == 0);
        ivars
            .line
            .setFrame(NSRect::new(NSPoint::new(0.0, list), NSSize::new(width, 1.0)));
        ivars
            .scroll
            .setFrame(NSRect::new(NSPoint::ZERO, NSSize::new(width - 2.0, list)));
        ivars.bottom.set(theme::PALETTE_TOP + height);
        ivars.panel.place(height);
    }

    fn step(&self, by: NSInteger) {
        let count = self.ivars().found.borrow().len() as NSInteger;
        if count == 0 {
            return;
        }
        let table = &self.ivars().table;
        let before = table.selectedRow();
        if self.mode() == Mode::Save && before <= 0 && by < 0 {
            unsafe { table.deselectAll(None) };
            self.ivars().has_stepped.set(false);
            return;
        }
        let is_nothing = self.found_at(0).is_some_and(|found| found.kind == Kind::Nothing);
        let row = (before + by).clamp(NSInteger::from(is_nothing), count - 1);
        let rows = NSIndexSet::indexSetWithIndex(row as usize);
        table.selectRowIndexes_byExtendingSelection(&rows, false);
        table.scrollRowToVisible(row);
        self.ivars().has_stepped.set(true);
        self.show_ghost();
        self.preview_soon();
    }

    fn found_at(&self, row: NSInteger) -> Option<Found> {
        let row = usize::try_from(row).ok()?;
        self.ivars().found.borrow().get(row).cloned()
    }

    pub fn is_showing(&self, found: &[Found]) -> bool {
        self.is_up_to_date() && *self.ivars().found.borrow() == found
    }

    fn is_up_to_date(&self) -> bool {
        *self.ivars().shown_for.borrow() == self.query()
    }

    fn confirm(&self) {
        let ivars = self.ivars();
        if self.mode() == Mode::Open && !self.is_up_to_date() {
            ivars.waiting.set(Some(sel!(insertNewline:)));
            return;
        }
        let row = ivars.table.selectedRow();
        if !self.mode().takes_text() || self.is_up_to_date() && self.found_at(row).is_some() {
            self.choose(row);
            return;
        }
        let Some(call) = ivars.on_text.get() else {
            return;
        };
        match call(&self.query()) {
            Ok(()) => self.close_with(true),
            Err(problem) => self.show_note(&problem),
        }
    }

    fn choose(&self, row: NSInteger) {
        let Some(found) = self.found_at(row).filter(|found| found.kind != Kind::Nothing) else {
            return;
        };
        if found.kind == Kind::Folder {
            self.complete(row);
            return;
        }
        self.close_with(true);
        if let Some(call) = self.ivars().on_choice.get() {
            call(&found);
        }
    }

    fn complete(&self, row: NSInteger) {
        let Some(found) = self
            .found_at(row)
            .filter(|found| !matches!(found.kind, Kind::Finder | Kind::Nothing))
        else {
            return;
        };
        let home = std::env::home_dir().unwrap_or_default();
        let mut text = paths::shortened(&found.path, &home);
        if found.kind == Kind::Folder {
            text = paths::with_slash(&text);
            if self.mode() == Mode::Save {
                text.push_str(&self.ivars().saved_name.borrow());
            }
        }
        self.ivars().has_stepped.set(false);
        self.type_query(&text);
        if let Some(view) = self.text_view() {
            let end = view.string().length();
            view.setSelectedRange(NSRange::new(end, 0));
            view.scrollRangeToVisible(NSRange::new(end, 0));
        }
        self.select_name();
    }

    fn show_ghost(&self) {
        let ivars = self.ivars();
        let rest = self.ghost_text().unwrap_or_default();
        ivars.ghost.setHidden(rest.is_empty());
        if rest.is_empty() {
            return;
        }
        ivars.ghost.setStringValue(&NSString::from_str(&rest));
        let typed = ivars.field.attributedStringValue().size().width;
        let (field, size) = (ivars.field.frame(), ivars.ghost.intrinsicContentSize());
        let room = field.size.width - typed;
        ivars.ghost.setHidden(room < theme::GHOST_ROOM);
        ivars.ghost.setFrame(NSRect::new(
            NSPoint::new(field.origin.x + typed, field.origin.y),
            NSSize::new(size.width.min(room), field.size.height),
        ));
    }

    pub fn ghost_text(&self) -> Option<String> {
        let query = self.query();
        if self.mode() != Mode::Open || !paths::is_path(&query) {
            return None;
        }
        let found = self.found_at(self.ivars().table.selectedRow())?;
        let start = paths::split(&query).1;
        let name = found.path.file_name()?.to_str()?;
        let rest = name.strip_prefix(start).filter(|_| !start.is_empty())?;
        let end = if found.kind == Kind::Folder { "/" } else { "" };
        matches!(found.kind, Kind::File | Kind::Folder).then(|| format!("{rest}{end}"))
    }
}

fn label(found: &Found) -> Retained<NSMutableAttributedString> {
    let text = NSMutableAttributedString::new();
    if matches!(found.kind, Kind::Finder | Kind::Nothing) {
        append(&text, &found.title, &[], theme::PALETTE_FONT, true);
        return text;
    }
    let (title, file) = (specials::shown(&found.title), specials::shown(&found.file));
    if found.place.is_some() {
        append(&text, &title, &found.marks, theme::PALETTE_FONT, false);
        append(&text, &format!("\n{file}"), &[], theme::PALETTE_SMALL_FONT, true);
        return text;
    }
    let split = file.rfind('/').map_or(0, |index| index + 1);
    let (folder, name) = file.split_at(split);
    let start = folder.encode_utf16().count();
    let marks = |from: usize, to: usize| -> Vec<Range<usize>> {
        let inside = found.marks.iter();
        let cut = inside.map(|mark| mark.start.clamp(from, to) - from..mark.end.clamp(from, to) - from);
        cut.filter(|mark| !mark.is_empty()).collect()
    };
    append(&text, name, &marks(start, usize::MAX), theme::PALETTE_FONT, false);
    match found.kind {
        Kind::Folder => append(&text, "/", &[], theme::PALETTE_FONT, false),
        Kind::New => append(&text, "  new file", &[], theme::PALETTE_SMALL_FONT, true),
        _ => {}
    }
    if !folder.is_empty() {
        append(&text, "  ", &[], theme::PALETTE_SMALL_FONT, true);
        let folder = folder.trim_end_matches('/');
        let end = folder.encode_utf16().count();
        append(&text, folder, &marks(0, end), theme::PALETTE_SMALL_FONT, true);
    }
    text
}

fn append(text: &NSMutableAttributedString, part: &str, marks: &[Range<usize>], size: f64, is_pale: bool) {
    let start = text.length();
    let part = NSMutableAttributedString::from_nsstring(&NSString::from_str(part));
    let whole = NSRange::new(0, part.length());
    let color = if is_pale || !marks.is_empty() {
        NSColor::secondaryLabelColor()
    } else {
        NSColor::labelColor()
    };
    let font = NSFont::systemFontOfSize(size);
    let bold = NSFont::systemFontOfSize_weight(size, unsafe { NSFontWeightSemibold });
    let strong = NSColor::labelColor();
    let paragraph = NSMutableParagraphStyle::new();
    paragraph.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    unsafe {
        part.addAttribute_value_range(NSFontAttributeName, &font, whole);
        part.addAttribute_value_range(NSParagraphStyleAttributeName, &paragraph, whole);
        part.addAttribute_value_range(NSForegroundColorAttributeName, &color, whole);
        for mark in marks {
            let range = NSRange::new(mark.start, mark.len());
            part.addAttribute_value_range(NSFontAttributeName, &bold, range);
            part.addAttribute_value_range(NSForegroundColorAttributeName, &strong, range);
        }
    }
    text.insertAttributedString_atIndex(&part, start);
}

fn cell(mtm: MainThreadMarker) -> Retained<NSTableCellView> {
    let frame = NSRect::new(
        NSPoint::ZERO,
        NSSize::new(theme::PALETTE_WIDTH, theme::PALETTE_NAME_ROW),
    );
    let cell = NSTableCellView::initWithFrame(NSTableCellView::alloc(mtm), frame);
    let field = NSTextField::labelWithString(ns_string!(""), mtm);
    field.setLineBreakMode(NSLineBreakMode::ByWordWrapping);
    field.setMaximumNumberOfLines(2);
    field.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
    cell.addSubview(&field);
    unsafe { cell.setTextField(Some(&field)) };
    cell.setIdentifier(Some(ns_string!("found")));
    cell
}
