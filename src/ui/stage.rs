use std::{
    cell::{Cell, RefCell},
    ops::Range,
};

use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained, runtime::AnyObject,
};
use objc2_app_kit::{NSColor, NSCompositingOperation, NSScrollView, NSView, NSWindowOrderingMode};
use objc2_foundation::{NSPoint, NSRect, NSSize};

use super::{strip::Strip, tabs::TabBar, theme};
use crate::core::tabs;

pub struct Ivars {
    bar: Retained<TabBar>,
    pages: RefCell<Vec<Retained<NSScrollView>>>,
    current: Cell<usize>,
    first: Cell<usize>,
    cover: RefCell<Option<Retained<NSScrollView>>>,
    covers_current: Cell<bool>,
    pair: RefCell<Option<Retained<NSScrollView>>>,
    strip: RefCell<Option<Retained<Strip>>>,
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
            NSColor::separatorColor().setFill();
            let (_, frames) = self.places();
            for frame in frames.iter().skip(1) {
                let place = NSPoint::new(frame.origin.x - 1.0, frame.origin.y);
                let line = NSRect::new(place, NSSize::new(1.0, frame.size.height));
                objc2_app_kit::NSRectFillUsingOperation(line, NSCompositingOperation::SourceOver);
            }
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
            pages: RefCell::default(),
            current: Cell::new(0),
            first: Cell::new(0),
            cover: RefCell::default(),
            covers_current: Cell::new(false),
            pair: RefCell::default(),
            strip: RefCell::default(),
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

    pub fn show(&self, pages: Vec<Retained<NSScrollView>>, current: usize) {
        self.ivars().current.set(current);
        *self.ivars().pages.borrow_mut() = pages;
        self.arrange_pages();
    }

    fn places(&self) -> (Range<usize>, Vec<NSRect>) {
        let whole = self.page_frame();
        let fits = ((whole.size.width / theme::PAGE_BESIDE) as usize).max(1);
        let shown = if self.is_paired() {
            0..fits.min(2)
        } else {
            let count = self.ivars().pages.borrow().len();
            tabs::shown_beside(count, self.ivars().current.get(), fits, self.ivars().first.get())
        };
        let number = shown.len().max(1);
        let width = (whole.size.width - (number - 1) as f64) / number as f64;
        let edge = |index: usize| (index as f64 * (width + 1.0)).round();
        let frames = (0..shown.len()).map(|index| {
            let (start, end) = (edge(index), edge(index + 1) - 1.0);
            NSRect::new(
                NSPoint::new(start, whole.origin.y),
                NSSize::new((end - start).max(0.0), whole.size.height),
            )
        });
        (shown.clone(), frames.collect())
    }

    fn is_paired(&self) -> bool {
        self.ivars().pair.borrow().is_some()
    }

    fn pages_in(&self, shown: Range<usize>) -> Vec<Retained<NSScrollView>> {
        let pages = self.ivars().pages.borrow();
        match self.ivars().pair.borrow().as_ref() {
            Some(past) => {
                let current = pages.get(self.ivars().current.get());
                let pair = [Some(past), current].into_iter().flatten();
                pair.take(shown.len()).cloned().collect()
            }
            None => pages[shown].to_vec(),
        }
    }

    pub fn has_room_for_pair(&self) -> bool {
        self.page_frame().size.width >= theme::PAGE_BESIDE * 2.0
    }

    pub fn pair_current(&self, past: &Retained<NSScrollView>) {
        self.ivars().covers_current.set(false);
        self.ivars().cover.take();
        self.ivars().pair.replace(Some(past.clone()));
        self.arrange_pages();
        self.arrange_cover();
    }

    fn arrange_pages(&self) {
        let (shown, frames) = self.places();
        if !self.is_paired() {
            self.ivars().first.set(shown.start);
        }
        let pages = self.pages_in(shown);
        let cover = self.ivars().cover.borrow().clone();
        for (page, frame) in pages.iter().zip(frames) {
            if page.frame() != frame {
                page.setFrame(frame);
            }
            if unsafe { page.superview() }.is_none() {
                self.addSubview_positioned_relativeTo(
                    page,
                    NSWindowOrderingMode::Below,
                    cover.as_deref().map(|cover| -> &NSView { cover }),
                );
            }
        }
        for view in self.subviews() {
            if let Ok(page) = view.downcast::<NSScrollView>()
                && !pages.contains(&page)
                && cover.as_ref() != Some(&page)
            {
                page.removeFromSuperview();
                forget_drawing(&page);
            }
        }
        self.setNeedsDisplay(true);
    }

    pub fn cover(&self, page: Option<&Retained<NSScrollView>>) {
        self.ivars().pair.take();
        let shown = self.pages_in(self.places().0);
        let page = page.filter(|page| !shown.contains(page));
        self.ivars().covers_current.set(false);
        *self.ivars().cover.borrow_mut() = page.cloned();
        if let Some(page) = page {
            page.setFrame(self.page_frame());
            self.addSubview(page);
        }
        self.arrange_pages();
    }

    fn arrange(&self) {
        let width = self.bounds().size.width;
        let bar = NSRect::new(NSPoint::ZERO, NSSize::new(width, theme::TAB_BAR));
        self.ivars().bar.setFrame(bar);
        self.ivars().bar.arrange(false);
        self.arrange_pages();
        self.arrange_cover();
    }

    fn current_frame(&self) -> NSRect {
        let (shown, frames) = self.places();
        let index = match self.is_paired() {
            true => 0,
            false => self.ivars().current.get().saturating_sub(shown.start),
        };
        frames.get(index).copied().unwrap_or_else(|| self.page_frame())
    }

    pub fn cover_current(&self, page: &Retained<NSScrollView>) {
        self.ivars().pair.take();
        self.ivars().covers_current.set(true);
        *self.ivars().cover.borrow_mut() = Some(page.clone());
        if unsafe { page.superview() }.is_none() {
            page.setFrame(self.current_frame());
            self.addSubview(page);
        }
        self.arrange_pages();
        self.arrange_cover();
    }

    pub fn set_strip(&self, strip: Option<&Retained<Strip>>) {
        if let Some(before) = self.ivars().strip.replace(strip.cloned()) {
            before.removeFromSuperview();
        }
        self.arrange_cover();
    }

    fn arrange_cover(&self) {
        if let Some(cover) = self.ivars().cover.borrow().clone() {
            let frame = match self.ivars().covers_current.get() {
                true => self.current_frame(),
                false => self.page_frame(),
            };
            if cover.frame() != frame {
                cover.setFrame(frame);
            }
        }
        if let Some(strip) = self.ivars().strip.borrow().clone() {
            let page = self.current_frame();
            let height = (theme::STRIP_HEIGHT + theme::STRIP_FADE).min(page.size.height);
            let top = page.origin.y + page.size.height - height;
            strip.setFrame(NSRect::new(
                NSPoint::new(page.origin.x, top),
                NSSize::new(page.size.width, height),
            ));
            self.addSubview(&strip);
            strip.setNeedsDisplay(true);
        }
    }
}
