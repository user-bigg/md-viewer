use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained};
use objc2_app_kit::{NSClipView, NSScrollView};
use objc2_foundation::{NSRect, NSSize};

use super::editor::Editor;

define_class!(
    #[unsafe(super(NSClipView))]
    #[thread_kind = MainThreadOnly]
    #[name = "MDVClip"]
    struct Clip;

    impl Clip {
        #[unsafe(method(constrainBoundsRect:))]
        fn constrain(&self, bounds: NSRect) -> NSRect {
            let mut bounds: NSRect = unsafe { msg_send![super(self), constrainBoundsRect: bounds] };
            bounds.origin.x = 0.0;
            bounds
        }
    }
);

define_class!(
    #[unsafe(super(NSScrollView))]
    #[thread_kind = MainThreadOnly]
    #[name = "MDVScroll"]
    pub struct Scroll;

    impl Scroll {
        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, size: NSSize) {
            self.keep_place(|| unsafe { msg_send![super(self), setFrameSize: size] });
        }

        #[unsafe(method(viewDidEndLiveResize))]
        fn view_did_end_live_resize(&self) {
            self.keep_place(|| unsafe { msg_send![super(self), viewDidEndLiveResize] });
        }
    }
);

impl Scroll {
    pub fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        let scroll: Retained<Self> = unsafe { msg_send![Self::alloc(mtm), initWithFrame: frame] };
        let clip: Retained<Clip> = unsafe { msg_send![Clip::alloc(mtm), initWithFrame: frame] };
        scroll.setContentView(&clip);
        scroll
    }

    fn keep_place(&self, change: impl FnOnce()) {
        let editor = self
            .documentView()
            .and_then(|view| view.downcast::<Editor>().ok());
        match editor {
            Some(editor) => editor.resize(change),
            None => change(),
        }
    }
}
