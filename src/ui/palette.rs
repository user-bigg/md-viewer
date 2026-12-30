use std::{
    cell::{Cell, OnceCell, RefCell},
    ops::Range,
};

use objc2::{
    ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject, NSObject, NSObjectProtocol, ProtocolObject, Sel},
    sel,
};
use objc2_app_kit::{
    NSApplication, NSAttributedStringNSStringDrawing, NSAutoresizingMaskOptions, NSBackingStoreType, NSBox,
    NSBoxType, NSColor, NSControl, NSControlTextEditingDelegate, NSEventType, NSFocusRingType, NSFont,
    NSFontAttributeName, NSFontWeightSemibold, NSForegroundColorAttributeName, NSLineBreakMode,
    NSMutableParagraphStyle, NSPanel, NSParagraphStyleAttributeName, NSScrollView, NSTableCellView,
    NSTableColumn, NSTableRowView, NSTableView, NSTableViewDataSource, NSTableViewDelegate, NSTableViewStyle,
    NSTextField, NSTextFieldDelegate, NSTextView, NSTitlePosition, NSUserInterfaceItemIdentification, NSView,
    NSWindow, NSWindowDelegate, NSWindowOrderingMode, NSWindowStyleMask,
};
use objc2_foundation::{
    NSIndexSet, NSInteger, NSMutableAttributedString, NSNotification, NSPoint, NSRange, NSRect, NSSize,
    NSString, ns_string,
};

use super::{colors, editor::Editor, glimpse::Glimpse, rows::QuietRow, theme};
use crate::core::{search::Found, specials};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Names,
    Contents,
}

define_class!(
    #[unsafe(super(NSPanel))]
    #[thread_kind = MainThreadOnly]
    #[name = "MDVPalettePanel"]
    struct Panel;

    impl Panel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            true
        }
    }
);

type QueryHandler = Box<dyn Fn(Mode, &str)>;
type ChoiceHandler = Box<dyn Fn(&Found)>;
type PreviewHandler = Box<dyn Fn(Option<&Found>, f64)>;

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
    is_nothing: Cell<bool>,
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
            } else {
                self.close();
            }
        }
    }

    unsafe impl NSTextFieldDelegate for Palette {}

    unsafe impl NSControlTextEditingDelegate for Palette {
        #[unsafe(method(controlTextDidChange:))]
        fn text_did_change(&self, _notification: &NSNotification) {
            self.ivars().has_stepped.set(false);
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
            if count == 0 && self.ivars().is_nothing.get() { 1 } else { count as NSInteger }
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
            (row as usize) < self.ivars().found.borrow().len()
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
    }
);

impl Palette {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let frame = NSRect::new(
            NSPoint::ZERO,
            NSSize::new(theme::PALETTE_WIDTH, theme::PALETTE_FIELD),
        );
        let style = NSWindowStyleMask::Borderless;
        let panel: Retained<Panel> = unsafe {
            msg_send![
                Panel::alloc(mtm),
                initWithContentRect: frame,
                styleMask: style,
                backing: NSBackingStoreType::Buffered,
                defer: true
            ]
        };
        unsafe { panel.setReleasedWhenClosed(false) };
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setHasShadow(true);

        let back = NSBox::initWithFrame(NSBox::alloc(mtm), frame);
        back.setBoxType(NSBoxType::Custom);
        back.setTitlePosition(NSTitlePosition::NoTitle);
        back.setContentViewMargins(NSSize::ZERO);
        back.setCornerRadius(theme::PALETTE_RADIUS);
        back.setBorderWidth(1.0);
        back.setBorderColor(&colors::edge());
        back.setFillColor(&colors::palette());
        let inside = NSView::initWithFrame(NSView::alloc(mtm), frame);
        back.setContentView(Some(&inside));

