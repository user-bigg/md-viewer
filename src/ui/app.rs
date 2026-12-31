use std::{
    cell::{Cell, OnceCell, RefCell},
    path::{Path, PathBuf},
    rc::{Rc, Weak},
};

use dispatch2::DispatchQueue;
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject},
    sel,
};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSApplicationTerminateReply,
    NSBackingStoreType, NSColor, NSControlStateValueOff, NSControlStateValueOn, NSDragOperation, NSMenuItem,
    NSModalResponseOK, NSOpenPanel, NSPasteboardTypeFileURL, NSTextFinderAction, NSTextView,
    NSTitlebarSeparatorStyle, NSWindow, NSWindowDelegate, NSWindowStyleMask, NSWindowTitleVisibility,
};
use objc2_foundation::{
    NSArray, NSNotification, NSRect, NSSize, NSString, NSURL, NSUndoManager, NSUserDefaults, ns_string,
};

use super::{
    about,
    alerts::Alerts,
    browser::Browser,
    desk::Desk,
    drops,
    files::Files,
    opener::Finder,
    palette::Mode,
    panel, recent,
    settings::{self, Preferences},
    theme,
};

use crate::core::{settings::Theme, tabs, workspace::EXTENSIONS};

const DISK_CHECK_DELAY: f64 = 0.1;

#[derive(Default)]
struct Ivars {
    desks: RefCell<Vec<Rc<Desk>>>,
    front: RefCell<Weak<Desk>>,
    closed: RefCell<Vec<Rc<Desk>>>,
    waiting: RefCell<Vec<PathBuf>>,
    is_quitting: Cell<bool>,
    is_check_planned: Cell<bool>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MDVAppDelegate"]
    #[ivars = Ivars]
    struct AppDelegate;

    unsafe impl NSObjectProtocol for AppDelegate {}

    unsafe impl NSApplicationDelegate for AppDelegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_finish_launching(&self, _notification: &NSNotification) {
            if !self.files().has_document() {
                self.open_last_tabs();
            }
            let is_empty = !self.desks().iter().any(|desk| desk.files.has_document());
            if is_empty {
                self.files().open_blank(None);
                self.browser().open_file();
            }
        }

        #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
        fn should_terminate_after_last_window_closed(&self, _app: &NSApplication) -> bool {
            true
        }

        #[unsafe(method(applicationShouldTerminate:))]
        fn should_terminate(&self, _app: &NSApplication) -> NSApplicationTerminateReply {
            if panel::is_asking(self.mtm()) {
                return NSApplicationTerminateReply::TerminateCancel;
            }
            let may_quit = self.desks().iter().all(|desk| {
                if !desk.files.edited_paths().is_empty() {
                    desk.window.makeKeyAndOrderFront(None);
                }
                desk.files.may_close()
            });
            if may_quit {
                self.remember_tabs();
                recent::forget_written();
                if !self.desks().is_empty() {
                    self.desk().window.saveFrameUsingName(ns_string!("Window"));
                }
                self.ivars().is_quitting.set(true);
                NSApplicationTerminateReply::TerminateNow
            } else {
                NSApplicationTerminateReply::TerminateCancel
            }
        }

        #[unsafe(method(application:openURLs:))]
        fn open_urls(&self, _app: &NSApplication, urls: &NSArray<NSURL>) {
            let paths = urls.iter().filter_map(|url| url.path());
            let paths = paths.map(|path| PathBuf::from(path.to_string()));
            self.ivars().waiting.borrow_mut().extend(paths);
            if panel::is_asking(self.mtm()) {
                let none = None::<&AnyObject>;
                let _: () = unsafe {
                    msg_send![self, performSelector: sel!(openWaiting), withObject: none, afterDelay: 0.0f64]
                };
            } else {
                self.open_waiting();
            }
        }

