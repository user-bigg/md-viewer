use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained, runtime::ProtocolObject};
use objc2_app_kit::{NSSplitView, NSSplitViewDividerStyle, NSView, NSWindow, NSWindowOrderingMode};
use objc2_foundation::{NSRect, NSString};

use super::{
    background,
    files::Files,
    palette::{Mode, Palette},
    sidebar::Sidebar,
    theme,
};
use crate::core::{
    search,
    workspace::{self, Listing},
};

pub struct Browser {
    this: Weak<Browser>,
    mtm: MainThreadMarker,
    window: Retained<NSWindow>,
    split: Retained<NSSplitView>,
    page: Retained<NSView>,
    files: Rc<Files>,
    sidebar: Retained<Sidebar>,
    palette: Retained<Palette>,
    listing: RefCell<Rc<Listing>>,
    scanning: RefCell<Option<Arc<AtomicBool>>>,
    searching: RefCell<Option<Arc<AtomicBool>>>,
    is_listed: Cell<bool>,
}

impl Browser {
    pub fn new(
        mtm: MainThreadMarker,
        window: Retained<NSWindow>,
        page: Retained<NSView>,
        files: Rc<Files>,
        frame: NSRect,
    ) -> Rc<Self> {
        let split = NSSplitView::initWithFrame(NSSplitView::alloc(mtm), frame);
        split.setVertical(true);
        split.setDividerStyle(NSSplitViewDividerStyle::Thin);
        let sidebar = Sidebar::new(mtm, frame.size.height);
        split.addSubview(&page);
        split.setDelegate(Some(ProtocolObject::from_ref(&*sidebar)));

        split.adjustSubviews();
        window.setContentView(Some(&split));

        let browser = Rc::new_cyclic(|this| Self {
            this: this.clone(),
            mtm,
            window,
            split,
            page,
            files,
            sidebar,
            palette: Palette::new(mtm),
            listing: RefCell::default(),
            scanning: RefCell::default(),
            searching: RefCell::default(),
            is_listed: Cell::new(false),
        });
        let weak = Rc::downgrade(&browser);
        browser.files.on_change(move || {
            if let Some(browser) = weak.upgrade() {
                browser.follow_current();
            }
        });
        let weak = Rc::downgrade(&browser);
        browser.sidebar.on_open(move |file| {
            if let Some(browser) = weak.upgrade() {
                let path = browser.listing.borrow().root.join(file);
                if !browser.files.open_existing(&path) {
                    browser.sidebar.forget_selection();
                    browser.refresh();
                }
                browser.show_files();
            }
        });
        let weak = Rc::downgrade(&browser);
        browser.palette.on_query(move |mode, query| {
            if let Some(browser) = weak.upgrade() {
                browser.search(mode, query);
            }
        });
        let weak = Rc::downgrade(&browser);
        browser.palette.on_choice(move |found| {
            if let Some(browser) = weak.upgrade() {
                let path = browser.listing.borrow().root.join(&found.file);
                let is_open = browser.files.open_existing(&path);
                browser.window.makeFirstResponder(Some(&browser.page));
                if is_open && let Some(place) = found.place.clone() {
                    browser.files.reveal(place);
                }
            }
        });
        browser
    }

    pub fn sidebar(&self) -> &Sidebar {
        &self.sidebar
    }

    pub fn palette(&self) -> &Palette {
        &self.palette
    }

    pub fn is_sidebar_open(&self) -> bool {
        unsafe { self.sidebar.view().superview() }.is_some()
    }

    pub fn toggle_sidebar(&self) {
        if self.is_sidebar_open() {
            self.sidebar.view().removeFromSuperview();
            self.split.adjustSubviews();
            self.window.makeFirstResponder(Some(&self.page));
            return;
        }
        self.split.addSubview_positioned_relativeTo(
            self.sidebar.view(),
            NSWindowOrderingMode::Below,
            Some(&self.page),
        );
        self.split.setHoldingPriority_forSubviewAtIndex(260.0, 0);
        self.split.setHoldingPriority_forSubviewAtIndex(240.0, 1);
        self.split.adjustSubviews();
        self.split.setPosition_ofDividerAtIndex(theme::SIDEBAR_WIDTH, 0);
        self.window.makeFirstResponder(Some(self.sidebar.list()));
        self.show_files();
        self.refresh();
    }

