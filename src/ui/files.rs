use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::HashMap,
    fs, io,
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
};

use objc2::rc::Retained;
use objc2_app_kit::NSWindow;
use objc2_foundation::NSString;

use super::editor::{Editor, Place};
use crate::core::{
    files::{self, fingerprint},
    links, volumes,
    watch::Watch,
};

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
    fn show_error(&self, title: &str, reason: &str);
}

struct Document {
    path: PathBuf,
    seen: u64,
    is_on_disk: bool,
    kept: Option<Kept>,
}

impl Document {
    fn differs(&self, mark: u64) -> bool {
        mark != if self.is_on_disk {
            self.seen
        } else {
            fingerprint("")
        }
    }

    fn see(&mut self, mark: u64) {
        self.seen = mark;
        self.is_on_disk = true;
    }
}

struct Kept {
    text: Option<String>,
    place: Place,
}

pub struct Files {
    window: Retained<NSWindow>,
    editor: Retained<Editor>,
    ask: Box<dyn Ask>,
    documents: RefCell<Vec<Document>>,
    current: Cell<Option<usize>>,
    watch: RefCell<Option<Watch>>,
    is_asking: Cell<bool>,
    on_disk_change: fn(),
    on_change: OnceCell<Box<dyn Fn()>>,
    recent: RefCell<Vec<PathBuf>>,
}

impl Files {
    pub fn new(
        window: Retained<NSWindow>,
        editor: Retained<Editor>,
        ask: Box<dyn Ask>,
        on_disk_change: fn(),
    ) -> Rc<Self> {
        let files = Rc::new(Self {
            window,
            editor,
            ask,
            documents: RefCell::default(),
            current: Cell::new(None),
            watch: RefCell::default(),
            is_asking: Cell::new(false),
            on_disk_change,
            on_change: OnceCell::new(),
            recent: RefCell::default(),
        });
        let weak = Rc::downgrade(&files);
        files.editor.on_edited(move || {
            if let Some(files) = weak.upgrade() {
                files.show_state();
            }
        });
        let weak = Rc::downgrade(&files);
        files.editor.on_link(move |target| {
            if let Some(files) = weak.upgrade() {
                files.open_link(target);
            }
        });
        files
    }

    pub fn on_change(&self, call: impl Fn() + 'static) {
        let _ = self.on_change.set(Box::new(call));
    }

    pub fn current_path(&self) -> Option<PathBuf> {
        Some(self.documents.borrow()[self.current.get()?].path.clone())
    }

    pub fn recent_paths(&self) -> Vec<PathBuf> {
        self.recent.borrow().clone()
    }

    pub fn edited_paths(&self) -> Vec<PathBuf> {
        let is_current_edited = self.is_edited();
        let documents = self.documents.borrow();
        let edited = documents.iter().enumerate().filter(|(index, document)| {
            if self.current.get() == Some(*index) {
                is_current_edited
            } else {
                document.kept.as_ref().is_some_and(|kept| kept.text.is_some())
            }
        });
        edited.map(|(_, document)| document.path.clone()).collect()
    }

    pub fn unsaved_texts(&self) -> HashMap<PathBuf, String> {
        let current = self
            .current_path()
            .filter(|_| self.is_edited())
            .map(|path| (path, self.editor.source()));
        let documents = self.documents.borrow();
        let kept = documents.iter().filter_map(|document| {
            let text = document.kept.as_ref()?.text.clone()?;
            Some((document.path.clone(), text))
        });
        kept.chain(current).collect()
    }

    pub fn reveal(&self, place: Range<usize>) {
        self.editor.reveal(place);
    }

    pub fn editor(&self) -> &Editor {
        &self.editor
    }

    pub fn has_document(&self) -> bool {
        self.current.get().is_some()
    }

    pub fn current_folder(&self) -> Option<PathBuf> {
        let documents = self.documents.borrow();
        let path = &documents[self.current.get()?].path;
        Some(folder_of(path))
    }

    pub fn open_existing(&self, path: &Path) -> bool {
        let is_kept = || {
            let documents = self.documents.borrow();
            let mut known = documents
                .iter()
                .enumerate()
                .filter(|(_, document)| files::same_file(&document.path, path));
            known.any(|(index, document)| {
                self.current.get() == Some(index)
                    || document.kept.as_ref().is_some_and(|kept| kept.text.is_some())
            })
        };
        if !path.exists() && !is_kept() {
            self.error(
                "Cannot open",
                path,
                &io::Error::other("the file no longer exists"),
            );
            return false;
        }
        self.open(path)
    }

    pub fn open(&self, path: &Path) -> bool {
        let known = {
            let documents = self.documents.borrow();
            documents
                .iter()
                .position(|document| files::same_file(&document.path, path))
        };
        if known.is_some() && known == self.current.get() {
            return true;
        }
        let kept = known.and_then(|index| self.documents.borrow_mut()[index].kept.take());
        let (text, place, is_edited) = match kept {
            Some(Kept {
                text: Some(text),
                place,
            }) => (text, Some(place), true),
            kept => match files::read(path) {
                Ok(text) => (text, kept.map(|kept| kept.place), false),
                Err(error) if error.kind() == io::ErrorKind::NotFound && !path.is_symlink() => {
                    (String::new(), None, false)
                }
                Err(error) => {
                    self.error("Cannot open", path, &error);
                    return false;
                }
            },
        };
        self.keep_current();
        let index = {
            let mut documents = self.documents.borrow_mut();
            let mark = fingerprint(&text);
            let index = known.unwrap_or_else(|| {
                documents.push(Document {
                    path: files::real_path(path),
                    seen: mark,
                    is_on_disk: path.exists(),
                    kept: None,
                });
                documents.len() - 1
            });
            if !is_edited {
                documents[index].seen = mark;
                documents[index].is_on_disk = path.exists();
            }
            index
        };
        self.current.set(Some(index));
        {
            let path = self.documents.borrow()[index].path.clone();
            let mut recent = self.recent.borrow_mut();
            recent.retain(|known| *known != path);
            recent.insert(0, path);
        }
        self.editor.load(&text, &folder_of(path));
        if let Some(place) = place {
            self.editor.go_to(&place);
        }
        self.watch_current();
        self.show_state();
        if is_edited {
            self.check_disk();
        }
        true
    }

