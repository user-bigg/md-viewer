use std::{
    cell::{Cell, RefCell},
    path::Path,
    ptr::NonNull,
    rc::{Rc, Weak},
};

use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchQueueAttr, DispatchRetained};
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{NSApplication, NSView, NSWindowOcclusionState, NSWorkspace};
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapContextCreateImage, CGColorSpace, CGImage, CGImageAlphaInfo,
    CGImageByteOrderInfo, kCGColorSpaceSRGB,
};
use objc2_foundation::{NSProcessInfo, NSRunLoop, NSRunLoopCommonModes, NSTimer};

use super::background;
use crate::core::film::{Frame, Tape};

const LONGEST_LAG: f64 = 0.1;
const SOONEST: f64 = 0.001;

pub struct Reel {
    tape: Cell<Option<Tape>>,
    queue: DispatchRetained<DispatchQueue>,
    ready: RefCell<Option<(Frame, CFRetained<CGImage>)>>,
    viewer: RefCell<Weak<Viewer>>,
}

struct Unpacked(CFRetained<CGImage>);

unsafe impl Send for Unpacked {}

type Show = Box<dyn Fn(usize, &CGImage)>;

struct Viewer {
    show: Show,
    timer: RefCell<Option<Retained<NSTimer>>>,
    due: Cell<f64>,
}

pub struct Film {
    viewer: Rc<Viewer>,
}

impl Reel {
    pub fn new(path: &Path, most_pixels: usize) -> Self {
        Self {
            tape: Cell::new(Some(Tape::new(path, most_pixels))),
            queue: DispatchQueue::new("md-viewer.film", DispatchQueueAttr::SERIAL),
            ready: RefCell::default(),
            viewer: RefCell::default(),
        }
    }

    fn go_on(self: &Rc<Self>) {
        let Some(viewer) = self.viewer.borrow().upgrade() else {
            return;
        };
        if self.ready.borrow().is_some() {
            self.show_when_due(&viewer);
        } else {
            self.prepare();
        }
    }

    fn prepare(self: &Rc<Self>) {
        let (Some(mtm), Some(mut tape)) = (MainThreadMarker::new(), self.tape.take()) else {
            return;
        };
        let job = move || {
            let frame = tape.turn();
            let ready = frame.and_then(|frame| Some((frame, unpacked(&mut tape)?)));
            (tape, ready)
        };
        let reel = self.clone();
        background::run_in_turn(&self.queue, mtm, job, move |(tape, ready)| {
            reel.tape.set(Some(tape));
            if let Some((frame, image)) = ready {
                reel.ready.replace(Some((frame, image.0)));
                reel.go_on();
            }
        });
    }

    fn show_when_due(self: &Rc<Self>, viewer: &Rc<Viewer>) {
        if viewer.timer.borrow().is_some() {
            return;
        }
        let (reel, watching) = (self.clone(), Rc::downgrade(viewer));
        let block = RcBlock::new(move |_: NonNull<NSTimer>| {
            let Some(viewer) = watching.upgrade() else {
                return;
            };
            viewer.timer.take();
            if let Some((frame, image)) = reel.ready.take() {
                viewer
                    .due
                    .set(viewer.due.get().max(now() - LONGEST_LAG) + frame.delay);
                (viewer.show)(frame.index, &image);
            }
            reel.go_on();
        });
        let wait = (viewer.due.get() - now()).max(SOONEST);
        let timer = unsafe { NSTimer::timerWithTimeInterval_repeats_block(wait, false, &block) };
        unsafe { NSRunLoop::currentRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes) };
        viewer.timer.replace(Some(timer));
    }
}

impl Film {
    pub fn play(reel: &Rc<Reel>, show: impl Fn(usize, &CGImage) + 'static) -> Self {
        let viewer = Rc::new(Viewer {
            show: Box::new(show),
            timer: RefCell::default(),
            due: Cell::new(now()),
        });
        reel.viewer.replace(Rc::downgrade(&viewer));
        reel.go_on();
        Self { viewer }
    }
}

impl Drop for Film {
    fn drop(&mut self) {
        if let Some(timer) = self.viewer.timer.take() {
            timer.invalidate();
        }
    }
}

fn unpacked(tape: &mut Tape) -> Option<Unpacked> {
    let (width, height) = tape.size();
    let colors = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))?;
    let layout = CGImageAlphaInfo::PremultipliedLast.0 | CGImageByteOrderInfo::Order32Big.0;
    let pixels = tape.pixels().as_mut_ptr().cast();
    let page = unsafe { CGBitmapContextCreate(pixels, width, height, 8, width * 4, Some(&colors), layout) }?;
    CGBitmapContextCreateImage(Some(&page)).map(Unpacked)
}

fn now() -> f64 {
    NSProcessInfo::processInfo().systemUptime()
}

pub fn is_watched(view: &NSView) -> bool {
    let Some(window) = view.window() else {
        return false;
    };
    let is_calm = NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
    let is_away = window.isMiniaturized()
        || MainThreadMarker::new().is_some_and(|mtm| NSApplication::sharedApplication(mtm).isHidden());
    let is_behind = window.isVisible() && !window.occlusionState().contains(NSWindowOcclusionState::Visible);
    !is_calm && !is_away && !is_behind && !view.isHiddenOrHasHiddenAncestor()
}
