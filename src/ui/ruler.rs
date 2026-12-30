use std::{
    cell::{Cell, OnceCell},
    ptr::NonNull,
};

use block2::RcBlock;
use objc2::{
    AnyThread, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::{Retained, Weak},
    runtime::{AnyClass, AnyObject, NSObject},
    sel,
};
use objc2_app_kit::{
    NSBezierPath, NSColor, NSCursor, NSEvent, NSEventMask, NSEventModifierFlags, NSEventType, NSFont,
    NSFontAttributeName, NSFontWeightRegular, NSForegroundColorAttributeName, NSGradient, NSStringDrawing,
    NSView, NSWindowDidResignKeyNotification,
};
use objc2_foundation::{
    NSDictionary, NSNotification, NSNotificationCenter, NSPoint, NSProcessInfo, NSRect, NSSize, NSString,
};

use super::{editor::Editor, scroll::Scroll, theme};

#[derive(Clone, Copy)]
struct Drag {
    x: f64,
    column: f64,
    side: f64,
}

#[derive(Default)]
pub struct Ivars {
    drag: Cell<Option<Drag>>,
    is_spent: Cell<bool>,
    held_since: Cell<f64>,
    monitor: OnceCell<Retained<AnyObject>>,
}

impl Drop for Ivars {
    fn drop(&mut self) {
        if let Some(monitor) = self.monitor.get() {
            unsafe { NSEvent::removeMonitor(monitor) };
        }
    }
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "MDVRuler"]
    #[ivars = Ivars]
    pub struct Ruler;

    impl Ruler {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method_id(hitTest:))]
        fn hit_test(&self, point: NSPoint) -> Option<Retained<NSView>> {
            let local = self.convertPoint_fromView(point, unsafe { self.superview() }.as_deref());
            (!self.isHidden() && self.covers(local)).then(|| self.retain_view())
        }

        #[unsafe(method(drawRect:))]
        fn draw(&self, _area: NSRect) {
            if let Some(editor) = self.editor() {
                self.draw_ruler(&editor);
            }
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let Some(editor) = self.editor() else {
                return;
            };
            if event.clickCount() > 1 {
                editor.set_column_width(theme::COLUMN_WIDTH);
                editor.keep_column_width();
                self.setNeedsDisplay(true);
                return;
            }
            let x = self.convertPoint_fromView(event.locationInWindow(), None).x;
            editor.start_pull();
            self.ivars().drag.set(Some(Drag {
                x,
                column: editor.column(),
                side: if x < self.middle(&editor) { -1.0 } else { 1.0 },
            }));
            self.setNeedsDisplay(true);
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            let (Some(editor), Some(drag)) = (self.editor(), self.ivars().drag.get()) else {
                return;
            };
            let x = self.convertPoint_fromView(event.locationInWindow(), None).x;
            let wanted = drag.column + (x - drag.x) * drag.side * 2.0 / editor.zoom();
            editor.set_column_width(settled(wanted, drag.column, editor.widest_column()));
            self.setNeedsDisplay(true);
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, _event: &NSEvent) {
            self.finish_drag();
            self.setNeedsDisplay(true);
            if !is_command(NSEvent::modifierFlags_class()) {
                self.hide();
            }
        }

        #[unsafe(method(showIfActive))]
        fn show_if_active(&self) {
            if self.is_active() && self.is_mouse_near() {
                self.show();
            }
        }

        #[unsafe(method(windowLeft:))]
        fn window_left(&self, notification: &NSNotification) {
            let window = notification.object();
            let is_own = self.window().is_some_and(|own| {
                let own: &AnyObject = own.as_ref();
                window.is_some_and(|window| std::ptr::eq(&*window, own))
            });
            if is_own {
                self.finish_drag();
                self.hide();
            }
        }

        #[unsafe(method(show))]
        fn show_now(&self) {
            self.show();
        }
    }
);

#[allow(deprecated)]
pub fn cursor() -> Retained<NSCursor> {
    NSCursor::resizeLeftRightCursor()
}

fn settled(wanted: f64, before: f64, widest: f64) -> f64 {
    let is_near = |place: f64| (wanted - place).abs() < theme::RULER_MAGNET;
    if wanted > widest - theme::RULER_MAGNET && wanted > before {
        theme::FULL_COLUMN
    } else if is_near(theme::COLUMN_WIDTH) {
        theme::COLUMN_WIDTH
    } else {
        wanted.clamp(theme::NARROW_COLUMN, widest.max(theme::NARROW_COLUMN))
    }
}

fn is_command(flags: NSEventModifierFlags) -> bool {
    let others = NSEventModifierFlags::Shift | NSEventModifierFlags::Option | NSEventModifierFlags::Control;
    flags.contains(NSEventModifierFlags::Command) && !flags.intersects(others)
}

