use std::{
    cell::{Cell, OnceCell},
    path::{Path, PathBuf},
    rc::Rc,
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
    NSArray, NSNotification, NSPoint, NSRect, NSSize, NSString, NSURL, NSUndoManager, NSUserDefaults,
    ns_string,
};

use super::{
    alerts::Alerts,
    browser::Browser,
    drops,
    files::Files,
    palette::Mode,
    settings::{self, Preferences},
    theme,
};

use crate::core::{settings::Theme, workspace::EXTENSIONS};

const DISK_CHECK_DELAY: f64 = 0.1;

#[derive(Default)]
struct Ivars {
    files: OnceCell<Rc<Files>>,
    browser: OnceCell<Rc<Browser>>,
    preferences: OnceCell<Rc<Preferences>>,
    is_closing: Cell<bool>,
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
            if !self.files().has_document() && !self.choose_file() {
                NSApplication::sharedApplication(self.mtm()).terminate(None);
            }
        }

        #[unsafe(method(applicationWillTerminate:))]
        fn will_terminate(&self, _notification: &NSNotification) {
            self.remember_tabs();
        }

        #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
        fn should_terminate_after_last_window_closed(&self, _app: &NSApplication) -> bool {
            true
        }

        #[unsafe(method(applicationShouldTerminate:))]
        fn should_terminate(&self, _app: &NSApplication) -> NSApplicationTerminateReply {
            if self.ivars().is_closing.get() || self.files().may_close() {
                NSApplicationTerminateReply::TerminateNow
            } else {
                NSApplicationTerminateReply::TerminateCancel
            }
        }

        #[unsafe(method(application:openURLs:))]
        fn open_urls(&self, _app: &NSApplication, urls: &NSArray<NSURL>) {
            for url in urls {
                if let Some(path) = url.path() {
                    self.files().open(Path::new(&path.to_string()));
                }
            }
        }

        #[unsafe(method(applicationDidBecomeActive:))]
        fn did_become_active(&self, _notification: &NSNotification) {
            self.files().check_disk();
            self.preferences().reload();
            self.browser().refresh_if_shown();
        }
    }

    unsafe impl NSWindowDelegate for AppDelegate {
        #[unsafe(method(windowShouldClose:))]
        fn should_close(&self, _window: &NSWindow) -> bool {
            let may_close = self.files().may_close();
            self.ivars().is_closing.set(may_close);
            may_close
        }

        #[unsafe(method_id(windowWillReturnUndoManager:))]
        fn undo_manager(&self, _window: &NSWindow) -> Option<Retained<NSUndoManager>> {
            self.files().front_editor().and_then(|editor| editor.undoManager())
        }
    }

    impl AppDelegate {
        #[unsafe(method(draggingEntered:))]
        fn dragging_entered(&self, info: &AnyObject) -> NSDragOperation {
            drops::answer(&drops::files_in(info).unwrap_or_default())
        }

        #[unsafe(method(performDragOperation:))]
        fn perform_drag(&self, info: &AnyObject) -> bool {
            let files = drops::files_in(info).unwrap_or_default();
            self.files().open_dropped(&files);
            !files.is_empty()
        }

        #[unsafe(method(openDocument:))]
        fn open_document(&self, _sender: Option<&AnyObject>) {
            self.choose_file();
        }

        #[unsafe(method(newFile:))]
        fn new_file(&self, _sender: Option<&AnyObject>) {
            self.files().open_new();
        }

        #[unsafe(method(closeTab:))]
        fn close_tab(&self, sender: Option<&AnyObject>) {
            let app = NSApplication::sharedApplication(self.mtm());
            let own = self.files().window();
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
            let is_reading_item = item.action() == Some(sel!(toggleReading:));
            if is_reading_item {
                item.setState(if self.files().is_reading() {
                    NSControlStateValueOn
                } else {
                    NSControlStateValueOff
                });
            }
            !is_reading_item || !self.files().is_settings_open()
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

        #[unsafe(method(toggleSettings:))]
        fn toggle_settings(&self, _sender: Option<&AnyObject>) {
            if !self.preferences().toggle_document() && self.choose_file() {
                self.files().close_settings();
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

        #[unsafe(method(checkDisk))]
        fn check_disk(&self) {
            self.ivars().is_check_planned.set(false);
            self.files().check_disk();
            self.preferences().reload();
            self.browser().refresh_if_shown();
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

    fn remember_tabs(&self) {
        let defaults = NSUserDefaults::standardUserDefaults();
        if !self.preferences().current().opens_last_tabs {
            defaults.removeObjectForKey(ns_string!("Tabs"));
            return;
        }
        let (paths, current) = self.files().saved_paths();
        if paths.is_empty() {
            return;
        }
        let paths: Vec<_> = paths
            .iter()
            .map(|path| NSString::from_str(&path.to_string_lossy()))
            .collect();
        let paths = NSArray::from_retained_slice(&paths);
        unsafe { defaults.setObject_forKey(Some(&paths), ns_string!("Tabs")) };
        defaults.setInteger_forKey(current as isize, ns_string!("Tab"));
    }

    fn open_last_tabs(&self) {
        if !self.preferences().current().opens_last_tabs {
            return;
        }
        let defaults = NSUserDefaults::standardUserDefaults();
        let paths = defaults.stringArrayForKey(ns_string!("Tabs"));
        let wanted = usize::try_from(defaults.integerForKey(ns_string!("Tab"))).unwrap_or(0);
        let paths: Vec<PathBuf> = paths
            .iter()
            .flatten()
            .map(|path| PathBuf::from(path.to_string()))
            .collect();
        let current = paths.get(wanted).cloned();
        for path in paths.iter().filter(|path| path.is_file()) {
            self.files().open(path);
        }
        if let Some(current) = current.filter(|path| path.is_file()) {
            self.files().open(&current);
        }
    }

    fn files(&self) -> &Files {
        self.ivars()
            .files
            .get()
            .expect("files are set before the app runs")
    }

    fn set_zoom(&self, zoom: Option<f64>) {
        if let Some(zoom) = zoom {
            self.files().set_zoom(zoom);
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

    fn preferences(&self) -> &Preferences {
        self.ivars()
            .preferences
            .get()
            .expect("the settings are read before the app runs")
    }

    fn browser(&self) -> &Browser {
        self.ivars()
            .browser
            .get()
            .expect("the browser is set before the app runs")
    }

    fn choose_file(&self) -> bool {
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
        if panel.runModal() != NSModalResponseOK {
            return false;
        }
        let path = panel.URL().and_then(|url| url.path());
        path.is_some_and(|path| self.files().open(Path::new(&path.to_string())))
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
    let delegate = AppDelegate::new(mtm);

    let frame = NSRect::new(NSPoint::ZERO, NSSize::new(960.0, 760.0));
    let window = window(mtm, frame);
    window.setTitle(ns_string!("MD Viewer"));
    let files = Files::new(mtm, window.clone(), Box::new(Alerts(mtm)), disk_changed);
    let browser = Browser::new(mtm, window.clone(), files.clone(), frame);
    let _ = delegate.ivars().files.set(files.clone());
    let _ = delegate.ivars().browser.set(browser);
    let preferences = Preferences::new(mtm, files.clone(), settings::usual_path(), disk_changed);
    let _ = delegate.ivars().preferences.set(preferences);
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    window.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    window.registerForDraggedTypes(&NSArray::from_slice(&[unsafe { NSPasteboardTypeFileURL }]));
    if path.is_some_and(|path| !files.open(path)) {
        return false;
    }
    let zoom = NSUserDefaults::standardUserDefaults().doubleForKey(ns_string!("Zoom"));
    let column = NSUserDefaults::standardUserDefaults().doubleForKey(ns_string!("Column"));
    if column > 0.0 {
        let column = column.clamp(theme::NARROW_COLUMN, theme::FULL_COLUMN);
        files.set_column_width(column);
    }
    files.on_column_change(|width| {
        NSUserDefaults::standardUserDefaults().setDouble_forKey(width, ns_string!("Column"));
    });
    if theme::ZOOMS.contains(&zoom) {
        files.set_zoom(zoom);
    }
    remember_frame(&window, ns_string!("Window"));
    window.makeKeyAndOrderFront(None);
    files.focus_page();
    app.activate();
    app.run();
    true
}

pub fn remember_frame(window: &NSWindow, name: &NSString) {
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