    fn keep_current(&self) {
        let Some(index) = self.current.get() else {
            return;
        };
        let text = self.editor.source();
        let mut documents = self.documents.borrow_mut();
        let document = &mut documents[index];
        let is_edited = document.differs(fingerprint(&text));
        document.kept = Some(Kept {
            text: is_edited.then_some(text),
            place: self.editor.place(),
        });
    }

    pub fn is_edited(&self) -> bool {
        let Some(index) = self.current.get() else {
            return false;
        };
        self.documents.borrow()[index].differs(self.editor.text_mark())
    }

    fn show_state(&self) {
        let Some(index) = self.current.get() else {
            return;
        };
        let is_edited = self.is_edited();
        let documents = self.documents.borrow();
        let path = &documents[index].path;
        let name = name_of(path);
        let title = if is_edited { format!("{name} •") } else { name };
        self.window.setTitle(&NSString::from_str(&title));
        self.window.setDocumentEdited(is_edited);
        drop(documents);
        if let Some(call) = self.on_change.get() {
            call();
        }
    }

    fn watch_current(&self) {
        let path = self
            .current
            .get()
            .map(|index| self.documents.borrow()[index].path.clone());
        let notify = self.on_disk_change;
        *self.watch.borrow_mut() = path.and_then(|path| Watch::new(&path, notify));
    }

    pub fn save(&self) -> bool {
        let Some(index) = self.current.get() else {
            return false;
        };
        self.editor.finish_input();
        let text = self.editor.source();
        self.write(index, &text)
    }

    fn write(&self, index: usize, text: &str) -> bool {
        let path = self.documents.borrow()[index].path.clone();
        let now = files::read(&path).ok().map(|text| fingerprint(&text));
        let is_known = {
            let document = &self.documents.borrow()[index];
            document.is_on_disk && now == Some(document.seen)
        };
        let is_changed_elsewhere = path.exists() && !is_known && now != Some(fingerprint(text));
        if is_changed_elsewhere && !self.asking(|ask| ask.whether_to_overwrite(&name_of(&path))) {
            return false;
        }
        if let Err(error) = files::write(&path, text) {
            self.error("Cannot save", &path, &error);
            return false;
        }
        self.documents.borrow_mut()[index].see(fingerprint(text));
        self.show_state();
        true
    }

    pub fn check_disk(&self) {
        if self.is_asking.get() {
            return;
        }
        let Some(index) = self.current.get() else {
            return;
        };
        let (path, seen, is_on_disk) = {
            let document = &self.documents.borrow()[index];
            (document.path.clone(), document.seen, document.is_on_disk)
        };
        let text = match files::read(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound && is_on_disk => {
                self.documents.borrow_mut()[index].is_on_disk = false;
                self.show_state();
                return;
            }
            Err(_) => return,
        };
        let mark = fingerprint(&text);
        if is_on_disk && mark == seen {
            return;
        }
        self.editor.finish_input();
        let is_edited = ![seen, mark].contains(&self.editor.text_mark());
        let reload = !is_edited || self.asking(|ask| ask.whether_to_reload(&name_of(&path)));
        self.documents.borrow_mut()[index].see(mark);
        if reload && self.current.get() == Some(index) {
            self.editor.replace_all(&text);
        } else if reload {
            self.documents.borrow_mut()[index].kept = None;
        }
        self.show_state();
        if is_edited {
            self.check_disk();
        }
    }

    pub fn may_close(&self) -> bool {
        self.editor.finish_input();
        let edited: Vec<usize> = {
            let documents = self.documents.borrow();
            (0..documents.len())
                .filter(|&index| {
                    let is_kept = documents[index]
                        .kept
                        .as_ref()
                        .is_some_and(|kept| kept.text.is_some());
                    let is_current = self.current.get() == Some(index);
                    if is_current { self.is_edited() } else { is_kept }
                })
                .collect()
        };
        for index in edited {
            let name = name_of(&self.documents.borrow()[index].path);
            match self.asking(|ask| ask.about_unsaved(&name)) {
                Unsaved::Cancel => return false,
                Unsaved::Discard => {}
                Unsaved::Save => {
                    let kept = self.documents.borrow()[index]
                        .kept
                        .as_ref()
                        .and_then(|kept| kept.text.clone());
                    let is_current = self.current.get() == Some(index);
                    let text = if is_current {
                        Some(self.editor.source())
                    } else {
                        kept
                    };
                    if text.is_some_and(|text| !self.write(index, &text)) {
                        return false;
                    }
                    if !is_current && let Some(kept) = &mut self.documents.borrow_mut()[index].kept {
                        kept.text = None;
                    }
                }
            }
        }
        true
    }

    fn open_link(&self, target: &str) {
        let Some(document) = links::local_document(target) else {
            return;
        };
        let document = NSString::from_str(document);
        let document = document.stringByRemovingPercentEncoding().unwrap_or(document);
        let folder = self.current_folder().unwrap_or_default();
        match volumes::local_file(&folder, &document.to_string()) {
            Some(path) => {
                self.open(&path);
            }
            None => {
                let path = folder.join(document.to_string());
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

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

fn folder_of(path: &Path) -> PathBuf {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    path.parent().unwrap_or(Path::new("/")).to_owned()
}
