use std::cell::{Cell, OnceCell, RefCell};

use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::{Retained, Weak},
    runtime::AnyObject,
};
use objc2_app_kit::{
    NSBezierPath, NSColor, NSCursor, NSEvent, NSFont, NSFontAttributeName, NSFontWeightRegular,
    NSForegroundColorAttributeName, NSGradient, NSLineBreakMode, NSMutableParagraphStyle,
    NSParagraphStyleAttributeName, NSRectFill, NSStringDrawing, NSTrackingArea, NSTrackingAreaOptions,
    NSView,
};
use objc2_foundation::{
    NSDate, NSDateFormatter, NSDictionary, NSLocale, NSPoint, NSRect, NSSize, NSString, ns_string,
};

use super::{editor::Editor, theme};
use crate::core::timeline::Timeline;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Caption {
    pub date: String,
    pub title: String,
    pub message: String,
}

#[derive(Default)]
struct Look {
    count: usize,
    current: usize,
    caption: Caption,
}

type ChoiceHandler = Box<dyn Fn(usize)>;

#[derive(Default)]
pub struct Ivars {
    look: RefCell<Look>,
    editor: RefCell<Option<Weak<Editor>>>,
    on_choice: OnceCell<ChoiceHandler>,
    held: Cell<Option<f64>>,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "MDVStrip"]
    #[ivars = Ivars]
    pub struct Strip;

    impl Strip {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method_id(hitTest:))]
        fn hit_test(&self, point: NSPoint) -> Option<Retained<NSView>> {
            let local = self.convertPoint_fromView(point, unsafe { self.superview() }.as_deref());
            let size = self.bounds().size;
            let is_inside = (0.0..size.width).contains(&local.x)
                && (theme::STRIP_FADE..size.height).contains(&local.y);
            let view: &NSView = self;
            is_inside.then(|| objc2::Message::retain(view))
        }

        #[unsafe(method(cursorUpdate:))]
        fn cursor_update(&self, event: &NSEvent) {
            self.show_pointer(event);
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            self.show_pointer(event);
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            if self.is_on_strokes(event) {
                let (_, width) = self.column();
                self.ivars().held.set(Some(self.timeline(width).offset()));
                self.choose(event);
            }
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, _event: &NSEvent) {
            self.ivars().held.set(None);
            self.setNeedsDisplay(true);
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            if self.ivars().held.get().is_some() {
                self.choose(event);
            }
        }

        #[unsafe(method(drawRect:))]
        fn draw(&self, _area: NSRect) {
            self.draw_strip();
        }
    }
);

pub fn date(time: i64, is_short: bool) -> String {
    let format = NSDateFormatter::new();
    format.setLocale(Some(&NSLocale::localeWithLocaleIdentifier(ns_string!(
        "en_US_POSIX"
    ))));
    format.setDateFormat(Some(if is_short {
        ns_string!("d MMM")
    } else {
        ns_string!("d MMM yyyy, HH:mm")
    }));
    let date = NSDate::dateWithTimeIntervalSince1970(time as f64);
    format.stringFromDate(&date).to_string()
}

