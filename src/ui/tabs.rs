use std::cell::{Cell, OnceCell, RefCell};

use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::{Retained, Weak},
    runtime::AnyObject,
    sel,
};
use objc2_app_kit::{
    NSAccessibility, NSAccessibilityRadioButtonRole, NSBezierPath, NSColor, NSEvent, NSFont,
    NSFontAttributeName, NSFontManager, NSFontTraitMask, NSForegroundColorAttributeName, NSGradient,
    NSLineBreakMode, NSLineCapStyle, NSMutableParagraphStyle, NSParagraphStyleAttributeName, NSStringDrawing,
    NSTrackingArea, NSTrackingAreaOptions, NSView, NSWindowButton, NSWindowDidBecomeMainNotification,
    NSWindowDidEnterFullScreenNotification, NSWindowDidExitFullScreenNotification,
    NSWindowDidResignMainNotification, NSWindowStyleMask,
};
use objc2_foundation::{
    NSArray, NSDictionary, NSNotification, NSNotificationCenter, NSNumber, NSPoint, NSRect, NSSize, NSString,
    NSUserDefaults, ns_string,
};

use super::theme;
use crate::core::tabs::{self, Label};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabEvent {
    Chosen(usize),
    Kept(usize),
    Closed(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabLook {
    pub label: Label,
    pub path: String,
    pub is_current: bool,
    pub is_temporary: bool,
    pub is_edited: bool,
}

type Handler = Box<dyn Fn(TabEvent)>;

#[derive(Default)]
pub struct BarIvars {
    tabs: RefCell<Vec<Retained<TabView>>>,
    offset: Cell<f64>,
    on_event: OnceCell<Handler>,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "MDVTabBar"]
    #[ivars = BarIvars]
    pub struct TabBar;

    impl TabBar {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(mouseDownCanMoveWindow))]
        fn can_move_window(&self) -> bool {
            false
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let Some(window) = self.window() else {
                return;
            };
            if event.clickCount() < 2 {
                window.performWindowDragWithEvent(event);
                return;
            }
            let wanted = NSUserDefaults::standardUserDefaults()
                .stringForKey(ns_string!("AppleActionOnDoubleClick"))
                .map(|action| action.to_string());
            match wanted.as_deref() {
                Some("None") => {}
                Some("Minimize") => window.performMiniaturize(None),
                _ => window.performZoom(None),
            }
        }

        #[unsafe(method(activityChanged:))]
        fn activity_changed(&self, _notification: &NSNotification) {
            self.arrange();
        }
    }
);

