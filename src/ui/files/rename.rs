use std::{
    path::{Path, PathBuf},
    rc::Rc,
};

use super::{Files, Tab, disk::read_page};
use crate::core::{files, formats::Format, paths};

impl Files {
    pub fn can_rename(&self) -> bool {
        let tab = self.current().filter(|_| !self.is_in_past());
        tab.is_some_and(|tab| !tab.is_settings.get() && !tab.is_new.get())
    }

    pub fn is_unnamed(&self) -> bool {
        self.current().is_some_and(|tab| tab.is_new.get())
    }

    pub fn rename_problem(&self, name: &str) -> Option<String> {
        self.new_path(&self.current_path()?, name).err()
    }

    fn new_path(&self, old: &Path, name: &str) -> Result<PathBuf, String> {
        let new = paths::renamed(old, name)?;
        let is_elsewhere = |path: &Path| self.is_open_elsewhere.get().is_some_and(|is_open| is_open(path));
        if !files::same_file(old, &new) && (self.tab_of(&new).is_some() || is_elsewhere(&new)) {
            let name = new.file_name().unwrap_or_default().to_string_lossy();
            return Err(format!("“{name}” is open in another tab"));
        }
        Ok(new)
    }

    pub fn rename(&self, name: &str) -> Result<(), String> {
        let Some(tab) = self.current().filter(|_| self.can_rename()) else {
            return Ok(());
        };
        tab.editor.finish_input();
        let old = tab.path();
        let new = self.new_path(&old, name)?;
        if new == old {
            return Ok(());
        }
        if !old.exists() {
            return Err("The file is no longer on the disk".to_owned());
        }
        if Format::of(&old) != Format::of(&new) && (tab.is_edited() || tab.keeps_undo.get()) {
            return Err("Save the text before changing the kind of the file".to_owned());
        }
        paths::rename(&old, &new).map_err(|error| format!("Cannot rename: {error}"))?;
        self.follow_rename(&old, &new);
        if let Some(call) = self.on_rename.get() {
            call(&old, &new);
        }
        Ok(())
    }

    pub fn follow_rename(&self, old: &Path, new: &Path) {
        let tabs = self.all();
        let renamed: Vec<Rc<Tab>> = tabs
            .into_iter()
            .filter(|tab| !tab.is_new.get() && *tab.path.borrow() == old)
            .collect();
        self.recent.borrow_mut().retain(|known| known != new);
        for known in self.recent.borrow_mut().iter_mut().filter(|known| **known == old) {
            new.clone_into(known);
        }
        for closed in self
            .closed
            .borrow_mut()
            .iter_mut()
            .filter(|closed| closed.path == old)
        {
            new.clone_into(&mut closed.path);
        }
        let place = self.places.borrow_mut().remove(old);
        if let Some(place) = place {
            self.places.borrow_mut().insert(new.to_owned(), place);
        }
        self.trail.borrow_mut().rename(old, new);
        if renamed.is_empty() {
            return;
        }
        for tab in &renamed {
            new.clone_into(&mut tab.path.borrow_mut());
            tab.is_temporary.set(false);
            if Format::of(old) != Format::of(new) && !tab.is_edited() {
                tab.is_document.set(Format::of(new) == Format::Markdown);
                if let Ok(page) = read_page(new) {
                    self.fill(tab, &page);
                }
            }
        }
        self.watch_current();
        self.show_state();
    }
}