        #[unsafe(method(applicationDidBecomeActive:))]
        fn did_become_active(&self, _notification: &NSNotification) {
            self.check_desks();
        }
    }

    unsafe impl NSWindowDelegate for AppDelegate {
        #[unsafe(method(windowShouldClose:))]
        fn should_close(&self, window: &NSWindow) -> bool {
            let may_close = self
                .desk_of(window)
                .is_none_or(|desk| desk.files.may_close());
            if may_close && self.desks().len() == 1 {
                self.remember_tabs();
            }
            may_close
        }

        #[unsafe(method(windowWillClose:))]
        fn will_close(&self, notification: &NSNotification) {
            let window = notification.object().and_then(|window| window.downcast::<NSWindow>().ok());
            if let Some(window) = window {
                if !self.ivars().is_quitting.get() {
                    window.saveFrameUsingName(ns_string!("Window"));
                }
                if let Some(desk) = self.desk_of(&window) {
                    self.ivars()
                        .desks
                        .borrow_mut()
                        .retain(|known| !Rc::ptr_eq(known, &desk));
                    self.ivars().closed.borrow_mut().push(desk);
                    let none = None::<&AnyObject>;
                    let _: () = unsafe {
                        msg_send![self, performSelector: sel!(forgetClosed), withObject: none, afterDelay: 0.0f64]
                    };
                }
            }
        }

        #[unsafe(method(windowDidBecomeMain:))]
        fn did_become_main(&self, notification: &NSNotification) {
            let window = notification.object().and_then(|window| window.downcast::<NSWindow>().ok());
            if let Some(desk) = window.and_then(|window| self.desk_of(&window)) {
                *self.ivars().front.borrow_mut() = Rc::downgrade(&desk);
            }
        }

        #[unsafe(method_id(windowWillReturnUndoManager:))]
        fn undo_manager(&self, window: &NSWindow) -> Option<Retained<NSUndoManager>> {
            let editor = self.desk_of(window).and_then(|desk| desk.files.front_editor());
            editor.and_then(|editor| editor.undoManager())
        }
    }

    impl AppDelegate {
        #[unsafe(method(draggingEntered:))]
        fn dragging_entered(&self, info: &AnyObject) -> NSDragOperation {
            let files = drops::files_in(info).filter(|_| !panel::is_asking(self.mtm()));
            drops::answer(&files.unwrap_or_default())
        }

        #[unsafe(method(performDragOperation:))]
        fn perform_drag(&self, info: &AnyObject) -> bool {
            let files = drops::files_in(info).unwrap_or_default();
            let window: Option<Retained<NSWindow>> = unsafe { msg_send![info, draggingDestinationWindow] };
            let desk = window.and_then(|window| self.desk_of(&window));
            let desk = desk.unwrap_or_else(|| self.desk());
            if !files.is_empty() {
                desk.browser.palette().close();
            }
            desk.files.open_dropped(&files);
            !files.is_empty()
        }

        #[unsafe(method(openDocument:))]
        fn open_document(&self, _sender: Option<&AnyObject>) {
            self.browser().open_file();
        }

        #[unsafe(method(renameFile:))]
        fn rename_file(&self, _sender: Option<&AnyObject>) {
            if self.files().is_unnamed() {
                self.browser().palette().close();
                self.files().save();
            } else {
                self.browser().open_rename();
            }
        }

        #[unsafe(method(newFile:))]
        fn new_file(&self, _sender: Option<&AnyObject>) {
            self.browser().palette().close();
            self.files().open_new();
        }

        #[unsafe(method(newWindow:))]
        fn new_window(&self, _sender: Option<&AnyObject>) {
            let near = self.desk();
            let desk = self.add_desk();
            desk.place_near(&near.window);
            desk.files.open_blank(near.files.work_folder());
            desk.window.makeKeyAndOrderFront(None);
            desk.files.focus_page();
        }

        #[unsafe(method(closeTab:))]
        fn close_tab(&self, sender: Option<&AnyObject>) {
            let app = NSApplication::sharedApplication(self.mtm());
            let own = self.desk().window.clone();
            let front = app.keyWindow().filter(|window| **window != *own);
            if let Some(front) = front {
                front.performClose(sender);
            } else if self.files().tab_count() > 1 {
                self.files().close_current();
            } else {
                own.performClose(sender);
            }
        }

        #[unsafe(method(reopenTab:))]
        fn reopen_tab(&self, _sender: Option<&AnyObject>) {
            self.files().reopen();
        }

        #[unsafe(method(nextTab:))]
        fn next_tab(&self, _sender: Option<&AnyObject>) {
            self.files().next_tab(false);
        }

        #[unsafe(method(previousTab:))]
        fn previous_tab(&self, _sender: Option<&AnyObject>) {
            self.files().next_tab(true);
        }

        #[unsafe(method(chooseTab:))]
        fn choose_tab(&self, sender: Option<&NSMenuItem>) {
            let index = sender.and_then(|item| usize::try_from(item.tag()).ok());
            if let Some(index) = index {
                self.files().choose_tab(index);
            }
        }

        #[unsafe(method(toggleReading:))]
        fn toggle_reading(&self, _sender: Option<&AnyObject>) {
            self.files().toggle_reading();
        }

        #[unsafe(method(validateMenuItem:))]
        fn validate(&self, item: &NSMenuItem) -> bool {
            let is_asking = panel::is_asking(self.mtm());
            let is_reading_item = item.action() == Some(sel!(toggleReading:));
            if is_reading_item {
                item.setState(if self.files().is_reading() {
                    NSControlStateValueOn
                } else {
                    NSControlStateValueOff
                });
            }
            !is_asking && (!is_reading_item || !self.files().is_settings_open())
        }

        #[unsafe(method(compareVersions:))]
        fn compare_versions(&self, _sender: Option<&AnyObject>) {
            self.browser().palette().close();
            self.files().compare_versions();
        }

        #[unsafe(method(olderVersion:))]
        fn older_version(&self, _sender: Option<&AnyObject>) {
            self.browser().palette().close();
            self.files().step_version(true);
        }

        #[unsafe(method(newerVersion:))]
        fn newer_version(&self, _sender: Option<&AnyObject>) {
            self.files().step_version(false);
        }

        #[unsafe(method(goBack:))]
        fn go_back(&self, _sender: Option<&AnyObject>) {
            self.files().step(true);
        }

        #[unsafe(method(goForward:))]
        fn go_forward(&self, _sender: Option<&AnyObject>) {
            self.files().step(false);
        }

        #[unsafe(method(saveDocument:))]
        fn save_document(&self, _sender: Option<&AnyObject>) {
            self.browser().palette().close();
            if self.files().save() {
                self.preferences().reload();
            }
        }

        #[unsafe(method(showAbout:))]
        fn show_about(&self, _sender: Option<&AnyObject>) {
            about::show(self.mtm());
        }

        #[unsafe(method(toggleSettings:))]
        fn toggle_settings(&self, _sender: Option<&AnyObject>) {
            if !self.preferences().toggle_document() {
                self.files().open_blank(self.files().work_folder());
                self.files().close_settings();
                self.browser().open_file();
            }
        }

        #[unsafe(method(chooseTheme:))]
        fn choose_theme(&self, sender: Option<&NSMenuItem>) {
            let theme = sender.and_then(|item| Theme::ALL.get(usize::try_from(item.tag()).ok()?));
            if let Some(theme) = theme {
                self.preferences().choose(*theme);
            }
        }

        #[unsafe(method(goToFile:))]
        fn go_to_file(&self, _sender: Option<&AnyObject>) {
            self.browser().open_palette(Mode::Names);
        }

        #[unsafe(method(searchFiles:))]
        fn search_files(&self, _sender: Option<&AnyObject>) {
            self.browser().open_palette(Mode::Contents);
        }

        #[unsafe(method(toggleFiles:))]
        fn toggle_files(&self, _sender: Option<&AnyObject>) {
            self.browser().toggle_sidebar();
        }

        #[unsafe(method(findInPage:))]
        fn find_in_page(&self, _sender: Option<&AnyObject>) {
            self.find(NSTextFinderAction::ShowFindInterface);
        }

        #[unsafe(method(findNext:))]
        fn find_next(&self, _sender: Option<&AnyObject>) {
            self.find(NSTextFinderAction::NextMatch);
        }

        #[unsafe(method(findPrevious:))]
        fn find_previous(&self, _sender: Option<&AnyObject>) {
            self.find(NSTextFinderAction::PreviousMatch);
        }

        #[unsafe(method(makeBigger:))]
        fn make_bigger(&self, _sender: Option<&AnyObject>) {
            let now = self.files().zoom();
            self.set_zoom(theme::ZOOMS.into_iter().find(|zoom| *zoom > now + 0.01));
        }

        #[unsafe(method(makeSmaller:))]
        fn make_smaller(&self, _sender: Option<&AnyObject>) {
            let now = self.files().zoom();
            self.set_zoom(theme::ZOOMS.into_iter().rev().find(|zoom| *zoom < now - 0.01));
        }

        #[unsafe(method(makeNormal:))]
        fn make_normal(&self, _sender: Option<&AnyObject>) {
            self.set_zoom(Some(1.0));
        }

        #[unsafe(method(openWaiting))]
        fn open_waiting_now(&self) {
            self.open_waiting();
        }

        #[unsafe(method(forgetClosed))]
        fn forget_closed(&self) {
            let _closed = self.ivars().closed.take();
        }

        #[unsafe(method(checkDisk))]
        fn check_disk(&self) {
            self.ivars().is_check_planned.set(false);
            self.check_desks();
        }

        #[unsafe(method(checkDiskSoon))]
        fn check_disk_soon(&self) {
            if self.ivars().is_check_planned.replace(true) {
                return;
            }
            let none = None::<&AnyObject>;
            let _: () = unsafe {
                msg_send![self, performSelector: sel!(checkDisk), withObject: none, afterDelay: DISK_CHECK_DELAY]
            };
        }
    }
);

