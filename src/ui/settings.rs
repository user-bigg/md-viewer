use std::{
    cell::{OnceCell, RefCell},
    env, fs,
    path::{Path, PathBuf},
    rc::Rc,
};

use objc2::MainThreadMarker;
use objc2_app_kit::{NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSApplication};
use objc2_foundation::NSString;

use super::{
    editor::FormEvent,
    files::{Files, SettingsPage},
    menu,
    opener::Opener,
    recent,
};
use crate::core::{
    files,
    settings::{self, Action, Settings, Shortcut, Theme},
    watch::Watch,
};

pub struct Preferences {
    mtm: MainThreadMarker,
    files: Rc<Files>,
    path: PathBuf,
    current: RefCell<Settings>,
    text: RefCell<Option<String>>,
    watch: RefCell<Option<Watch>>,
    watched: RefCell<PathBuf>,
    notify: fn(),
    opener: OnceCell<Box<dyn Opener>>,
}

pub fn usual_path() -> PathBuf {
    let home = env::home_dir().unwrap_or_default();
    home.join(".config/md-viewer/settings.md")
}

impl Preferences {
    pub fn new(
        mtm: MainThreadMarker,
        files: Rc<Files>,
        path: PathBuf,
        notify: fn(),
        known: Option<&Self>,
    ) -> Rc<Self> {
        files.set_settings_path(&path);
        let preferences = Rc::new(Self {
            mtm,
            files,
            path,
            current: RefCell::default(),
            text: RefCell::default(),
            watch: RefCell::default(),
            watched: RefCell::default(),
            notify,
            opener: OnceCell::new(),
        });
        preferences.follow_form();
        preferences.supply_page();
        preferences.watch();
        let text = preferences.read();
        let settings = Settings::parse(text.as_deref().unwrap_or_default());
        let known = known.filter(|_| !settings.is_recognized && preferences.path.exists());
        *preferences.current.borrow_mut() = known.map_or(settings, |known| known.current());
        *preferences.text.borrow_mut() = text;
        preferences.apply();
        preferences
    }

    pub fn set_opener(&self, opener: impl Opener + 'static) {
        let _ = self.opener.set(Box::new(opener));
    }

    fn dressed(&self, text: &str) -> String {
        let plain = settings::without_offer(text);
        match self.opener.get().is_some_and(|opener| opener.can_take()) {
            true => settings::with_offer(&plain),
            false => plain,
        }
    }

    pub fn refresh_offer(&self) {
        self.files.refresh_settings(|text| self.dressed(text));
    }

    fn follow_form(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.files
            .on_form(move |event| weak.upgrade().and_then(|preferences| preferences.answer(event)));
    }

    fn supply_page(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.files.on_settings_page(move || weak.upgrade()?.page());
    }

    fn answer(&self, event: FormEvent) -> Option<String> {
        match event {
            FormEvent::Toggled(before) => {
                self.keep(&before);
                None
            }
            FormEvent::Pressed(action, shortcut) => self.change(action, shortcut),
            FormEvent::MadeDefault => {
                if let Some(opener) = self.opener.get() {
                    opener.take(self.notify);
                }
                None
            }
        }
    }

    fn change(&self, action: Action, shortcut: Option<Shortcut>) -> Option<String> {
        let settings = self.current();
        let owner = shortcut
            .filter(|shortcut| settings.shortcut(action) != Some(*shortcut))
            .and_then(|shortcut| Some((shortcut, settings.owner(shortcut)?)));
        let refusal = match (shortcut, owner) {
            (Some(shortcut), _) if !shortcut.is_usable() => Some("Add ⌘ or ⌃ to the key".to_owned()),
            (Some(shortcut), _) if !shortcut.is_readable() => Some("This key cannot be used".to_owned()),
            (_, Some((shortcut, owner))) => Some(format!("{shortcut} is taken by “{owner}”")),
            _ => None,
        };
        if refusal.is_some() {
            return refusal;
        }
        let editor = self.files.editor()?;
        let before = editor.source();
        editor.change_to(&settings::with_shortcut(&editor.source(), action, shortcut));
        self.keep(&before);
        None
    }

    fn keep(&self, before: &str) {
        if !self.files.save() {
            let in_force = self.whole_text();
            let in_force = in_force.map(|text| self.dressed(&settings::completed(&text)));
            let page = in_force.as_deref().unwrap_or(before);
            if let Some(editor) = self.files.editor() {
                editor.change_to(page);
            }
            self.files.show_state();
        }
        self.reload();
    }

    pub fn current(&self) -> Settings {
        self.current.borrow().clone()
    }

