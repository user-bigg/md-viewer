use std::cell::OnceCell;

use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained};
use objc2_app_kit::{NSClipView, NSScrollView};
use objc2_foundation::{NSPoint, NSRect, NSSize};

use super::{bar::Bar, editor::Editor, exhibit::ExhibitView, ruler::Ruler};

const BAR: f64 = 16.0;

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
    #[ivars = OnceCell<Retained<Ruler>>]
    pub struct Scroll;

    impl Scroll {
        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, size: NSSize) {
            self.keep_place(|| unsafe { msg_send![super(self), setFrameSize: size] });
        }

        #[unsafe(method(reflectScrolledClipView:))]
        fn reflect(&self, clip: &NSClipView) {
            let reflect = || {
                let _: () = unsafe { msg_send![super(self), reflectScrolledClipView: clip] };
            };
            match self.bar() {
                Some(bar) => bar.follow(reflect),
                None => reflect(),
            }
            if let Some(editor) = self.editor() {
                editor.show_share();
                editor.prepare_hints_later();
                editor.run_films_soon();
                editor.tell_scroll();
            }
            if let Some(ruler) = self.ruler() {
                ruler.follow_scroll(self.contentView().bounds().origin.y);
            }
        }

        #[unsafe(method(viewDidEndLiveResize))]
        fn view_did_end_live_resize(&self) {
            self.keep_place(|| unsafe { msg_send![super(self), viewDidEndLiveResize] });
        }
    }
);

impl Scroll {
    pub fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(OnceCell::new());
        let scroll: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        let clip: Retained<Clip> = unsafe { msg_send![Clip::alloc(mtm), initWithFrame: frame] };
        scroll.setContentView(&clip);
        scroll.setVerticalScroller(Some(&Bar::new(
            mtm,
            NSRect::new(NSPoint::ZERO, NSSize::new(BAR, frame.size.height)),
        )));
        let ruler = Ruler::new(mtm);
        scroll.addSubview(&ruler);
        let _ = scroll.ivars().set(ruler);
        scroll
    }

    pub fn ruler(&self) -> Option<&Ruler> {
        self.ivars().get().map(|ruler| &**ruler)
    }

    pub fn bar(&self) -> Option<Retained<Bar>> {
        self.verticalScroller()?.downcast::<Bar>().ok()
    }

    pub fn editor(&self) -> Option<Retained<Editor>> {
        self.documentView()?.downcast::<Editor>().ok()
    }

    fn keep_place(&self, change: impl FnOnce()) {
        match self.editor() {
            Some(editor) => editor.resize(change),
            None => change(),
        }
        if let Some(ruler) = self.ruler() {
            ruler.follow_size();
        }
        for view in self.subviews() {
            if let Ok(exhibit) = view.downcast::<ExhibitView>() {
                exhibit.setFrame(self.bounds());
            }
        }
    }
}
