use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
};

use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{NSApplication, NSModalResponseOK, NSSavePanel, NSWindow};
use objc2_foundation::{NSArray, NSString, NSURL};

use super::{
    background,
    palette::{Mode, Palette},
    question::Question,
};
use crate::core::{
    paths::{self, Wanted},
    search::{Found, Kind},
    workspace::{EXTENSIONS, is_markdown},
};

const MOST_FOLDERS: usize = 4;

#[derive(Clone)]
enum Answer {
    Place(PathBuf),
    Finder,
}

pub fn finder_row() -> Found {
    Found::named("Choose in Finder…".to_owned(), PathBuf::new(), Kind::Finder)
}

pub fn decomposed(query: &str) -> String {
    NSString::from_str(query)
        .decomposedStringWithCanonicalMapping()
        .to_string()
}

pub fn ask(
    mtm: MainThreadMarker,
    parent: Option<&NSWindow>,
    usual: &Path,
    recent: &[PathBuf],
) -> Option<PathBuf> {
    let home = std::env::home_dir().unwrap_or_default();
    let base = usual.parent().unwrap_or(Path::new("/")).to_owned();
    let answer: Rc<RefCell<Option<Answer>>> = Rc::default();
    let first = Rc::new(RefCell::new(paths::shortened(usual, &home)));
    let palette = panel(mtm, &home, &base, &answer, &first, recent);
    loop {
        answer.take();
        let text = first.borrow().clone();
        palette.open_with(Mode::Save, parent, &text);
        NSApplication::sharedApplication(mtm).runModalForWindow(palette.window());
        palette.close();
        if let Some(parent) = parent.filter(|parent| parent.isVisible()) {
            parent.makeKeyWindow();
        }
        match answer.take()? {
            Answer::Finder => return in_finder(mtm, usual),
            Answer::Place(path) if !path.exists() || may_replace(mtm, parent, &path) => return Some(path),
            Answer::Place(path) => *first.borrow_mut() = paths::shortened(&path, &home),
        }
    }
}

fn panel(
    mtm: MainThreadMarker,
    home: &Path,
    base: &Path,
    answer: &Rc<RefCell<Option<Answer>>>,
    first: &Rc<RefCell<String>>,
    recent: &[PathBuf],
) -> Retained<Palette> {
    let palette = Palette::new(mtm);
    let mut folders = vec![base.to_owned()];
    for folder in recent.iter().filter_map(|path| path.parent()) {
        if folders.len() < MOST_FOLDERS && !folders.iter().any(|known| known == folder) {
            folders.push(folder.to_owned());
        }
    }
    let usual_rows: Vec<Found> = folders
        .into_iter()
        .map(|folder| Found::named(paths::shortened(&folder, home), folder, Kind::Folder))
        .chain([finder_row()])
        .collect();

    let (weak, first) = (objc2::rc::Weak::from(&*palette), first.clone());
    let (home_of_query, base_of_query) = (home.to_owned(), base.to_owned());
    let asked = Rc::new(Cell::new(0));
    palette.on_query(move |_, query| {
        asked.set(asked.get() + 1);
        let Some(palette) = weak.load() else {
            return;
        };
        if *query == *first.borrow() {
            palette.show_found(usual_rows.clone());
            return;
        }
        let (query, home, base) = (query.to_owned(), home_of_query.clone(), base_of_query.clone());
        let job = move || paths::matching(&query, &home, &base, Wanted::Folders, decomposed);
        let (weak, number, asked) = (weak.clone(), asked.get(), asked.clone());
        background::run(mtm, job, move |mut found| {
            if let Some(palette) = weak.load().filter(|_| asked.get() == number) {
                found.push(finder_row());
                palette.show_found(found);
            }
        });
    });

    let given = answer.clone();
    palette.on_choice(move |found| {
        if found.kind == Kind::Finder {
            *given.borrow_mut() = Some(Answer::Finder);
        }
    });
    let (given, home, base) = (answer.clone(), home.to_owned(), base.to_owned());
    palette.on_text(move |text| {
        *given.borrow_mut() = Some(Answer::Place(chosen(text, &home, &base)?));
        Ok(())
    });
    palette.on_close(move |_| NSApplication::sharedApplication(mtm).stopModal());
    palette
}

fn chosen(text: &str, home: &Path, base: &Path) -> Result<PathBuf, String> {
    let name = paths::split(text).1.trim_end();
    if matches!(name, "" | "." | "..") {
        return Err("Type a name for the file".to_owned());
    }
    let folder = paths::expanded(paths::split(text).0, home, base);
    if !folder.is_dir() {
        return Err("There is no such folder".to_owned());
    }
    let name = match is_markdown(name) {
        true => name.to_owned(),
        false => format!("{}.md", name.trim_end_matches('.')),
    };
    let path = folder.join(name);
    match path.is_dir() {
        true => Err("There is a folder with this name".to_owned()),
        false => Ok(path),
    }
}

fn may_replace(mtm: MainThreadMarker, parent: Option<&NSWindow>, path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let question = Question {
        title: &format!("Replace “{name}”?"),
        text: "A file with this name is already there. Its text will be lost.",
        answers: &["Replace", "Cancel"],
        chosen: 1,
        on_escape: 1,
        is_sudden: false,
    };
    question.ask(mtm, parent) == 0
}

fn in_finder(mtm: MainThreadMarker, usual: &Path) -> Option<PathBuf> {
    let panel = NSSavePanel::savePanel(mtm);
    let types: Vec<_> = EXTENSIONS.into_iter().map(NSString::from_str).collect();
    #[allow(deprecated)]
    panel.setAllowedFileTypes(Some(&NSArray::from_retained_slice(&types)));
    if let (Some(folder), Some(name)) = (usual.parent(), usual.file_name()) {
        let folder = NSString::from_str(&folder.to_string_lossy());
        panel.setDirectoryURL(Some(&NSURL::fileURLWithPath_isDirectory(&folder, true)));
        panel.setNameFieldStringValue(&NSString::from_str(&name.to_string_lossy()));
    }
    if panel.runModal() != NSModalResponseOK {
        return None;
    }
    Some(PathBuf::from(panel.URL()?.path()?.to_string()))
}
