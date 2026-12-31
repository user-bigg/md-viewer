use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::HashMap,
    path::PathBuf,
    ptr::{self, NonNull},
    rc::Rc,
    time::{Duration, Instant},
};

use block2::RcBlock;
use objc2::{rc::Retained, runtime::AnyObject};
use objc2_app_kit::{
    NSEvent, NSEventMask, NSEventModifierFlags, NSScrollView, NSTextInputClient, NSTextView, NSView,
};

use super::{Files, Tab, compare::Comparison};
use crate::{
    core::{
        changes::{self, Change},
        formats::Format,
        git::{self, Version},
        specials,
    },
    ui::{
        background,
        editor::{Editor, Mark},
        strip::{self, Caption, Choice, Strip},
        theme,
    },
};

const PATIENCE: Duration = Duration::from_secs(5);
const ESCAPE: u16 = 53;
const LEFT: u16 = 123;
const RIGHT: u16 = 124;
const DOWN: u16 = 125;
const UP: u16 = 126;
const RETURN: u16 = 36;
const ENTER: u16 = 76;

pub(super) struct Request {
    path: PathBuf,
    time: Instant,
}

pub(super) struct Past {
    pub(super) tab: Rc<Tab>,
    path: PathBuf,
    versions: Vec<Version>,
    has_now: Cell<bool>,
    pub(super) index: Cell<usize>,
    shown: Cell<usize>,
    texts: RefCell<HashMap<usize, Option<Rc<str>>>>,
    pub(super) page: (Retained<Editor>, Retained<NSScrollView>),
    pub(super) strip: Retained<Strip>,
    pub(super) comparison: RefCell<Option<Rc<Comparison>>>,
    pub(super) chosen: Cell<Option<usize>>,
    pub(super) is_following: Cell<bool>,
    pub(super) is_reading: Cell<bool>,
    keys: OnceCell<Retained<AnyObject>>,
}

impl Drop for Past {
    fn drop(&mut self) {
        if let Some(keys) = self.keys.get() {
            unsafe { NSEvent::removeMonitor(keys) };
        }
    }
}

impl Past {
    fn count(&self) -> usize {
        self.versions.len() + usize::from(self.has_now.get())
    }

    fn last(&self) -> usize {
        self.count() - 1
    }

    pub(super) fn is_shown(&self) -> bool {
        !self.is_now() && self.shown.get() == self.index.get()
    }

    pub(super) fn is_lost(&self) -> bool {
        matches!(self.texts.borrow().get(&self.index.get()), Some(None))
    }

    pub(super) fn notice_edits(&self, now: &str) {
        let last = self
            .texts
            .borrow()
            .get(&(self.versions.len() - 1))
            .cloned()
            .flatten();
        if last.is_some_and(|last| !git::is_same_text(&last, now)) {
            self.has_now.set(true);
        }
    }

    pub(super) fn is_now(&self) -> bool {
        self.index.get() == self.last()
    }

    fn caption(&self) -> Caption {
        let is_lost = self.is_lost();
        match self.versions.get(self.index.get()) {
            Some(version) if is_lost => Caption {
                date: strip::date(version.time, false),
                title: "This version cannot be read on this Mac".to_owned(),
                message: version.message.clone(),
            },
            Some(version) => Caption {
                date: strip::date(version.time, false),
                title: specials::shown(version.title()),
                message: version.message.clone(),
            },
            None => Caption {
                date: "Now".to_owned(),
                title: "Changes not in git yet".to_owned(),
                message: "Changes not in git yet".to_owned(),
            },
        }
    }

    fn front(&self) -> &Retained<Editor> {
        match self.shown.get() == self.last() {
            true => &self.tab.editor,
            false => &self.page.0,
        }
    }
}

fn plain(text: &str) -> Rc<str> {
    Rc::from(text.strip_prefix('\u{feff}').unwrap_or(text))
}

impl Files {
    pub(super) fn past(&self) -> Option<Rc<Past>> {
        self.past.borrow().clone()
    }

    pub(super) fn is_past(&self, past: &Rc<Past>) -> bool {
        self.past().is_some_and(|now| Rc::ptr_eq(&now, past))
    }

