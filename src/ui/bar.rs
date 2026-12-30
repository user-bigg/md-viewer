use std::cell::Cell;

use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, Sel},
};
use objc2_app_kit::{NSEvent, NSScroller, NSScrollerPart};
use objc2_foundation::NSRect;

use super::scroll::Scroll;

#[derive(Default)]
pub struct Ivars {
    shown: Cell<Option<(f64, f64)>>,
    is_held: Cell<bool>,
    is_following: Cell<bool>,
}

define_class!(
    #[unsafe(super(NSScroller))]
    #[thread_kind = MainThreadOnly]
    #[name = "MDVBar"]
    #[ivars = Ivars]
    pub struct Bar;

    impl Bar {
        #[unsafe(method(isCompatibleWithOverlayScrollers))]
        fn is_overlay() -> bool {
            true
        }

        #[unsafe(method(setDoubleValue:))]
        fn set_value(&self, value: f64) {
            let ivars = self.ivars();
            if ivars.is_held.get() && ivars.is_following.get() {
                return;
            }
            let shown = ivars.shown.get().filter(|_| !ivars.is_held.get());
            let value = shown.map_or(value, |(value, _)| value);
            let _: () = unsafe { msg_send![super(self), setDoubleValue: value] };
        }

        #[unsafe(method(setKnobProportion:))]
        fn set_knob(&self, share: f64) {
            let share = self.ivars().shown.get().map_or(share, |(_, share)| share);
            let _: () = unsafe { msg_send![super(self), setKnobProportion: share] };
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let is_on_knob = self.testPart(event.locationInWindow()) == NSScrollerPart::Knob;
            self.ivars().is_held.set(is_on_knob);
            let _: () = unsafe { msg_send![super(self), mouseDown: event] };
            self.ivars().is_held.set(false);
            if let Some((value, share)) = self.ivars().shown.get() {
                self.show(value, share);
            }
        }

        #[unsafe(method(sendAction:to:))]
        fn send(&self, action: Option<Sel>, target: Option<&AnyObject>) -> bool {
            let is_knob = matches!(self.hitPart(), NSScrollerPart::Knob | NSScrollerPart::KnobSlot);
            let editor = target
                .and_then(|target| target.downcast_ref::<Scroll>())
                .and_then(Scroll::editor);
            match editor.filter(|_| is_knob) {
                Some(editor) => {
                    self.ivars().is_held.set(true);
                    editor.go_to_share(self.doubleValue());
                    true
                }
                None => unsafe { msg_send![super(self), sendAction: action, to: target] },
            }
        }
    }
);

impl Bar {
    pub fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars::default());
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }

    pub fn follow(&self, change: impl FnOnce()) {
        let before = self.ivars().is_following.replace(true);
        change();
        self.ivars().is_following.set(before);
    }

    pub fn show(&self, value: f64, share: f64) {
        self.ivars().shown.set(Some((value, share)));
        self.follow(|| {
            self.setDoubleValue(value);
            self.setKnobProportion(share);
        });
    }
}
