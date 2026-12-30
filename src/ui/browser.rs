use std::{
    cell::RefCell,
    collections::HashSet,
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained, runtime::ProtocolObject};
use objc2_app_kit::{
    NSApplication, NSEvent, NSEventModifierFlags, NSEventType, NSSplitView, NSSplitViewDividerStyle, NSView,
    NSWindow, NSWindowOrderingMode,
};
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
    workspace::{self, Listing, Project},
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
    projects: RefCell<Rc<Vec<Project>>>,
    open: RefCell<Vec<PathBuf>>,
    opened_on: RefCell<Option<PathBuf>>,
    leaving: RefCell<Option<Arc<AtomicBool>>>,
    scanning: RefCell<Option<Arc<AtomicBool>>>,
    searching: RefCell<Option<Arc<AtomicBool>>>,
}

impl Browser {
    pub fn new(
        mtm: MainThreadMarker,
        window: Retained<NSWindow>,
        files: Rc<Files>,
        frame: NSRect,
    ) -> Rc<Self> {
        let split = NSSplitView::initWithFrame(NSSplitView::alloc(mtm), frame);
        split.setVertical(true);
        split.setDividerStyle(NSSplitViewDividerStyle::Thin);
        let sidebar = Sidebar::new(mtm, frame.size.height);
        let page = files.page();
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
            projects: RefCell::default(),
            open: RefCell::default(),
            opened_on: RefCell::default(),
            leaving: RefCell::default(),
            scanning: RefCell::default(),
            searching: RefCell::default(),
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
                let event = NSApplication::sharedApplication(browser.mtm).currentEvent();
                let is_beside = event.is_some_and(|event| {
                    event.r#type() == NSEventType::LeftMouseDown
                        && event.modifierFlags().contains(NSEventModifierFlags::Command)
                });
                let path = Path::new(file);
                let is_open = match is_beside {
                    true => browser.files.can_open(path) && browser.files.open_beside(path),
                    false => browser.files.browse(path),
                };
                if !is_open {
                    browser.sidebar.forget_selection();
                    browser.refresh();
                }
                browser.show_files();
            }
        });
        let weak = Rc::downgrade(&browser);
        browser.sidebar.on_keep(move |file| {
            if let Some(browser) = weak.upgrade() {
                browser.files.keep(Path::new(file));
            }
        });
        let weak = Rc::downgrade(&browser);
        browser.palette.on_preview(move |found, bottom| {
            if let Some(browser) = weak.upgrade() {
                match found {
                    Some(found) => {
                        browser.files.preview(&found.path, found.place.clone(), bottom);
                        if let Some(editor) = browser.files.previewed() {
                            browser.palette.show_glimpse(&editor);
                        }
                    }
                    None => browser.files.end_preview(false),
                }
            }
        });
        let weak = Rc::downgrade(&browser);
        browser.palette.on_close(move |is_chosen| {
            if let Some(browser) = weak.upgrade() {
                browser.files.end_preview(is_chosen);
            }
        });
        let weak = Rc::downgrade(&browser);
        browser.palette.set_page(move |place| {
            weak.upgrade()
                .is_some_and(|browser| browser.files.is_on_page(place))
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
                let is_open = browser.files.browse(&found.path);
                browser.files.focus_page();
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
            self.files.focus_page();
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
        self.files.end_past();
        if let Some(editor) = self.files.editor() {
            editor.finish_input();
        }
        *self.opened_on.borrow_mut() = self.files.current_path();
        self.palette.open(mode, &self.window);
        self.refresh();
    }

    pub fn refresh_if_shown(&self) {
        if self.is_sidebar_open() || self.palette.is_open() {
            self.refresh();
        }
    }

    fn follow_current(&self) {
        if self.palette.is_open() && *self.opened_on.borrow() != self.files.current_path() {
            self.palette.close();
        }
        let open = self.files.open_paths();
        if *self.open.borrow() != open {
            let before = self.roots();
            let roots = workspace::roots(&before, &open);
            let grown = workspace::grown_roots(&before, &open);
            *self.open.borrow_mut() = open;
            stop(&self.leaving);
            if self.is_sidebar_open() && grown != roots {
                self.set_roots(grown);
                self.leave_soon();
            } else {
                self.set_roots(roots);
            }
        }
        self.show_files();
    }

    fn leave_soon(&self) {
        let cancel = Arc::new(AtomicBool::new(false));
        *self.leaving.borrow_mut() = Some(cancel.clone());
        let pause = Duration::from_secs_f64(NSEvent::doubleClickInterval());
        self.when_done(
            move || thread::sleep(pause),
            cancel,
            |browser, ()| {
                let roots = workspace::roots(&browser.roots(), &browser.open.borrow());
                browser.set_roots(roots);
                browser.show_files();
            },
        );
    }

    fn set_roots(&self, roots: Vec<PathBuf>) {
        if roots == self.roots() {
            return;
        }
        let projects = workspace::projects(roots, &self.projects.borrow());
        *self.projects.borrow_mut() = Rc::new(projects);
        stop(&self.scanning);
        stop(&self.searching);
        self.refresh_if_shown();
        if self.palette.is_open() {
            self.search(self.palette.mode(), &self.palette.query());
        }
    }

    pub fn roots(&self) -> Vec<PathBuf> {
        let projects = self.projects.borrow();
        projects
            .iter()
            .map(|project| project.listing.root.clone())
            .collect()
    }

    fn refresh(&self) {
        stop(&self.scanning);
        let roots = self.roots();
        if roots.is_empty() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        *self.scanning.borrow_mut() = Some(cancel.clone());
        let job_cancel = cancel.clone();
        let job = move || -> Vec<Listing> {
            let roots = roots.iter();
            roots.map(|root| workspace::scan(root, &job_cancel)).collect()
        };
        self.when_done(job, cancel, |browser, listings| {
            let mut projects = (**browser.projects.borrow()).clone();
            for listing in listings {
                let mut same = projects.iter_mut();
                if let Some(project) = same.find(|project| project.listing.root == listing.root) {
                    project.listing = listing;
                }
            }
            if **browser.projects.borrow() == projects {
                return;
            }
            *browser.projects.borrow_mut() = Rc::new(projects);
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
        let text = |path: &Path| path.to_str().map(str::to_owned);
        let current = self.files.current_path().and_then(|path| text(&path));
        let edited = self.files.edited_paths();
        let edited: HashSet<String> = edited.iter().filter_map(|path| text(path)).collect();
        let projects = self.projects.borrow().clone();
        self.sidebar.show(&projects, current.as_deref(), edited);
    }

    fn search(&self, mode: Mode, query: &str) {
        stop(&self.searching);
        let projects = self.projects.borrow().clone();
        let files = projects.iter().flat_map(Project::files);
        if mode == Mode::Names {
            let others = self.files.other_paths().into_iter();
            let others =
                others.filter_map(|path| Some((path.file_name()?.to_str()?.to_owned(), path.clone())));
            let files: Vec<_> = files.chain(others).collect();
            let recent = self.recent_paths();
            let decomposed = NSString::from_str(query)
                .decomposedStringWithCanonicalMapping()
                .to_string();
            self.palette
                .show_found(search::names(&files, query, &decomposed, &recent));
            return;
        }
        if query.trim().is_empty() {
            self.palette.show_found(Vec::new());
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        *self.searching.borrow_mut() = Some(cancel.clone());
        let (files, query): (Vec<_>, _) = (files.collect(), query.to_owned());
        let unsaved = self.files.unsaved_texts();
        let job_cancel = cancel.clone();
        let job = move || search::contents(&files, &query, &unsaved, &job_cancel);
        self.when_done(job, cancel, |browser, found| {
            if browser.palette.is_open() && browser.palette.mode() == Mode::Contents {
                browser.palette.show_found(found);
            }
        });
    }

    fn recent_paths(&self) -> Vec<PathBuf> {
        let (open, current) = (self.files.open_paths(), self.files.current_path());
        let others = self.files.other_paths();
        let mut recent = self.files.recent_paths();
        recent.sort_by_key(|path| match path {
            path if Some(path) == current.as_ref() => 1,
            path if open.contains(path) || others.contains(path) => 0,
            _ => 2,
        });
        recent
    }
}

fn stop(job: &RefCell<Option<Arc<AtomicBool>>>) {
    if let Some(cancel) = job.borrow_mut().take() {
        cancel.store(true, Ordering::Relaxed);
    }
}
