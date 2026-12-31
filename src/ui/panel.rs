use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained, runtime::AnyObject};
use objc2_app_kit::{
    NSAccessibility, NSAccessibilityAnnouncementKey, NSAccessibilityAnnouncementRequestedNotification,
    NSAccessibilityDialogSubrole, NSAccessibilityPostNotificationWithUserInfo, NSApplication,
    NSBackingStoreType, NSBox, NSBoxType, NSColor, NSPanel, NSTitlePosition, NSView, NSWindow,
    NSWindowOrderingMode, NSWindowStyleMask,
};
use objc2_foundation::{NSDictionary, NSPoint, NSRect, NSSize, NSString};

use super::{colors, theme};

define_class!(
    #[unsafe(super(NSPanel))]
    #[thread_kind = MainThreadOnly]
    #[name = "MDVPanel"]
    pub struct Panel;

    impl Panel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            true
        }
    }
);

impl Panel {
    pub fn create(mtm: MainThreadMarker) -> (Retained<Self>, Retained<NSView>) {
        let frame = NSRect::new(
            NSPoint::ZERO,
            NSSize::new(theme::PALETTE_WIDTH, theme::PALETTE_FIELD),
        );
        let panel: Retained<Self> = unsafe {
            msg_send![
                Self::alloc(mtm),
                initWithContentRect: frame,
                styleMask: NSWindowStyleMask::Borderless,
                backing: NSBackingStoreType::Buffered,
                defer: true
            ]
        };
        unsafe { panel.setReleasedWhenClosed(false) };
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setHasShadow(true);
        panel.setHidesOnDeactivate(false);
        panel.setAccessibilitySubrole(Some(unsafe { NSAccessibilityDialogSubrole }));

        let back = NSBox::initWithFrame(NSBox::alloc(mtm), frame);
        back.setBoxType(NSBoxType::Custom);
        back.setTitlePosition(NSTitlePosition::NoTitle);
        back.setContentViewMargins(NSSize::ZERO);
        back.setCornerRadius(theme::PALETTE_RADIUS);
        back.setBorderWidth(1.0);
        back.setBorderColor(&colors::edge());
        back.setFillColor(&colors::palette());
        let inside = NSView::initWithFrame(NSView::alloc(mtm), frame);
        back.setContentView(Some(&inside));
        panel.setContentView(Some(&back));
        (panel, inside)
    }

    pub fn show_over(&self, parent: Option<&NSWindow>) {
        if let Some(parent) = parent
            && self.parentWindow().is_none()
        {
            unsafe { parent.addChildWindow_ordered(self, NSWindowOrderingMode::Above) };
        }
    }

    pub fn hide(&self) {
        let parent = self.parentWindow();
        if let Some(parent) = &parent {
            parent.removeChildWindow(self);
        }
        let was_key = self.isKeyWindow();
        self.orderOut(None);
        if let Some(parent) = parent.filter(|_| was_key) {
            parent.makeKeyWindow();
        }
    }

    pub fn place(&self, height: f64) {
        let width = theme::PALETTE_WIDTH;
        let Some(parent) = self.parentWindow() else {
            self.setContentSize(NSSize::new(width, height));
            return;
        };
        let outer = parent.frame();
        let x = outer.origin.x + ((outer.size.width - width) / 2.0).round();
        let top = outer.origin.y + outer.size.height - theme::PALETTE_TOP;
        let mut frame = NSRect::new(NSPoint::new(x, top - height), NSSize::new(width, height));
        if let Some(screen) = parent.screen() {
            let visible = screen.visibleFrame();
            let right = visible.origin.x + visible.size.width - width;
            frame.origin.x = frame.origin.x.min(right).max(visible.origin.x);
            frame.origin.y = frame.origin.y.max(visible.origin.y);
        }
        self.setFrame_display(frame, true);
        self.invalidateShadow();
    }

    pub fn run(&self) -> isize {
        if self.parentWindow().is_none() {
            self.center();
        }
        self.makeKeyAndOrderFront(None);
        let answer = NSApplication::sharedApplication(self.mtm()).runModalForWindow(self);
        self.hide();
        answer
    }
}

pub fn separator(mtm: MainThreadMarker) -> Retained<NSBox> {
    let line = NSBox::new(mtm);
    line.setBoxType(NSBoxType::Separator);
    line
}

pub fn asking(mtm: MainThreadMarker) -> Option<Retained<Panel>> {
    let modal = NSApplication::sharedApplication(mtm).modalWindow()?;
    modal.downcast::<Panel>().ok()
}

pub fn announce(mtm: MainThreadMarker, text: &str) {
    let text = NSString::from_str(text);
    let info = NSDictionary::from_slices(
        &[unsafe { NSAccessibilityAnnouncementKey }],
        &[text.as_ref() as &AnyObject],
    );
    let app = NSApplication::sharedApplication(mtm);
    let kind = unsafe { NSAccessibilityAnnouncementRequestedNotification };
    unsafe { NSAccessibilityPostNotificationWithUserInfo(&app, kind, Some(&info)) };
}

pub fn is_asking(mtm: MainThreadMarker) -> bool {
    asking(mtm).is_some()
}
