use std::cell::{Cell, OnceCell, RefCell};

use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::{Retained, Weak},
    runtime::AnyObject,
    sel,
};
use objc2_app_kit::{
    NSAccessibility, NSAccessibilityRadioButtonRole, NSApplication, NSBezierPath, NSColor, NSEvent,
    NSEventModifierFlags, NSFont, NSFontAttributeName, NSFontManager, NSFontTraitMask,
    NSForegroundColorAttributeName, NSGradient, NSLineBreakMode, NSLineCapStyle, NSMutableParagraphStyle,
    NSParagraphStyleAttributeName, NSStringDrawing, NSTrackingArea, NSTrackingAreaOptions, NSView,
    NSWindowButton, NSWindowDidBecomeMainNotification, NSWindowDidEnterFullScreenNotification,
    NSWindowDidExitFullScreenNotification, NSWindowDidResignMainNotification, NSWindowOrderingMode,
    NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{
    NSArray, NSDictionary, NSNotification, NSNotificationCenter, NSNumber, NSPoint, NSProcessInfo, NSRect,
    NSRunLoop, NSRunLoopCommonModes, NSSize, NSString, NSUserDefaults, ns_string,
};

use super::{colors, theme};
use crate::core::{
    specials,
    tabs::{self, Fit, Label},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabEvent {
    Chosen(usize),
    Kept(usize),
    Closed(usize),
    Beside(usize),
    Moved(usize, usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabLook {
    pub label: Label,
    pub path: String,
    pub is_current: bool,
    pub is_temporary: bool,
    pub is_edited: bool,
    pub is_beside: bool,
    pub is_reading: bool,
}

type Handler = Box<dyn Fn(TabEvent)>;

#[derive(Clone, Copy, Default)]
struct Pill {
    x: f64,
    width: f64,
    strength: f64,
    goal_x: f64,
    goal_width: f64,
    goal_strength: f64,
}

#[derive(Clone, Copy, Default)]
struct Push {
    direction: isize,
    since: f64,
}

#[derive(Clone, Copy)]
struct Grab {
    index: usize,
    offset: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

#[derive(Default)]
pub struct BarIvars {
    tabs: RefCell<Vec<Retained<TabView>>>,
    offset: Cell<f64>,
    room: Cell<(f64, f64)>,
    pill: Cell<Pill>,
    grab: Cell<Option<Grab>>,
    link: RefCell<Option<Retained<AnyObject>>>,
    ticked: Cell<f64>,
    push: Cell<Push>,
    fit: RefCell<Option<Fit>>,
    is_scrolled: Cell<bool>,
    covers: OnceCell<Retained<Covers>>,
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

        #[unsafe(method_id(hitTest:))]
        fn hit_test(&self, point: NSPoint) -> Option<Retained<NSView>> {
            let place = self.convertPoint_fromView(point, unsafe { self.superview() }.as_deref());
            let (start, end) = self.ivars().room.get();
            let is_on_tabs = (start..end).contains(&place.x) && self.arrow_at(place).is_none();
            let view: Option<Retained<NSView>> = unsafe { msg_send![super(self), hitTest: point] };
            match is_on_tabs {
                true => view,
                false => view.map(|_| objc2::Message::retain(self).into_super()),
            }
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            let (x, y) = (event.scrollingDeltaX(), event.scrollingDeltaY());
            let moved = if x.abs() > y.abs() { x } else { y };
            let scale = match event.hasPreciseScrollingDeltas() {
                true => 1.0,
                false => theme::TAB_WHEEL_STEP,
            };
            if moved != 0.0 && self.ivars().grab.get().is_none() {
                self.scroll_to(self.ivars().offset.get() - moved * scale, false);
            }
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let place = self.convertPoint_fromView(event.locationInWindow(), None);
            if let Some(side) = self.arrow_at(place) {
                self.turn_page(side);
                return;
            }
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
            self.arrange(false);
        }

        #[unsafe(method(drawRect:))]
        fn draw(&self, _area: NSRect) {
            let pill = self.ivars().pill.get();
            if pill.strength > 0.0 {
                let ink = colors::hovered();
                let alpha = ink.alphaComponent();
                ink.colorWithAlphaComponent(alpha * pill.strength).setFill();
                let middle = self.free_place().1;
                rounded(pill.x, middle, pill.width).fill();
            }
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, _event: &NSEvent) {
            self.find_mouse();
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, _event: &NSEvent) {
            self.drop_tab();
            self.find_mouse();
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            self.find_mouse();
            self.hover(None);
        }

        #[unsafe(method(tick:))]
        fn tick(&self, _link: &AnyObject) {
            let now = NSProcessInfo::processInfo().systemUptime();
            let time = (now - self.ivars().ticked.replace(now)).clamp(0.0, 0.05);
            self.push_on(now);
            if !self.needs_ticks(self.glide(time)) {
                self.stop();
            }
        }
    }
);

impl TabBar {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(BarIvars::default());
        let bar: Retained<Self> = unsafe { msg_send![super(this), init] };
        bar.setClipsToBounds(true);
        let options = NSTrackingAreaOptions::MouseEnteredAndExited
            | NSTrackingAreaOptions::MouseMoved
            | NSTrackingAreaOptions::ActiveAlways
            | NSTrackingAreaOptions::InVisibleRect;
        let area = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                NSRect::ZERO,
                options,
                Some(&bar),
                None,
            )
        };
        bar.addTrackingArea(&area);
        let covers = Covers::new(&bar);
        bar.addSubview(&covers);
        let _ = bar.ivars().covers.set(covers);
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
        let mut before = self.ivars().tabs.take();
        let current = Self::current_place(&before);
        let mut is_changed = before.len() != looks.len();
        let is_alone = looks.len() == 1;
        let mut tabs = Vec::with_capacity(looks.len());
        for (index, look) in looks.into_iter().enumerate() {
            let known = before.iter().position(|tab| tab.shows(&look.path));
            let tab = known.map(|known| before.remove(known)).unwrap_or_else(|| {
                let tab = TabView::new(self);
                self.addSubview(&tab);
                tab
            });
            is_changed |= tab.ivars().index.replace(index) != index;
            is_changed |= tab.set_look(look, is_alone);
            tabs.push(tab);
        }
        for tab in before {
            tab.removeFromSuperview();
        }
        self.raise_covers();
        if Self::current_place(&tabs) != current {
            self.ivars().is_scrolled.set(false);
        }
        if let Some(grab) = self.ivars().grab.get() {
            let dragged = tabs.iter().position(|tab| tab.ivars().is_dragged.get());
            let grab = dragged.map(|index| Grab { index, ..grab });
            self.ivars().grab.set(grab);
        }
        *self.ivars().tabs.borrow_mut() = tabs;
        if is_changed {
            self.arrange(true);
        }
    }

    fn current_place(tabs: &[Retained<TabView>]) -> Option<(String, usize)> {
        let current = tabs.iter().find(|tab| tab.is_current())?;
        let look = current.ivars().look.borrow();
        Some((look.as_ref()?.path.clone(), current.ivars().index.get()))
    }

    fn raise_covers(&self) {
        if let Some(covers) = self.ivars().covers.get() {
            self.addSubview_positioned_relativeTo(covers, NSWindowOrderingMode::Above, None);
        }
    }

    pub fn has_more(&self, side: Side) -> bool {
        let fit = self.ivars().fit.borrow();
        fit.as_ref().is_some_and(|fit| match side {
            Side::Left => fit.offset > 0.5,
            Side::Right => fit.offset < fit.hidden - 0.5,
        })
    }

    pub fn arrow_at(&self, place: NSPoint) -> Option<Side> {
        let (start, end) = self.ivars().room.get();
        let is_inside = (0.0..self.bounds().size.height).contains(&place.y);
        let side = if (start..start + theme::TAB_ARROW).contains(&place.x) {
            Side::Left
        } else if (end - theme::TAB_ARROW..end).contains(&place.x) {
            Side::Right
        } else {
            return None;
        };
        (is_inside && self.has_more(side)).then_some(side)
    }

    pub fn turn_page(&self, side: Side) {
        let (start, end) = self.ivars().room.get();
        let fit = self.ivars().fit.borrow();
        let wanted = fit.as_ref().map(|fit| fit.page(end - start, side == Side::Right));
        drop(fit);
        if let Some(wanted) = wanted {
            self.scroll_to(wanted, true);
        }
    }

    fn scroll_to(&self, offset: f64, is_smooth: bool) {
        self.ivars().is_scrolled.set(true);
        self.ivars().offset.set(offset);
        self.arrange(is_smooth);
    }

    pub fn arrange(&self, is_smooth: bool) {
        let tabs = self.shown();
        let (start, middle) = self.free_place();
        let room = (self.bounds().size.width - start - theme::TAB_EDGE).max(0.0);
        self.ivars().room.set((start, start + room));
        let natural: Vec<f64> = tabs.iter().map(|tab| tab.natural_width()).collect();
        let current = tabs.iter().position(|tab| tab.is_current());
        let current = current.filter(|_| !self.ivars().is_scrolled.get());
        let fit = tabs::fit(
            &natural,
            room,
            theme::TAB_NARROWEST,
            theme::TAB_ARROW,
            current,
            self.ivars().offset.get(),
        );
        self.ivars().offset.set(fit.offset);
        let mut x = start - fit.offset;
        for (tab, &width) in tabs.iter().zip(&fit.widths) {
            let ivars = tab.ivars();
            let is_inside = |x: f64| x + width > start && x < start + room;
            let is_passing = is_smooth && ivars.is_placed.get() && is_inside(tab.frame().origin.x);
            tab.setHidden(!is_inside(x) && !is_passing && !ivars.is_dragged.get());
            ivars.middle.set(middle);
            ivars.goal.set(x);
            let size = NSSize::new(width, theme::TAB_BAR);
            if tab.frame().size != size {
                tab.setFrameSize(size);
            }
            let is_new = !ivars.is_placed.replace(true);
            if (is_new || !is_smooth) && !ivars.is_dragged.get() {
                tab.setFrameOrigin(NSPoint::new(x, 0.0));
            }
            tab.setNeedsDisplay(true);
            x += width;
        }
        *self.ivars().fit.borrow_mut() = Some(fit);
        if let Some(covers) = self.ivars().covers.get() {
            covers.setFrame(self.bounds());
            covers.setNeedsDisplay(true);
        }
        self.find_mouse();
        self.start();
    }

    fn can_glide(&self) -> bool {
        let is_calm = NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
        !is_calm && self.window().is_some_and(|window| window.isVisible())
    }

    fn start(&self) {
        if !self.can_glide() {
            self.glide(f64::MAX);
            return;
        }
        if self.ivars().link.borrow().is_some() || !self.needs_ticks(self.glide(0.0)) {
            return;
        }
        let now = NSProcessInfo::processInfo().systemUptime();
        self.ivars().ticked.set(now);
        let link: Retained<AnyObject> =
            unsafe { msg_send![self, displayLinkWithTarget: self, selector: sel!(tick:)] };
        let run_loop = NSRunLoop::currentRunLoop();
        let mode = unsafe { NSRunLoopCommonModes };
        let _: () = unsafe { msg_send![&*link, addToRunLoop: &*run_loop, forMode: mode] };
        *self.ivars().link.borrow_mut() = Some(link);
    }

    fn stop(&self) {
        if let Some(link) = self.ivars().link.take() {
            let _: () = unsafe { msg_send![&*link, invalidate] };
        }
    }

    fn glide(&self, time: f64) -> bool {
        let toward = |from: f64, to: f64| tabs::glide(from, to, time, theme::GLIDE_TIME);
        let (start, end) = self.ivars().room.get();
        let mut is_moving = false;
        for tab in self.shown() {
            let (x, goal) = (tab.frame().origin.x, tab.ivars().goal.get());
            if x != goal && !tab.ivars().is_dragged.get() {
                let next = toward(x, goal);
                tab.setFrameOrigin(NSPoint::new(next, 0.0));
                is_moving |= next != goal;
            }
            if tab.frame().origin.x == goal && !tab.ivars().is_dragged.get() {
                tab.setHidden(goal + tab.frame().size.width <= start || goal >= end);
            }
        }
        let mut pill = self.ivars().pill.get();
        let before = (pill.x, pill.width, pill.strength);
        pill.x = toward(pill.x, pill.goal_x);
        pill.width = toward(pill.width, pill.goal_width);
        pill.strength = toward(pill.strength * 100.0, pill.goal_strength * 100.0) / 100.0;
        self.ivars().pill.set(pill);
        if before != (pill.x, pill.width, pill.strength) {
            self.setNeedsDisplay(true);
        }
        is_moving || (pill.x, pill.width, pill.strength) != (pill.goal_x, pill.goal_width, pill.goal_strength)
    }

    fn find_mouse(&self) {
        let Some(window) = self.window() else {
            return;
        };
        let place = self.convertPoint_fromView(window.mouseLocationOutsideOfEventStream(), None);
        let (start, end) = self.ivars().room.get();
        let arrow = self.arrow_at(place);
        if let Some(covers) = self.ivars().covers.get()
            && covers.ivars().under.replace(arrow) != arrow
        {
            covers.setNeedsDisplay(true);
        }
        let is_inside = (0.0..self.bounds().size.height).contains(&place.y)
            && (start..end).contains(&place.x)
            && arrow.is_none();
        let tabs = self.shown();
        let under = tabs.iter().find(|tab| {
            let from_left = place.x - tab.ivars().goal.get();
            is_inside && !tab.isHidden() && (0.0..tab.frame().size.width).contains(&from_left)
        });
        self.hover(under.map(|tab| (&**tab, place.x - tab.ivars().goal.get())));
    }

    fn hover(&self, under: Option<(&TabView, f64)>) {
        let is_dragging = self.ivars().grab.get().is_some();
        let is_on_tab = under.is_some_and(|(tab, _)| !tab.ivars().is_alone.get());
        if let Some(window) = self.window() {
            let covers = self.ivars().covers.get();
            let is_on_arrow = covers.is_some_and(|covers| covers.ivars().under.get().is_some());
            window.setMovable(!is_on_tab && !is_on_arrow && !is_dragging);
        }
        let is_active = NSApplication::sharedApplication(self.mtm()).isActive();
        let under = under.filter(|_| is_active);
        for tab in self.shown() {
            let own = under.filter(|(under, _)| std::ptr::eq(*under, &*tab) && !is_dragging);
            let is_on_cross = own.is_some_and(|(_, x)| x >= tab.frame().size.width - theme::TAB_MARK);
            tab.hover(own.is_some(), is_on_cross);
        }
        let mut pill = self.ivars().pill.get();
        match under.filter(|(tab, _)| !is_dragging && !tab.ivars().is_alone.get()) {
            Some((tab, _)) => {
                (pill.goal_x, pill.goal_width) = (tab.ivars().goal.get(), tab.frame().size.width);
                pill.goal_strength = 1.0;
                if pill.strength == 0.0 {
                    (pill.x, pill.width) = (pill.goal_x, pill.goal_width);
                }
            }
            None => pill.goal_strength = 0.0,
        }
        self.ivars().pill.set(pill);
        self.start();
    }

    fn needs_ticks(&self, is_moving: bool) -> bool {
        is_moving || self.pushed_index().is_some()
    }

    fn pushed_index(&self) -> Option<usize> {
        let grab = self.ivars().grab.get()?;
        let direction = self.ivars().push.get().direction;
        let index = grab.index.checked_add_signed(direction)?;
        (direction != 0 && index < self.ivars().tabs.borrow().len()).then_some(index)
    }

    fn push_on(&self, now: f64) {
        let push = self.ivars().push.get();
        if now - push.since < theme::TAB_PUSH_TIME {
            return;
        }
        if let (Some(index), Some(grab)) = (self.pushed_index(), self.ivars().grab.get()) {
            self.ivars().push.set(Push { since: now, ..push });
            self.ivars().grab.set(Some(Grab { index, ..grab }));
            self.tell(TabEvent::Moved(grab.index, index));
        }
    }

    fn drag(&self, tab: &TabView, pressed: f64, mouse: f64) {
        let is_known = self.shown().iter().any(|known| std::ptr::eq(&**known, tab));
        if !is_known || self.ivars().grab.get().is_some() && !tab.ivars().is_dragged.get() {
            return;
        }
        if self.ivars().grab.get().is_none() {
            if (mouse - pressed).abs() < theme::TAB_PULL {
                return;
            }
            self.ivars().grab.set(Some(Grab {
                index: tab.ivars().index.get(),
                offset: pressed - tab.frame().origin.x,
            }));
            tab.ivars().is_dragged.set(true);
            self.addSubview(tab);
            self.raise_covers();
            self.hover(None);
        }
        let Some(grab) = self.ivars().grab.get() else {
            return;
        };
        let (start, end) = self.ivars().room.get();
        let width = tab.frame().size.width;
        let wanted = mouse - grab.offset;
        let x = wanted.clamp(start, (end - width).max(start));
        let direction = if wanted > x { 1 } else { -isize::from(wanted < x) };
        let push = self.ivars().push.get();
        if push.direction != direction {
            let since = NSProcessInfo::processInfo().systemUptime();
            self.ivars().push.set(Push { direction, since });
            self.start();
        }
        tab.setFrameOrigin(NSPoint::new(x, 0.0));
        tab.setNeedsDisplay(true);
        let middle = x + width / 2.0;
        let tabs = self.shown();
        let is_left = |other: &&Retained<TabView>| {
            let ivars = other.ivars();
            let half = other.frame().size.width / 2.0;
            !ivars.is_dragged.get() && ivars.goal.get() + half < middle
        };
        let index = tabs.iter().filter(is_left).count();
        if index != grab.index {
            self.ivars().grab.set(Some(Grab { index, ..grab }));
            self.tell(TabEvent::Moved(grab.index, index));
        }
    }

    fn drop_tab(&self) {
        self.ivars().push.take();
        if self.ivars().grab.take().is_none() {
            self.find_mouse();
            return;
        }
        for tab in self.shown() {
            tab.ivars().is_dragged.set(false);
            tab.setNeedsDisplay(true);
        }
        self.find_mouse();
        self.start();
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

pub struct CoverIvars {
    bar: Weak<TabBar>,
    under: Cell<Option<Side>>,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "MDVTabCovers"]
    #[ivars = CoverIvars]
    pub struct Covers;

    impl Covers {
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
            if let Some(bar) = self.ivars().bar.load() {
                for side in [Side::Left, Side::Right] {
                    if bar.has_more(side) {
                        self.draw_side(&bar, side);
                    }
                }
            }
        }
    }
);

impl Covers {
    fn new(bar: &TabBar) -> Retained<Self> {
        let this = Self::alloc(bar.mtm()).set_ivars(CoverIvars {
            bar: Weak::from(bar),
            under: Cell::new(None),
        });
        unsafe { msg_send![super(this), init] }
    }

    fn draw_side(&self, bar: &TabBar, side: Side) {
        let (start, end) = bar.ivars().room.get();
        let size = self.bounds().size;
        let page = NSColor::textBackgroundColor();
        let area = |from: f64, to: f64| {
            NSRect::new(
                NSPoint::new(from, 0.0),
                NSSize::new((to - from).max(0.0), size.height),
            )
        };
        let arrow = theme::TAB_ARROW;
        let (solid, fade, middle) = match side {
            Side::Left => (
                area(0.0, start + arrow * 0.6),
                area(start + arrow * 0.6, start + arrow * 1.6),
                start + arrow * 0.3,
            ),
            Side::Right => (
                area(end - arrow * 0.6, size.width),
                area(end - arrow * 1.6, end - arrow * 0.6),
                end - arrow * 0.3,
            ),
        };
        page.setFill();
        NSBezierPath::fillRect(solid);
        let clear = page.colorWithAlphaComponent(0.0);
        let (from, to) = if side == Side::Left {
            (&page, &clear)
        } else {
            (&clear, &page)
        };
        if let Some(fade_out) = NSGradient::initWithStartingColor_endingColor(NSGradient::alloc(), from, to) {
            fade_out.drawInRect_angle(fade, 0.0);
        }
        let ink = match self.ivars().under.get() == Some(side) {
            true => NSColor::labelColor(),
            false => NSColor::secondaryLabelColor(),
        };
        let half = theme::TAB_ARROW_SIZE;
        let tip = if side == Side::Left {
            -half / 2.0
        } else {
            half / 2.0
        };
        let y = bar.free_place().1;
        let path = NSBezierPath::bezierPath();
        path.setLineWidth(1.5);
        path.setLineCapStyle(NSLineCapStyle::Round);
        path.moveToPoint(NSPoint::new(middle - tip, y - half));
        path.lineToPoint(NSPoint::new(middle + tip, y));
        path.lineToPoint(NSPoint::new(middle - tip, y + half));
        ink.setStroke();
        path.stroke();
    }
}

pub struct TabIvars {
    bar: Weak<TabBar>,
    index: Cell<usize>,
    pressed: Cell<Option<f64>>,
    is_waiting: Cell<bool>,
    goal: Cell<f64>,
    is_placed: Cell<bool>,
    is_dragged: Cell<bool>,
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
            if is_closing {
                return;
            }
            if event.modifierFlags().contains(NSEventModifierFlags::Command) {
                self.tell(TabEvent::Beside);
                return;
            }
            if let Some(window) = self.window() {
                window.setMovable(false);
            }
            self.ivars().pressed.set(Some(self.mouse_in_bar(event)));
            let look = self.ivars().look.borrow();
            let is_shown = look.as_ref().is_some_and(|look| look.is_beside);
            drop(look);
            self.ivars().is_waiting.set(is_shown && event.clickCount() == 1);
            if event.clickCount() > 1 {
                self.tell(TabEvent::Kept);
            } else if !is_shown {
                self.tell(TabEvent::Chosen);
            }
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            if let (Some(pressed), Some(bar)) = (self.ivars().pressed.get(), self.ivars().bar.load()) {
                bar.drag(self, pressed, self.mouse_in_bar(event));
            }
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            self.ivars().pressed.set(None);
            let is_waiting = self.ivars().is_waiting.replace(false);
            let was_dragged = self.ivars().is_dragged.get();
            if let Some(bar) = self.ivars().bar.load() {
                bar.drop_tab();
            }
            if is_waiting && !was_dragged {
                self.tell(TabEvent::Chosen);
            }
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

        #[unsafe(method(accessibilityPerformPress))]
        fn press(&self) -> bool {
            self.tell(TabEvent::Chosen);
            true
        }
    }
);

