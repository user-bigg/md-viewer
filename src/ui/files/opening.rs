use std::{
    cell::{Cell, RefCell},
    io,
    path::{Path, PathBuf},
    rc::Rc,
};

use objc2::rc::Retained;
use objc2_app_kit::{NSScrollView, NSTextFinderBarContainer, NSTextInputClient};
use objc2_foundation::{NSPoint, NSRect};

use super::{
    Closed, Draft, Files, SettingsPage, Tab, Text,
    disk::{disk_state, read_page, stamp},
    folder_of,
};
use crate::{
    core::{
        files::{self, fingerprint},
        formats::Format,
    },
    ui::{editor::Editor, exhibit::ExhibitView},
};

impl Files {
    pub fn can_open(&self, path: &Path) -> bool {
        path.exists() || self.tab_of(path).is_some()
    }

    pub fn browse(&self, path: &Path) -> bool {
        if !self.can_open(path) {
            self.error(
                "Cannot open",
                path,
                &io::Error::other("the file no longer exists"),
            );
            return false;
        }
        self.open_text(path, true)
    }

    pub fn open(&self, path: &Path) -> bool {
        self.open_text(path, false)
    }

    pub fn keep(&self, path: &Path) {
        if let Some(tab) = self.tab_of(path) {
            tab.is_temporary.set(false);
            self.show_state();
        } else if self.browse(path) {
            self.open(path);
        }
    }

    pub fn open_dropped(&self, paths: &[PathBuf]) {
        for path in paths {
            self.open(path);
        }
    }

    pub(super) fn open_text(&self, path: &Path, is_temporary: bool) -> bool {
        if let Some(tab) = self.tab_of(path) {
            if !is_temporary {
                tab.is_temporary.set(false);
            }
            self.activate(&tab);
            return true;
        }
        let text = match self.settings_page(path) {
            Some(SettingsPage { text, keeps_copy }) => Text {
                source: text,
                is_on_disk: path.exists(),
                draft: Some(Draft {
                    disk: disk_state(path),
                    keeps_copy,
                }),
                exhibit: None,
            },
            None => match read_page(path) {
                Ok(text) => text,
                Err(error) => {
                    self.error("Cannot open", path, &error);
                    return false;
                }
            },
        };
        let path = files::real_path(path);
        self.find_lost();
        let is_settings = self.is_settings(&path);
        let is_blank = |tab: &Tab| !is_settings && tab.is_new.get() && tab.is_temporary.get();
        let replaced = self.all().into_iter().find(|tab| {
            (is_temporary && tab.is_temporary.get() && !tab.is_new.get() || is_blank(tab))
                && !tab.editor.hasMarkedText()
                && !tab.is_edited()
        });
        if let Some(tab) = &replaced {
            self.leave(tab);
        }
        self.add(path, &text, replaced.as_ref(), is_temporary);
        true
    }

    fn add(&self, path: PathBuf, text: &Text, replaced: Option<&Rc<Tab>>, is_temporary: bool) -> Rc<Tab> {
        let (editor, scroll) = match replaced {
            Some(tab) => (tab.editor.clone(), tab.scroll.clone()),
            None => self.new_page(),
        };
        let place = self.places.borrow_mut().remove(&path);
        let is_form = self.is_settings(&path);
        if let Some(view) = replaced.and_then(|tab| tab.exhibit.take()) {
            view.removeFromSuperview();
        }
        let tab = Rc::new(Tab {
            is_document: Cell::new(Format::of(&path) == Format::Markdown),
            path: RefCell::new(path),
            editor,
            scroll,
            seen: Cell::new(fingerprint(&text.source)),
            is_on_disk: Cell::new(text.is_on_disk),
            draft: Cell::new(text.draft),
            keeps_undo: Cell::new(false),
            is_temporary: Cell::new(is_temporary),
            is_new: Cell::new(false),
            is_settings: Cell::new(is_form),
            exhibit: RefCell::default(),
            stamp: Cell::new(0),
        });
        {
            let mut tabs = self.tabs.borrow_mut();
            tabs.retain(|tab| !replaced.is_some_and(|replaced| Rc::ptr_eq(tab, replaced)));
            tabs.push(tab.clone());
        }
        if !self.keeps_group.get() {
            self.group.borrow_mut().clear();
        }
        self.group.borrow_mut().push(tab.clone());
        self.mount(&tab);
        self.fill(&tab, text);
        tab.editor.set_form(is_form);
        if let Some(place) = place.filter(|_| !tab.is_exhibit()) {
            tab.editor.go_to(&place);
        }
        self.settle();
        tab
    }

    pub(super) fn fill(&self, tab: &Tab, text: &Text) {
        if let Some(view) = tab.exhibit.take() {
            view.removeFromSuperview();
        }
        let path = tab.path();
        tab.stamp.set(stamp(&path));
        tab.keeps_undo.set(false);
        tab.seen.set(fingerprint(&text.source));
        tab.is_on_disk.set(text.is_on_disk);
        tab.draft.set(text.draft);
        let exhibit = text.exhibit.clone().map(|exhibit| {
            let editor = tab.editor.clone();
            let view = ExhibitView::new(self.mtm, exhibit, move || editor.tell_press());
            view.setFrame(tab.scroll.bounds());
            tab.scroll.setFindBarVisible(false);
            tab.scroll.addSubview(&view);
            view
        });
        tab.editor.set_covered(exhibit.is_some());
        *tab.exhibit.borrow_mut() = exhibit;
        tab.editor.set_format(Format::of(&path));
        tab.editor.load(&text.source, &folder_of(&path));
    }