    pub fn open_palette(&self, mode: Mode) {
        self.palette.open(mode, &self.window);
        self.refresh();
    }

    pub fn refresh_if_shown(&self) {
        if self.is_sidebar_open() || self.palette.is_open() {
            self.refresh();
        }
    }

    fn follow_current(&self) {
        let Some(path) = self.files.current_path() else {
            return;
        };
        let is_inside = path.starts_with(&self.listing.borrow().root) && self.is_listed.get();
        let is_side_trip = self.is_listed.get() && self.files.is_settings_open();
        if !is_inside
            && !is_side_trip
            && let Some(folder) = path.parent()
        {
            *self.listing.borrow_mut() = Rc::new(Listing {
                root: folder.to_owned(),
                files: Vec::new(),
            });
            self.is_listed.set(true);
            if let Some(cancel) = self.searching.borrow_mut().take() {
                cancel.store(true, Ordering::Relaxed);
            }
            self.palette.show_found(Vec::new());
            self.refresh_if_shown();
        }
        self.show_files();
    }

    fn refresh(&self) {
        if let Some(cancel) = self.scanning.borrow_mut().take() {
            cancel.store(true, Ordering::Relaxed);
        }
        let root = self.listing.borrow().root.clone();
        if root.as_os_str().is_empty() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        *self.scanning.borrow_mut() = Some(cancel.clone());
        let job_cancel = cancel.clone();
        let job = move || workspace::scan(&root, &job_cancel);
        self.when_done(job, cancel, |browser, listing| {
            if **browser.listing.borrow() == listing {
                return;
            }
            *browser.listing.borrow_mut() = Rc::new(listing);
            browser.show_files();
            if browser.palette.is_open() {
                browser.search(browser.palette.mode(), &browser.palette.query());
            }
        });
    }

    fn when_done<T: Send + 'static>(
        &self,
        job: impl FnOnce() -> T + Send + 'static,
        cancel: Arc<AtomicBool>,
        done: impl FnOnce(&Browser, T) + 'static,
    ) {
        let browser = self.this.clone();
        background::run(self.mtm, job, move |result| {
            if !cancel.load(Ordering::Relaxed)
                && let Some(browser) = browser.upgrade()
            {
                done(&browser, result);
            }
        });
    }

    fn show_files(&self) {
        if !self.is_sidebar_open() {
            return;
        }
        let listing = self.listing.borrow().clone();
        let relative = |path: &Path| -> Option<String> {
            Some(path.strip_prefix(&listing.root).ok()?.to_str()?.to_owned())
        };
        let current = self.files.current_path().and_then(|path| relative(&path));
        let edited: HashSet<String> = self
            .files
            .edited_paths()
            .iter()
            .filter_map(|path| relative(path))
            .collect();
        self.sidebar.show(&listing.files, current.as_deref(), edited);
    }

    fn search(&self, mode: Mode, query: &str) {
        if let Some(cancel) = self.searching.borrow_mut().take() {
            cancel.store(true, Ordering::Relaxed);
        }
        let listing = self.listing.borrow().clone();
        if mode == Mode::Names {
            let recent: Vec<String> = self
                .files
                .recent_paths()
                .iter()
                .filter_map(|path| Some(path.strip_prefix(&listing.root).ok()?.to_str()?.to_owned()))
                .collect();
            let decomposed = NSString::from_str(query)
                .decomposedStringWithCanonicalMapping()
                .to_string();
            self.palette
                .show_found(search::names(&listing.files, query, &decomposed, &recent));
            return;
        }
        if query.trim().is_empty() {
            self.palette.show_found(Vec::new());
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        *self.searching.borrow_mut() = Some(cancel.clone());
        let (listing, query) = ((*listing).clone(), query.to_owned());
        let unsaved = self.files.unsaved_texts();
        let job_cancel = cancel.clone();
        let job = move || search::contents(&listing, &query, &unsaved, &job_cancel);
        self.when_done(job, cancel, |browser, found| {
            if browser.palette.is_open() && browser.palette.mode() == Mode::Contents {
                browser.palette.show_found(found);
            }
        });
    }

    pub fn root(&self) -> PathBuf {
        self.listing.borrow().root.clone()
    }
}