impl TabView {
    fn new(bar: &TabBar) -> Retained<Self> {
        let this = Self::alloc(bar.mtm()).set_ivars(TabIvars {
            bar: Weak::from(bar),
            index: Cell::new(0),
            pressed: Cell::new(None),
            is_waiting: Cell::new(false),
            goal: Cell::new(0.0),
            is_placed: Cell::new(false),
            is_dragged: Cell::new(false),
            look: RefCell::default(),
            is_alone: Cell::new(true),
            is_hovered: Cell::new(false),
            is_closing: Cell::new(false),
            is_on_cross: Cell::new(false),
            middle: Cell::new(theme::TAB_BAR / 2.0),
        });
        let tab: Retained<Self> = unsafe { msg_send![super(this), init] };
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
        self.setToolTip(Some(&NSString::from_str(&specials::shown(&look.path))));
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
            bar.tell(event(self.ivars().index.get()));
        }
    }

    fn shows(&self, path: &str) -> bool {
        let look = self.ivars().look.borrow();
        look.as_ref().is_some_and(|look| look.path == path)
    }

    fn mouse_in_bar(&self, event: &NSEvent) -> f64 {
        let bar = self.ivars().bar.load();
        bar.map_or(0.0, |bar| {
            bar.convertPoint_fromView(event.locationInWindow(), None).x
        })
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

    fn natural_width(&self) -> f64 {
        let look = self.ivars().look.borrow();
        let Some(look) = look.as_ref() else {
            return 0.0;
        };
        let name = width_of(&look.label.name, &font(look.is_temporary));
        let folder = look.label.folder.as_ref().map_or(0.0, |folder| {
            width_of(folder, &font(false)) + theme::TAB_FOLDER_GAP
        });
        let lock = if look.is_reading { LOCK_ROOM } else { 0.0 };
        (theme::TAB_PADDING + name + folder + lock + theme::TAB_MARK).ceil()
    }

    fn draw_look(&self, look: &TabLook) {
        let is_active = self.window().is_some_and(|window| window.isMainWindow());
        let (strong, pale) = if is_active {
            (NSColor::labelColor(), NSColor::secondaryLabelColor())
        } else {
            (NSColor::secondaryLabelColor(), NSColor::tertiaryLabelColor())
        };
        let beside = strong.colorWithAlphaComponent(strong.alphaComponent() * theme::TAB_BESIDE_ALPHA);
        let brightest = colors::brightest();
        let color = match (look.is_current, look.is_beside) {
            (true, _) if is_active => &brightest,
            (true, _) => &strong,
            (_, true) => &beside,
            _ => &pale,
        };
        let ivars = self.ivars();
        if ivars.is_dragged.get() {
            let width = self.bounds().size.width;
            for ink in [NSColor::textBackgroundColor(), colors::chosen()] {
                ink.setFill();
                rounded(0.0, ivars.middle.get(), width).fill();
            }
        } else {
            if ivars.index.get() > 0 {
                self.draw_rule();
            }
            if (look.is_current || look.is_beside) && !ivars.is_alone.get() {
                let ink = colors::shown(look.is_current);
                let share = if is_active { 1.0 } else { theme::TAB_RESTING_SHARE };
                ink.colorWithAlphaComponent(ink.alphaComponent() * share)
                    .setFill();
                rounded(0.0, ivars.middle.get(), self.bounds().size.width).fill();
            }
        }
        let end = self.bounds().size.width - theme::TAB_MARK;
        let name_font = font(look.is_temporary);
        let folder_font = font(false);
        let lock = if look.is_reading { LOCK_ROOM } else { 0.0 };
        let text_limit = end - lock;
        let room = text_limit - theme::TAB_PADDING;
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
            let width = width_of(folder, &folder_font).min(text_limit - x);
            if width > theme::TAB_FOLDER_NARROWEST {
                self.draw_text(folder, &folder_font, &NSColor::tertiaryLabelColor(), x, width);
                text_end = x + width;
            }
        }
        if look.is_reading {
            self.draw_lock(text_end + theme::TAB_LOCK_GAP, &pale);
            text_end += lock;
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

    fn draw_lock(&self, x: f64, color: &NSColor) {
        let middle = self.ivars().middle.get();
        let (width, height) = (theme::TAB_LOCK - 2.0, 5.5);
        color.set();
        let body = NSRect::new(NSPoint::new(x, middle - 0.5), NSSize::new(width, height));
        NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(body, 1.0, 1.0).fill();
        let arch = NSBezierPath::bezierPath();
        arch.setLineWidth(1.0);
        let (left, right) = (x + 1.5, x + width - 1.5);
        arch.moveToPoint(NSPoint::new(left, middle));
        arch.lineToPoint(NSPoint::new(left, middle - 2.5));
        arch.curveToPoint_controlPoint1_controlPoint2(
            NSPoint::new(right, middle - 2.5),
            NSPoint::new(left, middle - 5.0),
            NSPoint::new(right, middle - 5.0),
        );
        arch.lineToPoint(NSPoint::new(right, middle));
        arch.stroke();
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

fn rounded(x: f64, middle: f64, width: f64) -> Retained<NSBezierPath> {
    let height = theme::TAB_HOVER_HEIGHT;
    let place = NSRect::new(
        NSPoint::new(x + theme::TAB_HOVER_INSET, middle - height / 2.0),
        NSSize::new((width - theme::TAB_HOVER_INSET * 2.0).max(0.0), height),
    );
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(place, theme::ROW_RADIUS, theme::ROW_RADIUS)
}

const LOCK_ROOM: f64 = theme::TAB_LOCK_GAP + theme::TAB_LOCK;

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