impl Strip {
    pub fn new(mtm: MainThreadMarker, on_choice: impl Fn(usize) + 'static) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars::default());
        let strip: Retained<Self> = unsafe { msg_send![super(this), init] };
        strip.setClipsToBounds(true);
        let options = NSTrackingAreaOptions::CursorUpdate
            | NSTrackingAreaOptions::MouseMoved
            | NSTrackingAreaOptions::ActiveInKeyWindow
            | NSTrackingAreaOptions::InVisibleRect;
        let area = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                NSRect::ZERO,
                options,
                Some(&strip),
                None,
            )
        };
        strip.addTrackingArea(&area);
        let _ = strip.ivars().on_choice.set(Box::new(on_choice));
        strip
    }

    pub fn show(&self, count: usize, current: usize, caption: Caption, editor: &Editor) {
        self.setToolTip(Some(&NSString::from_str(&caption.message)));
        self.ivars().look.replace(Look {
            count,
            current,
            caption,
        });
        self.ivars().editor.replace(Some(Weak::from(editor)));
        self.setNeedsDisplay(true);
    }

    pub fn caption(&self) -> Caption {
        self.ivars().look.borrow().caption.clone()
    }

    fn column(&self) -> (f64, f64) {
        let editor = self.ivars().editor.borrow().as_ref().and_then(Weak::load);
        let Some(editor) = editor else {
            return (theme::GUTTER, self.bounds().size.width - theme::GUTTER * 2.0);
        };
        let left = editor.textContainerOrigin().x + theme::GUTTER;
        let place = |x: f64| self.convertPoint_fromView(NSPoint::new(x, 0.0), Some(&editor)).x;
        let start = place(left);
        (start.round(), (place(left + editor.column()) - start).max(1.0))
    }

    fn timeline(&self, width: f64) -> Timeline {
        let look = self.ivars().look.borrow();
        Timeline {
            count: look.count,
            current: look.current,
            width,
            held: self.ivars().held.get(),
        }
    }

    fn is_on_strokes(&self, event: &NSEvent) -> bool {
        let place = self.convertPoint_fromView(event.locationInWindow(), None);
        let (left, width) = self.column();
        let bottom = theme::STRIP_FADE + theme::STRIP_TOP + theme::STRIP_LONG + theme::STRIP_GAP;
        (theme::STRIP_FADE..bottom).contains(&place.y)
            && self.timeline(width).reaches(place.x - left, theme::STRIP_REACH)
    }

    fn show_pointer(&self, event: &NSEvent) {
        match self.is_on_strokes(event) {
            true => NSCursor::pointingHandCursor().set(),
            false => NSCursor::arrowCursor().set(),
        }
    }

    fn choose(&self, event: &NSEvent) {
        let x = self.convertPoint_fromView(event.locationInWindow(), None).x;
        let (left, width) = self.column();
        let index = self.timeline(width).nearest(x - left);
        if index != self.ivars().look.borrow().current
            && let Some(call) = self.ivars().on_choice.get()
        {
            call(index);
        }
    }

    fn draw_strip(&self) {
        let size = self.bounds().size;
        let page = NSColor::textBackgroundColor();
        let clear = page.colorWithAlphaComponent(0.0);
        let fade = NSRect::new(NSPoint::ZERO, NSSize::new(size.width, theme::STRIP_FADE));
        let gradient = NSGradient::initWithStartingColor_endingColor(NSGradient::alloc(), &clear, &page);
        if let Some(gradient) = gradient {
            gradient.drawInRect_angle(fade, 90.0);
        }
        page.setFill();
        NSRectFill(NSRect::new(
            NSPoint::new(0.0, theme::STRIP_FADE),
            NSSize::new(size.width, size.height - theme::STRIP_FADE),
        ));

        let (left, width) = self.column();
        let timeline = self.timeline(width);
        let bottom = theme::STRIP_FADE + theme::STRIP_TOP + theme::STRIP_LONG;
        for index in 0..timeline.count {
            let Some((x, alpha)) = timeline.place(index) else {
                continue;
            };
            let is_current = index == timeline.current;
            let (color, length, thick) = match index.cmp(&timeline.current) {
                std::cmp::Ordering::Less => (NSColor::secondaryLabelColor(), theme::STRIP_SHORT, 1.5),
                std::cmp::Ordering::Equal => (NSColor::labelColor(), theme::STRIP_LONG, 2.0),
                std::cmp::Ordering::Greater => (NSColor::tertiaryLabelColor(), theme::STRIP_SHORT, 1.5),
            };
            let alpha = if is_current { 1.0 } else { alpha };
            color
                .colorWithAlphaComponent(color.alphaComponent() * alpha)
                .setFill();
            let place = NSPoint::new(left + x, bottom - length);
            NSBezierPath::fillRect(NSRect::new(place, NSSize::new(thick, length)));
        }

        let look = self.ivars().look.borrow();
        let top = bottom + theme::STRIP_GAP;
        let pale = NSColor::secondaryLabelColor();
        self.draw_text(&look.caption.date, &pale, left, theme::STRIP_DATE, top);
        let (title, color) = match look.caption.title.is_empty() {
            true => ("No message", NSColor::tertiaryLabelColor()),
            false => (look.caption.title.as_str(), NSColor::labelColor()),
        };
        let room = (width - theme::STRIP_DATE).max(theme::STRIP_DATE);
        self.draw_text(title, &color, left + theme::STRIP_DATE, room, top);
    }

    fn draw_text(&self, text: &str, color: &NSColor, left: f64, width: f64, top: f64) {
        let font =
            NSFont::monospacedDigitSystemFontOfSize_weight(theme::STRIP_FONT, unsafe { NSFontWeightRegular });
        let style = NSMutableParagraphStyle::new();
        style.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        let keys = unsafe {
            [
                NSFontAttributeName,
                NSForegroundColorAttributeName,
                NSParagraphStyleAttributeName,
            ]
        };
        let values: [&AnyObject; 3] = [font.as_ref(), color.as_ref(), style.as_ref()];
        let attributes = NSDictionary::from_slices(&keys, &values);
        let place = NSRect::new(NSPoint::new(left, top), NSSize::new(width, theme::STRIP_LINE));
        unsafe { NSString::from_str(text).drawInRect_withAttributes(place, Some(&attributes)) };
    }
}
