use std::{fs, io::Read, ops::Range, path::Path, rc::Rc};

use objc2::rc::Retained;

use super::{Files, Preview, Tab, folder_of};
use crate::{
    core::{
        files::{self, fingerprint},
        formats::Format,
        volumes,
    },
    ui::{editor::Editor, theme},
};

const LARGEST_PREVIEW: u64 = 1 << 17;

impl Files {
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