impl TabBar {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(BarIvars::default());
        let bar: Retained<Self> = unsafe { msg_send![super(this), init] };
        bar.setClipsToBounds(true);
        let center = NSNotificationCenter::defaultCenter();
        for name in unsafe {
            [
                NSWindowDidBecomeMainNotification,
                NSWindowDidResignMainNotification,
                NSWindowDidEnterFullScreenNotification,
                NSWindowDidExitFullScreenNotification,
            ]
        } {
            unsafe {
                center.addObserver_selector_name_object(&bar, sel!(activityChanged:), Some(name), None);
            }
        }
        bar
    }

    pub fn on_event(&self, call: impl Fn(TabEvent) + 'static) {
        let _ = self.ivars().on_event.set(Box::new(call));
    }

    pub fn shown(&self) -> Vec<Retained<TabView>> {
        self.ivars().tabs.borrow().clone()
    }

    pub fn show(&self, looks: Vec<TabLook>) {
        let mut is_changed = false;
        {
            let mut tabs = self.ivars().tabs.borrow_mut();
            while tabs.len() > looks.len() {
                if let Some(tab) = tabs.pop() {
                    tab.removeFromSuperview();
                }
                is_changed = true;
            }
            let is_alone = looks.len() == 1;
            for (index, look) in looks.into_iter().enumerate() {
                if tabs.len() == index {
                    let tab = TabView::new(self, index);
                    self.addSubview(&tab);
                    tabs.push(tab);
                }
                is_changed |= tabs[index].set_look(look, is_alone);
            }
        }
        if is_changed {
            self.arrange();
        }
    }

    pub fn arrange(&self) {
        let tabs = self.shown();
        let (start, middle) = self.free_place();
        let room = (self.bounds().size.width - start - theme::TAB_EDGE).max(0.0);
        let natural: Vec<f64> = tabs.iter().map(|tab| tab.natural_width()).collect();
        let current = tabs.iter().position(|tab| tab.is_current()).unwrap_or(0);
        let fit = tabs::fit(
            &natural,
            room,
            theme::TAB_NARROWEST,
            current,
            self.ivars().offset.get(),
        );
        self.ivars().offset.set(fit.offset);
        let mut x = start - fit.offset;
        for (tab, width) in tabs.iter().zip(fit.widths) {
            let is_inside = x > start - 1.0 && x + width < start + room + 1.0;
            tab.setHidden(!is_inside && !tab.is_current());
            tab.ivars().middle.set(middle);
            let frame = NSRect::new(NSPoint::new(x, 0.0), NSSize::new(width, theme::TAB_BAR));
            if tab.frame() != frame {
                tab.setFrame(frame);
            }
            tab.find_mouse();
            tab.setNeedsDisplay(true);
            x += width;
        }
    }

    fn free_place(&self) -> (f64, f64) {
        let usual = (theme::TAB_EDGE, theme::TAB_BAR / 2.0);
        let Some(window) = self.window() else {
            return usual;
        };
        if window.styleMask().contains(NSWindowStyleMask::FullScreen) {
            return usual;
        }
        let Some(button) = window.standardWindowButton(NSWindowButton::ZoomButton) else {
            return usual;
        };
        let place = self.convertRect_fromView(button.bounds(), Some(&button));
        let start = place.origin.x + place.size.width + theme::TAB_PADDING;
        (
            start.max(theme::TAB_EDGE),
            (place.origin.y + place.size.height / 2.0).round(),
        )
    }

    fn tell(&self, event: TabEvent) {
        if let Some(call) = self.ivars().on_event.get() {
            call(event);
        }
    }
}

pub struct TabIvars {
    bar: Weak<TabBar>,
    index: usize,
    look: RefCell<Option<TabLook>>,
    is_alone: Cell<bool>,
    is_hovered: Cell<bool>,
    is_closing: Cell<bool>,
    is_on_cross: Cell<bool>,
    middle: Cell<f64>,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "MDVTab"]
    #[ivars = TabIvars]
    pub struct TabView;

    impl TabView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(mouseDownCanMoveWindow))]
        fn can_move_window(&self) -> bool {
            false
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw(&self, _area: NSRect) {
            if let Some(look) = &*self.ivars().look.borrow() {
                self.draw_look(look);
            }
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            if self.ivars().is_alone.get() {
                let _: () = unsafe { msg_send![super(self), mouseDown: event] };
                return;
            }
            let is_closing = self.is_on_mark(event);
            self.ivars().is_closing.set(is_closing);
            if !is_closing {
                self.tell(if event.clickCount() > 1 {
                    TabEvent::Kept
                } else {
                    TabEvent::Chosen
                });
            }
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            if self.ivars().is_closing.replace(false) && self.is_on_mark(event) {
                self.tell(TabEvent::Closed);
            }
        }

        #[unsafe(method(otherMouseUp:))]
        fn other_mouse_up(&self, event: &NSEvent) {
            let place = self.convertPoint_fromView(event.locationInWindow(), None);
            if event.buttonNumber() == 2 && !self.ivars().is_alone.get() && self.is_inside(place) {
                self.tell(TabEvent::Closed);
            }
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, _event: &NSEvent) {
            self.find_mouse();
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, _event: &NSEvent) {
            self.find_mouse();
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            self.hover(false, false);
        }

        #[unsafe(method(accessibilityPerformPress))]
        fn press(&self) -> bool {
            self.tell(TabEvent::Chosen);
            true
        }
    }
);

