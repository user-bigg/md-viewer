use std::{
    cell::{Cell, RefCell},
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, Instant},
};

use md_viewer::ui::{
    editor::Editor,
    files::{Ask, Files, Unsaved},
};
use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSTextInputClient, NSTextSelectionDataSource, NSWindow,
    NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRange, NSRect, NSSize, NSString};

static DISK_CHANGES: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Default)]
struct Answers {
    unsaved: Rc<Cell<Option<Unsaved>>>,
    reload: Rc<Cell<bool>>,
    overwrite: Rc<Cell<bool>>,
    asked: Rc<RefCell<Vec<String>>>,
}

impl Answers {
    fn note(&self, question: String) {
        self.asked.borrow_mut().push(question);
    }

    fn take(&self) -> Vec<String> {
        self.asked.take()
    }
}

impl Ask for Answers {
    fn about_unsaved(&self, name: &str) -> Unsaved {
        self.note(format!("unsaved {name}"));
        self.unsaved.get().expect("the question is expected")
    }

    fn whether_to_reload(&self, name: &str) -> bool {
        self.note(format!("reload {name}"));
        self.reload.get()
    }

    fn whether_to_overwrite(&self, name: &str) -> bool {
        self.note(format!("overwrite {name}"));
        self.overwrite.get()
    }

    fn show_error(&self, title: &str, reason: &str) {
        self.note(format!("{title}: {reason}"));
    }
}

struct Desk {
    folder: PathBuf,
    window: Retained<NSWindow>,
    editor: Retained<Editor>,
    files: Rc<Files>,
    answers: Answers,
}

impl Desk {
    fn new(mtm: MainThreadMarker, name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("mdv-app-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let frame = NSRect::new(NSPoint::ZERO, NSSize::new(900.0, 700.0));
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                frame,
                NSWindowStyleMask::Titled,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        unsafe { window.setReleasedWhenClosed(false) };
        let editor = Editor::new(mtm, frame);
        window.setContentView(Some(&editor.in_scroll_view(mtm, frame)));
        let answers = Answers::default();
        let changed = || {
            DISK_CHANGES.fetch_add(1, Ordering::Relaxed);
        };
        let files = Files::new(window.clone(), editor.clone(), Box::new(answers.clone()), changed);
        Self {
            folder,
            window,
            editor,
            files,
            answers,
        }
    }

    fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.folder.join(name);
        fs::write(&path, text).unwrap();
        path
    }

    fn type_at(&self, location: usize, text: &str) {
        self.editor.setEditable(true);
        self.window.makeFirstResponder(Some(&self.editor));
        self.editor.setSelectedRange(NSRange::new(location, 0));
        let range = NSRange::new(location, 0);
        unsafe {
            self.editor
                .insertText_replacementRange(&NSString::from_str(text), range);
        }
    }

    fn title(&self) -> String {
        self.window.title().to_string()
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn main() {
    let mtm = MainThreadMarker::new().unwrap();
    NSApplication::sharedApplication(mtm);
    saving(&Desk::new(mtm, "saving"));
    switching(&Desk::new(mtm, "switching"));
    outside_changes(&Desk::new(mtm, "outside"));
    closing(&Desk::new(mtm, "closing"));
    links_and_errors(&Desk::new(mtm, "links"));
    println!("files test passed");
}

fn saving(desk: &Desk) {
    let source = "\u{feff}# Привет\r\n\r\n- a\r\n";
    let path = desk.file("a.md", source);
    assert!(desk.files.open(&path));
    assert_eq!(desk.title(), "a.md");
    assert!(!desk.window.isDocumentEdited());
    assert!(desk.files.save());
    assert_eq!(
        fs::read(&path).unwrap(),
        source.as_bytes(),
        "saving untouched text changes nothing"
    );

    desk.type_at(2, "!");
    assert_eq!(desk.title(), "a.md •");
    assert!(desk.window.isDocumentEdited());
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        source,
        "nothing is written before saving"
    );
    desk.editor.undoManager().unwrap().undo();
    assert_eq!(desk.title(), "a.md", "undo brings the saved state back");

    desk.type_at(2, "!");
    assert!(desk.files.save());
    assert_eq!(desk.title(), "a.md");
    assert_eq!(fs::read_to_string(&path).unwrap(), source.replace("# ", "# !"));

    let new = desk.folder.join("new.md");
    assert!(desk.files.open(&new));
    assert!(!new.exists(), "a new file appears only when it is saved");
    desk.type_at(0, "text");
    assert!(desk.files.save());
    assert_eq!(fs::read_to_string(&new).unwrap(), "text");
    assert!(desk.answers.take().is_empty());
}

fn switching(desk: &Desk) {
    let long = "text\n\n".repeat(300);
    let (a, b) = (desk.file("a.md", &long), desk.file("b.md", "bbb"));
    desk.files.open(&a);
    desk.type_at(900, "XYZ");
    desk.editor.scrollRangeToVisible(NSRange::new(900, 0));
    let top_line = || {
        let clip = desk.editor.enclosingScrollView().unwrap().contentView();
        let manager = desk.editor.textLayoutManager().unwrap();
        let top = clip.bounds().origin.y - 48.0;
        let line = manager
            .textLayoutFragmentForPosition(NSPoint::new(100.0, top))
            .unwrap();
        let start = line.rangeInElement().location();
        let location = manager.offsetFromLocation_toLocation(&manager.documentRange().location(), &start);
        (location, (line.layoutFragmentFrame().origin.y - top).round())
    };
    let top = top_line();
    assert!(top.0 > 300);

    desk.files.open(&b);
    assert_eq!(desk.editor.source(), "bbb");
    assert_eq!(desk.title(), "b.md");
    desk.files.open(&desk.folder.join("./a.md"));
    assert!(
        desk.editor.source().contains("XYZ"),
        "unsaved text survives switching"
    );
    assert_eq!(desk.title(), "a.md •");
    assert_eq!(desk.editor.selectedRange().location, 903);
    assert_eq!(top_line(), top, "the page returns to the same line");
    assert_eq!(fs::read_to_string(&a).unwrap(), long);
}

fn outside_changes(desk: &Desk) {
    let path = desk.file("a.md", "one 👋\n\ntwo\n");
    desk.files.open(&path);
    std::thread::sleep(Duration::from_millis(100));
    let before = DISK_CHANGES.load(Ordering::Relaxed);
    fs::write(&path, "one 👍\n\nnew\n\ntwo\n").unwrap();
    let started = Instant::now();
    while DISK_CHANGES.load(Ordering::Relaxed) == before && started.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        DISK_CHANGES.load(Ordering::Relaxed) > before,
        "the change is noticed"
    );
    desk.files.check_disk();
    assert_eq!(desk.editor.source(), "one 👍\n\nnew\n\ntwo\n");
    assert_eq!(desk.title(), "a.md");
    assert!(
        desk.answers.take().is_empty(),
        "no question without unsaved edits"
    );

