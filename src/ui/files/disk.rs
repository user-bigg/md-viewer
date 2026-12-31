use std::{
    fs,
    io::{self, Write},
    path::Path,
    rc::Rc,
};

use super::{Draft, Files, SettingsPage, Tab, Text, Unsaved, folder_of, name_of};
use crate::{
    core::{
        files::{self, fingerprint},
        formats::{self, Format},
        settings,
        watch::Watch,
    },
    ui::exhibit::Exhibit,
};

impl Files {
    pub(super) fn find_lost(&self) {
        for tab in self.all() {
            let is_kept = tab.is_new.get() || tab.draft.get().is_some() || tab.is_exhibit();
            if tab.is_on_disk.get() && !is_kept && files::open(&tab.path.borrow()).is_err() {
                tab.is_on_disk.set(false);
                tab.is_temporary.set(false);
            }
        }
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

    pub(super) fn watch_current(&self) {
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
        if !tab.is_document.get() && path.is_file() && is_exhibit(read_page(&path)) {
            let reason = io::Error::other("another program put a file there that is not text");
            self.error("Cannot save", &path, &reason);
            return false;
        }
        let shown = tab.editor.source();
        let text = match tab.is_settings.get() {
            true => settings::without_offer(&shown),
            false => shown.clone(),
        };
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
        tab.see(fingerprint(&shown));
        if text != shown {
            tab.draft.set(Some(Draft {
                disk: fingerprint(&text),
                keeps_copy: false,
            }));
        }
        tab.keeps_undo.set(false);
        self.show_state();
        true
    }

    pub fn refresh_settings(&self, page: impl Fn(&str) -> String) {
        let tab = self.all().into_iter().find(|tab| tab.is_settings.get());
        let Some(tab) = tab.filter(|tab| !tab.is_edited()) else {
            return;
        };
        let shown = tab.editor.source();
        let text = page(&shown);
        if text == shown {
            return;
        }
        let draft = tab.draft.get().unwrap_or(Draft {
            disk: tab.seen.get(),
            keeps_copy: false,
        });
        tab.draft.set(Some(draft));
        tab.seen.set(fingerprint(&text));
        tab.editor.replace_all(&text);
        self.show_state();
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
        if !tab.is_document.get() && self.follow_kind(tab) {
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
            match &whole {
                Some(page) => tab.editor.replace_all(&page.text),
                None if is_edited || tab.keeps_undo.get() || !is_on_disk => {
                    tab.keeps_undo.set(true);
                    tab.editor.replace_with_undo(&text);
                }
                None => tab.editor.replace_all(&text),
            }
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

    pub(super) fn may_lose(&self, tab: &Rc<Tab>) -> bool {
        match self.asking(|ask| ask.about_unsaved(&tab.name())) {
            Unsaved::Cancel => false,
            Unsaved::Discard => true,
            Unsaved::Save => self.save_tab(tab),
        }
    }
}

pub(super) fn read_page(path: &Path) -> io::Result<Text> {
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

pub(super) fn stamp(path: &Path) -> u64 {
    let metadata = path.metadata().ok();
    let state = metadata.map(|metadata| (metadata.len(), metadata.modified().ok()));
    fingerprint(&format!("{state:?}"))
}

pub(super) fn disk_state(path: &Path) -> u64 {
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
