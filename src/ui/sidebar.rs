use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::HashSet,
    rc::Rc,
};

use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject},
    sel,
};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSColor, NSControlTextEditingDelegate, NSFont, NSFontWeightSemibold,
    NSLineBreakMode, NSOutlineView, NSOutlineViewDataSource, NSOutlineViewDelegate, NSRectFill, NSScrollView,
    NSSplitView, NSSplitViewDelegate, NSTableCellView, NSTableColumn, NSTableRowView, NSTableViewStyle,
    NSTextField, NSUserInterfaceItemIdentification, NSView,
};
use objc2_foundation::{NSIndexSet, NSInteger, NSNotification, NSPoint, NSRect, NSSize, NSString, ns_string};

use super::{colors, rows::QuietRow, theme};
use crate::core::{
    specials,
    workspace::{self, Node, Project},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Project,
    Folder,
    File,
}

pub struct Entry {
    path: String,
    name: String,
    kind: Kind,
    is_first: bool,
    children: Vec<Retained<Item>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "MDVSidebarItem"]
    #[ivars = Entry]
    pub struct Item;
);

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "MDVSidebarBack"]
    struct Back;

    impl Back {
        #[unsafe(method(drawRect:))]
        fn draw(&self, area: NSRect) {
            colors::sidebar().setFill();
            NSRectFill(area);
        }
    }
);

define_class!(
    #[unsafe(super(NSOutlineView))]
    #[thread_kind = MainThreadOnly]
    #[name = "MDVOutline"]
    struct Outline;

    impl Outline {
        #[unsafe(method(frameOfCellAtColumn:row:))]
        fn cell_frame(&self, column: NSInteger, row: NSInteger) -> NSRect {
            let mut frame: NSRect =
                unsafe { msg_send![super(self), frameOfCellAtColumn: column, row: row] };
            let shift = self.shift(row);
            frame.origin.x -= shift;
            frame.size.width += shift;
            frame
        }

        #[unsafe(method(frameOfOutlineCellAtRow:))]
        fn arrow_frame(&self, row: NSInteger) -> NSRect {
            let mut frame: NSRect = unsafe { msg_send![super(self), frameOfOutlineCellAtRow: row] };
            if frame.size.width > 0.0 {
                frame.origin.x -= self.shift(row);
                let height = self.rectOfRow(row).size.height;
                frame.origin.y += ((height - theme::SIDEBAR_ROW) / 2.0).max(0.0);
            }
            frame
        }
    }
);

impl Outline {
    fn shift(&self, row: NSInteger) -> f64 {
        let first = self.itemAtRow(0).and_then(|item| item.downcast::<Item>().ok());
        let has_projects = first.is_some_and(|item| item.ivars().kind == Kind::Project);
        match has_projects && self.levelForRow(row) > 0 {
            true => self.indentationPerLevel(),
            false => 0.0,
        }
    }
}

impl Item {
    fn new(root: &str, node: Node) -> Retained<Self> {
        let name = match node.name.rsplit_once('.') {
            Some((stem, _)) if !node.is_folder => stem.to_owned(),
            _ => node.name,
        };
        Self::with(Entry {
            path: format!("{root}/{}", node.path),
            name,
            kind: if node.is_folder { Kind::Folder } else { Kind::File },
            is_first: false,
            children: node
                .children
                .into_iter()
                .map(|child| Self::new(root, child))
                .collect(),
        })
    }

    fn header(root: &str, title: &str, is_first: bool, children: Vec<Retained<Self>>) -> Retained<Self> {
        Self::with(Entry {
            path: root.to_owned(),
            name: title.to_owned(),
            kind: Kind::Project,
            is_first,
            children,
        })
    }

    fn with(entry: Entry) -> Retained<Self> {
        let this = Self::alloc().set_ivars(entry);
        unsafe { msg_send![super(this), init] }
    }

    fn is_folder(&self) -> bool {
        self.ivars().kind != Kind::File
    }
}