impl AppDelegate {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars::default());
        unsafe { msg_send![super(this), init] }
    }

    fn desks(&self) -> Vec<Rc<Desk>> {
        self.ivars().desks.borrow().clone()
    }

    fn desk(&self) -> Rc<Desk> {
        let front = self.ivars().front.borrow().upgrade();
        let desks = self.ivars().desks.borrow();
        let front = front.filter(|front| desks.iter().any(|desk| Rc::ptr_eq(desk, front)));
        front
            .or_else(|| desks.last().cloned())
            .expect("the app ends with its last window")
    }

    fn desk_of(&self, window: &NSWindow) -> Option<Rc<Desk>> {
        self.desks().into_iter().find(|desk| *desk.window == *window)
    }

    fn open_waiting(&self) {
        for path in self.ivars().waiting.take() {
            if self.desks().is_empty() {
                self.add_desk();
            }
            let mut desks = self.desks();
            let front = self.desk();
            desks.sort_by_key(|desk| !Rc::ptr_eq(desk, &front));
            let owner = desks.iter().find(|desk| desk.has_file(&path));
            let desk = owner.cloned().unwrap_or_else(|| self.desk());
            desk.browser.palette().close();
            desk.window.makeKeyAndOrderFront(None);
            desk.files.open(&path);
        }
    }

    fn check_desks(&self) {
        let desks = self.desks();
        if desks.is_empty() || desks.iter().any(|desk| desk.files.is_asking()) {
            return;
        }
        let front = self.desk();
        front.check_disk();
        for desk in desks.iter().filter(|desk| !Rc::ptr_eq(desk, &front)) {
            desk.check_disk_like(&front);
        }
    }

    fn add_desk(&self) -> Rc<Desk> {
        let mtm = self.mtm();
        let near = self.desks().last().cloned();
        let window = Rc::new(OnceCell::new());
        let desk = Desk::new(
            mtm,
            Box::new(Alerts::new(mtm, window.clone())),
            settings::usual_path(),
            disk_changed,
            near.as_deref(),
        );
        let _ = window.set(objc2::rc::Weak::from(&*desk.window));
        desk.preferences.set_opener(Finder);
        desk.window.setDelegate(Some(ProtocolObject::from_ref(self)));
        desk.window
            .registerForDraggedTypes(&NSArray::from_slice(&[unsafe { NSPasteboardTypeFileURL }]));
        let defaults = NSUserDefaults::standardUserDefaults();
        let zoom = defaults.doubleForKey(ns_string!("Zoom"));
        let column = defaults.doubleForKey(ns_string!("Column"));
        if column > 0.0 {
            let column = column.clamp(theme::NARROW_COLUMN, theme::FULL_COLUMN);
            desk.files.set_column_width(column);
        }
        if theme::ZOOMS.contains(&zoom) {
            desk.files.set_zoom(zoom);
        }
        let delegate = objc2::rc::Weak::from(self);
        desk.files.on_column_change(move |width| {
            NSUserDefaults::standardUserDefaults().setDouble_forKey(width, ns_string!("Column"));
            for desk in delegate.load().iter().flat_map(|delegate| delegate.desks()) {
                desk.files.set_column_width(width);
            }
        });
        desk.files.on_visit(recent::note);
        let delegate = objc2::rc::Weak::from(self);
        let window = objc2::rc::Weak::from(&*desk.window);
        desk.files.on_rename(move |old, new| {
            recent::rename(old, new);
            let own = window.load();
            for desk in delegate.load().iter().flat_map(|delegate| delegate.desks()) {
                if own.as_ref().is_none_or(|own| **own != *desk.window) {
                    desk.files.follow_rename(old, new);
                }
            }
        });
        let delegate = objc2::rc::Weak::from(self);
        let window = objc2::rc::Weak::from(&*desk.window);
        desk.files.set_open_elsewhere(move |path| {
            let own = window.load();
            let desks = delegate.load().map(|delegate| delegate.desks());
            let mut others = desks.into_iter().flatten();
            others.any(|desk| own.as_ref().is_none_or(|own| **own != *desk.window) && desk.has_file(path))
        });
        desk.browser.set_known_paths(recent::paths);
        let delegate = objc2::rc::Weak::from(self);
        desk.browser.on_finder(move || {
            if let Some(delegate) = delegate.load() {
                delegate.choose_file();
            }
        });
        self.ivars().desks.borrow_mut().push(desk.clone());
        desk
    }

    fn remember_tabs(&self) {
        if self.desks().is_empty() {
            return;
        }
        let defaults = NSUserDefaults::standardUserDefaults();
        if !self.preferences().current().opens_last_tabs {
            for key in ["Windows", "Tabs", "Tab"] {
                defaults.removeObjectForKey(&NSString::from_str(key));
            }
            return;
        }
        let windows: Vec<_> = self
            .desks()
            .iter()
            .map(|desk| (desk.files.saved_paths(), desk.window.stringWithSavedFrame()))
            .filter(|((paths, _), _)| !paths.is_empty())
            .map(|((paths, current), frame)| {
                NSString::from_str(&tabs::remembered(&paths, current, &frame.to_string()))
            })
            .collect();
        if windows.is_empty() {
            return;
        }
        let windows = NSArray::from_retained_slice(&windows);
        unsafe { defaults.setObject_forKey(Some(&windows), ns_string!("Windows")) };
        defaults.removeObjectForKey(ns_string!("Tabs"));
        defaults.removeObjectForKey(ns_string!("Tab"));
    }

    fn open_last_tabs(&self) {
        if !self.preferences().current().opens_last_tabs {
            return;
        }
        let defaults = NSUserDefaults::standardUserDefaults();
        let windows = defaults.stringArrayForKey(ns_string!("Windows"));
        let mut windows: Vec<String> = windows
            .iter()
            .flatten()
            .map(|window| window.to_string())
            .collect();
        if windows.is_empty() {
            let tabs = defaults.stringArrayForKey(ns_string!("Tabs"));
            let tabs: Vec<PathBuf> = tabs
                .iter()
                .flatten()
                .map(|path| PathBuf::from(path.to_string()))
                .collect();
            let current = usize::try_from(defaults.integerForKey(ns_string!("Tab"))).unwrap_or(0);
            windows.push(tabs::remembered(&tabs, current, ""));
        }
        for window in windows {
            let window = tabs::recalled(&window);
            let paths: Vec<&PathBuf> = window.paths.iter().filter(|path| path.is_file()).collect();
            if paths.is_empty() {
                continue;
            }
            let mut desk = self.desks().last().cloned().unwrap_or_else(|| self.desk());
            if desk.files.has_document() {
                let near = desk.window.clone();
                desk = self.add_desk();
                desk.place_near(&near);
                desk.window.makeKeyAndOrderFront(None);
            }
            if let Some(frame) = &window.frame {
                desk.window.setFrameFromString(&NSString::from_str(frame));
            }
            for path in paths {
                desk.files.open(path);
            }
            if let Some(current) = window.current.filter(|path| desk.files.has_tab(path)) {
                desk.files.open(&current);
            }
            desk.files.focus_page();
        }
        let desks = self.desks();
        if let Some(empty) = desks.iter().skip(1).find(|desk| !desk.files.has_document()) {
            empty.window.close();
        }
    }

    fn files(&self) -> Rc<Files> {
        self.desk().files.clone()
    }

    fn set_zoom(&self, zoom: Option<f64>) {
        if let Some(zoom) = zoom {
            for desk in self.desks() {
                desk.files.set_zoom(zoom);
            }
            NSUserDefaults::standardUserDefaults().setDouble_forKey(zoom, ns_string!("Zoom"));
        }
    }

    fn find(&self, action: NSTextFinderAction) {
        self.browser().palette().close();
        let Some(editor) = self.files().front_editor().filter(|editor| !editor.is_covered()) else {
            return;
        };
        let is_typing = editor
            .window()
            .and_then(|window| window.firstResponder())
            .is_some_and(|responder| responder.downcast::<NSTextView>().is_ok());
        if let Some(window) = editor.window()
            && (action == NSTextFinderAction::ShowFindInterface || !is_typing)
        {
            window.makeFirstResponder(Some(&editor));
        }
        let item = NSMenuItem::new(self.mtm());
        item.setTag(action.0);
        unsafe { editor.performTextFinderAction(Some(&item)) };
    }

    fn preferences(&self) -> Rc<Preferences> {
        self.desk().preferences.clone()
    }

    fn browser(&self) -> Rc<Browser> {
        self.desk().browser.clone()
    }

    fn choose_file(&self) {
        let panel = NSOpenPanel::openPanel(self.mtm());
        panel.setCanChooseDirectories(false);
        panel.setAllowsMultipleSelection(false);
        let types: Vec<_> = EXTENSIONS.into_iter().map(NSString::from_str).collect();
        #[allow(deprecated)]
        panel.setAllowedFileTypes(Some(&NSArray::from_retained_slice(&types)));
        if let Some(folder) = self.files().work_folder() {
            let folder = NSString::from_str(&folder.to_string_lossy());
            panel.setDirectoryURL(Some(&NSURL::fileURLWithPath_isDirectory(&folder, true)));
        }
        let answer = panel.runModal();
        recent::forget_written();
        if answer != NSModalResponseOK {
            return;
        }
        if let Some(path) = panel.URL().and_then(|url| url.path()) {
            self.files().open(Path::new(&path.to_string()));
        }
    }
}