impl TabView {
    fn new(bar: &TabBar, index: usize) -> Retained<Self> {
        let this = Self::alloc(bar.mtm()).set_ivars(TabIvars {
            bar: Weak::from(bar),
            index,
            look: RefCell::default(),
            is_alone: Cell::new(true),
            is_hovered: Cell::new(false),
            is_closing: Cell::new(false),
            is_on_cross: Cell::new(false),
            middle: Cell::new(theme::TAB_BAR / 2.0),
        });
        let tab: Retained<Self> = unsafe { msg_send![super(this), init] };
        let options = NSTrackingAreaOptions::MouseEnteredAndExited
            | NSTrackingAreaOptions::MouseMoved
            | NSTrackingAreaOptions::ActiveInActiveApp
            | NSTrackingAreaOptions::InVisibleRect;
        let area = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                NSRect::ZERO,
                options,
                Some(&tab),
                None,
            )
        };
        tab.addTrackingArea(&area);
        tab.setAccessibilityElement(true);
        tab.setAccessibilityRole(Some(unsafe { NSAccessibilityRadioButtonRole }));
        tab
    }

    pub fn text(&self) -> String {
        let look = self.ivars().look.borrow();
        look.as_ref().map_or_else(String::new, |look| {
            let folder = look.label.folder.iter().map(|folder| format!(" {folder}"));
            let folder: String = folder.collect();
            let dot = if look.is_edited { " •" } else { "" };
            format!("{}{folder}{dot}", look.label.name)
        })
    }

    pub fn is_current(&self) -> bool {
        self.ivars()
            .look
            .borrow()
            .as_ref()
            .is_some_and(|look| look.is_current)
    }

    fn set_look(&self, look: TabLook, is_alone: bool) -> bool {
        let ivars = self.ivars();
        if ivars.look.borrow().as_ref() == Some(&look) && ivars.is_alone.get() == is_alone {
            return false;
        }
        self.setToolTip(Some(&NSString::from_str(&look.path)));
        let folder = look.label.folder.as_ref();
        let folder = folder.map_or_else(String::new, |folder| format!(", {folder}"));
        let edited = if look.is_edited { ", edited" } else { "" };
        let label = format!("{}{folder}{edited}", look.label.name);
        self.setAccessibilityLabel(Some(&NSString::from_str(&label)));
        let value = NSNumber::new_bool(look.is_current);
        unsafe { self.setAccessibilityValue(Some(&value)) };
        ivars.is_alone.set(is_alone);
        *ivars.look.borrow_mut() = Some(look);
        true
    }

    fn tell(&self, event: fn(usize) -> TabEvent) {
        if let Some(bar) = self.ivars().bar.load() {
            bar.tell(event(self.ivars().index));
        }
    }

    fn is_inside(&self, place: NSPoint) -> bool {
        let size = self.bounds().size;
        (0.0..size.width).contains(&place.x) && (0.0..size.height).contains(&place.y)
    }

    fn is_on_mark(&self, event: &NSEvent) -> bool {
        let place = self.convertPoint_fromView(event.locationInWindow(), None);
        self.is_mark(place)
    }

    fn is_mark(&self, place: NSPoint) -> bool {
        self.is_inside(place) && place.x >= self.bounds().size.width - theme::TAB_MARK
    }

    fn hover(&self, is_hovered: bool, is_on_cross: bool) {
        let was_hovered = self.ivars().is_hovered.replace(is_hovered);
        let was_on_cross = self.ivars().is_on_cross.replace(is_on_cross);
        if (was_hovered, was_on_cross) != (is_hovered, is_on_cross) {
            self.setNeedsDisplay(true);
        }
    }

    fn find_mouse(&self) {
        if let Some(window) = self.window() {
            let place = self.convertPoint_fromView(window.mouseLocationOutsideOfEventStream(), None);
            self.hover(self.is_inside(place), self.is_mark(place));
        }
    }

    fn natural_width(&self) -> f64 {
        let look = self.ivars().look.borrow();
        let Some(look) = look.as_ref() else {
            return 0.0;
        };
        let name = width_of(&look.label.name, &font(look.is_temporary));
        let folder = look.label.folder.as_ref().map_or(0.0, |folder| {
            width_of(folder, &font(false)) + theme::TAB_FOLDER_GAP
        });
        (theme::TAB_PADDING + name + folder + theme::TAB_MARK).ceil()
    }

    fn draw_look(&self, look: &TabLook) {
        let is_active = self.window().is_some_and(|window| window.isMainWindow());
        let (strong, pale) = if is_active {
            (NSColor::labelColor(), NSColor::secondaryLabelColor())
        } else {
            (NSColor::secondaryLabelColor(), NSColor::tertiaryLabelColor())
        };
        let color = if look.is_current { &strong } else { &pale };
        if self.ivars().index > 0 {
            self.draw_rule();
        }
        let ivars = self.ivars();
        let end = self.bounds().size.width - theme::TAB_MARK;
        let name_font = font(look.is_temporary);
        let folder_font = font(false);
        let room = end - theme::TAB_PADDING;
        let name_width = width_of(&look.label.name, &name_font).min(room);
        self.draw_text(
            &look.label.name,
            &name_font,
            color,
            theme::TAB_PADDING,
            name_width,
        );
        let mut text_end = theme::TAB_PADDING + name_width;
        if let Some(folder) = &look.label.folder {
            let x = text_end + theme::TAB_FOLDER_GAP;
            let width = width_of(folder, &folder_font).min(end - x);
            if width > theme::TAB_FOLDER_NARROWEST {
                self.draw_text(folder, &folder_font, &NSColor::tertiaryLabelColor(), x, width);
                text_end = x + width;
            }
        }
        let x = text_end + theme::TAB_MARK_GAP;
        if ivars.is_hovered.get() && !ivars.is_alone.get() {
            let color = if ivars.is_on_cross.get() { &strong } else { &pale };
            self.draw_cross(x, color);
        } else if look.is_edited {
            let size = theme::TAB_DOT;
            color.setFill();
            let top = ivars.middle.get() - size / 2.0;
            let dot = NSRect::new(NSPoint::new(x - size / 2.0, top), NSSize::new(size, size));
            NSBezierPath::bezierPathWithOvalInRect(dot).fill();
        }
    }

    fn draw_rule(&self) {
        let ink = |alpha: f64| NSColor::labelColor().colorWithAlphaComponent(alpha);
        let colors = [0.0, theme::TAB_RULE_ALPHA, theme::TAB_RULE_ALPHA, 0.0].map(ink);
        let fade = NSGradient::initWithColors(NSGradient::alloc(), &NSArray::from_retained_slice(&colors));
        let top = self.ivars().middle.get() - theme::TAB_RULE / 2.0;
        let place = NSRect::new(NSPoint::new(0.0, top), NSSize::new(1.0, theme::TAB_RULE));
        if let Some(fade) = fade {
            fade.drawInRect_angle(place, 90.0);
        }
    }

    fn draw_cross(&self, x: f64, color: &NSColor) {
        let half = theme::TAB_CROSS / 2.0;
        let y = self.ivars().middle.get();
        let path = NSBezierPath::bezierPath();
        path.setLineWidth(1.0);
        path.setLineCapStyle(NSLineCapStyle::Round);
        for side in [-1.0, 1.0] {
            path.moveToPoint(NSPoint::new(x - half, y - half * side));
            path.lineToPoint(NSPoint::new(x + half, y + half * side));
        }
        color.setStroke();
        path.stroke();
    }

    fn draw_text(&self, text: &str, font: &NSFont, color: &NSColor, x: f64, width: f64) {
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
        let height = (font.ascender() - font.descender()).ceil();
        let baseline = self.ivars().middle.get() + (font.capHeight() / 2.0).round();
        let top = baseline - font.ascender().ceil();
        let place = NSRect::new(
            NSPoint::new(x, top),
            NSSize::new(width.ceil() + 1.0, height + 2.0),
        );
        unsafe { NSString::from_str(text).drawInRect_withAttributes(place, Some(&attributes)) };
    }
}

fn font(is_italic: bool) -> Retained<NSFont> {
    let font = NSFont::systemFontOfSize(theme::TAB_FONT);
    if !is_italic {
        return font;
    }
    let mtm = MainThreadMarker::new().expect("tabs are drawn on the main thread");
    NSFontManager::sharedFontManager(mtm).convertFont_toHaveTrait(&font, NSFontTraitMask::ItalicFontMask)
}

fn width_of(text: &str, font: &NSFont) -> f64 {
    let keys = unsafe { [NSFontAttributeName] };
    let values: [&AnyObject; 1] = [font.as_ref()];
    let attributes = NSDictionary::from_slices(&keys, &values);
    unsafe { NSString::from_str(text).sizeWithAttributes(Some(&attributes)) }.width
}