fn items_of(projects: &[Project]) -> Vec<Retained<Item>> {
    let mut items = Vec::new();
    for (index, project) in projects.iter().enumerate() {
        let root = project.listing.root.to_string_lossy();
        let root = root.trim_end_matches('/');
        let nodes = workspace::tree(&project.listing.files).into_iter();
        let children = nodes.map(|node| Item::new(root, node));
        if projects.len() > 1 {
            items.push(Item::header(root, &project.title, index == 0, children.collect()));
        } else {
            items.extend(children);
        }
    }
    items
}

type OpenHandler = Box<dyn Fn(&str)>;

pub struct Ivars {
    view: Retained<Back>,
    outline: Retained<NSOutlineView>,
    roots: RefCell<Vec<Retained<Item>>>,
    projects: RefCell<Rc<Vec<Project>>>,
    edited: RefCell<HashSet<String>>,
    current: RefCell<Option<String>>,
    is_updating: Cell<bool>,
    on_open: OnceCell<OpenHandler>,
    on_keep: OnceCell<OpenHandler>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MDVSidebar"]
    #[ivars = Ivars]
    pub struct Sidebar;

    unsafe impl NSObjectProtocol for Sidebar {}

    unsafe impl NSControlTextEditingDelegate for Sidebar {}

    unsafe impl NSSplitViewDelegate for Sidebar {


        #[unsafe(method(splitView:constrainMinCoordinate:ofSubviewAt:))]
        fn narrowest(&self, _split: &NSSplitView, _proposed: f64, _index: NSInteger) -> f64 {
            theme::SIDEBAR_NARROWEST
        }

        #[unsafe(method(splitView:constrainMaxCoordinate:ofSubviewAt:))]
        fn widest(&self, split: &NSSplitView, _proposed: f64, _index: NSInteger) -> f64 {
            (split.frame().size.width - theme::PAGE_NARROWEST).min(theme::SIDEBAR_WIDEST)
        }
    }

    unsafe impl NSOutlineViewDataSource for Sidebar {
        #[unsafe(method(outlineView:numberOfChildrenOfItem:))]
        fn number_of_children(&self, _outline: &NSOutlineView, item: Option<&AnyObject>) -> NSInteger {
            self.with_children(item, |children| children.len() as NSInteger)
        }

        #[unsafe(method_id(outlineView:child:ofItem:))]
        fn child(&self, _outline: &NSOutlineView, index: NSInteger, item: Option<&AnyObject>) -> Retained<AnyObject> {
            let child = self.with_children(item, |children| children[index as usize].clone());
            Retained::into_super(Retained::into_super(child))
        }

        #[unsafe(method(outlineView:isItemExpandable:))]
        fn is_expandable(&self, _outline: &NSOutlineView, item: &AnyObject) -> bool {
            item.downcast_ref::<Item>().is_some_and(Item::is_folder)
        }
    }

    unsafe impl NSOutlineViewDelegate for Sidebar {
        #[unsafe(method_id(outlineView:viewForTableColumn:item:))]
        fn view_for_item(
            &self,
            outline: &NSOutlineView,
            _column: Option<&NSTableColumn>,
            item: &AnyObject,
        ) -> Option<Retained<NSView>> {
            self.row_view(outline, item)
        }

        #[unsafe(method_id(outlineView:rowViewForItem:))]
        fn row(&self, _outline: &NSOutlineView, _item: &AnyObject) -> Option<Retained<NSTableRowView>> {
            Some(QuietRow::create(self.mtm()))
        }

        #[unsafe(method(outlineView:heightOfRowByItem:))]
        fn row_height(&self, _outline: &NSOutlineView, item: &AnyObject) -> f64 {
            let entry = item.downcast_ref::<Item>().map(|item| item.ivars());
            let is_lower = entry.is_some_and(|entry| entry.kind == Kind::Project && !entry.is_first);
            theme::SIDEBAR_ROW + if is_lower { theme::SIDEBAR_HEADER_GAP } else { 0.0 }
        }