    pub fn is_in_past(&self) -> bool {
        self.past().is_some_and(|past| !past.is_now())
    }

    pub fn front_editor(&self) -> Option<Retained<Editor>> {
        match self.past() {
            Some(past) if self.is_comparing() && self.is_focused(&past.tab.scroll) => {
                Some(past.tab.editor.clone())
            }
            Some(past) => Some(past.front().clone()),
            None => self.editor(),
        }
    }

    pub fn past_caption(&self) -> Option<Caption> {
        Some(self.past()?.strip.caption())
    }

    pub(super) fn past_date(&self, tab: &Rc<Tab>) -> Option<String> {
        let past = self
            .past()
            .filter(|past| Rc::ptr_eq(&past.tab, tab) && !past.is_now())?;
        Some(strip::date(past.versions[past.index.get()].time, true))
    }

    pub fn step_version(&self, is_older: bool) {
        self.wants_pair.set(false);
        self.walk(is_older);
    }

    pub(super) fn walk(&self, is_older: bool) {
        match self.past() {
            Some(past) => {
                let index = past.index.get();
                let next = if is_older {
                    index.saturating_sub(1)
                } else {
                    (index + 1).min(past.last())
                };
                if next != index {
                    self.go_to_version(next);
                }
            }
            None if is_older => self.read_past(),
            None => {}
        }
    }

    fn read_past(&self) {
        let tab = self
            .current()
            .filter(|tab| !tab.is_new.get() && !tab.is_exhibit());
        let Some(tab) = tab else {
            return;
        };
        let path = tab.path();
        let asked = self.asked_past.borrow().clone();
        if asked.is_some_and(|asked| asked.path == path && asked.time.elapsed() < PATIENCE) {
            return;
        }
        let request = Rc::new(Request {
            path: path.clone(),
            time: Instant::now(),
        });
        *self.asked_past.borrow_mut() = Some(request.clone());
        let mark = tab.editor.text_mark();
        let wanted = path.clone();
        let job = move || {
            let versions = git::versions(&wanted);
            let last = versions.last().and_then(|version| git::text(&wanted, version));
            (versions, last)
        };
        let this = self.this.clone();
        background::run(self.mtm, job, move |(versions, last)| {
            let Some(files) = this.upgrade() else {
                return;
            };
            let asked = files.asked_past.borrow().clone();
            if !asked.is_some_and(|asked| Rc::ptr_eq(&asked, &request)) {
                return;
            }
            files.asked_past.take();
            let is_same = files.is_current(&tab) && tab.path() == path && tab.editor.text_mark() == mark;
            if let Some(last) = last.filter(|_| is_same) {
                files.open_past(tab, path, versions, &last);
            }
        });
    }

    fn open_past(&self, tab: Rc<Tab>, path: PathBuf, versions: Vec<Version>, last: &str) {
        self.end_preview(false);
        let this = self.this.clone();
        let strip = Strip::new(self.mtm, move |choice| {
            let Some(files) = this.upgrade() else {
                return;
            };
            match choice {
                Choice::Version(index) => files.go_to_version(index),
                Choice::Aside => files.press_aside(),
            }
        });
        let has_now = !git::is_same_text(last, &tab.editor.source());
        let count = versions.len() + usize::from(has_now);
        let texts = HashMap::from([(versions.len() - 1, Some(plain(last)))]);
        let past = Rc::new(Past {
            tab,
            path,
            versions,
            has_now: Cell::new(has_now),
            index: Cell::new(count - 1),
            shown: Cell::new(count - 1),
            texts: RefCell::new(texts),
            page: self.new_page(),
            strip,
            comparison: RefCell::default(),
            chosen: Cell::new(None),
            is_following: Cell::new(false),
            is_reading: Cell::new(false),
            keys: OnceCell::new(),
        });
        *self.past.borrow_mut() = Some(past.clone());
        self.watch_keys(&past);
        self.stage.set_strip(Some(&past.strip));
        self.go_to_version(past.last().saturating_sub(1));
    }