impl Ruler {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars::default());
        let ruler: Retained<Self> = unsafe { msg_send![super(this), init] };
        ruler.setHidden(true);
        let weak = Weak::from_retained(&ruler);
        let watch = RcBlock::new(move |event: NonNull<NSEvent>| {
            if let Some(ruler) = weak.load() {
                ruler.notice(unsafe { event.as_ref() });
            }
            event.as_ptr()
        });
        let center = NSNotificationCenter::defaultCenter();
        unsafe {
            let name = NSWindowDidResignKeyNotification;
            center.addObserver_selector_name_object(&ruler, sel!(windowLeft:), Some(name), None);
        }
        let mask = NSEventMask::FlagsChanged | NSEventMask::KeyDown | NSEventMask::MouseMoved;
        let monitor = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &watch) };
        if let Some(monitor) = monitor {
            let _ = ruler.ivars().monitor.set(monitor);
        }
        ruler
    }

    fn retain_view(&self) -> Retained<NSView> {
        let view: &NSView = self;
        objc2::Message::retain(view)
    }

    fn scroll(&self) -> Option<Retained<Scroll>> {
        unsafe { self.superview() }?.downcast::<Scroll>().ok()
    }

    fn editor(&self) -> Option<Retained<Editor>> {
        self.scroll()?.editor()
    }

    fn covers(&self, point: NSPoint) -> bool {
        self.ivars().drag.get().is_some() || (0.0..theme::RULER_BAND).contains(&point.y)
    }

    pub fn covers_mouse(&self, in_window: NSPoint) -> bool {
        !self.isHidden() && self.covers(self.convertPoint_fromView(in_window, None))
    }

    pub fn notice(&self, event: &NSEvent) {
        let has_command = event.modifierFlags().contains(NSEventModifierFlags::Command);
        if event.r#type() == NSEventType::KeyDown {
            self.ivars().is_spent.set(has_command);
            self.hide();
            return;
        }
        let now = NSProcessInfo::processInfo().systemUptime();
        if event.r#type() == NSEventType::FlagsChanged {
            self.ivars().held_since.set(now);
        }
        if !has_command {
            self.ivars().is_spent.set(false);
        }
        let is_held = is_command(event.modifierFlags()) && !self.ivars().is_spent.get();
        if !is_held || !self.is_active() || !self.is_mouse_near() {
            self.hide();
            return;
        }
        if !self.isHidden() {
            return;
        }
        let delay = (theme::RULER_DELAY - (now - self.ivars().held_since.get())).max(0.0);
        let none = None::<&AnyObject>;
        self.forget_plan();
        let _: () = unsafe {
            msg_send![self, performSelector: sel!(showIfActive), withObject: none, afterDelay: delay]
        };
    }

    fn is_active(&self) -> bool {
        self.window().is_some_and(|window| window.isKeyWindow())
    }

    fn is_mouse_near(&self) -> bool {
        let (Some(window), Some(scroll)) = (self.window(), self.scroll()) else {
            return false;
        };
        let mouse = window.mouseLocationOutsideOfEventStream();
        let place = scroll.convertPoint_fromView(mouse, None);
        let top = scroll.contentView().frame().origin.y;
        (0.0..scroll.frame().size.width).contains(&place.x)
            && (top..top + theme::RULER_BAND).contains(&place.y)
    }

    fn forget_plan(&self) {
        let class: &AnyClass = NSObject::class();
        let none = None::<&AnyObject>;
        let _: () = unsafe {
            msg_send![class, cancelPreviousPerformRequestsWithTarget: self, selector: sel!(showIfActive), object: none]
        };
    }

    pub fn show(&self) {
        let (Some(scroll), Some(editor)) = (self.scroll(), self.editor()) else {
            return;
        };
        let clip = scroll.contentView();
        let has_room = editor.widest_column() > theme::NARROW_COLUMN + theme::RULER_MAGNET;
        let is_busy = editor.is_covered()
            || editor.waiting_cell().is_some()
            || unsafe { msg_send![&*scroll, isFindBarVisible] };
        if clip.bounds().origin.y > 1.0 || !has_room || is_busy {
            return;
        }
        let frame = clip.frame();
        let size = NSSize::new(frame.size.width, theme::RULER_HEIGHT.min(frame.size.height));
        self.setFrame(NSRect::new(frame.origin, size));
        self.setHidden(false);
        self.setNeedsDisplay(true);
        if self.is_mouse_near() {
            cursor().set();
        }
    }

    fn finish_drag(&self) {
        if self.ivars().drag.take().is_some()
            && let Some(editor) = self.editor()
        {
            editor.finish_pull();
        }
    }

    pub fn hide(&self) {
        self.forget_plan();
        if self.isHidden() || self.ivars().drag.get().is_some() {
            return;
        }
        self.setHidden(true);
        if self.is_mouse_near() {
            NSCursor::IBeamCursor().set();
        }
    }

    pub fn follow_size(&self) {
        if !self.isHidden() {
            self.setHidden(true);
            self.show();
        }
    }

    pub fn follow_scroll(&self, top: f64) {
        if top > 1.0 && !self.isHidden() {
            self.finish_drag();
            self.hide();
        }
    }

    fn middle(&self, editor: &Editor) -> f64 {
        let (left, right) = self.edges(editor);
        (left + right) / 2.0
    }

    fn edges(&self, editor: &Editor) -> (f64, f64) {
        let left = editor.textContainerOrigin().x + theme::GUTTER;
        let place = |x: f64| self.convertPoint_fromView(NSPoint::new(x, 0.0), Some(editor)).x;
        (place(left), place(left + editor.column()))
    }

    fn draw_ruler(&self, editor: &Editor) {
        let width = self.bounds().size.width;
        let (left, right) = self.edges(editor);
        let middle = (left + right) / 2.0;
        let letter = editor.letter_width();
        let step = letter * editor.zoom();
        let ink = |alpha: f64| NSColor::labelColor().colorWithAlphaComponent(alpha);
        let count = (middle.max(width - middle) / step) as i32;
        for index in -count..=count {
            let x = middle + f64::from(index) * step;
            let outside = (left - x).max(x - right).max(0.0);
            let fade = (1.0 - outside / theme::RULER_FADE).max(0.0);
            let (length, strength) = match index.rem_euclid(5) {
                0 => (theme::RULER_LONG, 0.45),
                _ => (theme::RULER_SHORT, 0.25),
            };
            let alpha = strength * if outside > 0.0 { fade * 0.6 } else { 1.0 };
            if alpha > 0.01 {
                ink(alpha).setFill();
                NSBezierPath::fillRect(rect(x.round() - 0.5, 0.0, 1.0, length));
            }
        }

        let is_dragging = self.ivars().drag.get().is_some();
        for x in [left - theme::RULER_AIR, right + theme::RULER_AIR] {
            if is_dragging {
                let below = rect(
                    x.round() - 0.5,
                    theme::RULER_EDGE,
                    1.0,
                    self.bounds().size.height - theme::RULER_EDGE,
                );
                let fade =
                    NSGradient::initWithStartingColor_endingColor(NSGradient::alloc(), &ink(0.35), &ink(0.0));
                if let Some(fade) = fade {
                    fade.drawInRect_angle(below, 90.0);
                }
            }
            ink(if is_dragging { 0.95 } else { 0.7 }).setFill();
            let edge = rect(x.round() - 1.0, 0.0, 2.0, theme::RULER_EDGE);
            NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(edge, 1.0, 1.0).fill();
        }

        if (editor.column() - theme::COLUMN_WIDTH).abs() > 1.0 && editor.widest_column() > theme::COLUMN_WIDTH
        {
            let half = theme::COLUMN_WIDTH * editor.zoom() / 2.0;
            let size = theme::RULER_DOT;
            ink(0.45).setFill();
            for x in [middle - half, middle + half] {
                let dot = rect(x - size / 2.0, theme::RULER_LONG + 4.0, size, size);
                NSBezierPath::bezierPathWithOvalInRect(dot).fill();
            }
        }

        let text = match editor.is_column_full() {
            true => "full width".to_owned(),
            false => format!("{:.0} characters", editor.column() / letter),
        };
        let font =
            NSFont::monospacedDigitSystemFontOfSize_weight(theme::RULER_FONT, unsafe { NSFontWeightRegular });
        let color = NSColor::secondaryLabelColor();
        let keys = unsafe { [NSFontAttributeName, NSForegroundColorAttributeName] };
        let values: [&AnyObject; 2] = [font.as_ref(), color.as_ref()];
        let attributes = NSDictionary::from_slices(&keys, &values);
        let text = NSString::from_str(&text);
        let size = unsafe { text.sizeWithAttributes(Some(&attributes)) };
        let place = NSPoint::new((middle - size.width / 2.0).round(), theme::RULER_LONG + 4.0);
        unsafe { text.drawAtPoint_withAttributes(place, Some(&attributes)) };
    }
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stops_at_useful_widths() {
        assert_eq!(settled(500.0, 400.0, 900.0), 500.0);
        assert_eq!(settled(645.0, 400.0, 900.0), theme::COLUMN_WIDTH);
        assert_eq!(settled(100.0, 400.0, 900.0), theme::NARROW_COLUMN);
        assert_eq!(settled(895.0, 400.0, 900.0), theme::FULL_COLUMN);
        assert_eq!(settled(640.0, 400.0, 600.0), theme::FULL_COLUMN);
        assert_eq!(
            settled(618.0, 620.0, 620.0),
            618.0,
            "a pull inwards never fills the window"
        );
    }
}
