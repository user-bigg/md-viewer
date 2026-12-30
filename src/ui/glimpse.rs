use block2::RcBlock;
use objc2::{
    ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject, NSObject},
    sel,
};
use objc2_app_kit::{
    NSAnimatablePropertyContainer, NSAnimationContext, NSBezierPath, NSColor, NSGraphicsContext, NSView,
    NSWorkspace,
};
use objc2_core_graphics::CGContext;
use objc2_foundation::{NSPoint, NSRect, NSSize};

use super::{editor::Editor, fragment::Fragment, theme};

pub struct Ivars {
    fragment: Retained<Fragment>,
    origin: NSPoint,
    zoom: f64,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "MDVGlimpse"]
    #[ivars = Ivars]
    pub struct Glimpse;

    impl Glimpse {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method_id(hitTest:))]
        fn hit_test(&self, _point: NSPoint) -> Option<Retained<NSView>> {
            None
        }

        #[unsafe(method(drawRect:))]
        fn draw(&self, _area: NSRect) {
            let Some(graphics) = NSGraphicsContext::currentContext() else {
                return;
            };
            let radius = theme::GLIMPSE_RADIUS;
            let shape =
                NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(self.bounds(), radius, radius);
            NSGraphicsContext::saveGraphicsState_class();
            NSColor::textBackgroundColor().setFill();
            shape.fill();
            shape.addClip();
            let ivars = self.ivars();
            let context = graphics.CGContext();
            CGContext::scale_ctm(Some(&context), ivars.zoom, ivars.zoom);
            ivars.fragment.drawAtPoint_inContext(ivars.origin, &context);
            NSGraphicsContext::restoreGraphicsState_class();
        }

        #[unsafe(method(fade))]
        fn fade(&self) {
            if NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion() {
                self.setHidden(true);
                return;
            }
            let change = RcBlock::new(|context: std::ptr::NonNull<NSAnimationContext>| {
                unsafe { context.as_ref() }.setDuration(theme::GLIMPSE_FADE);
                self.animator().setAlphaValue(0.0);
            });
            NSAnimationContext::runAnimationGroup(&change);
        }
    }
);

impl Glimpse {
    pub fn show(mtm: MainThreadMarker, editor: &Editor, over: &NSView) -> Option<Retained<Self>> {
        let (fragment, found) = editor.shown_bounds()?;
        let padding = theme::GLIMPSE_PADDING;
        let area = NSRect::new(
            NSPoint::new(found.origin.x - padding, found.origin.y - padding),
            NSSize::new(
                found.size.width + padding * 2.0,
                found.size.height + padding * 2.0,
            ),
        );
        let on_screen = editor
            .window()?
            .convertRectToScreen(editor.convertRect_toView(area, None));
        let in_window = over.window()?.convertRectFromScreen(on_screen);
        let frame = over.convertRect_fromView(in_window, None);
        let size = over.bounds().size;
        let is_covered = frame.origin.x < size.width
            && frame.origin.x + frame.size.width > 0.0
            && frame.origin.y < size.height
            && frame.origin.y + frame.size.height > 0.0;
        if !is_covered {
            return None;
        }
        let inset = editor.textContainerOrigin();
        let place = fragment.layoutFragmentFrame().origin;
        let origin = NSPoint::new(
            inset.x + place.x - area.origin.x,
            inset.y + place.y - area.origin.y,
        );
        let this = Self::alloc(mtm).set_ivars(Ivars {
            fragment,
            origin,
            zoom: editor.zoom(),
        });
        let glimpse: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        over.addSubview(&glimpse);
        let none = None::<&AnyObject>;
        let _: () = unsafe {
            msg_send![&*glimpse, performSelector: sel!(fade), withObject: none, afterDelay: theme::GLIMPSE_TIME]
        };
        Some(glimpse)
    }

    pub fn end(&self) {
        let class: &AnyClass = NSObject::class();
        let _: () = unsafe { msg_send![class, cancelPreviousPerformRequestsWithTarget: self] };
        self.removeFromSuperview();
    }
}