fn disk_changed() {
    DispatchQueue::main().exec_async(|| {
        let mtm = MainThreadMarker::new().expect("the main queue runs on the main thread");
        if let Some(delegate) = NSApplication::sharedApplication(mtm).delegate() {
            let _: () = unsafe { msg_send![&*delegate, checkDiskSoon] };
        }
    });
}

pub fn run(path: Option<&Path>) -> bool {
    let mtm = MainThreadMarker::new().expect("the app starts on the main thread");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    NSWindow::setAllowsAutomaticWindowTabbing(false, mtm);
    let delegate = AppDelegate::new(mtm);

    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    let desk = delegate.add_desk();
    if path.is_some_and(|path| !desk.files.open(path)) {
        return false;
    }
    remember_frame(&desk.window, ns_string!("Window"));
    desk.window.makeKeyAndOrderFront(None);
    desk.files.focus_page();
    drop(desk);
    app.activate();
    app.run();
    true
}

pub fn remember_frame(window: &NSWindow, name: &NSString) {
    let defaults = NSUserDefaults::standardUserDefaults();
    let key = NSString::from_str(&format!("NSWindow Frame {name}"));
    let frame = defaults
        .objectForKey(&key)
        .map(|frame| frame.downcast::<NSString>());
    if frame.is_some_and(|frame| !frame.is_ok_and(|frame| tabs::is_frame(&frame.to_string()))) {
        defaults.removeObjectForKey(&key);
    }
    if !window.setFrameUsingName(name) {
        window.center();
    }
    window.setFrameAutosaveName(name);
}

pub fn window(mtm: MainThreadMarker, frame: NSRect) -> Retained<NSWindow> {
    let style = NSWindowStyleMask::Titled
        | NSWindowStyleMask::Closable
        | NSWindowStyleMask::Miniaturizable
        | NSWindowStyleMask::Resizable
        | NSWindowStyleMask::FullSizeContentView;
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            frame,
            style,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    unsafe { window.setReleasedWhenClosed(false) };
    window.setTitlebarAppearsTransparent(true);
    window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
    window.setTitlebarSeparatorStyle(NSTitlebarSeparatorStyle::None);
    window.setBackgroundColor(Some(&NSColor::textBackgroundColor()));
    window.setMinSize(NSSize::new(420.0, 320.0));
    window
}