        #[unsafe(method(outlineView:shouldSelectItem:))]
        fn should_select(&self, _outline: &NSOutlineView, item: &AnyObject) -> bool {
            item.downcast_ref::<Item>().is_some_and(|item| item.ivars().kind != Kind::Project)
        }

        #[unsafe(method(outlineViewSelectionDidChange:))]
        fn selection_did_change(&self, _notification: &NSNotification) {
            if self.ivars().is_updating.get() {
                return;
            }
            let entry = self.item_at(self.ivars().outline.selectedRow());
            if let Some(entry) = entry.filter(|entry| entry.ivars().kind == Kind::File)
                && let Some(open) = self.ivars().on_open.get()
            {
                open(&entry.ivars().path);
            }
        }
    }

    impl Sidebar {
        #[unsafe(method(clickedTwice:))]
        fn clicked_twice(&self, _sender: Option<&AnyObject>) {
            let item = self.item_at(self.ivars().outline.clickedRow());
            match item.filter(|item| item.ivars().kind == Kind::File) {
                Some(item) => {
                    if let Some(keep) = self.ivars().on_keep.get() {
                        keep(&item.ivars().path);
                    }
                }
                None => self.toggle_clicked(),
            }
        }

        #[unsafe(method(clicked:))]
        fn clicked(&self, _sender: Option<&AnyObject>) {
            self.toggle_clicked();
        }
    }
);

impl Sidebar {
    fn toggle_clicked(&self) {
        let outline = &self.ivars().outline;
        let Some(item) = self.item_at(outline.clickedRow()).filter(|item| item.is_folder()) else {
            return;
        };
        let object: &AnyObject = item.as_ref();
        unsafe {
            if outline.isItemExpanded(Some(object)) {
                outline.collapseItem(Some(object));
            } else {
                outline.expandItem(Some(object));
            }
        }
    }

