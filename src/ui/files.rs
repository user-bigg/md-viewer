use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::HashMap,
    fs,
    io::{self, Read, Write},
    ops::Range,
    path::{Path, PathBuf},
    rc::{Rc, Weak},
};

use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{
    NSResponder, NSScrollView, NSTextFinderBarContainer, NSTextInputClient, NSView, NSWindow,
};
use objc2_foundation::{NSPoint, NSRect, NSString};

use super::{
    editor::{Editor, FormEvent, Place},
    exhibit::{Exhibit, ExhibitView},
    stage::Stage,
    tabs::{TabBar, TabEvent, TabLook},
    theme,
};
use crate::core::{
    files::{self, fingerprint},
    formats::{self, Format},
    links, specials,
    tabs::{self, Label, Trail},
    volumes,
    watch::Watch,
};

mod past;

const LARGEST_PREVIEW: u64 = 1 << 17;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsaved {
    Save,
    Discard,
    Cancel,
}

pub trait Ask {
    fn about_unsaved(&self, name: &str) -> Unsaved;
    fn whether_to_reload(&self, name: &str) -> bool;
    fn whether_to_overwrite(&self, name: &str) -> bool;
    fn where_to_save(&self, usual: &Path) -> Option<PathBuf>;
    fn show_error(&self, title: &str, reason: &str);
}

struct Tab {
    path: RefCell<PathBuf>,
    editor: Retained<Editor>,
    scroll: Retained<NSScrollView>,
    seen: Cell<u64>,
    is_on_disk: Cell<bool>,
    draft: Cell<Option<Draft>>,
    is_temporary: Cell<bool>,
    is_new: Cell<bool>,
    is_settings: Cell<bool>,
    is_document: bool,
    exhibit: RefCell<Option<Retained<ExhibitView>>>,
    stamp: Cell<u64>,
}

impl Tab {
    fn path(&self) -> PathBuf {
        self.path.borrow().clone()
    }

    fn is(&self, path: &Path) -> bool {
        !self.is_new.get() && files::same_file(&self.path.borrow(), path)
    }

    fn name(&self) -> String {
        let path = self.path.borrow();
        match self.is_new.get() {
            true => specials::shown_short(&tabs::short_name(&path)),
            false => name_of(&path),
        }
    }

    fn differs(&self, mark: u64) -> bool {
        mark != if self.is_on_disk.get() || self.draft.get().is_some() {
            self.seen.get()
        } else {
            fingerprint("")
        }
    }

    fn is_exhibit(&self) -> bool {
        self.exhibit.borrow().is_some()
    }

    fn is_edited(&self) -> bool {
        !self.is_exhibit() && self.differs(self.editor.text_mark())
    }

    fn see(&self, mark: u64) {
        self.seen.set(mark);
        self.is_on_disk.set(true);
        self.draft.set(None);
    }
}

#[derive(Clone, Copy)]
struct Draft {
    disk: u64,
    keeps_copy: bool,
}

struct Text {
    source: String,
    is_on_disk: bool,
    draft: Option<Draft>,
    exhibit: Option<Exhibit>,
}

struct Preview {
    path: PathBuf,
    tab: Option<(Rc<Tab>, Place)>,
}

struct Closed {
    path: PathBuf,
    index: usize,
}

pub struct SettingsPage {
    pub text: String,
    pub keeps_copy: bool,
}

type SettingsSource = Box<dyn Fn() -> Option<SettingsPage>>;
type FormHandler = Box<dyn Fn(FormEvent) -> Option<String>>;

pub struct Files {
    this: Weak<Files>,
    mtm: MainThreadMarker,
    window: Retained<NSWindow>,
    stage: Retained<Stage>,
    ask: Box<dyn Ask>,
    tabs: RefCell<Vec<Rc<Tab>>>,
    current: RefCell<Option<Rc<Tab>>>,
    group: RefCell<Vec<Rc<Tab>>>,
    places: RefCell<HashMap<PathBuf, Place>>,
    closed: RefCell<Vec<Closed>>,
    trail: RefCell<Trail<Place>>,
    preview: RefCell<Option<Preview>>,
    preview_page: RefCell<Option<(Retained<Editor>, Retained<NSScrollView>)>>,
    watch: RefCell<Vec<Watch>>,
    is_asking: Cell<bool>,
    past: RefCell<Option<Rc<past::Past>>>,
    asked_past: RefCell<Option<Rc<past::Request>>>,
    keeps_group: Cell<bool>,
    zoom: Cell<f64>,
    column: Cell<f64>,
    on_disk_change: fn(),
    on_change: OnceCell<Box<dyn Fn()>>,
    on_form: OnceCell<FormHandler>,
    settings_page: OnceCell<SettingsSource>,
    on_column: OnceCell<Box<dyn Fn(f64)>>,
    recent: RefCell<Vec<PathBuf>>,
    settings: OnceCell<PathBuf>,
}