    desk.type_at(0, "mine ");
    fs::write(&path, "theirs").unwrap();
    desk.files.check_disk();
    assert_eq!(desk.answers.take(), ["reload a.md"]);
    assert!(desk.editor.source().starts_with("mine one"));
    desk.files.check_disk();
    assert!(
        desk.answers.take().is_empty(),
        "the same change is asked about once"
    );
    assert!(desk.files.save(), "keeping my version allows saving it");
    assert!(fs::read_to_string(&path).unwrap().starts_with("mine one"));

    desk.type_at(0, "again ");
    fs::write(&path, "theirs 2").unwrap();
    assert!(!desk.files.save());
    assert_eq!(desk.answers.take(), ["overwrite a.md"]);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "theirs 2",
        "a refused save writes nothing"
    );
    desk.answers.reload.set(true);
    desk.files.check_disk();
    assert_eq!(desk.editor.source(), "theirs 2");
    assert_eq!(desk.title(), "a.md");
    desk.answers.take();

    fs::remove_file(&path).unwrap();
    desk.files.check_disk();
    assert_eq!(desk.editor.source(), "theirs 2", "a deleted file stays open");
    assert!(desk.files.save());
    assert_eq!(fs::read_to_string(&path).unwrap(), "theirs 2");
}

fn closing(desk: &Desk) {
    let (a, b) = (desk.file("a.md", "aaa"), desk.file("b.md", "bbb"));
    desk.files.open(&a);
    assert!(desk.files.may_close());
    assert!(desk.answers.take().is_empty());
    desk.type_at(0, "1");
    desk.files.open(&b);
    desk.type_at(0, "2");

    desk.answers.unsaved.set(Some(Unsaved::Cancel));
    assert!(!desk.files.may_close());
    assert_eq!(desk.answers.take(), ["unsaved a.md"]);
    desk.answers.unsaved.set(Some(Unsaved::Discard));
    assert!(desk.files.may_close());
    assert_eq!(fs::read_to_string(&a).unwrap(), "aaa");
    desk.answers.take();
    desk.answers.unsaved.set(Some(Unsaved::Save));
    assert!(desk.files.may_close());
    assert_eq!(desk.answers.take(), ["unsaved a.md", "unsaved b.md"]);
    assert_eq!(fs::read_to_string(&a).unwrap(), "1aaa");
    assert_eq!(fs::read_to_string(&b).unwrap(), "2bbb");
    assert!(desk.files.may_close());
    assert!(desk.answers.take().is_empty());
}

fn links_and_errors(desk: &Desk) {
    let main = desk.file("main.md", "[next](other%20file.md#part) [gone](gone.md)");
    desk.file("other file.md", "other");
    desk.files.open(&main);
    let origin = desk.editor.textContainerOrigin();
    let target = |x: f64| {
        desk.editor
            .link_at(NSPoint::new(origin.x + 80.0 + x, origin.y + 14.0))
    };
    assert_eq!(target(5.0).unwrap().1, "other%20file.md#part");
    desk.editor.open_target("gone.md");
    let asked = desk.answers.take();
    assert!(asked[0].contains("Cannot open “gone.md”"), "{asked:?}");
    desk.editor.open_target("other%20file.md#part");
    assert_eq!(desk.title(), "other file.md");

    let binary = desk.folder.join("binary.md");
    fs::write(&binary, [0xFF, 0xFE]).unwrap();
    assert!(!desk.files.open(&binary));
    assert!(desk.answers.take()[0].contains("UTF-8"));
    assert_eq!(
        desk.editor.source(),
        "other",
        "a failed open keeps the current file"
    );
    assert!(!desk.files.open(Path::new("/dev/null")));
    desk.answers.take();
}
