use std::{path::Path, rc::Rc};

use super::{Files, Tab};

impl Files {
    pub(super) fn beside(&self) -> Vec<Rc<Tab>> {
        let group = self.group.borrow();
        let mut tabs = self.all();
        tabs.retain(|tab| group.iter().any(|known| Rc::ptr_eq(known, tab)));
        tabs
    }

    pub(super) fn is_beside(&self, tab: &Rc<Tab>) -> bool {
        self.group.borrow().iter().any(|known| Rc::ptr_eq(known, tab))
    }

    pub(super) fn toggle_beside(&self, tab: &Rc<Tab>) {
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

    pub(super) fn most_recent(&self, tabs: &[Rc<Tab>]) -> Option<Rc<Tab>> {
        let recent = self.recent.borrow();
        let mut known = recent.iter();
        let found = known.find_map(|path| tabs.iter().find(|tab| *tab.path.borrow() == *path));
        found.or_else(|| tabs.first()).cloned()
    }

    pub(super) fn show_pages(&self) {
        let tabs = self.beside();
        let current = tabs.iter().position(|tab| self.is_current(tab)).unwrap_or(0);
        let pages = tabs.iter().map(|tab| tab.scroll.clone()).collect();
        self.stage.show(pages, current);
        self.fit_look();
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
}
