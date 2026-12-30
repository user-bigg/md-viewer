use std::cell::RefCell;

use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained, runtime::AnyObject,
};
use objc2_app_kit::{NSColor, NSScrollView, NSView};
use objc2_foundation::{NSPoint, NSRect, NSSize};

use super::{tabs::TabBar, theme};

pub struct Ivars {
    bar: Retained<TabBar>,
    page: RefCell<Option<Retained<NSScrollView>>>,
    cover: RefCell<Option<Retained<NSScrollView>>>,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "MDVStage"]
    #[ivars = Ivars]
    pub struct Stage;

    impl Stage {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, size: NSSize) {
            let _: () = unsafe { msg_send![super(self), setFrameSize: size] };
            self.arrange();
        }

        #[unsafe(method(viewDidMoveToWindow))]
        fn moved_to_window(&self) {
            self.arrange();
        }

        #[unsafe(method(drawRect:))]
        fn draw(&self, area: NSRect) {
            NSColor::textBackgroundColor().setFill();
            objc2_app_kit::NSRectFill(area);
        }
    }
);

fn forget_drawing(view: &NSView) {
    let layer: Option<Retained<AnyObject>> = unsafe { msg_send![view, layer] };
    if let Some(layer) = layer {
        let _: () = unsafe { msg_send![&*layer, setContents: None::<&AnyObject>] };
    }
    view.setNeedsDisplay(true);
    for part in view.subviews() {
        forget_drawing(&part);
    }
}

impl Stage {
    pub fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars {
            bar: TabBar::new(mtm),
            page: RefCell::default(),
            cover: RefCell::default(),
        });
        let stage: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        stage.setAutoresizesSubviews(false);
        stage.setClipsToBounds(true);
        stage.addSubview(&stage.ivars().bar);
        stage.arrange();
        stage
    }

    pub fn bar(&self) -> &TabBar {
        &self.ivars().bar
    }

    pub fn page_frame(&self) -> NSRect {
        let size = self.bounds().size;
        NSRect::new(
            NSPoint::new(0.0, theme::TAB_BAR),
            NSSize::new(size.width, (size.height - theme::TAB_BAR).max(0.0)),
        )
    }

    pub fn show(&self, page: &Retained<NSScrollView>) {
        let before = self.ivars().page.replace(Some(page.clone()));
        if before.as_ref() == Some(page) {
            return;
        }
        page.setFrame(self.page_frame());
        self.addSubview(page);
        if let Some(before) = before {
            before.removeFromSuperview();
            forget_drawing(&before);
        }
    }

    pub fn cover(&self, page: Option<&Retained<NSScrollView>>) {
        let page = page.filter(|page| self.ivars().page.borrow().as_ref() != Some(page));
        let before = self.ivars().cover.replace(page.cloned());
        if before.as_ref() == page {
            return;
        }
        if let Some(page) = page {
            page.setFrame(self.page_frame());
            self.addSubview(page);
        }
        if let Some(before) = before.filter(|before| self.ivars().page.borrow().as_ref() != Some(before)) {
            before.removeFromSuperview();
            forget_drawing(&before);
        }
    }

    fn arrange(&self) {
        let width = self.bounds().size.width;
        let bar = NSRect::new(NSPoint::ZERO, NSSize::new(width, theme::TAB_BAR));
        self.ivars().bar.setFrame(bar);
        self.ivars().bar.arrange();
        let page = self.ivars().page.borrow().clone();
        let cover = self.ivars().cover.borrow().clone();
        for page in page.into_iter().chain(cover) {
            page.setFrame(self.page_frame());
        }
    }
}