impl Files {
    pub fn new(
        mtm: MainThreadMarker,
        window: Retained<NSWindow>,
        ask: Box<dyn Ask>,
        on_disk_change: fn(),
    ) -> Rc<Self> {
        let frame = NSRect::new(NSPoint::ZERO, window.frame().size);
        let files = Rc::new_cyclic(|this: &Weak<Self>| Self {
            this: this.clone(),
            mtm,
            window,
            stage: Stage::new(mtm, frame),
            ask,
            tabs: RefCell::default(),
            current: RefCell::default(),
            group: RefCell::default(),
            places: RefCell::default(),
            closed: RefCell::default(),
            trail: RefCell::default(),
            preview: RefCell::default(),
            preview_page: RefCell::default(),
            watch: RefCell::default(),
            is_asking: Cell::new(false),
            past: RefCell::default(),
            asked_past: RefCell::default(),
            keeps_group: Cell::new(false),
            zoom: Cell::new(1.0),
            column: Cell::new(theme::COLUMN_WIDTH),
            on_disk_change,
            on_change: OnceCell::new(),
            on_form: OnceCell::new(),
            settings_page: OnceCell::new(),
            on_column: OnceCell::new(),
            recent: RefCell::default(),
            settings: OnceCell::new(),
        });
        let this = files.this.clone();
        files.bar().on_event(move |event| {
            if let Some(files) = this.upgrade() {
                files.follow_tab(event);
            }
        });
        files
    }

    pub fn page(&self) -> Retained<NSView> {
        self.stage.clone().into_super()
    }

    pub fn window(&self) -> &NSWindow {
        &self.window
    }

    pub fn bar(&self) -> &TabBar {
        self.stage.bar()
    }

    fn follow_tab(&self, event: TabEvent) {
        let tab_at = |index: usize| self.tabs.borrow().get(index).cloned();
        match event {
            TabEvent::Chosen(index) => self.choose_tab(index),
            TabEvent::Beside(index) => {
                if let Some(tab) = tab_at(index) {
                    self.toggle_beside(&tab);
                }
            }
            TabEvent::Closed(index) => {
                self.close_tab(index);
            }
            TabEvent::Kept(index) => {
                if let Some(tab) = tab_at(index) {
                    tab.is_temporary.set(false);
                    self.show_state();
                }
            }
            TabEvent::Moved(from, to) => self.move_tab(from, to),
        }
    }

    fn move_tab(&self, from: usize, to: usize) {
        {
            let mut tabs = self.tabs.borrow_mut();
            if from.max(to) >= tabs.len() {
                return;
            }
            let tab = tabs.remove(from);
            tab.is_temporary.set(false);
            tabs.insert(to, tab);
        }
        self.show_pages();
        self.show_state();
    }

    fn beside(&self) -> Vec<Rc<Tab>> {
        let group = self.group.borrow();
        let mut tabs = self.all();
        tabs.retain(|tab| group.iter().any(|known| Rc::ptr_eq(known, tab)));
        tabs
    }

    fn is_beside(&self, tab: &Rc<Tab>) -> bool {
        self.group.borrow().iter().any(|known| Rc::ptr_eq(known, tab))
    }

    fn toggle_beside(&self, tab: &Rc<Tab>) {
        if !self.is_beside(tab) {
            self.group.borrow_mut().push(tab.clone());
            self.go(tab);
            self.focus_page();
            return;
        }
        if self.beside().len() == 1 {
            return;
        }
        self.group.borrow_mut().retain(|known| !Rc::ptr_eq(known, tab));
        if self.is_current(tab) {
            if let Some(next) = self.most_recent(&self.beside()) {
                self.go(&next);
            }
        } else {
            self.show_pages();
            self.watch_current();
            self.show_state();
        }
        self.focus_page();
    }

    fn most_recent(&self, tabs: &[Rc<Tab>]) -> Option<Rc<Tab>> {
        let recent = self.recent.borrow();
        let mut known = recent.iter();
        let found = known.find_map(|path| tabs.iter().find(|tab| *tab.path.borrow() == *path));
        found.or_else(|| tabs.first()).cloned()
    }

    fn show_pages(&self) {
        let tabs = self.beside();
        let current = tabs.iter().position(|tab| self.is_current(tab)).unwrap_or(0);
        let pages = tabs.iter().map(|tab| tab.scroll.clone()).collect();
        self.stage.show(pages, current);
        self.fit_look();
    }