    pub fn new(mtm: MainThreadMarker, height: f64) -> Retained<Self> {
        let frame = NSRect::new(NSPoint::ZERO, NSSize::new(theme::SIDEBAR_WIDTH, height));
        let fills =
            NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable;
        let view: Retained<Back> = unsafe { msg_send![Back::alloc(mtm), initWithFrame: frame] };
        view.setClipsToBounds(true);

        let outline: Retained<Outline> = unsafe { msg_send![Outline::alloc(mtm), initWithFrame: frame] };
        let outline = outline.into_super();
        let column = NSTableColumn::initWithIdentifier(NSTableColumn::alloc(mtm), ns_string!("file"));
        column.setWidth(theme::SIDEBAR_WIDTH - 20.0);
        outline.addTableColumn(&column);
        unsafe { outline.setOutlineTableColumn(Some(&column)) };
        outline.setHeaderView(None);
        outline.setAutoresizesOutlineColumn(false);
        outline.setStyle(NSTableViewStyle::Inset);
        outline.setRowHeight(theme::SIDEBAR_ROW);
        outline.setIndentationPerLevel(14.0);
        outline.setBackgroundColor(&NSColor::clearColor());

        let below = NSSize::new(frame.size.width, height - theme::TAB_BAR);
        let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), NSRect::new(NSPoint::ZERO, below));
        scroll.setAutomaticallyAdjustsContentInsets(false);
        scroll.setDrawsBackground(false);
        scroll.setHasVerticalScroller(true);
        scroll.setAutohidesScrollers(true);
        scroll.setAutoresizingMask(fills);
        scroll.setDocumentView(Some(&outline));
        view.addSubview(&scroll);

        let this = Self::alloc(mtm).set_ivars(Ivars {
            view,
            outline,
            roots: RefCell::default(),
            projects: RefCell::default(),
            edited: RefCell::default(),
            current: RefCell::default(),
            is_updating: Cell::new(false),
            on_open: OnceCell::new(),
            on_keep: OnceCell::new(),
        });
        let sidebar: Retained<Self> = unsafe { msg_send![super(this), init] };
        let outline = &sidebar.ivars().outline;
        unsafe {
            outline.setDataSource(Some(ProtocolObject::from_ref(&*sidebar)));
            outline.setDelegate(Some(ProtocolObject::from_ref(&*sidebar)));
            outline.setTarget(Some(&sidebar));
            outline.setAction(Some(sel!(clicked:)));
            outline.setDoubleAction(Some(sel!(clickedTwice:)));
        }
        sidebar
    }

    pub fn view(&self) -> &NSView {
        &self.ivars().view
    }

    pub fn list(&self) -> &NSOutlineView {
        &self.ivars().outline
    }

    pub fn on_open(&self, call: impl Fn(&str) + 'static) {
        let _ = self.ivars().on_open.set(Box::new(call));
    }

    pub fn on_keep(&self, call: impl Fn(&str) + 'static) {
        let _ = self.ivars().on_keep.set(Box::new(call));
    }

    fn row_view(&self, outline: &NSOutlineView, item: &AnyObject) -> Option<Retained<NSView>> {
        let entry = item.downcast_ref::<Item>()?.ivars();
        let cell = unsafe { outline.makeViewWithIdentifier_owner(ns_string!("file"), None) }
            .and_then(|view| view.downcast::<NSTableCellView>().ok())
            .unwrap_or_else(|| cell(self.mtm()));
        let is_edited = self.ivars().edited.borrow().contains(&entry.path);
        let mark = if is_edited { " •" } else { "" };
        let field = unsafe { cell.textField() }?;
        field.setStringValue(&NSString::from_str(&format!(
            "{}{mark}",
            specials::shown(&entry.name)
        )));
        let color = match entry.kind {
            Kind::File => NSColor::labelColor(),
            _ => NSColor::secondaryLabelColor(),
        };
        let font = match entry.kind {
            Kind::Project => {
                NSFont::systemFontOfSize_weight(theme::SIDEBAR_HEADER_FONT, unsafe { NSFontWeightSemibold })
            }
            _ => NSFont::systemFontOfSize(theme::SIDEBAR_FONT),
        };
        field.setFont(Some(&font));
        field.setTextColor(Some(&color));
        field.setToolTip(Some(&NSString::from_str(&specials::shown(&entry.path))));
        Some(Retained::into_super(cell))
    }

    fn with_children<T>(&self, item: Option<&AnyObject>, call: impl FnOnce(&[Retained<Item>]) -> T) -> T {
        match item.and_then(|item| item.downcast_ref::<Item>()) {
            Some(item) => call(&item.ivars().children),
            None => call(&self.ivars().roots.borrow()),
        }
    }

    fn item_at(&self, row: NSInteger) -> Option<Retained<Item>> {
        if row < 0 {
            return None;
        }
        self.ivars().outline.itemAtRow(row)?.downcast().ok()
    }

    pub fn show(&self, projects: &Rc<Vec<Project>>, current: Option<&str>, edited: HashSet<String>) {
        let ivars = self.ivars();
        let was_updating = ivars.is_updating.replace(true);
        let outline = &ivars.outline;
        let is_same = *ivars.projects.borrow() == *projects;
        let is_marked = *ivars.edited.borrow() == edited;
        *ivars.edited.borrow_mut() = edited;
        let is_moved = ivars.current.borrow().as_deref() != current;
        *ivars.current.borrow_mut() = current.map(str::to_owned);
        let selected = self
            .item_at(outline.selectedRow())
            .map(|item| item.ivars().path.clone());
        if !is_same {
            let expanded = self.expanded();
            let closed = self.closed_projects();
            let roots = items_of(projects);
            let _old_roots = ivars.roots.replace(roots);
            ivars.projects.borrow_mut().clone_from(projects);
            outline.reloadData();
            self.expand(|item| {
                let path = &item.ivars().path;
                match item.ivars().kind {
                    Kind::Project => !closed.contains(path),
                    _ => expanded.contains(path),
                }
            });
            if !is_moved && let Some(selected) = &selected {
                self.select_row(selected);
            }
        } else if !is_marked {
            let rows = NSIndexSet::indexSetWithIndexesInRange((0..outline.numberOfRows() as usize).into());
            outline.reloadDataForRowIndexes_columnIndexes(&rows, &NSIndexSet::indexSetWithIndex(0));
        }
        if is_moved || selected.is_none() && !is_same {
            self.select(current);
        }
        ivars.is_updating.set(was_updating);
    }

    pub fn forget_selection(&self) {
        self.ivars().current.take();
    }

    fn expanded(&self) -> HashSet<String> {
        let outline = &self.ivars().outline;
        (0..outline.numberOfRows())
            .filter_map(|row| self.item_at(row))
            .filter(|item| unsafe { outline.isItemExpanded(Some(item)) })
            .map(|item| item.ivars().path.clone())
            .collect()
    }

    fn closed_projects(&self) -> HashSet<String> {
        let outline = &self.ivars().outline;
        let roots = self.ivars().roots.borrow();
        let projects = roots.iter().filter(|item| item.ivars().kind == Kind::Project);
        projects
            .filter(|item| !unsafe { outline.isItemExpanded(Some(item)) })
            .map(|item| item.ivars().path.clone())
            .collect()
    }

    fn expand(&self, is_wanted: impl Fn(&Item) -> bool) {
        let outline = &self.ivars().outline;
        let mut row = 0;
        while row < outline.numberOfRows() {
            if let Some(item) = self.item_at(row)
                && item.is_folder()
                && is_wanted(&item)
            {
                unsafe { outline.expandItem(Some(&item)) };
            }
            row += 1;
        }
    }

    fn select(&self, current: Option<&str>) {
        let outline = &self.ivars().outline;
        let Some(current) = current else {
            unsafe { outline.deselectAll(None) };
            return;
        };
        let selected = self.item_at(outline.selectedRow());
        if selected.is_some_and(|item| item.ivars().path == current) {
            return;
        }
        self.expand(|folder| {
            current
                .strip_prefix(folder.ivars().path.as_str())
                .is_some_and(|rest| rest.starts_with('/'))
        });
        self.select_row(current);
    }

    fn select_row(&self, path: &str) {
        let outline = &self.ivars().outline;
        let row = (0..outline.numberOfRows())
            .find(|&row| self.item_at(row).is_some_and(|item| item.ivars().path == path));
        match row {
            Some(row) => {
                let rows = NSIndexSet::indexSetWithIndex(row as usize);
                outline.selectRowIndexes_byExtendingSelection(&rows, false);
                outline.scrollRowToVisible(row);
            }
            None => unsafe { outline.deselectAll(None) },
        }
    }
}

fn cell(mtm: MainThreadMarker) -> Retained<NSTableCellView> {
    let frame = NSRect::new(NSPoint::ZERO, NSSize::new(100.0, theme::SIDEBAR_ROW));
    let cell = NSTableCellView::initWithFrame(NSTableCellView::alloc(mtm), frame);
    let field = NSTextField::labelWithString(ns_string!(""), mtm);
    field.setFont(Some(&NSFont::systemFontOfSize(theme::SIDEBAR_FONT)));
    field.setLineBreakMode(NSLineBreakMode::ByTruncatingMiddle);
    let height = field.intrinsicContentSize().height;
    let y = ((theme::SIDEBAR_ROW - height) / 2.0).round();
    field.setFrame(NSRect::new(NSPoint::new(0.0, y), NSSize::new(100.0, height)));
    field.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
    cell.addSubview(&field);
    unsafe { cell.setTextField(Some(&field)) };
    cell.setIdentifier(Some(ns_string!("file")));
    cell
}