        let field = NSTextField::initWithFrame(NSTextField::alloc(mtm), frame);
        field.setBezeled(false);
        field.setDrawsBackground(false);
        field.setFocusRingType(NSFocusRingType::None);
        field.setFont(Some(&NSFont::systemFontOfSize(theme::PALETTE_QUERY_FONT)));
        field.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);

        let line = NSBox::initWithFrame(NSBox::alloc(mtm), frame);
        line.setBoxType(NSBoxType::Separator);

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
        inside.addSubview(&field);
        inside.addSubview(&line);
        inside.addSubview(&scroll);
        panel.setContentView(Some(&back));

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
            is_nothing: Cell::new(false),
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
        self.ask();
    }

    pub fn open(&self, mode: Mode, parent: &NSWindow) {
        let ivars = self.ivars();
        if self.is_open() && ivars.mode.get() == mode {
            self.close();
            return;
        }
        ivars.mode.set(mode);
        ivars.has_stepped.set(false);
        let hint = match mode {
            Mode::Names => ns_string!("Go to file"),
            Mode::Contents => ns_string!("Search in all files"),
        };
        ivars.field.setPlaceholderString(Some(hint));
        ivars.field.setStringValue(ns_string!(""));
        self.show_found(Vec::new());
        if ivars.panel.parentWindow().is_none() {
            unsafe { parent.addChildWindow_ordered(&ivars.panel, NSWindowOrderingMode::Above) };
        }
        self.place();
        ivars.panel.makeKeyAndOrderFront(None);
        ivars.panel.makeFirstResponder(Some(&ivars.field));
        if let Some(text) = ivars
            .field
            .currentEditor()
            .and_then(|text| text.downcast::<NSTextView>().ok())
        {
            text.setInsertionPointColor(Some(&NSColor::labelColor()));
        }
        self.ask();
    }

    pub fn close(&self) {
        self.close_with(false);
    }

    fn close_with(&self, is_chosen: bool) {
        let panel = &self.ivars().panel;
        if !panel.isVisible() {
            return;
        }
        let parent = panel.parentWindow();
        if let Some(parent) = &parent {
            parent.removeChildWindow(panel);
        }
        let was_key = panel.isKeyWindow();
        panel.orderOut(None);
        if let Some(parent) = parent.filter(|_| was_key) {
            parent.makeKeyWindow();
        }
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
                append(&text, "Nothing found", &[], theme::PALETTE_FONT, true);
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
            self.choose(self.ivars().table.selectedRow());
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
        let ivars = self.ivars();
        let is_nothing = found.is_empty() && !self.query().trim().is_empty();
        ivars.is_nothing.set(is_nothing);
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
        if !is_empty {
            let first = NSIndexSet::indexSetWithIndex(row);
            ivars.table.selectRowIndexes_byExtendingSelection(&first, false);
            ivars.table.scrollRowToVisible(row as NSInteger);
        }
        self.place();
        self.preview_soon();
    }

    fn row_height(&self) -> f64 {
        match self.mode() {
            Mode::Names => theme::PALETTE_NAME_ROW,
            Mode::Contents => theme::PALETTE_TEXT_ROW,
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
            .max(usize::from(ivars.is_nothing.get()));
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
        let Some(parent) = ivars.panel.parentWindow() else {
            return;
        };
        let outer = parent.frame();
        let x = outer.origin.x + ((outer.size.width - width) / 2.0).round();
        let top = outer.origin.y + outer.size.height - theme::PALETTE_TOP;
        let frame = NSRect::new(NSPoint::new(x, top - height), NSSize::new(width, height));
        ivars.panel.setFrame_display(frame, true);
        ivars.panel.invalidateShadow();
    }

    fn step(&self, by: NSInteger) {
        let count = self.ivars().found.borrow().len() as NSInteger;
        if count == 0 {
            return;
        }
        let table = &self.ivars().table;
        let row = (table.selectedRow() + by).clamp(0, count - 1);
        let rows = NSIndexSet::indexSetWithIndex(row as usize);
        table.selectRowIndexes_byExtendingSelection(&rows, false);
        table.scrollRowToVisible(row);
        self.ivars().has_stepped.set(true);
        self.preview_soon();
    }

    fn choose(&self, row: NSInteger) {
        let found = usize::try_from(row)
            .ok()
            .and_then(|row| self.ivars().found.borrow().get(row).cloned());
        if let Some(found) = found {
            self.close_with(true);
            if let Some(call) = self.ivars().on_choice.get() {
                call(&found);
            }
        }
    }
}

fn label(found: &Found) -> Retained<NSMutableAttributedString> {
    let text = NSMutableAttributedString::new();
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