    fn follow_press(&self, editor: &Editor) {
        self.end_past_now();
        let tab = self
            .beside()
            .into_iter()
            .find(|tab| std::ptr::eq(&*tab.editor, editor));
        if let Some(tab) = tab.filter(|tab| !self.is_current(tab)) {
            self.go(&tab);
        }
    }

    pub fn toggle_reading(&self) {
        if self.is_in_past() {
            return;
        }
        let Some(tab) = self
            .current()
            .filter(|tab| !tab.is_settings.get() && !tab.is_exhibit())
        else {
            return;
        };
        tab.editor.set_reading(!tab.editor.is_reading());
        self.show_state();
        self.focus_page();
    }

    pub fn is_reading(&self) -> bool {
        self.current().is_some_and(|tab| tab.editor.is_reading())
    }

    pub fn on_change(&self, call: impl Fn() + 'static) {
        let _ = self.on_change.set(Box::new(call));
    }

    pub fn on_settings_page(&self, call: impl Fn() -> Option<SettingsPage> + 'static) {
        let _ = self.settings_page.set(Box::new(call));
    }

    fn settings_page(&self, path: &Path) -> Option<SettingsPage> {
        self.settings_page.get().filter(|_| self.is_settings(path))?()
    }

    pub fn on_form(&self, call: impl Fn(FormEvent) -> Option<String> + 'static) {
        let _ = self.on_form.set(Box::new(call));
    }

    pub fn on_column_change(&self, call: impl Fn(f64) + 'static) {
        let _ = self.on_column.set(Box::new(call));
    }

    pub fn zoom(&self) -> f64 {
        self.zoom.get()
    }

    pub fn set_zoom(&self, zoom: f64) {
        self.zoom.set(zoom);
        self.fit_look();
    }

    pub fn set_column_width(&self, width: f64) {
        self.column.set(width);
        self.fit_look();
    }

    fn fit_look(&self) {
        for tab in self.beside() {
            self.fit_editor(&tab.editor);
        }
        if let Some(editor) = self.previewed() {
            self.fit_editor(&editor);
        }
        self.fit_past();
    }

    fn fit_editor(&self, editor: &Editor) {
        if editor.zoom() != self.zoom.get() {
            editor.set_zoom(self.zoom.get());
        }
        editor.set_column_width(self.column.get());
    }

    pub fn preview(&self, path: &Path, place: Option<Range<usize>>, bottom: f64) {
        self.end_past();
        let known = self.preview.take();
        let tab = self.tab_of(path).filter(|tab| self.is_fresh(tab));
        let mut kept = None;
        if let Some((known, before)) = known.as_ref().and_then(|preview| preview.tab.as_ref()) {
            if tab.as_ref().is_some_and(|tab| Rc::ptr_eq(tab, known)) {
                kept = Some(*before);
            } else {
                known.editor.forget_shown();
                known.editor.go_to(before);
            }
        }
        let editor = if let Some(tab) = tab {
            let before = kept.unwrap_or_else(|| tab.editor.place());
            self.stage.cover(Some(&tab.scroll));
            let editor = tab.editor.clone();
            *self.preview.borrow_mut() = Some(Preview {
                path: path.to_owned(),
                tab: Some((tab, before)),
            });
            editor
        } else {
            let is_shown = known.is_some_and(|preview| preview.tab.is_none() && preview.path == path);
            let page = self.preview_page.borrow_mut().take();
            let page = page.unwrap_or_else(|| self.new_page());
            *self.preview_page.borrow_mut() = Some(page.clone());
            let (editor, scroll) = page;
            if !is_shown {
                let text = preview_text(path);
                let wanted = place.as_ref().map_or(0, |place| place.end);
                let text = text.filter(|(text, is_whole)| *is_whole || text.encode_utf16().count() >= wanted);
                let Some((text, is_whole)) = text else {
                    self.stage.cover(None);
                    self.show_state();
                    return;
                };
                self.stage.cover(Some(&scroll));
                self.fit_editor(&editor);
                editor.set_format(Format::of(path));
                editor.load(&text, &folder_of(path));
                let before = self.places.borrow().get(&files::real_path(path)).copied();
                if let Some(before) = before.filter(|_| is_whole) {
                    editor.go_to(&before);
                    editor.setEditable(false);
                }
            }
            *self.preview.borrow_mut() = Some(Preview {
                path: path.to_owned(),
                tab: None,
            });
            editor
        };
        self.fit_editor(&editor);
        match place {
            Some(place) => {
                editor.show_place(place, bottom + theme::PREVIEW_GAP - theme::TAB_BAR);
            }
            None => editor.forget_shown(),
        }
        self.show_state();
    }