    pub fn reload(&self) {
        self.watch();
        let text = self.read();
        if *self.text.borrow() == text {
            return;
        }
        let settings = Settings::parse(text.as_deref().unwrap_or_default());
        let is_missing = text.is_none() && !self.path.exists();
        *self.text.borrow_mut() = text;
        if !settings.is_recognized && !is_missing {
            return;
        }
        let known = self.current.borrow().problems.clone();
        let problems = settings
            .problems
            .iter()
            .filter(|problem| !known.contains(problem));
        let problems = problems.cloned().collect::<Vec<_>>().join("\n");
        *self.current.borrow_mut() = settings;
        self.apply();
        if !problems.is_empty() && self.files.is_settings_open() {
            self.files
                .show_problem("Some settings were not applied", &problems);
        }
    }

    pub fn adopt(&self, other: &Self) {
        self.watch();
        self.current.borrow_mut().clone_from(&other.current.borrow());
        self.text.borrow_mut().clone_from(&other.text.borrow());
    }

    pub fn toggle_document(&self) -> bool {
        if self.files.is_settings_open() {
            if self.files.tab_count() == 1 {
                let recent = self.files.recent_paths();
                let mut others = recent.iter().skip(1);
                let previous = others.find(|path| path.is_file() && !files::same_file(path, &self.path));
                if !previous.is_some_and(|path| self.files.open(path)) {
                    return false;
                }
            }
            self.files.close_settings();
            return true;
        }
        self.open();
        true
    }

    fn open(&self) {
        if self.path.exists() && !self.path.is_file() {
            self.files.show_problem(
                "Cannot open the settings",
                "there is a folder in place of the file",
            );
            return;
        }
        let is_damaged = self.path.exists() && self.whole_text().is_none();
        self.files.open(&self.path);
        if is_damaged && self.files.is_settings_open() && !self.files.is_edited() {
            self.files.show_problem(
                "The settings file is damaged",
                "Everything that could be read is here, the rest has its usual value. The first \
                change replaces the file; the damaged one stays next to it as settings.broken.md",
            );
        }
    }

    fn page(&self) -> Option<SettingsPage> {
        let page = |text: String, keeps_copy| {
            let text = self.dressed(&text);
            Some(SettingsPage { text, keeps_copy })
        };
        let is_blank = || files::read(&self.path).is_ok_and(|text| text.trim().is_empty());
        if !self.path.exists() || is_blank() {
            return page(Settings::default().to_text(), false);
        }
        if let Some(text) = self.whole_text() {
            let whole = settings::completed(&text);
            return page(whole, false).filter(|page| page.text != text);
        }
        let text = self.read()?;
        page(Settings::parse(&text).to_text(), true)
    }

    pub fn choose(&self, theme: Theme) {
        let text = self.whole_text();
        if text.is_none() && self.path.exists() && !self.files.is_settings_open() {
            self.open();
        }
        if self.files.is_settings_open()
            && let Some(editor) = self.files.editor()
        {
            let before = editor.source();
            editor.change_to(&settings::with_theme(&editor.source(), theme));
            self.keep(&before);
            return;
        }
        let text = text.unwrap_or_else(|| Settings::default().to_text());
        if self.write(&settings::with_theme(&text, theme)) {
            self.reload();
        }
    }

    fn whole_text(&self) -> Option<String> {
        let text = files::read(&self.path).ok()?;
        if text.trim().is_empty() {
            return Some(Settings::default().to_text());
        }
        Settings::parse(&text).is_recognized.then_some(text)
    }

    fn read(&self) -> Option<String> {
        files::read_damaged(&self.path).ok()
    }

    fn write(&self, text: &str) -> bool {
        let folder = self.path.parent().unwrap_or(Path::new("/"));
        let result = fs::create_dir_all(folder).and_then(|()| files::write(&self.path, text));
        if let Err(error) = &result {
            self.files
                .show_problem("Cannot save the settings", &error.to_string());
        }
        result.is_ok()
    }

    fn watch(&self) {
        let mut place = self.path.as_path();
        while let Some(folder) = place.parent().filter(|folder| !folder.is_dir()) {
            place = folder;
        }
        if *self.watched.borrow() != place {
            *self.watched.borrow_mut() = place.to_owned();
            *self.watch.borrow_mut() = Watch::new(place, self.notify);
        }
    }

    fn apply(&self) {
        let settings = self.current.borrow();
        let is_blank = |text: &String| text.trim().is_empty();
        if settings.is_recognized || self.text.borrow().as_ref().is_none_or(is_blank) {
            recent::set_kept(settings.keeps_recent);
        }
        let app = NSApplication::sharedApplication(self.mtm);
        let name = match settings.theme {
            Theme::Auto => None,
            Theme::Light => Some(unsafe { NSAppearanceNameAqua }),
            Theme::Dark => Some(unsafe { NSAppearanceNameDarkAqua }),
        };
        let appearance = name.and_then(NSAppearance::appearanceNamed);
        app.setAppearance(appearance.as_deref());
        let bar = menu::build(self.mtm, &settings);
        app.setMainMenu(Some(&bar));
        let windows = bar.itemWithTitle(&NSString::from_str(menu::WINDOWS));
        app.setWindowsMenu(windows.and_then(|item| item.submenu()).as_deref());
    }
}