    fn watch_keys(&self, past: &Past) {
        let this = self.this.clone();
        let watch = RcBlock::new(move |event: NonNull<NSEvent>| {
            let is_taken = this
                .upgrade()
                .is_some_and(|files| files.take_past_key(unsafe { event.as_ref() }));
            if is_taken { ptr::null_mut() } else { event.as_ptr() }
        });
        let keys =
            unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &watch) };
        if let Some(keys) = keys {
            let _ = past.keys.set(keys);
        }
    }

    pub fn take_past_key(&self, event: &NSEvent) -> bool {
        let Some(past) = self
            .past()
            .filter(|_| event.windowNumber() == self.window.windowNumber())
        else {
            return false;
        };
        let modifiers = NSEventModifierFlags::Command
            | NSEventModifierFlags::Control
            | NSEventModifierFlags::Option
            | NSEventModifierFlags::Shift;
        if event.modifierFlags().intersects(modifiers) {
            return false;
        }
        let focus = self.window.firstResponder();
        let view = focus.and_then(|focus| focus.downcast::<NSView>().ok());
        let is = |known: &NSView| view.as_ref().is_some_and(|view| ptr::eq(&**view, known));
        let is_on_page = [&past.page.0, &past.tab.editor]
            .into_iter()
            .any(|editor| is(editor))
            || [&past.page.1, &past.tab.scroll]
                .into_iter()
                .any(|scroll| is(scroll));
        let is_field = |view: &Retained<NSView>| view.downcast_ref::<NSTextView>().is_some();
        let is_in_field = !is_on_page && view.as_ref().is_some_and(is_field);
        let is_composing = past.tab.editor.hasMarkedText();
        if is_in_field || is_composing || !is_on_page && event.keyCode() != ESCAPE {
            return false;
        }
        let is_comparing = self.is_comparing();
        if is_comparing && self.is_focused(&past.tab.scroll) && event.keyCode() != ESCAPE {
            return false;
        }
        match event.keyCode() {
            ESCAPE => self.end_past(),
            RETURN | ENTER if !past.is_now() => self.toggle_comparison(),
            UP | DOWN if is_comparing => self.step_change(event.keyCode() == UP),
            LEFT if !past.is_now() => self.step_version(true),
            RIGHT if !past.is_now() => self.step_version(false),
            _ => {
                if past.is_now() {
                    self.end_past();
                }
                return false;
            }
        }
        true
    }

    fn go_to_version(&self, index: usize) {
        let Some(past) = self.past() else {
            return;
        };
        past.index.set(index);
        self.show_strip(&past);
        self.show_state();
        let wanted: Vec<usize> = (index.saturating_sub(1)..=index)
            .filter(|index| *index < past.versions.len() && !past.texts.borrow().contains_key(index))
            .collect();
        if wanted.is_empty() {
            self.show_version(&past);
            return;
        }
        let path = past.path.clone();
        let versions: Vec<Version> = wanted.iter().map(|index| past.versions[*index].clone()).collect();
        let job = move || -> Vec<Option<String>> {
            versions.iter().map(|version| git::text(&path, version)).collect()
        };
        let this = self.this.clone();
        let weak = Rc::downgrade(&past);
        background::run(self.mtm, job, move |texts| {
            let (Some(files), Some(past)) = (this.upgrade(), weak.upgrade()) else {
                return;
            };
            for (index, text) in wanted.into_iter().zip(texts) {
                past.texts.borrow_mut().insert(index, text.as_deref().map(plain));
            }
            if files.is_past(&past) && past.index.get() == index {
                files.show_version(&past);
            }
        });
    }

    pub(super) fn show_strip(&self, past: &Past) {
        let look = (past.count(), past.index.get(), past.caption());
        past.strip.show(look, self.aside(past), past.front());
    }

    pub(super) fn text_of(past: &Past, index: usize) -> Option<Rc<str>> {
        match past.texts.borrow().get(&index) {
            Some(text) if index != past.last() => text.clone(),
            _ => Some(plain(&past.tab.editor.source())),
        }
    }

    pub(super) fn show_version(&self, past: &Rc<Past>) {
        let index = past.index.get();
        let known = Self::text_of(past, index);
        let is_known = known.is_some();
        let text = known.unwrap_or_else(|| Rc::from(""));
        let previous = index.checked_sub(1).filter(|_| is_known);
        let previous = previous.and_then(|index| Self::text_of(past, index));
        let found = previous.map_or_else(Vec::new, |previous| changes::changes(&previous, &text));
        let marks = marks(&text, &found);
        if past.is_now() {
            self.stop_comparing(past);
            self.wants_pair.set(false);
            past.shown.set(index);
            past.page.0.set_marks(Vec::new());
            past.tab.editor.set_marks(marks);
            past.tab.editor.make_room_below(theme::STRIP_HEIGHT);
            self.stage.cover(None);
            self.focus_page();
            self.show_strip(past);
            return;
        }
        let before = past.front().clone();
        let old = Self::text_of(past, past.shown.get()).unwrap_or_else(|| Rc::from(""));
        let top = line_at(&old, before.first_shown());
        let line = changes::moved(top, &changes::changes(&old, &text));
        let (editor, scroll) = &past.page;
        let is_comparing = self.is_comparing();
        if !is_comparing {
            past.tab.editor.finish_input();
            self.stage.cover_current(scroll);
        }
        self.fit_editor(editor);
        let was_following = past.is_following.replace(true);
        editor.set_format(Format::of(&past.path));
        editor.load(&text, &super::folder_of(&past.path));
        editor.set_reading(true);
        editor.make_room_below(theme::STRIP_HEIGHT);
        past.shown.set(index);
        if is_comparing {
            self.compare(past);
            self.align(past, false);
            past.is_following.set(was_following);
            self.show_strip(past);
            return;
        }
        past.is_following.set(was_following);
        editor.bring(start_of(&text, line), 0.0);
        editor.set_marks(marks.clone());
        let shown = editor.shown_range().unwrap_or_default();
        let is_shown = |mark: &Mark| mark.range.start < shown.end() && mark.range.end >= shown.location;
        if !marks.iter().any(is_shown) {
            let distance = |mark: &&Mark| mark.range.start.abs_diff(shown.location);
            if let Some(nearest) = marks.iter().min_by_key(distance) {
                editor.bring(nearest.range.start, theme::PAST_PLACE);
            }
        }
        self.window.makeFirstResponder(Some(scroll));
        self.show_strip(past);
        if self.wants_pair.take() {
            self.toggle_comparison();
        }
    }

    pub(super) fn fit_past(&self) {
        if let Some(past) = self.past().filter(|past| past.shown.get() != past.last()) {
            self.fit_editor(&past.page.0);
            self.align(&past, true);
            self.show_strip(&past);
        }
    }

    pub(super) fn past_page(&self) -> Option<Retained<NSScrollView>> {
        let past = self.past().filter(|past| past.shown.get() != past.last())?;
        Some(past.page.1.clone())
    }

    pub fn end_past(&self) {
        self.asked_past.take();
        let Some(past) = self.past.take() else {
            return;
        };
        self.stop_comparing(&past);
        past.tab.editor.set_marks(Vec::new());
        past.tab.editor.make_room_below(0.0);
        self.stage.set_strip(None);
        if past.shown.get() != past.last() {
            let focus = self.window.firstResponder();
            let view = focus.and_then(|focus| focus.downcast::<NSView>().ok());
            let is_here = view.is_some_and(|view| view.isDescendantOf(&past.page.1));
            self.stage.cover(None);
            if is_here {
                self.focus_page();
            }
        }
        self.show_state();
    }

    pub(super) fn end_past_now(&self) {
        self.asked_past.take();
        if self.past().is_some_and(|past| past.is_now()) {
            self.end_past();
        }
    }
}

pub(super) fn line_in(starts: &[usize], place: usize) -> usize {
    starts.partition_point(|start| *start <= place).saturating_sub(1)
}

fn line_at(text: &str, place: usize) -> usize {
    line_in(&changes::starts(text), place)
}

fn start_of(text: &str, line: usize) -> usize {
    let starts = changes::starts(text);
    starts.get(line).or(starts.last()).copied().unwrap_or(0)
}

pub(super) fn marks(text: &str, changes: &[Change]) -> Vec<Mark> {
    let starts = changes::starts(text);
    let at = |line: usize| starts[line.min(starts.len() - 1)];
    changes
        .iter()
        .map(|change| Mark {
            range: at(change.new.start)..at(change.new.end),
            is_gone: change.new.is_empty(),
        })
        .collect()
}
