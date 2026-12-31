use std::{
    path::{Path, PathBuf},
    rc::Rc,
};

use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{NSWindow, NSWindowStyleMask};
use objc2_foundation::{NSPoint, NSRect, NSSize, ns_string};

use super::{
    app,
    browser::Browser,
    files::{Ask, Files},
    settings::Preferences,
    theme,
};

pub struct Desk {
    pub window: Retained<NSWindow>,
    pub files: Rc<Files>,
    pub browser: Rc<Browser>,
    pub preferences: Rc<Preferences>,
}

impl Desk {
    pub fn new(
        mtm: MainThreadMarker,
        ask: Box<dyn Ask>,
        settings: PathBuf,
        notify: fn(),
        near: Option<&Self>,
    ) -> Rc<Self> {
        let size = NSSize::new(theme::WINDOW_WIDTH, theme::WINDOW_HEIGHT);
        let frame = NSRect::new(NSPoint::ZERO, size);
        let window = app::window(mtm, frame);
        window.setTitle(ns_string!("MD Viewer"));
        let files = Files::new(mtm, window.clone(), ask, notify);
        let browser = Browser::new(mtm, window.clone(), files.clone(), frame);
        let preferences = Preferences::new(
            mtm,
            files.clone(),
            settings,
            notify,
            near.map(|near| &*near.preferences),
        );
        Rc::new(Self {
            window,
            files,
            browser,
            preferences,
        })
    }

    pub fn place_near(&self, other: &NSWindow) {
        let Some(screen) = other.screen() else {
            self.window.center();
            return;
        };
        let visible = screen.visibleFrame();
        let mut frame = other.frame();
        if other.styleMask().contains(NSWindowStyleMask::FullScreen) {
            frame.size = NSSize::new(theme::WINDOW_WIDTH, theme::WINDOW_HEIGHT);
        }
        frame.size.width = frame.size.width.min(visible.size.width);
        frame.size.height = frame.size.height.min(visible.size.height);
        frame.origin.x += theme::WINDOW_STEP;
        frame.origin.y -= theme::WINDOW_STEP;
        let right = visible.origin.x + visible.size.width - frame.size.width;
        let top = visible.origin.y + visible.size.height - frame.size.height;
        frame.origin.x = frame.origin.x.clamp(visible.origin.x, right);
        frame.origin.y = frame.origin.y.clamp(visible.origin.y, top);
        self.window.setFrame_display(frame, false);
    }

    pub fn check_disk_like(&self, front: &Self) {
        self.preferences.adopt(&front.preferences);
        self.files.check_disk();
        self.preferences.refresh_offer();
        self.browser.refresh_if_shown();
    }

    pub fn check_disk(&self) {
        self.files.check_disk();
        self.preferences.reload();
        self.preferences.refresh_offer();
        self.browser.refresh_if_shown();
    }

    pub fn has_file(&self, path: &Path) -> bool {
        self.files.has_tab(path)
    }
}