    pub(super) fn new_page(&self) -> (Retained<Editor>, Retained<NSScrollView>) {
        let frame = NSRect::new(NSPoint::ZERO, self.stage.page_frame().size);
        let editor = Editor::new(self.mtm, frame);
        let scroll = editor.in_scroll_view(self.mtm, frame);
        let this = self.this.clone();
        editor.on_edited(move || {
            if let Some(files) = this.upgrade() {
                files.follow_edits();
            }
        });
        let this = self.this.clone();
        editor.on_press(move |editor| {
            if let Some(files) = this.upgrade() {
                files.follow_press(editor);
            }
        });
        let this = self.this.clone();
        editor.on_files(move |paths| {
            if let Some(files) = this.upgrade() {
                files.open_dropped(&paths);
            }
        });
        let this = self.this.clone();
        editor.on_link(move |target| {
            if let Some(files) = this.upgrade() {
                files.open_link(target);
            }
        });
        let this = self.this.clone();
        editor.on_form(move |event| this.upgrade()?.on_form.get()?(event));
        let this = self.this.clone();
        editor.on_column_change(move |width| {
            if let Some(files) = this.upgrade() {
                files.column.set(width);
                files.fit_look();
                if let Some(call) = files.on_column.get() {
                    call(width);
                }
            }
        });
        (editor, scroll)
    }

    pub fn open_blank(&self, folder: Option<PathBuf>) {
        self.open_new_in(folder);
        if let Some(tab) = self.current() {
            tab.is_temporary.set(true);
            self.show_state();
        }
    }

    pub fn open_new(&self) {
        let blank = self
            .current()
            .filter(|tab| tab.is_new.get() && tab.is_temporary.get());
        if let Some(tab) = blank.filter(|tab| !tab.is_edited()) {
            tab.is_temporary.set(false);
            self.show_state();
            return;
        }
        self.open_new_in(self.work_folder());
    }

    fn open_new_in(&self, folder: Option<PathBuf>) {
        let folder = folder.or_else(std::env::home_dir).unwrap_or_default();
        let path = (1..)
            .map(|number| match number {
                1 => folder.join("untitled.md"),
                _ => folder.join(format!("untitled {number}.md")),
            })
            .find(|path| !path.exists() && !self.all().iter().any(|tab| *tab.path.borrow() == *path));
        let Some(path) = path else {
            return;
        };
        let text = Text {
            source: String::new(),
            is_on_disk: false,
            draft: None,
            exhibit: None,
        };
        let tab = self.add(path, &text, None, false);
        tab.is_new.set(true);
        tab.editor.setEditable(true);
        self.show_state();
        self.focus_page();
    }

    fn leave(&self, tab: &Tab) {
        if !tab.is_new.get() {
            self.places.borrow_mut().insert(tab.path(), tab.editor.place());
        }
    }

    pub fn close_tab(&self, index: usize) -> bool {
        let tab = self.tabs.borrow().get(index).cloned();
        tab.is_some_and(|tab| self.close(&tab))
    }

    pub fn close_current(&self) -> bool {
        self.current().is_some_and(|tab| self.close(&tab))
    }

    pub fn close_settings(&self) {
        let is_settings = |tab: &Rc<Tab>| tab.is_settings.get();
        let tab = self.all().into_iter().find(is_settings);
        if let Some(tab) = tab {
            self.close(&tab);
        }
    }

    fn close(&self, tab: &Rc<Tab>) -> bool {
        self.end_past();
        self.end_preview(false);
        tab.editor.finish_input();
        self.find_lost();
        let (before, group) = (self.current(), self.group.borrow().clone());
        if tab.is_edited() && self.is_beside(tab) {
            self.go(tab);
        } else if tab.is_edited() {
            self.activate(tab);
        }
        let may_close = !tab.is_edited() || self.may_lose(tab);
        if let Some(before) = before.filter(|before| !Rc::ptr_eq(before, tab)) {
            *self.group.borrow_mut() = group;
            self.go(&before);
        }
        if !may_close {
            return false;
        }
        let index = self.all().iter().position(|known| Rc::ptr_eq(known, tab));
        let Some(index) = index else {
            return true;
        };
        self.leave(tab);
        self.tabs.borrow_mut().remove(index);
        if !tab.is_new.get() {
            let path = tab.path();
            let mut closed = self.closed.borrow_mut();
            closed.retain(|known| known.path != path);
            closed.push(Closed { path, index });
        }
        self.group.borrow_mut().retain(|known| !Rc::ptr_eq(known, tab));
        if !self.is_current(tab) {
            self.show_pages();
            self.watch_current();
            self.show_state();
            return true;
        }
        let neighbors = self.beside();
        if let Some(next) = self.most_recent(&neighbors) {
            self.go(&next);
        } else if let Some(next) = self.most_recent(&self.all()) {
            self.activate(&next);
        } else {
            self.current.take();
            self.watch.take();
        }
        true
    }

    pub fn reopen(&self) {
        loop {
            let Some(closed) = self.closed.borrow_mut().pop() else {
                return;
            };
            if self.tab_of(&closed.path).is_some() || !closed.path.is_file() {
                continue;
            }
            if self.open(&closed.path)
                && let Some(tab) = self.current()
            {
                let mut tabs = self.tabs.borrow_mut();
                tabs.retain(|known| !Rc::ptr_eq(known, &tab));
                let index = closed.index.min(tabs.len());
                tabs.insert(index, tab);
            }
            self.show_state();
            return;
        }
    }
}