    fn is_fresh(&self, tab: &Rc<Tab>) -> bool {
        let is_same = |(text, is_whole): (String, bool)| !is_whole || fingerprint(&text) == tab.seen.get();
        self.is_current(tab)
            || tab.is_exhibit()
            || tab.is_edited()
            || preview_text(&tab.path.borrow()).is_none_or(is_same)
    }

    pub fn end_preview(&self, is_chosen: bool) {
        let page = self.preview_page.take();
        let Some(preview) = self.preview.take() else {
            if self.past_page().is_none() {
                self.stage.cover(None);
            }
            return;
        };
        if let Some((tab, _)) = &preview.tab {
            tab.editor.forget_shown();
        }
        match (preview.tab, page) {
            (Some((tab, before)), _) if !is_chosen => tab.editor.go_to(&before),
            (None, Some((editor, _))) if is_chosen => {
                let path = files::real_path(&preview.path);
                self.places.borrow_mut().insert(path, editor.place());
            }
            _ => {}
        }
        self.stage.cover(None);
        self.show_state();
    }

    pub fn previewed(&self) -> Option<Retained<Editor>> {
        let preview = self.preview.borrow();
        match &preview.as_ref()?.tab {
            Some((tab, _)) => Some(tab.editor.clone()),
            None => self
                .preview_page
                .borrow()
                .as_ref()
                .map(|(editor, _)| editor.clone()),
        }
    }

    pub fn other_paths(&self) -> Vec<PathBuf> {
        let mut tabs = self.all();
        tabs.retain(|tab| !tab.is_document);
        tabs.iter().map(|tab| tab.path()).collect()
    }

    pub fn open_paths(&self) -> Vec<PathBuf> {
        let mut tabs = self.all();
        tabs.retain(|tab| tab.is_document && !tab.is_settings.get());
        tabs.iter().map(|tab| tab.path()).collect()
    }

    pub fn saved_paths(&self) -> (Vec<PathBuf>, usize) {
        let mut tabs = self.all();
        tabs.retain(|tab| !tab.is_new.get() && !tab.is_settings.get());
        let current = tabs.iter().position(|tab| self.is_current(tab));
        (tabs.iter().map(|tab| tab.path()).collect(), current.unwrap_or(0))
    }

    fn current(&self) -> Option<Rc<Tab>> {
        self.current.borrow().clone()
    }

    fn is_current(&self, tab: &Rc<Tab>) -> bool {
        self.current().is_some_and(|current| Rc::ptr_eq(&current, tab))
    }

    fn all(&self) -> Vec<Rc<Tab>> {
        self.tabs.borrow().clone()
    }

    fn edited(&self) -> Vec<Rc<Tab>> {
        let mut tabs = self.all();
        tabs.retain(|tab| tab.is_edited());
        tabs
    }

    fn find_lost(&self) {
        for tab in self.all() {
            let is_kept = tab.is_new.get() || tab.draft.get().is_some() || tab.is_exhibit();
            if tab.is_on_disk.get() && !is_kept && files::open(&tab.path.borrow()).is_err() {
                tab.is_on_disk.set(false);
                tab.is_temporary.set(false);
            }
        }
    }

    fn tab_of(&self, path: &Path) -> Option<Rc<Tab>> {
        self.all().into_iter().find(|tab| tab.is(path))
    }

    pub fn tab_count(&self) -> usize {
        self.tabs.borrow().len()
    }

    pub fn current_path(&self) -> Option<PathBuf> {
        Some(self.current()?.path())
    }

    pub fn set_settings_path(&self, path: &Path) {
        let _ = self.settings.set(path.to_owned());
        for tab in self.all() {
            tab.is_settings.set(self.is_settings(&tab.path()));
            tab.editor.set_form(tab.is_settings.get());
        }
    }

    fn is_settings(&self, path: &Path) -> bool {
        let settings = self.settings.get();
        settings.is_some_and(|settings| files::same_file(settings, path))
    }

    pub fn is_settings_open(&self) -> bool {
        self.current().is_some_and(|tab| tab.is_settings.get())
    }

    pub fn show_problem(&self, title: &str, reason: &str) {
        self.asking(|ask| ask.show_error(title, reason));
    }

    pub fn recent_paths(&self) -> Vec<PathBuf> {
        self.recent.borrow().clone()
    }

    pub fn edited_paths(&self) -> Vec<PathBuf> {
        self.edited().iter().map(|tab| tab.path()).collect()
    }

    pub fn unsaved_texts(&self) -> HashMap<PathBuf, String> {
        let edited = self.edited().into_iter();
        edited.map(|tab| (tab.path(), tab.editor.source())).collect()
    }

    pub fn reveal(&self, place: Range<usize>) {
        if let Some(editor) = self.editor() {
            editor.reveal(place);
        }
    }

