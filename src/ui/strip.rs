use std::cell::{Cell, OnceCell, RefCell};

use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::{Retained, Weak},
    runtime::AnyObject,
    sel,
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

use super::{
    editor::Editor,
    pulse::{self, Pulse},
    theme,
};
use crate::core::{tabs::glide, timeline::Timeline};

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
    aside: Option<Aside>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Motion {
    place: f64,
    offset: f64,
    count: usize,
    width: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Aside {
    pub text: String,
    pub is_active: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Version(usize),
    Aside,
}

type ChoiceHandler = Box<dyn Fn(Choice)>;

#[derive(Default)]
pub struct Ivars {
    look: RefCell<Look>,
    editor: RefCell<Option<Weak<Editor>>>,
    on_choice: OnceCell<ChoiceHandler>,
    held: Cell<Option<f64>>,
    motion: Cell<Option<Motion>>,
    pulse: Pulse,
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
                self.ivars().held.set(Some(self.motion(width).offset));
                self.choose(event);
            } else if self.is_on_aside(event)
                && let Some(call) = self.ivars().on_choice.get()
            {
                call(Choice::Aside);
            }
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, _event: &NSEvent) {
            self.ivars().held.set(None);
            self.start();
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

        #[unsafe(method(viewDidMoveToWindow))]
        fn moved_to_window(&self) {
            if self.window().is_none() {
                self.ivars().pulse.stop();
            }
        }

        #[unsafe(method(tick:))]
        fn tick(&self, _link: &AnyObject) {
            let (_, time) = self.ivars().pulse.step();
            if !self.glide(time) {
                self.ivars().pulse.stop();
            }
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
    pub fn new(mtm: MainThreadMarker, on_choice: impl Fn(Choice) + 'static) -> Retained<Self> {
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

    pub fn show(
        &self,
        (count, current, caption): (usize, usize, Caption),
        aside: Option<Aside>,
        editor: &Editor,
    ) {
        self.setToolTip(Some(&NSString::from_str(&caption.message)));
        self.ivars().look.replace(Look {
            count,
            current,
            caption,
            aside,
        });
        self.ivars().editor.replace(Some(Weak::from(editor)));
        self.setNeedsDisplay(true);
        self.start();
    }

    fn start(&self) {
        if !pulse::can_glide(self) {
            self.glide(f64::MAX);
        } else if self.glide(0.0) {
            self.ivars().pulse.start(self, sel!(tick:));
        }
    }

    fn goal(&self, width: f64) -> Motion {
        let timeline = self.timeline(width);
        Motion {
            place: timeline.current as f64,
            offset: timeline.offset(),
            count: timeline.count,
            width,
        }
    }

    fn motion(&self, width: f64) -> Motion {
        let same = |motion: &Motion| {
            (motion.width - width).abs() < 0.5 && motion.count == self.ivars().look.borrow().count
        };
        let motion = self.ivars().motion.get().filter(same);
        let motion = motion.unwrap_or_else(|| self.goal(width));
        self.ivars().motion.set(Some(motion));
        motion
    }

    fn glide(&self, time: f64) -> bool {
        let (_, width) = self.column();
        let (before, goal) = (self.motion(width), self.goal(width));
        let toward = |from: f64, to: f64| glide(from, to, time, theme::GLIDE_TIME);
        let next = Motion {
            place: toward(before.place * 100.0, goal.place * 100.0) / 100.0,
            offset: toward(before.offset, goal.offset),
            ..goal
        };
        self.ivars().motion.set(Some(next));
        if next != before {
            self.setNeedsDisplay(true);
        }
        next != goal
    }

    fn shown_timeline(&self, width: f64) -> Timeline {
        Timeline {
            held: Some(self.motion(width).offset),
            ..self.timeline(width)
        }
    }

    pub fn caption(&self) -> Caption {
        self.ivars().look.borrow().caption.clone()
    }

    pub fn aside(&self) -> Option<Aside> {
        self.ivars().look.borrow().aside.clone()
    }

    fn aside_frame(&self) -> Option<NSRect> {
        let look = self.ivars().look.borrow();
        let aside = look.aside.as_ref()?;
        let text = NSString::from_str(&aside.text);
        let color = NSColor::labelColor();
        let size = unsafe { text.sizeWithAttributes(Some(&attributes(&color))) };
        let (left, width) = self.column();
        let top = theme::STRIP_FADE + theme::STRIP_TOP + theme::STRIP_LONG + theme::STRIP_GAP;
        let wide = size.width.ceil();
        Some(NSRect::new(
            NSPoint::new(left + width - wide, top),
            NSSize::new(wide + 1.0, theme::STRIP_LINE),
        ))
    }

    fn is_on_aside(&self, event: &NSEvent) -> bool {
        let place = self.convertPoint_fromView(event.locationInWindow(), None);
        let is_active = self.aside().is_some_and(|aside| aside.is_active);
        let reach = theme::STRIP_REACH;
        self.aside_frame().filter(|_| is_active).is_some_and(|frame| {
            let (x, y) = (place.x - frame.origin.x, place.y - frame.origin.y);
            (-reach..frame.size.width + reach).contains(&x)
                && (-reach..frame.size.height + reach).contains(&y)
        })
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
            && self
                .shown_timeline(width)
                .reaches(place.x - left, theme::STRIP_REACH)
    }

    fn show_pointer(&self, event: &NSEvent) {
        match self.is_on_strokes(event) || self.is_on_aside(event) {
            true => NSCursor::pointingHandCursor().set(),
            false => NSCursor::arrowCursor().set(),
        }
    }

    fn choose(&self, event: &NSEvent) {
        let x = self.convertPoint_fromView(event.locationInWindow(), None).x;
        let (left, width) = self.column();
        let index = self.shown_timeline(width).nearest(x - left);
        if index != self.ivars().look.borrow().current
            && let Some(call) = self.ivars().on_choice.get()
        {
            call(Choice::Version(index));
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
        let (timeline, middle) = (self.shown_timeline(width), self.motion(width).place);
        let mix = |from: &NSColor, to: &NSColor, share: f64| {
            let mixed = from.blendedColorWithFraction_ofColor(share, to);
            mixed.unwrap_or_else(|| to.colorWithAlphaComponent(to.alphaComponent()))
        };
        let (past, future) = (NSColor::secondaryLabelColor(), NSColor::tertiaryLabelColor());
        let bottom = theme::STRIP_FADE + theme::STRIP_TOP + theme::STRIP_LONG;
        for index in 0..timeline.count {
            let Some((x, alpha)) = timeline.place(index) else {
                continue;
            };
            let emphasis = Timeline::emphasis(index, middle);
            let grow = |from: f64, to: f64| from + (to - from) * emphasis.current;
            let color = mix(
                &mix(&future, &past, emphasis.past),
                &NSColor::labelColor(),
                emphasis.current,
            );
            let (length, thick) = (grow(theme::STRIP_SHORT, theme::STRIP_LONG), grow(1.5, 2.0));
            let alpha = grow(alpha, 1.0);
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
        let aside = self.aside_frame();
        let end = aside.map_or(left + width, |frame| frame.origin.x - theme::STRIP_ASIDE);
        let start = left + theme::STRIP_DATE;
        if end > start {
            self.draw_text(title, &color, start, end - start, top);
        }
        if let (Some(frame), Some(aside)) = (aside, look.aside.as_ref()) {
            let color = match aside.is_active {
                true => NSColor::secondaryLabelColor(),
                false => NSColor::tertiaryLabelColor(),
            };
            self.draw_text(&aside.text, &color, frame.origin.x, frame.size.width, top);
        }
    }

    fn draw_text(&self, text: &str, color: &NSColor, left: f64, width: f64, top: f64) {
        let place = NSRect::new(NSPoint::new(left, top), NSSize::new(width, theme::STRIP_LINE));
        unsafe { NSString::from_str(text).drawInRect_withAttributes(place, Some(&attributes(color))) };
    }
}

fn attributes(color: &NSColor) -> Retained<NSDictionary<NSString, AnyObject>> {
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
    NSDictionary::from_slices(&keys, &values)
}
