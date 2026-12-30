use std::{fs, io, path::Path};

use objc2_foundation::NSString;

use super::Files;
use crate::core::{links, volumes};

impl Files {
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

    pub(super) fn open_link(&self, target: &str) {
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
}