    pub fn editor(&self) -> Option<Retained<Editor>> {
        Some(self.current()?.editor.clone())
    }

    pub fn has_document(&self) -> bool {
        self.current.borrow().is_some()
    }

    pub fn current_folder(&self) -> Option<PathBuf> {
        Some(folder_of(&self.current_path()?))
    }

    pub fn work_folder(&self) -> Option<PathBuf> {
        if !self.is_settings_open() {
            return self.current_folder();
        }
        let recent = self.recent.borrow();
        let work = recent.iter().find(|path| !self.is_settings(path));
        work.map(|path| folder_of(path))
    }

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

    pub fn exhibited(&self) -> Option<String> {
        self.current()?.exhibit.borrow().as_ref().map(|view| view.text())
    }

    pub fn open_beside(&self, path: &Path) -> bool {
        if let Some(tab) = self.tab_of(path) {
            if self.is_beside(&tab) {
                self.go(&tab);
            } else {
                self.toggle_beside(&tab);
            }
            return true;
        }
        self.keeps_group.set(true);
        let is_open = self.open(path);
        self.keeps_group.set(false);
        is_open
    }

    fn open_text(&self, path: &Path, is_temporary: bool) -> bool {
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
            is_document: Format::of(&path) == Format::Markdown,
            path: RefCell::new(path),
            editor,
            scroll,
            seen: Cell::new(fingerprint(&text.source)),
            is_on_disk: Cell::new(text.is_on_disk),
            draft: Cell::new(text.draft),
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

    fn fill(&self, tab: &Tab, text: &Text) {
        if let Some(view) = tab.exhibit.take() {
            view.removeFromSuperview();
        }
        let path = tab.path();
        tab.stamp.set(stamp(&path));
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

    fn follow_kind(&self, tab: &Rc<Tab>) -> bool {
        let path = tab.path();
        let now = stamp(&path);
        if !path.is_file() || tab.stamp.replace(now) == now {
            return tab.is_exhibit();
        }
        let page = read_page(&path).ok().filter(|_| !tab.is_edited());
        let is_new_kind = |page: &Text| page.exhibit.is_some() || tab.is_exhibit();
        match page.filter(is_new_kind) {
            Some(page) => {
                self.fill(tab, &page);
                self.show_state();
                true
            }
            None => tab.is_exhibit(),
        }
    }

    fn new_page(&self) -> (Retained<Editor>, Retained<NSScrollView>) {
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

    pub fn is_asking(&self) -> bool {
        self.is_asking.get()
    }

    pub fn has_tab(&self, path: &Path) -> bool {
        self.tab_of(path).is_some()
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

    fn activate(&self, tab: &Rc<Tab>) {
        *self.group.borrow_mut() = vec![tab.clone()];
        self.go(tab);
    }

    fn go(&self, tab: &Rc<Tab>) {
        self.end_past();
        if self.is_current(tab) {
            self.show_pages();
            self.show_state();
            return;
        }
        self.mount(tab);
        self.settle();
        self.check_disk();
    }

    fn mount(&self, tab: &Rc<Tab>) {
        self.end_past();
        self.end_preview(false);
        let before = self.current();
        if let Some(before) = &before {
            before.editor.finish_input();
        }
        let is_page_focused = match self.window.firstResponder() {
            Some(focused) => match focused.downcast::<NSView>() {
                Ok(view) => before.is_some_and(|before| view.isDescendantOf(&before.scroll)),
                Err(_) => true,
            },
            None => true,
        };
        *self.current.borrow_mut() = Some(tab.clone());
        self.show_pages();
        if is_page_focused {
            self.focus_page();
        }
    }

    pub fn is_on_page(&self, in_window: NSPoint) -> bool {
        let place = self.stage.convertPoint_fromView(in_window, None);
        let (page, size) = (self.stage.page_frame(), self.stage.bounds().size);
        (0.0..size.width).contains(&place.x) && (page.origin.y..size.height).contains(&place.y)
    }

    pub fn focus_page(&self) {
        if let Some(page) = self.past_page() {
            self.window.makeFirstResponder(Some(&page));
            return;
        }
        if let Some(tab) = self.current() {
            let page: &NSResponder = if tab.editor.isEditable() {
                &tab.editor
            } else {
                &tab.scroll
            };
            self.window.makeFirstResponder(Some(page));
        }
    }

    fn settle(&self) {
        let Some(tab) = self.current() else {
            return;
        };
        let path = tab.path();
        {
            let mut recent = self.recent.borrow_mut();
            recent.retain(|known| *known != path);
            recent.insert(0, path.clone());
        }
        self.trail.borrow_mut().visit(&path);
        self.watch_current();
        self.show_state();
    }

    fn leave(&self, tab: &Tab) {
        if !tab.is_new.get() {
            self.places.borrow_mut().insert(tab.path(), tab.editor.place());
        }
    }

    pub fn step(&self, is_back: bool) {
        let left = self.editor().map(|editor| editor.place());
        let step = self
            .trail
            .borrow_mut()
            .step(is_back, left, |path| self.has_page(path));
        let Some((path, spot)) = step else {
            return;
        };
        if let (Some(spot), Some(editor)) = (spot, self.editor()) {
            self.end_past();
            editor.come_back(&spot);
            self.focus_page();
            return;
        }
        let tab = self.all().into_iter().find(|tab| *tab.path.borrow() == path);
        match tab {
            Some(tab) => self.activate(&tab),
            None => {
                self.browse(&path);
            }
        }
        self.focus_page();
    }

    fn has_page(&self, path: &Path) -> bool {
        path.is_file() || self.all().iter().any(|tab| *tab.path.borrow() == path)
    }

    fn choose(&self, tab: &Rc<Tab>) {
        self.activate(tab);
        self.focus_page();
    }

    pub fn choose_tab(&self, index: usize) {
        let tab = self.tabs.borrow().get(index).cloned();
        if let Some(tab) = tab {
            self.choose(&tab);
        }
    }

    pub fn next_tab(&self, is_back: bool) {
        let tabs = self.all();
        let current = tabs.iter().position(|tab| self.is_current(tab));
        if let Some(index) = current {
            let step = if is_back { tabs.len() - 1 } else { 1 };
            self.choose(&tabs[(index + step) % tabs.len()]);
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

    fn follow_edits(&self) {
        self.end_past_now();
        if let Some(tab) = self.current()
            && tab.is_edited()
        {
            tab.is_temporary.set(false);
        }
        self.show_state();
    }

    pub fn is_edited(&self) -> bool {
        self.current().is_some_and(|tab| tab.is_edited())
    }

    pub fn show_state(&self) {
        let Some(current) = self.current() else {
            return;
        };
        let mark = if current.is_edited() { " •" } else { "" };
        let title = format!("{}{mark}", current.name());
        if self.window.title().to_string() != title {
            self.window.setTitle(&NSString::from_str(&title));
        }
        self.window.setDocumentEdited(!self.edited().is_empty());
        self.show_tabs(&current);
        if let Some(call) = self.on_change.get() {
            call();
        }
    }

    fn show_tabs(&self, current: &Rc<Tab>) {
        let tabs = self.all();
        let paths: Vec<PathBuf> = tabs.iter().map(|tab| tab.path()).collect();
        let mut looks = Vec::with_capacity(tabs.len());
        let preview = self.preview.borrow();
        let shown = match preview.as_ref() {
            Some(preview) => preview.tab.as_ref().map(|(tab, _)| tab),
            None => Some(current),
        };
        let beside = self.beside();
        let is_beside =
            |tab: &Rc<Tab>| preview.is_none() && beside.iter().any(|known| Rc::ptr_eq(known, tab));
        for (tab, mut label) in tabs.iter().zip(tabs::labels(&paths)) {
            let path = tab.path();
            if tab.is_settings.get() {
                label = Label {
                    name: "Settings".to_owned(),
                    folder: None,
                };
            }
            if let Some(date) = self.past_date(tab) {
                label.folder = Some(date);
            }
            looks.push(TabLook {
                label,
                path: path.to_string_lossy().into_owned(),
                is_current: shown.is_some_and(|shown| Rc::ptr_eq(tab, shown)),
                is_temporary: tab.is_temporary.get(),
                is_edited: tab.is_edited(),
                is_beside: is_beside(tab),
                is_reading: tab.editor.is_reading(),
            });
        }
        self.bar().show(looks);
    }

    fn watch_current(&self) {
        let notify = self.on_disk_change;
        let tabs = self.beside().into_iter().filter(|tab| !tab.is_new.get());
        let watches = tabs.filter_map(|tab| Watch::new(&tab.path(), notify)).collect();
        *self.watch.borrow_mut() = watches;
    }

    pub fn save(&self) -> bool {
        self.current().is_some_and(|tab| self.save_tab(&tab))
    }

    fn save_tab(&self, tab: &Rc<Tab>) -> bool {
        if tab.is_exhibit() {
            return true;
        }
        tab.editor.finish_input();
        if !tab.is_new.get() {
            return self.write(tab);
        }
        let usual = tab.path();
        let Some(path) = self.asking(|ask| ask.where_to_save(&usual)) else {
            return false;
        };
        if self.tab_of(&path).is_some() {
            self.error(
                "Cannot save",
                &path,
                &io::Error::other("this file is open in another tab"),
            );
            return false;
        }
        let draft = Draft {
            disk: disk_state(&path),
            keeps_copy: false,
        };
        *tab.path.borrow_mut() = path;
        tab.is_new.set(false);
        tab.draft.set(Some(draft));
        if !self.write(tab) {
            *tab.path.borrow_mut() = usual;
            tab.is_new.set(true);
            tab.draft.set(None);
            self.show_state();
            return false;
        }
        let path = files::real_path(&tab.path());
        tab.path.borrow_mut().clone_from(&path);
        tab.editor.set_folder(&folder_of(&path));
        for known in self
            .recent
            .borrow_mut()
            .iter_mut()
            .filter(|known| **known == usual)
        {
            known.clone_from(&path);
        }
        self.trail.borrow_mut().rename(&usual, &path);
        if self.is_current(tab) {
            self.settle();
        }
        true
    }

    fn write(&self, tab: &Rc<Tab>) -> bool {
        let path = tab.path();
        let is_exhibit = |page: io::Result<Text>| page.is_ok_and(|page| page.exhibit.is_some());
        if !tab.is_document && path.is_file() && is_exhibit(read_page(&path)) {
            let reason = io::Error::other("another program put a file there that is not text");
            self.error("Cannot save", &path, &reason);
            return false;
        }
        let text = tab.editor.source();
        let now = files::read(&path).ok().map(|text| fingerprint(&text));
        let draft = tab.draft.get();
        let is_known = match draft {
            Some(draft) => draft.disk == disk_state(&path),
            None => tab.is_on_disk.get() && now == Some(tab.seen.get()),
        };
        let is_changed_elsewhere = path.exists() && !is_known && now != Some(fingerprint(&text));
        if is_changed_elsewhere && !self.asking(|ask| ask.whether_to_overwrite(&name_of(&path))) {
            return false;
        }
        let result = match draft {
            Some(draft) => prepare_draft(&path, draft.keeps_copy).and_then(|()| files::write(&path, &text)),
            None => files::write(&path, &text),
        };
        if let Err(error) = result {
            self.error("Cannot save", &path, &error);
            return false;
        }
        tab.see(fingerprint(&text));
        self.show_state();
        true
    }

    pub fn check_disk(&self) {
        if self.is_asking.get() {
            return;
        }
        for tab in self.beside() {
            self.check_tab(&tab);
        }
    }

    fn check_tab(&self, tab: &Rc<Tab>) {
        if tab.is_new.get() {
            return;
        }
        let path = tab.path();
        if !tab.is_document && self.follow_kind(tab) {
            return;
        }
        if let Some(Draft { disk, .. }) = tab.draft.get() {
            if disk == disk_state(&path) || files::read(&path).is_err() {
                return;
            }
            tab.draft.set(None);
            tab.is_on_disk.set(true);
        }
        let (seen, is_on_disk) = (tab.seen.get(), tab.is_on_disk.get());
        let text = match files::read(&path) {
            Ok(text) => text,
            Err(_) if is_on_disk => {
                tab.is_on_disk.set(false);
                tab.is_temporary.set(false);
                self.show_state();
                return;
            }
            Err(_) => return,
        };
        let mark = fingerprint(&text);
        if is_on_disk && mark == seen {
            return;
        }
        tab.editor.finish_input();
        let is_edited = ![seen, mark].contains(&tab.editor.text_mark());
        if is_edited && self.window.isVisible() {
            self.window.makeKeyAndOrderFront(None);
        }
        let reload = !is_edited || self.asking(|ask| ask.whether_to_reload(&name_of(&path)));
        tab.see(mark);
        if reload {
            let whole = self.settings_page(&path);
            if let Some(SettingsPage { text, keeps_copy }) = &whole {
                tab.seen.set(fingerprint(text));
                tab.draft.set(Some(Draft {
                    disk: disk_state(&path),
                    keeps_copy: *keeps_copy,
                }));
            }
            tab.editor
                .replace_all(whole.as_ref().map_or(&text, |page| &page.text));
        }
        self.show_state();
        if is_edited {
            self.check_tab(tab);
        }
    }

    pub fn may_close(&self) -> bool {
        if let Some(editor) = self.editor() {
            editor.finish_input();
        }
        self.find_lost();
        self.edited().iter().all(|tab| self.may_lose(tab))
    }

    fn may_lose(&self, tab: &Rc<Tab>) -> bool {
        match self.asking(|ask| ask.about_unsaved(&tab.name())) {
            Unsaved::Cancel => false,
            Unsaved::Discard => true,
            Unsaved::Save => self.save_tab(tab),
        }
    }

    fn open_link(&self, target: &str) {
        let decoded = |part: &str| {
            let part = NSString::from_str(part);
            part.stringByRemovingPercentEncoding().unwrap_or(part).to_string()
        };
        let section = links::section(target).map(decoded);
        let Some(document) = links::local_document(target) else {
            let section = section.filter(|_| target.starts_with('#'));
            let (Some(section), Some(editor)) = (section, self.front_editor()) else {
                return;
            };
            let left = editor.place();
            if editor.go_to_section(&section) {
                if !self.is_in_past() {
                    self.trail.borrow_mut().jump(left, editor.place());
                }
            } else {
                let reason = io::Error::other("there is no such heading");
                self.error("Cannot find", Path::new(&section), &reason);
            }
            return;
        };
        let document = decoded(document);
        let folder = self.current_folder().unwrap_or_default();
        match volumes::local_file(&folder, &document) {
            Some(path) => {
                if self.open_text(&path, true)
                    && let (Some(section), Some(editor)) = (section, self.editor())
                {
                    editor.go_to_section(&section);
                }
            }
            None => {
                let path = folder.join(&document);
                let reason = match fs::exists(&path) {
                    Ok(false) => "there is no such file",
                    _ => "it is not a file on this Mac",
                };
                self.error("Cannot open", &path, &io::Error::other(reason));
            }
        }
    }

    fn asking<T>(&self, question: impl FnOnce(&dyn Ask) -> T) -> T {
        let before = self.is_asking.replace(true);
        let answer = question(&*self.ask);
        self.is_asking.set(before);
        answer
    }

    fn error(&self, title: &str, path: &Path, error: &io::Error) {
        let title = format!("{title} “{}”", name_of(path));
        self.asking(|ask| ask.show_error(&title, &error.to_string()));
    }
}

fn read_page(path: &Path) -> io::Result<Text> {
    let page = |source: String, is_on_disk: bool, exhibit: Option<Exhibit>| Text {
        source,
        is_on_disk,
        draft: None,
        exhibit,
    };
    let is_document = Format::of(path) == Format::Markdown;
    if !is_document && path.is_file() {
        fs::File::open(path)?;
        let is_text = formats::is_text_name(path) && files::read(path).is_ok_and(|text| !text.contains('\0'));
        let picture = if is_text { None } else { Exhibit::picture(path) };
        let is_binary = || formats::is_picture_name(path) || formats::is_binary(path);
        let shown = picture.or_else(|| is_binary().then(|| Exhibit::binary(path)));
        if shown.is_some() {
            return Ok(page(String::new(), true, shown));
        }
    }
    match files::read(path) {
        Ok(source) => Ok(page(source, true, None)),
        Err(error) if error.kind() == io::ErrorKind::NotFound && !path.is_symlink() => {
            Ok(page(String::new(), false, None))
        }
        Err(error) if error.kind() == io::ErrorKind::Other && !is_document && path.is_file() => {
            Ok(page(String::new(), true, Some(Exhibit::binary(path))))
        }
        Err(error) => Err(error),
    }
}

fn stamp(path: &Path) -> u64 {
    let metadata = path.metadata().ok();
    let state = metadata.map(|metadata| (metadata.len(), metadata.modified().ok()));
    fingerprint(&format!("{state:?}"))
}

fn preview_text(path: &Path) -> Option<(String, bool)> {
    let metadata = path.metadata().ok()?;
    if !metadata.is_file() || !volumes::is_downloaded(&metadata) {
        return None;
    }
    if metadata.len() <= LARGEST_PREVIEW {
        return Some((files::read(path).ok()?, true));
    }
    let mut start = Vec::new();
    let file = fs::File::open(path).ok()?;
    file.take(LARGEST_PREVIEW).read_to_end(&mut start).ok()?;
    let end = start.iter().rposition(|byte| *byte == b'\n')? + 1;
    start.truncate(end);
    Some((String::from_utf8(start).ok()?, false))
}

fn disk_state(path: &Path) -> u64 {
    files::read_bytes(path).map_or(0, |bytes| fingerprint(&String::from_utf8_lossy(&bytes)))
}

fn prepare_draft(path: &Path, keeps_copy: bool) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    if !keeps_copy || !path.is_file() {
        return Ok(());
    }
    let bytes = fs::read(path)?;
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    for number in 1.. {
        let number = if number > 1 {
            format!("-{number}")
        } else {
            String::new()
        };
        let copy = path.with_file_name(format!("{stem}.broken{number}.md"));
        match fs::File::create_new(&copy) {
            Ok(mut file) => return file.write_all(&bytes).and_then(|()| file.sync_all()),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    specials::shown_short(&name.to_string_lossy())
}

fn folder_of(path: &Path) -> PathBuf {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    path.parent().unwrap_or(Path::new("/")).to_owned()
}
