use std::cell::{Cell, RefCell};

use objc2::{
    msg_send,
    rc::Retained,
    runtime::{AnyObject, Sel},
};
use objc2_app_kit::{NSView, NSWorkspace};
use objc2_foundation::{NSProcessInfo, NSRunLoop, NSRunLoopCommonModes};

const LONGEST_STEP: f64 = 0.05;

#[derive(Default)]
pub struct Pulse {
    link: RefCell<Option<Retained<AnyObject>>>,
    ticked: Cell<f64>,
}

pub fn can_glide(view: &NSView) -> bool {
    let is_calm = NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
    !is_calm && view.window().is_some_and(|window| window.isVisible())
}

impl Pulse {
    pub fn is_running(&self) -> bool {
        self.link.borrow().is_some()
    }

    pub fn start(&self, view: &NSView, tick: Sel) {
        if self.is_running() {
            return;
        }
        self.ticked.set(NSProcessInfo::processInfo().systemUptime());
        let link: Retained<AnyObject> =
            unsafe { msg_send![view, displayLinkWithTarget: view, selector: tick] };
        let run_loop = NSRunLoop::currentRunLoop();
        let mode = unsafe { NSRunLoopCommonModes };
        let _: () = unsafe { msg_send![&*link, addToRunLoop: &*run_loop, forMode: mode] };
        *self.link.borrow_mut() = Some(link);
    }

    pub fn stop(&self) {
        if let Some(link) = self.link.take() {
            let _: () = unsafe { msg_send![&*link, invalidate] };
        }
    }

    pub fn step(&self) -> (f64, f64) {
        let now = NSProcessInfo::processInfo().systemUptime();
        let time = (now - self.ticked.replace(now)).clamp(0.0, LONGEST_STEP);
        (now, time)
    }
}
