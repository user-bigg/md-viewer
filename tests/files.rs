use std::{
    cell::{Cell, RefCell},
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    rc::Rc,
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, Instant},
};

mod common;
use common::{Cases, wait};
use md_viewer::core::files;
use md_viewer::core::settings::{Action, Settings, Theme};
use md_viewer::ui::{
    app, desk,
    editor::Editor,
    files::{Ask, Files, SettingsPage, Unsaved},
    menu,
    opener::Opener,
    palette::Mode,
    settings::Preferences,
    tabs::Side,
};
use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained, sel};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSEvent, NSEventMask, NSEventModifierFlags, NSEventType, NSFont,
    NSFontAttributeName, NSFontDescriptorSymbolicTraits, NSStandardKeyBindingResponding, NSTextInputClient,
    NSTextSelectionDataSource, NSView, NSWindow, NSWindowButton, NSWindowStyleMask,
};
use objc2_foundation::{
    NSDate, NSNotFound, NSPoint, NSProcessInfo, NSRange, NSRect, NSRunLoop, NSSize, NSString,
};

static DISK_CHANGES: AtomicUsize = AtomicUsize::new(0);

type Event = Box<dyn Fn()>;

#[derive(Clone, Default)]
struct Answers {
    unsaved: Rc<Cell<Option<Unsaved>>>,
    reload: Rc<Cell<bool>>,
    overwrite: Rc<Cell<bool>>,
    place: Rc<RefCell<Option<PathBuf>>>,
    asked: Rc<RefCell<Vec<String>>>,
    meanwhile: Rc<RefCell<Option<Event>>>,
}

impl Answers {
    fn note(&self, question: String) {
        self.asked.borrow_mut().push(question);
        if let Some(happen) = self.meanwhile.take() {
            happen();
        }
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

    fn where_to_save(&self, usual: &Path) -> Option<PathBuf> {
        self.note(format!("where {}", usual.file_name().unwrap().display()));
        self.place.borrow().clone()
    }

    fn show_error(&self, title: &str, reason: &str) {
        self.note(format!("{title}: {reason}"));
    }
}

struct Desk {
    folder: PathBuf,
    window: Retained<NSWindow>,
    files: Rc<Files>,
    answers: Answers,
    pressed: RefCell<Option<Retained<NSView>>>,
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
        let answers = Answers::default();
        let changed = || {
            DISK_CHANGES.fetch_add(1, Ordering::Relaxed);
        };
        let files = Files::new(mtm, window.clone(), Box::new(answers.clone()), changed);
        window.setContentView(Some(&files.page()));
        Self {
            folder,
            window,
            files,
            answers,
            pressed: RefCell::default(),
        }
    }

    fn editor(&self) -> Retained<Editor> {
        self.files.editor().unwrap()
    }

    fn tabs(&self) -> Vec<String> {
        let tabs = self.files.bar().shown();
        let named = tabs.iter().map(|tab| match tab.is_current() {
            true => format!("[{}]", tab.text()),
            false => tab.text(),
        });
        named.collect()
    }

    fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.folder.join(name);
        fs::write(&path, text).unwrap();
        path
    }

    fn top_line(&self) -> (isize, f64) {
        let clip = self.editor().enclosingScrollView().unwrap().contentView();
        let manager = self.editor().textLayoutManager().unwrap();
        let top = clip.bounds().origin.y - 48.0;
        let line = manager
            .textLayoutFragmentForPosition(NSPoint::new(100.0, top))
            .unwrap();
        let start = line.rangeInElement().location();
        let location = manager.offsetFromLocation_toLocation(&manager.documentRange().location(), &start);
        (location, (line.layoutFragmentFrame().origin.y - top).round())
    }

    fn type_at(&self, location: usize, text: &str) {
        self.editor().setEditable(true);
        self.window.makeFirstResponder(Some(&self.editor()));
        self.editor().setSelectedRange(NSRange::new(location, 0));
        let range = NSRange::new(location, 0);
        unsafe {
            self.editor()
                .insertText_replacementRange(&NSString::from_str(text), range);
        }
    }

    fn compose(&self, text: &str) {
        self.editor().setEditable(true);
        self.window.makeFirstResponder(Some(&self.editor()));
        self.editor().setSelectedRange(NSRange::new(0, 0));
        let text = NSString::from_str(text);
        let nowhere = NSRange::new(NSNotFound as usize, 0);
        unsafe {
            self.editor().setMarkedText_selectedRange_replacementRange(
                &text,
                NSRange::new(text.length(), 0),
                nowhere,
            );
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
    let mut cases = Cases::new();
    cases.run("saving", || saving(&Desk::new(mtm, "saving")));
    cases.run("switching", || switching(&Desk::new(mtm, "switching")));
    cases.run("outside_changes", || outside_changes(&Desk::new(mtm, "outside")));
    cases.run("switching_during_a_question", || {
        switching_during_a_question(&Desk::new(mtm, "question"))
    });
    cases.run("changing_during_a_question", || {
        changing_during_a_question(&Desk::new(mtm, "twice"))
    });
    cases.run("keeping_my_version", || {
        keeping_my_version(&Desk::new(mtm, "mine"))
    });
    cases.run("deleted_file", || deleted_file(&Desk::new(mtm, "deleted")));
    cases.run("replaced_file", || replaced_file(&Desk::new(mtm, "replaced")));
    cases.run("change_during_composition", || {
        change_during_composition(&Desk::new(mtm, "composition"))
    });
    cases.run("missing_choice", || missing_choice(&Desk::new(mtm, "missing")));
    cases.run("failed_save", || failed_save(&Desk::new(mtm, "failed")));
    cases.run("undo_after_reload", || undo_after_reload(&Desk::new(mtm, "undo")));
    cases.run("byte_order_mark", || byte_order_mark(&Desk::new(mtm, "mark")));
    cases.run("unreadable_file", || {
        unreadable_file(&Desk::new(mtm, "unreadable"))
    });
    cases.run("odd_names", || odd_names(&Desk::new(mtm, "names")));
    cases.run("changes_in_other_files", || {
        changes_in_other_files(&Desk::new(mtm, "other"))
    });
    cases.run("closing", || closing(&Desk::new(mtm, "closing")));
    cases.run("switching_while_saving", || {
        switching_while_saving(&Desk::new(mtm, "saving2"))
    });
    cases.run("closing_during_composition", || {
        closing_during_composition(&Desk::new(mtm, "input"))
    });
    cases.run("links_and_errors", || links_and_errors(&Desk::new(mtm, "links")));
    cases.run("temporary_tab", || temporary_tab(&Desk::new(mtm, "temporary")));
    cases.run("own_undo", || own_undo(&Desk::new(mtm, "own-undo")));
    cases.run("closing_tabs", || closing_tabs(&Desk::new(mtm, "tabs")));
    cases.run("walking", || walking(&Desk::new(mtm, "walking")));
    cases.run("walking_in_a_file", || {
        walking_in_a_file(&Desk::new(mtm, "headings"))
    });
    cases.run("new_file", || new_file(&Desk::new(mtm, "new")));
    cases.run("forgetting_closed_pages", || {
        forgetting_closed_pages(&Desk::new(mtm, "memory"))
    });
    cases.run("lost_in_background", || {
        lost_in_background(&Desk::new(mtm, "lost"))
    });
    cases.run("cancelled_quit", || cancelled_quit(&Desk::new(mtm, "quit")));
    cases.run("settings_anywhere", || settings_anywhere(mtm));
    cases.run("offer_in_settings", || offer_in_settings(mtm));
    cases.run("clicking_tabs", || clicking_tabs(mtm));
    cases.run("pages_beside", || pages_beside(mtm));
    cases.run("closing_near_a_split", || closing_near_a_split(mtm));
    cases.run("reading_mode", || reading_mode(&Desk::new(mtm, "reading")));
    cases.run("other_formats", || other_formats(&Desk::new(mtm, "formats")));
    cases.run("walking_through_versions", || {
        walking_through_versions(&Desk::new(mtm, "versions"))
    });
    cases.run("separate_windows", || separate_windows(mtm));
    cases.run("check_settings", || check_settings(mtm));
    cases.run("saving_while_composing", || {
        saving_while_composing(&Desk::new(mtm, "saving_while_composing"))
    });
    cases.run("overwriting_other_kinds", || {
        overwriting_other_kinds(&Desk::new(mtm, "overwriting_other_kinds"))
    });
    cases.run("unwritable_place", || {
        unwritable_place(&Desk::new(mtm, "unwritable_place"))
    });
    cases.run("neighbour_goes_away", || {
        neighbour_goes_away(&Desk::new(mtm, "neighbour_goes_away"))
    });
    cases.run("settings_changed_elsewhere", || {
        settings_changed_elsewhere(&Desk::new(mtm, "settings_changed_elsewhere"))
    });
    cases.run("undo_before_a_key", || {
        undo_before_a_key(&Desk::new(mtm, "undo_before_a_key"))
    });
    cases.run("cutting_cells", || {
        cutting_cells(&Desk::new(mtm, "cutting_cells"))
    });
    cases.run("marks_in_other_scripts", || {
        marks_in_other_scripts(&Desk::new(mtm, "marks_in_other_scripts"))
    });
    cases.run("clicking_versions", || clicking_versions(mtm));
    cases.run("comparing_versions", || comparing_versions(mtm));
    cases.run("many_tabs", || many_tabs(mtm));
    cases.run("palette_while_composing", || palette_while_composing(mtm));
    cases.finish("files");
}

fn palette_while_composing(mtm: MainThreadMarker) {
    let base = Desk::new(mtm, "composing");
    let path = base.file("a.md", "**bold** text");
    let ask = Box::new(base.answers.clone());
    let desk = desk::Desk::new(mtm, ask, base.folder.join("settings.md"), || {}, None);
    desk.files.open(&path);
    let editor = desk.files.editor().unwrap();
    editor.setEditable(true);
    desk.window.makeFirstResponder(Some(&editor));
    editor.setSelectedRange(NSRange::new(8, 0));
    let nowhere = NSRange::new(NSNotFound as usize, 0);
    let text = NSString::from_str(" **に**");
    unsafe {
        editor.setMarkedText_selectedRange_replacementRange(&text, NSRange::new(6, 0), nowhere);
    }
    desk.browser.open_palette(Mode::Names);
    assert!(!editor.hasMarkedText(), "the palette ends the input");
    assert_eq!(editor.source(), "**bold** **に** text");
    let storage = unsafe { editor.textStorage() }.unwrap();
    let font =
        unsafe { storage.attribute_atIndex_effectiveRange(NSFontAttributeName, 11, std::ptr::null_mut()) };
    let traits = font
        .unwrap()
        .downcast::<NSFont>()
        .unwrap()
        .fontDescriptor()
        .symbolicTraits();
    assert!(
        traits.contains(NSFontDescriptorSymbolicTraits::TraitBold),
        "the typed text is styled at once"
    );
    desk.browser.palette().close();
}

fn saving_while_composing(desk: &Desk) {
    let (a, b) = (desk.file("a.md", "aaa"), desk.file("b.md", "bbb"));
    desk.files.open(&a);
    desk.compose("に");
    assert!(desk.files.save());
    assert_eq!(fs::read_to_string(&a).unwrap(), "にaaa");
    assert!(!desk.files.is_edited() && !desk.editor().hasMarkedText());
    while desk.files.tab_count() > 1 {
        desk.files.close_current();
    }
    let c = desk.file("c.md", "ccc");
    desk.files.browse(&c);
    desk.compose("に");
    let before = desk.files.tab_count();
    desk.files.browse(&b);
    assert_eq!(
        desk.files.tab_count(),
        before + 1,
        "a half-typed word keeps its tab"
    );
}

fn overwriting_other_kinds(desk: &Desk) {
    let foreign = [0xFF_u8, 0xFE, 1];
    let document = desk.file("a.md", "aaa");
    desk.files.open(&document);
    desk.type_at(0, "x");
    fs::write(&document, foreign).unwrap();
    assert!(!desk.files.save());
    assert_eq!(desk.answers.take(), ["overwrite a.md"]);
    assert_eq!(fs::read(&document).unwrap(), foreign);

    let binary = [0_u8, 1, 2, 0xFF, 0];
    let text = desk.file("a.txt", "aaa");
    desk.files.open(&text);
    desk.type_at(0, "x");
    fs::write(&text, binary).unwrap();
    desk.answers.overwrite.set(true);
    assert!(!desk.files.save(), "a binary file is never replaced with text");
    assert_eq!(fs::read(&text).unwrap(), binary);
}

fn unwritable_place(desk: &Desk) {
    desk.files.open(&desk.file("a.md", "aaa"));
    desk.files.open_new();
    desk.type_at(0, "text");
    let closed = desk.folder.join("closed");
    fs::create_dir(&closed).unwrap();
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o555)).unwrap();
    *desk.answers.place.borrow_mut() = Some(closed.join("x.md"));
    let is_saved = desk.files.save();
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(!is_saved);
    assert_eq!(desk.tabs(), ["a", "[untitled •]"], "the new file keeps its name");
}

fn neighbour_goes_away(desk: &Desk) {
    let (a, b) = (desk.file("a.md", "aaa"), desk.file("b.md", "bbb"));
    desk.files.open(&a);
    desk.files.open_beside(&b);
    fs::remove_file(&a).unwrap();
    desk.files.check_disk();
    assert_eq!(desk.tabs(), ["a •", "[b]"], "every page on screen is watched");

    desk.type_at(0, "mine ");
    fs::write(&b, "theirs").unwrap();
    let (files, path) = (desk.files.clone(), b.clone());
    *desk.answers.meanwhile.borrow_mut() = Some(Box::new(move || {
        fs::write(&path, "newer").unwrap();
        files.check_disk();
    }));
    desk.files.check_disk();
    assert_eq!(
        desk.answers.take(),
        ["reload b.md", "reload b.md"],
        "one question at a time"
    );
}

fn settings_changed_elsewhere(desk: &Desk) {
    let path = desk.folder.join("settings.md");
    desk.files.set_settings_path(&path);
    desk.files.on_settings_page(|| {
        Some(SettingsPage {
            text: "page".to_owned(),
            keeps_copy: false,
        })
    });
    desk.files.open(&path);
    fs::write(&path, "theirs").unwrap();
    assert!(!desk.files.save());
    assert_eq!(desk.answers.take(), ["overwrite settings.md"]);
    assert_eq!(fs::read_to_string(&path).unwrap(), "theirs");
}

fn undo_before_a_key(desk: &Desk) {
    desk.files.open(&desk.file("a.md", "- a"));
    desk.type_at(3, "b");
    let editor = desk.editor();
    unsafe {
        editor.insertText_replacementRange(&NSString::from_str("c"), NSRange::new(4, 0));
        let soon = NSDate::dateWithTimeIntervalSinceNow(0.05);
        NSRunLoop::currentRunLoop().runUntilDate(&soon);
        NSTextInputClient::doCommandBySelector(&**editor, sel!(insertNewline:));
    }
    assert_eq!(editor.source(), "- abc\n- ");
    editor.undoManager().unwrap().undo();
    assert_eq!(editor.source(), "- abc", "undo takes back the new item only");
}

fn cutting_cells(desk: &Desk) {
    desk.files
        .open(&desk.file("a.md", "| a | b |\n|---|---|\n| c | d |\n"));
    let editor = desk.editor();
    editor.setEditable(true);
    desk.window.makeFirstResponder(Some(&editor));
    editor.setSelectedRange(NSRange::new(2, 5));
    unsafe { editor.cut(None) };
    let first = editor.source().lines().next().unwrap().to_owned();
    assert_eq!(first.matches('|').count(), 3, "the row keeps its cells: {first}");
    assert!(!first.contains(['a', 'b']), "{first}");
}

fn marks_in_other_scripts(desk: &Desk) {
    git(desk, &["init", "-q"]);
    let path = desk.file("a.md", "мир 👋 один\n\nдва\n\nтри\n");
    git(desk, &["add", "-A"]);
    git(desk, &["commit", "-q", "-m", "first"]);
    fs::write(&path, "мир 👋 один\n\nдва\n\nновое\n").unwrap();
    git(desk, &["commit", "-q", "-a", "-m", "second"]);
    fs::write(&path, "мир\n").unwrap();
    desk.files.open(&path);
    desk.files.step_version(true);
    let front = || desk.files.front_editor().unwrap();
    wait("the last commit", || front().source().ends_with("новое\n"));
    let source = front().source();
    let place = source[..source.find("новое").unwrap()].encode_utf16().count();
    wait("its marks", || front().marks_in(place, 5).len() == 1);
    assert!(
        front().marks_in(0, place - 1).is_empty(),
        "only the last line changed"
    );
}

fn git(desk: &Desk, arguments: &[&str]) {
    let status = std::process::Command::new("git")
        .arg("-C")
        .arg(&desk.folder)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env_remove("GIT_DIR")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_WORK_TREE")
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args(arguments)
        .status();
    assert!(status.unwrap().success(), "{arguments:?}");
}

fn unreadable_file(desk: &Desk) {
    let other = desk.file("other.md", "other");
    for (name, damage) in [
        (
            "folder.md",
            (|path: &Path| fs::create_dir(path).unwrap()) as fn(&Path),
        ),
        ("bytes.md", |path| fs::write(path, [0xFF, 0xFE]).unwrap()),
    ] {
        let path = desk.file(name, "the only copy");
        desk.files.open(&path);
        fs::remove_file(&path).unwrap();
        damage(&path);
        desk.files.check_disk();
        assert!(desk.files.is_edited(), "{name}: the tab holds the only copy");
        assert_eq!(desk.editor().source(), "the only copy");
    }
    let path = desk.file("hidden.md", "the only copy");
    desk.files.open(&path);
    desk.files.open(&other);
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    desk.answers.unsaved.set(Some(Unsaved::Discard));
    desk.files.may_close();
    let asked = desk.answers.take().join("\n");
    assert!(asked.contains("hidden.md"), "{asked}");

    let marks = desk.file("marks.md", "\u{feff}\u{feff}a");
    desk.files.open(&marks);
    assert!(!desk.files.is_edited(), "opening changes nothing");
    assert_eq!(desk.editor().source(), "\u{feff}\u{feff}a");
}

fn odd_names(desk: &Desk) {
    let path = desk.file("rlo\u{202E}fdp\nx.md", "text");
    desk.files.open(&path);
    let tabs = desk.tabs().join(" ");
    assert!(tabs.contains("rlo\u{FFFD}fdp x"), "{tabs}");
    assert!(desk.title().contains("rlo\u{FFFD}fdp x"), "{}", desk.title());
    assert_eq!(desk.editor().source(), "text");
    desk.editor().open_target(&format!("#{}", "long ".repeat(20_000)));
    let asked = desk.answers.take();
    assert!(asked[0].chars().count() < 200, "{} characters", asked[0].len());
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
    desk.editor().undoManager().unwrap().undo();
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
    desk.editor().scrollRangeToVisible(NSRange::new(900, 0));
    let top_line = || desk.top_line();
    let top = top_line();
    assert!(top.0 > 300);

    desk.files.open(&b);
    assert_eq!(desk.editor().source(), "bbb");
    assert_eq!(desk.title(), "b.md");
    let fresh = desk.file("fresh.md", &long);
    desk.files.open(&fresh);
    let clip = desk.editor().enclosingScrollView().unwrap().contentView();
    assert_eq!(clip.bounds().origin.y, 0.0, "a new file opens at its beginning");
    desk.files.open(&desk.folder.join("./a.md"));
    assert!(
        desk.editor().source().contains("XYZ"),
        "unsaved text survives switching"
    );
    assert_eq!(desk.title(), "a.md •");
    assert_eq!(desk.editor().selectedRange().location, 903);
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
    while DISK_CHANGES.load(Ordering::Relaxed) == before && started.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        DISK_CHANGES.load(Ordering::Relaxed) > before,
        "the change is noticed"
    );
    desk.files.check_disk();
    assert_eq!(desk.editor().source(), "one 👍\n\nnew\n\ntwo\n");
    assert_eq!(desk.title(), "a.md");
    assert!(
        desk.answers.take().is_empty(),
        "no question without unsaved edits"
    );

    desk.type_at(0, "mine ");
    fs::write(&path, "theirs").unwrap();
    desk.files.check_disk();
    assert_eq!(desk.answers.take(), ["reload a.md"]);
    assert!(desk.editor().source().starts_with("mine one"));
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
    assert_eq!(desk.editor().source(), "theirs 2");
    assert_eq!(desk.title(), "a.md");
    desk.answers.take();

    fs::remove_file(&path).unwrap();
    desk.files.check_disk();
    assert_eq!(desk.editor().source(), "theirs 2", "a deleted file stays open");
    assert!(desk.files.save());
    assert_eq!(fs::read_to_string(&path).unwrap(), "theirs 2");
}

fn switching_during_a_question(desk: &Desk) {
    let (a, b) = (desk.file("a.md", "aaa"), desk.file("b.md", "bbb"));
    desk.files.open(&a);
    desk.type_at(0, "mine ");
    fs::write(&a, "theirs").unwrap();
    desk.answers.reload.set(true);
    let files = desk.files.clone();
    let other = b.clone();
    *desk.answers.meanwhile.borrow_mut() = Some(Box::new(move || {
        files.open(&other);
    }));
    desk.files.check_disk();
    assert_eq!(desk.title(), "b.md");
    assert_eq!(
        desk.editor().source(),
        "bbb",
        "the answer is about the other file"
    );
    desk.files.open(&a);
    assert_eq!(desk.editor().source(), "theirs");
    assert_eq!(desk.title(), "a.md");
}

fn changing_during_a_question(desk: &Desk) {
    let path = desk.file("a.md", "aaa");
    desk.files.open(&path);
    desk.type_at(0, "mine ");
    fs::write(&path, "theirs").unwrap();
    desk.answers.reload.set(true);
    let changed = path.clone();
    *desk.answers.meanwhile.borrow_mut() = Some(Box::new(move || {
        fs::write(&changed, "newer").unwrap();
    }));
    desk.files.check_disk();
    assert_eq!(desk.editor().source(), "newer", "no change is missed");
}

fn keeping_my_version(desk: &Desk) {
    let path = desk.file("a.md", "old");
    desk.files.open(&path);
    desk.type_at(0, "x");
    fs::write(&path, "theirs").unwrap();
    desk.files.check_disk();
    desk.editor().undoManager().unwrap().undo();
    assert_eq!(desk.editor().source(), "old");
    assert_eq!(desk.title(), "a.md •", "this text is no longer on disk");
    desk.answers.take();
    desk.answers.unsaved.set(Some(Unsaved::Cancel));
    assert!(!desk.files.may_close());
}

fn deleted_file(desk: &Desk) {
    let (a, b) = (desk.file("a.md", "only copy"), desk.file("b.md", "bbb"));
    desk.files.open(&a);
    fs::remove_file(&a).unwrap();
    desk.files.check_disk();
    assert_eq!(desk.title(), "a.md •", "the only copy is in memory");
    desk.answers.unsaved.set(Some(Unsaved::Cancel));
    assert!(!desk.files.may_close());
    desk.files.open(&b);
    desk.files.open(&a);
    assert_eq!(desk.editor().source(), "only copy");
    assert!(desk.files.save());
    assert_eq!(desk.title(), "a.md");
    assert_eq!(fs::read_to_string(&a).unwrap(), "only copy");
}

fn replaced_file(desk: &Desk) {
    let path = desk.file("a.md", "old");
    desk.files.open(&path);
    fs::remove_file(&path).unwrap();
    desk.files.check_disk();
    fs::write(&path, "new").unwrap();
    desk.files.check_disk();
    assert_eq!(desk.editor().source(), "new");
    assert_eq!(desk.title(), "a.md");
    assert!(
        desk.answers.take().is_empty(),
        "a program that deletes and writes again loses nothing of mine"
    );
}

fn change_during_composition(desk: &Desk) {
    let path = desk.file("a.md", "aaa");
    desk.files.open(&path);
    desk.compose("にほん");
    fs::write(&path, "theirs").unwrap();
    desk.files.check_disk();
    assert_eq!(desk.answers.take(), ["reload a.md"]);
    assert_eq!(desk.editor().source(), "にほんaaa");
}

fn missing_choice(desk: &Desk) {
    let (a, b) = (desk.file("a.md", "aaa"), desk.file("b.md", "bbb"));
    desk.files.open(&a);
    fs::remove_file(&b).unwrap();
    assert!(!desk.files.browse(&b));
    assert!(desk.answers.take()[0].contains("Cannot open “b.md”"));
    assert_eq!(desk.title(), "a.md");

    let link = desk.folder.join("link.md");
    std::os::unix::fs::symlink("nowhere.md", &link).unwrap();
    assert!(!desk.files.open(&link), "it could not be saved");
    desk.answers.take();
}

fn failed_save(desk: &Desk) {
    let path = desk.file("a.md", "old");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
    desk.files.open(&path);
    desk.type_at(0, "!");
    assert!(!desk.files.save());
    assert!(desk.answers.take()[0].contains("Cannot save"));
    assert_eq!(desk.title(), "a.md •");
    desk.answers.unsaved.set(Some(Unsaved::Save));
    assert!(!desk.files.may_close(), "unsaved text keeps the window open");
    assert_eq!(desk.editor().source(), "!old");
}

fn undo_after_reload(desk: &Desk) {
    let path = desk.file("a.md", "one two three");
    desk.files.open(&path);
    desk.type_at(0, "!");
    assert!(desk.files.save());
    let undo = desk.editor().undoManager().unwrap();
    undo.undo();
    assert_eq!(desk.title(), "a.md •");
    undo.redo();
    assert_eq!(desk.title(), "a.md");

    desk.type_at(4, "mine ");
    let soon = NSDate::dateWithTimeIntervalSinceNow(0.02);
    NSRunLoop::currentRunLoop().runUntilDate(&soon);
    desk.answers.reload.set(true);
    fs::write(&path, "X").unwrap();
    desk.files.check_disk();
    assert_eq!(desk.editor().source(), "X");
    assert_eq!(desk.title(), "a.md");
    undo.undo();
    assert_eq!(
        desk.editor().source(),
        "!onemine  two three",
        "one step brings the replaced text back"
    );
    assert_eq!(desk.title(), "a.md •");
    undo.redo();
    assert_eq!(desk.editor().source(), "X");

    let pause = || NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.02));
    pause();
    fs::write(&path, "\u{feff}Y").unwrap();
    desk.files.check_disk();
    assert_eq!(desk.editor().source(), "\u{feff}Y");
    pause();
    undo.undo();
    assert_eq!(desk.editor().source(), "X", "the mark goes with its text");
    undo.undo();
    assert_eq!(
        desk.editor().source(),
        "!onemine  two three",
        "a second change on disk does not lose it"
    );
    undo.redo();
    undo.redo();
    assert_eq!(desk.editor().source(), "\u{feff}Y");

    pause();
    desk.type_at(0, "1");
    assert!(desk.files.save());
    fs::write(&path, "Z").unwrap();
    desk.files.check_disk();
    undo.undo();
    assert_eq!(
        desk.editor().source(),
        "Z",
        "old edits do not apply to the new text"
    );

    desk.type_at(0, "mine ");
    pause();
    desk.files.toggle_reading();
    fs::write(&path, "W").unwrap();
    desk.files.check_disk();
    assert_eq!(desk.editor().source(), "W", "a page for reading reloads too");
    assert!(!desk.files.is_edited() && !desk.editor().isEditable());
    desk.files.toggle_reading();
    undo.undo();
    assert_eq!(desk.editor().source(), "mine Z");
}

fn byte_order_mark(desk: &Desk) {
    let path = desk.file("a.md", "\u{feff}one");
    desk.files.open(&path);
    fs::write(&path, "two").unwrap();
    desk.files.check_disk();
    assert_eq!(desk.editor().source(), "two");
    fs::write(&path, "\u{feff}three").unwrap();
    desk.files.check_disk();
    assert!(desk.files.save());
    assert_eq!(fs::read_to_string(&path).unwrap(), "\u{feff}three");
}

fn changes_in_other_files(desk: &Desk) {
    let (a, b) = (desk.file("a.md", "a"), desk.file("b.md", "b"));
    desk.files.open(&a);
    desk.type_at(0, "!");
    desk.files.open(&b);
    fs::write(&a, "theirs").unwrap();
    desk.answers.unsaved.set(Some(Unsaved::Save));
    assert!(!desk.files.may_close());
    assert_eq!(desk.answers.take(), ["unsaved a.md", "overwrite a.md"]);
    assert_eq!(fs::read_to_string(&a).unwrap(), "theirs");
    desk.files.open(&a);
    assert_eq!(desk.answers.take(), ["reload a.md"]);
    assert_eq!(desk.editor().source(), "!a");
}

fn switching_while_saving(desk: &Desk) {
    let (a, b) = (desk.file("a.md", "a"), desk.file("b.md", "b"));
    desk.files.open(&a);
    desk.type_at(0, "!");
    desk.answers.unsaved.set(Some(Unsaved::Save));
    let files = desk.files.clone();
    *desk.answers.meanwhile.borrow_mut() = Some(Box::new(move || {
        files.open(&b);
    }));
    assert!(desk.files.may_close());
    assert_eq!(fs::read_to_string(&a).unwrap(), "!a");
    assert!(desk.files.edited_paths().is_empty(), "saved text leaves no dot");
}

fn closing_during_composition(desk: &Desk) {
    let path = desk.file("a.md", "old");
    desk.files.open(&path);
    desk.compose("に");
    desk.answers.unsaved.set(Some(Unsaved::Save));
    assert!(desk.files.may_close());
    assert_eq!(fs::read_to_string(&path).unwrap(), "にold");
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
    let origin = desk.editor().textContainerOrigin();
    let target = |x: f64| {
        desk.editor()
            .link_at(NSPoint::new(origin.x + 80.0 + x, origin.y + 14.0))
    };
    assert_eq!(target(5.0).unwrap().1, "other%20file.md#part");
    desk.editor().open_target("gone.md");
    let asked = desk.answers.take();
    assert!(asked[0].contains("Cannot open “gone.md”"), "{asked:?}");
    desk.editor().open_target("other%20file.md#part");
    assert_eq!(desk.title(), "other file.md");

    let filler = "a line\n\n".repeat(200);
    let long = format!("[down](#build--deploy)\n\n{filler}## Build & Deploy\n\n{filler}");
    let long = desk.file("long.md", &long);
    let top = || {
        let scroll = desk.editor().enclosingScrollView().unwrap();
        scroll.contentView().bounds().origin.y
    };
    desk.files.open(&long);
    assert_eq!(target(5.0).unwrap().1, "#build--deploy");
    desk.editor().open_target("#build--deploy");
    let down = top();
    assert!(down > 1_000.0, "the page went to {down}");
    let heading = desk.editor().source().find("##").unwrap();
    assert_eq!(desk.editor().selectedRange().location, heading);
    desk.editor().open_target("#top");
    assert_eq!(top(), 0.0);
    desk.editor().open_target("#none");
    assert!(desk.answers.take()[0].contains("no such heading"));
    desk.files.open(&main);
    desk.editor().open_target("long.md#build--deploy");
    assert_eq!(desk.title(), "long.md");
    assert!((top() - down).abs() < 1.0, "from another file to {}", top());
    desk.files.open(&desk.folder.join("other file.md"));

    let binary = desk.folder.join("binary.md");
    fs::write(&binary, [0xFF, 0xFE]).unwrap();
    assert!(!desk.files.open(&binary));
    assert!(desk.answers.take()[0].contains("UTF-8"));
    assert_eq!(
        desk.editor().source(),
        "other",
        "a failed open keeps the current file"
    );
    assert!(!desk.files.open(Path::new("/dev/null")));
    desk.answers.take();
}

fn check_settings(mtm: MainThreadMarker) {
    let desk = Desk::new(mtm, "settings");
    let app = NSApplication::sharedApplication(mtm);
    let page = desk.file("page.md", "page");
    desk.files.open(&page);
    let path = desk.folder.join("config/md-viewer/settings.md");
    let preferences = Preferences::new(mtm, desk.files.clone(), path.clone(), || {}, None);
    let shown = |action: Action| {
        let shortcut = preferences.current().shortcut(action);
        shortcut.map(|shortcut| shortcut.to_string()).unwrap_or_default()
    };
    let key_of = |menu: isize, item: isize| {
        let menu = app
            .mainMenu()
            .unwrap()
            .itemAtIndex(menu)
            .unwrap()
            .submenu()
            .unwrap();
        menu.itemAtIndex(item).unwrap().keyEquivalent().to_string()
    };
    assert_eq!(key_of(3, 0), "p");
    let press = |typed: &str, shifted: &str, code: u16, flags: NSEventModifierFlags| {
        let [typed, shifted] = [typed, shifted].map(NSString::from_str);
        let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
            NSEventType::KeyDown,
            NSPoint::ZERO,
            flags,
            0.0,
            0,
            None,
            &typed,
            &shifted,
            false,
            code,
        );
        let menu = menu::build(mtm, &Settings::parse("| Find | ⇧⌘/ |\n| Save | ⌃⌥S |\n"));
        let mut found = None;
        for index in 0..menu.numberOfItems() {
            let menu = menu.itemAtIndex(index).unwrap().submenu().unwrap();
            for item in menu.itemArray() {
                unsafe { item.setTarget(Some(&*app)) };
                unsafe { item.setAction(Some(sel!(hash))) };
            }
            menu.setAutoenablesItems(false);
            if menu.performKeyEquivalent(&event.clone().unwrap()) {
                found = Some(menu.title().to_string());
            }
        }
        found
    };
    let command = NSEventModifierFlags::Command;
    let shift = NSEventModifierFlags::Shift;
    assert_eq!(press("p", "p", 35, command).as_deref(), Some("Go"));
    assert_eq!(press("f", "F", 3, command | shift).as_deref(), Some("Go"));
    assert_eq!(press("/", "?", 44, command | shift).as_deref(), Some("Edit"));
    assert_eq!(press("f", "f", 3, command), None, "the usual key is free");
    let control = NSEventModifierFlags::Control;
    assert_eq!(press("\t", "\t", 48, control).as_deref(), Some("Go"));
    assert_eq!(
        press("\u{19}", "\u{19}", 48, control | shift).as_deref(),
        Some("Go")
    );
    assert_eq!(press("1", "1", 18, command).as_deref(), Some("Go"));
    assert_eq!(press("[", "[", 33, command).as_deref(), Some("Go"));
    assert_eq!(press("w", "W", 13, command | shift).as_deref(), Some("File"));

    preferences.toggle_document();
    assert!(desk.editor().source().starts_with("# Settings\n"));
    assert!(!path.exists(), "looking at the settings creates nothing");
    assert!(!desk.files.is_edited() && desk.files.may_close());
    preferences.toggle_document();
    assert_eq!(desk.editor().source(), "page", "the same key goes back");

    preferences.toggle_document();
    let place = |part: &str| {
        let source = desk.editor().source();
        source[..source.find(part).unwrap()].encode_utf16().count()
    };
    let point_of = |part: &str| {
        let range = NSRange::new(place(part), 1);
        desk.editor().scrollRangeToVisible(range);
        let rect = unsafe {
            desk.editor()
                .firstRectForCharacterRange_actualRange(range, std::ptr::null_mut())
        };
        let rect = desk.window.convertRectFromScreen(rect);
        NSPoint::new(rect.origin.x + 2.0, rect.origin.y + rect.size.height / 2.0)
    };
    let click = |place: NSPoint| {
        let event = |kind| {
            NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                kind, place, NSEventModifierFlags::empty(), NSProcessInfo::processInfo().systemUptime(),
                desk.window.windowNumber(), None, 0, 1, 1.0,
            )
            .unwrap()
        };
        app.postEvent_atStart(&event(NSEventType::LeftMouseUp), true);
        desk.editor().mouseDown(&event(NSEventType::LeftMouseDown));
        app.discardEventsMatchingMask_beforeEvent(NSEventMask::LeftMouseUp, None);
    };
    let strike = |typed: &str, code: u16, flags: NSEventModifierFlags| {
        let typed = NSString::from_str(typed);
        let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
            NSEventType::KeyDown, NSPoint::ZERO, flags, 0.0, desk.window.windowNumber(), None, &typed, &typed, false, code,
        )
        .unwrap();
        if !desk.window.performKeyEquivalent(&event) {
            desk.editor().keyDown(&event);
        }
    };
    let none = NSEventModifierFlags::empty();
    let note = || {
        desk.editor()
            .form_note()
            .map(|note| note.text)
            .unwrap_or_default()
    };
    let checkbox = |part: &str| {
        let point = point_of(part);
        NSPoint::new(point.x - 17.0, point.y)
    };
    click(checkbox("Dark"));
    let themes = "- [ ] Auto\n- [ ] Light\n- [x] Dark\n";
    assert!(desk.editor().source().contains(themes), "one theme at a time");
    assert_eq!(
        preferences.current().theme,
        Theme::Dark,
        "a click applies at once"
    );
    assert!(app.appearance().is_some());
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        desk.editor().source(),
        "and is saved"
    );
    assert!(!desk.files.is_edited());
    click(checkbox("Dark"));
    assert!(desk.editor().source().contains(themes), "and always one");

    for theme in ["Light", "Dark", "Auto", "Dark"] {
        click(checkbox(theme));
        let storage = unsafe { desk.editor().textStorage() }.unwrap();
        for part in ["Auto\n", "Light\n", "Dark\n"] {
            let mark = place(part) - 3;
            let key = unsafe { NSFontAttributeName };
            let font = unsafe { storage.attribute_atIndex_effectiveRange(key, mark, std::ptr::null_mut()) };
            let size = font.unwrap().downcast::<NSFont>().unwrap().pointSize();
            assert!(size < 1.0, "the marker of {part:?} shows after choosing {theme}");
        }
    }

    click(point_of("Settings"));
    assert!(!desk.editor().isEditable(), "the page is for reading");
    click(point_of("⌘P"));
    assert!(note().starts_with("Press new keys"), "{}", note());
    strike("k", 40, command);
    assert_eq!(note(), "");
    assert_eq!(
        (shown(Action::GoToFile).as_str(), key_of(3, 0).as_str()),
        ("⌘K", "k")
    );
    assert_eq!(desk.title(), "settings.md");
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("| Go to file | `⌘K` |")
    );
    click(point_of("⌘K"));
    strike("c", 8, command);
    assert!(note().contains("taken by “Copy”"), "{}", note());
    strike("f", 3, command);
    assert!(note().contains("taken by “Find”"), "{}", note());
    strike("k", 40, none);
    assert!(note().contains("Add ⌘"), "{}", note());
    strike("\u{1b}", 53, none);
    assert_eq!(
        (desk.title().as_str(), shown(Action::GoToFile).as_str()),
        ("settings.md", "⌘K")
    );
    let special = |key: &str, code: u16, flags| {
        click(point_of("Find previous"));
        strike(key, code, flags | NSEventModifierFlags::Function);
        shown(Action::FindPrevious)
    };
    assert_eq!(special("\u{f708}", 96, none), "F5");
    assert_eq!(special("\u{f702}", 123, command), "⌘←");
    assert_eq!(special("\u{f728}", 117, command), "⌘⌦");
    click(point_of("Find previous"));
    strike("g", 5, command | NSEventModifierFlags::Shift);
    assert_eq!(shown(Action::FindPrevious), "⇧⌘G");
    click(point_of("⇧⌘G"));
    let ticks = place("`⇧⌘G`");
    let storage = unsafe { desk.editor().textStorage() }.unwrap();
    let size = |at: usize| {
        let key = unsafe { NSFontAttributeName };
        let font = unsafe { storage.attribute_atIndex_effectiveRange(key, at, std::ptr::null_mut()) };
        font.unwrap().downcast::<NSFont>().unwrap().pointSize()
    };
    assert!(size(ticks) > 5.0, "the backticks show while the page waits");
    strike("\u{1b}", 53, none);
    assert!(size(ticks) < 1.0, "and hide after that");
    assert!(
        !desk.editor().undoManager().is_some_and(|undo| undo.canUndo()),
        "a click undoes a click"
    );

    let saved = desk.editor().source();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
    click(checkbox("Light"));
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(desk.answers.take().len(), 1, "a failed save is reported");
    assert_eq!(desk.editor().source(), saved, "and the page shows what is true");
    assert_eq!(preferences.current().theme, Theme::Dark);

    desk.files.open(&page);
    desk.files.open(&path);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
    click(checkbox("Light"));
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(desk.answers.take().len(), 1);
    assert_eq!(
        desk.editor().source(),
        saved,
        "the page survives when it was opened as a file"
    );
    assert!(!desk.files.is_edited());

    click(point_of("Find next"));
    strike("\u{7f}", 51, none);
    assert_eq!(shown(Action::FindNext), "", "the whole row can be clicked");
    let find_hint = |text: &str| {
        let hints = desk.editor().hinted_areas();
        let area = hints.iter().find(|(_, hint)| hint == text)?.0;
        let middle = NSPoint::new(
            area.origin.x + area.size.width / 2.0,
            area.origin.y + area.size.height / 2.0,
        );
        Some(desk.editor().convertPoint_toView(middle, None))
    };
    let hint = |text: &str| {
        wait(text, || find_hint(text).is_some());
        find_hint(text).unwrap()
    };
    click(hint("Restore ⌘P"));
    assert_eq!(shown(Action::GoToFile), "⌘P");
    wait("the button goes away", || find_hint("Restore ⌘P").is_none());
    click(hint("Restore ⌘G"));
    assert_eq!(shown(Action::FindNext), "⌘G");
    assert_eq!(desk.answers.take(), Vec::<String>::new());

    let text = fs::read_to_string(&path).unwrap();
    fs::write(&path, text.replace("⌘P", "⌘K")).unwrap();
    desk.files.check_disk();
    preferences.reload();
    assert_eq!(
        (shown(Action::GoToFile).as_str(), key_of(3, 0).as_str()),
        ("⌘K", "k")
    );
    assert!(desk.editor().source().contains("⌘K"), "the open page follows");

    let half = b"\xff\xfe- [ ] Auto\n- [x] Light\n\n| Go to file | \xe2\x8c\x98J |\n| Find | \xe2\x8c";
    fs::write(&path, b"\xff\xfe\x00").unwrap();
    preferences.reload();
    assert_eq!(shown(Action::GoToFile), "⌘K", "garbage keeps the last settings");
    preferences.toggle_document();
    fs::write(&path, half).unwrap();
    preferences.reload();
    assert_eq!(
        preferences.current().theme,
        Theme::Light,
        "what can be read is used"
    );
    desk.answers.take();
    preferences.toggle_document();
    assert!(desk.answers.take()[0].starts_with("The settings file is damaged"));
    let source = desk.editor().source();
    assert!(source.contains("- [x] Light") && source.contains("⌘J") && source.contains("| Find | `⌘F` |"));
    assert_eq!(fs::read(&path).unwrap(), half, "the file waits for a save");
    desk.files.check_disk();
    assert_eq!(desk.editor().source(), source);
    assert!(desk.files.save());
    assert_eq!(fs::read_to_string(&path).unwrap(), source);
    assert_eq!(fs::read(path.with_file_name("settings.broken.md")).unwrap(), half);
    assert_eq!(
        desk.answers.take(),
        Vec::<String>::new(),
        "no questions about own files"
    );

    preferences.toggle_document();
    preferences.choose(Theme::Auto);
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("- [x] Auto\n- [ ] Light")
    );
    assert_eq!(preferences.current().theme, Theme::Auto);
    assert!(app.appearance().is_none());
    fs::write(&path, "| Find | hello |\n").unwrap();
    preferences.toggle_document();
    fs::write(&path, "| Find | hello again |\n").unwrap();
    desk.files.check_disk();
    preferences.reload();
    assert!(
        desk.answers.take()[0].contains("hello again"),
        "a mistake is explained"
    );
    assert_eq!(shown(Action::Find), "⌘F");

    fs::write(&path, half).unwrap();
    preferences.toggle_document();
    preferences.toggle_document();
    assert!(desk.files.save());
    desk.answers.take();
    let second = path.with_file_name("settings.broken-2.md");
    assert_eq!(fs::read(second).unwrap(), half, "an older copy is never replaced");

    desk.files.choose_tab(0);
    desk.files.close_current();
    fs::remove_file(&page).unwrap();
    desk.files.open(&path);
    assert_eq!(desk.tabs(), ["[Settings]"]);
    assert!(!preferences.toggle_document(), "there is nothing to go back to");
    assert_eq!(desk.answers.take(), Vec::<String>::new());

    let notes = "- [x] milk\n- [ ] ask about [x] boxes\n- [ ] third\n\n- [x] Auto\n- [ ] Dark\n";
    fs::write(&path, notes).unwrap();
    desk.files.check_disk();
    let whole = desk.editor().source();
    assert!(whole.starts_with(notes) && whole.contains("| Find |"));
    assert!(desk.editor().toggle_task(place("third")));
    assert_eq!(
        desk.editor().source(),
        whole.replace("[ ] third", "[x] third"),
        "notes are ordinary"
    );
    assert!(desk.editor().toggle_task(place("third")));
    assert!(desk.editor().toggle_task(place("Dark")));
    let dark = whole.replace("[x] Auto\n- [ ] Dark", "[ ] Auto\n- [x] Dark");
    assert_eq!(desk.editor().source(), dark);

    preferences.choose(Theme::Light);
    assert_eq!(preferences.current().theme, Theme::Light);
    assert!(!desk.files.is_edited(), "the menu saves too");
    desk.answers.take();

    let linked = Desk::new(mtm, "linked");
    let target = linked.file("dot.md", "");
    fs::write(&target, b"\xff- [x] Dark\n- [x] Light\n").unwrap();
    let link = linked.folder.join("settings.md");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let preferences = Preferences::new(mtm, linked.files.clone(), link.clone(), || {}, None);
    preferences.toggle_document();
    assert!(linked.files.save());
    assert!(link.is_symlink(), "a link to dotfiles stays a link");
    assert!(fs::read_to_string(&target).unwrap().starts_with("# Settings"));

    let late = Desk::new(mtm, "late");
    let path = late.folder.join("a/b/settings.md");
    let before = DISK_CHANGES.load(Ordering::Relaxed);
    let changed = || {
        DISK_CHANGES.fetch_add(1, Ordering::Relaxed);
    };
    let preferences = Preferences::new(mtm, late.files.clone(), path.clone(), changed, None);
    let wait = |last: usize| {
        let started = Instant::now();
        while DISK_CHANGES.load(Ordering::Relaxed) == last {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "no news about a new file"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(60));
    };
    std::thread::sleep(Duration::from_millis(100));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    wait(before);
    preferences.reload();
    std::thread::sleep(Duration::from_millis(100));
    let before = DISK_CHANGES.load(Ordering::Relaxed);
    fs::write(&path, "- [x] Dark\n").unwrap();
    wait(before);
    preferences.reload();
    assert_eq!(preferences.current().theme, Theme::Dark, "a new file is noticed");
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    preferences.reload();
    preferences.toggle_document();
    assert!(late.answers.take()[0].contains("folder"));
    app.setAppearance(None);
}

fn temporary_tab(desk: &Desk) {
    let names = ["a.md", "b.md", "c.md", "d.md"];
    let [a, b, c, d] = names.map(|name| desk.file(name, name));
    desk.files.open(&a);
    desk.files.browse(&b);
    assert_eq!(desk.tabs(), ["a", "[b]"]);
    desk.files.browse(&c);
    assert_eq!(desk.tabs(), ["a", "[c]"], "the next file takes the same tab");
    desk.type_at(0, "x");
    desk.files.browse(&d);
    assert_eq!(desk.tabs(), ["a", "c •", "[d]"], "an edited file keeps its tab");
    desk.files.browse(&a);
    assert_eq!(desk.tabs(), ["[a]", "c •", "d"], "an open file is only shown");
    desk.files.browse(&b);
    assert_eq!(desk.tabs(), ["a", "c •", "[b]"]);
    desk.files.open(&b);
    desk.files.browse(&d);
    assert_eq!(
        desk.tabs(),
        ["a", "c •", "b", "[d]"],
        "a file opened on purpose stays"
    );
    fs::remove_file(&d).unwrap();
    desk.files.check_disk();
    desk.files.browse(&a);
    assert_eq!(desk.tabs(), ["[a]", "c •", "b", "d •"]);
    let e = desk.file("e.md", "e");
    desk.files.browse(&e);
    assert_eq!(
        desk.tabs().len(),
        5,
        "the only copy of a lost file is not replaced"
    );
}

fn own_undo(desk: &Desk) {
    let (a, b) = (desk.file("a.md", "aaa"), desk.file("b.md", "bbb"));
    let undo = || desk.editor().undoManager().unwrap();
    desk.files.open(&a);
    desk.type_at(0, "1");
    desk.files.open(&b);
    assert!(!undo().canUndo());
    desk.type_at(0, "2");
    desk.files.choose_tab(0);
    undo().undo();
    assert_eq!(desk.editor().source(), "aaa");
    assert_eq!(desk.tabs(), ["[a]", "b •"]);
    desk.files.choose_tab(1);
    assert_eq!(desk.editor().source(), "2bbb");
    undo().undo();
    assert_eq!(desk.tabs(), ["a", "[b]"]);
    desk.files.choose_tab(0);
    undo().redo();
    assert_eq!(desk.editor().source(), "1aaa", "redo survives a switch too");
    assert!(desk.files.save());
    desk.files.next_tab(false);
    undo().redo();
    assert_eq!(desk.editor().source(), "2bbb");
}

fn closing_tabs(desk: &Desk) {
    let names = ["a.md", "b.md", "c.md"];
    let [a, b, c] = names.map(|name| desk.file(name, name));
    for path in [&a, &b, &c] {
        desk.files.open(path);
    }
    desk.files.choose_tab(0);
    desk.files.choose_tab(1);
    assert!(desk.files.close_current());
    assert_eq!(desk.tabs(), ["[a]", "c"], "the tab used before it comes back");
    desk.files.reopen();
    assert_eq!(desk.tabs(), ["a", "[b]", "c"], "in its old place");
    desk.type_at(0, "!");
    desk.answers.unsaved.set(Some(Unsaved::Cancel));
    assert!(!desk.files.close_current());
    assert_eq!(desk.tabs(), ["a", "[b •]", "c"]);
    desk.answers.unsaved.set(Some(Unsaved::Discard));
    assert!(desk.files.close_current());
    desk.files.reopen();
    assert_eq!(desk.editor().source(), "b.md");
    desk.type_at(0, "!");
    desk.answers.unsaved.set(Some(Unsaved::Save));
    assert!(desk.files.close_current());
    assert_eq!(fs::read_to_string(&b).unwrap(), "!b.md");
    fs::remove_file(&b).unwrap();
    desk.files.reopen();
    assert_eq!(desk.tabs(), ["[a]", "c"], "a deleted file does not come back");
}

fn walking(desk: &Desk) {
    let long = "text\n\n".repeat(300);
    let (a, b) = (desk.file("a.md", &long), desk.file("b.md", "bbb"));
    let c = desk.file("c.md", "ccc");
    desk.files.browse(&a);
    desk.editor().scrollRangeToVisible(NSRange::new(1200, 0));
    let before = desk.top_line();
    assert!(before.0 > 300);
    desk.files.browse(&b);
    desk.files.browse(&c);
    desk.files.step(true);
    assert_eq!(desk.tabs(), ["[b]"]);
    desk.files.step(true);
    assert_eq!(desk.tabs(), ["[a]"]);
    assert_eq!(desk.top_line(), before, "back to the same line");
    desk.files.step(true);
    assert_eq!(desk.tabs(), ["[a]"], "nothing is before the first page");
    fs::remove_file(&b).unwrap();
    desk.files.step(false);
    assert_eq!(desk.tabs(), ["[c]"]);
}

fn walking_in_a_file(desk: &Desk) {
    let filler = "a line\n\n".repeat(100);
    let text = format!("start\n\n{filler}## One\n\n{filler}## Two\n\n{filler}");
    let (a, b) = (desk.file("a.md", &text), desk.file("b.md", "bbb"));
    desk.files.open(&b);
    desk.files.open_beside(&a);
    desk.editor().scrollRangeToVisible(NSRange::new(600, 0));
    let left = desk.top_line();
    desk.editor().open_target("#one");
    let one = desk.top_line();
    desk.editor().open_target("#two");
    let two = desk.top_line();
    assert!(left.0 < one.0 && one.0 < two.0, "{left:?} {one:?} {two:?}");
    desk.files.step(true);
    assert_eq!(desk.top_line(), one);
    desk.files.step(true);
    assert_eq!(desk.top_line(), left, "back to the line with the link");
    assert_eq!(desk.tabs(), ["b", "[a]"]);
    assert!(desk.editor().window().is_some());
    desk.files.step(false);
    desk.files.step(false);
    assert_eq!(desk.top_line(), two);
    desk.files.step(false);
    assert_eq!(desk.top_line(), two, "nothing comes after the last jump");

    desk.editor().setEditable(true);
    desk.files.step(true);
    assert!(desk.editor().isEditable(), "going back does not end editing");
    desk.files.step(true);
    desk.files.step(true);
    assert_eq!(desk.tabs(), ["[b]", "a"], "then the walk goes on through files");
}

fn new_file(desk: &Desk) {
    let a = desk.file("a.md", "aaa");
    desk.files.open(&a);
    desk.files.open_new();
    desk.files.open_new();
    assert_eq!(desk.tabs(), ["a", "untitled", "[untitled 2]"]);
    assert!(!desk.files.is_edited());
    assert!(desk.files.close_current());
    desk.files.choose_tab(1);
    desk.type_at(0, "text");
    assert!(!desk.files.save(), "nobody chose a place");
    assert_eq!(desk.tabs(), ["a", "[untitled •]"]);
    *desk.answers.place.borrow_mut() = Some(a.clone());
    assert!(!desk.files.save(), "another tab has this file");
    assert_eq!(fs::read_to_string(&a).unwrap(), "aaa");
    let taken = desk.file("taken.md", "old");
    *desk.answers.place.borrow_mut() = Some(taken.clone());
    desk.answers.take();
    assert!(desk.files.save());
    assert_eq!(
        desk.answers.take(),
        ["where untitled.md"],
        "the panel has asked already"
    );
    assert_eq!(fs::read_to_string(&taken).unwrap(), "text");
    assert_eq!(desk.tabs(), ["a", "[taken]"]);
    desk.files.step(true);
    desk.files.step(false);
    assert_eq!(desk.tabs(), ["a", "[taken]"]);
    desk.type_at(0, "more ");
    assert!(desk.files.save());
    assert_eq!(fs::read_to_string(&taken).unwrap(), "more text");
    assert!(desk.answers.take().is_empty());

    let gallery = desk.folder.join("gallery");
    fs::create_dir(&gallery).unwrap();
    let picture = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/assets/earthrise.jpg");
    fs::copy(picture, gallery.join("earth.jpg")).unwrap();
    desk.files.open_new();
    desk.type_at(0, "![pic](earth.jpg)\n\ntext");
    let height = || {
        let manager = desk.editor().textLayoutManager().unwrap();
        manager.ensureLayoutForRange(&manager.documentRange());
        manager.usageBoundsForTextContainer().size.height
    };
    let before = height();
    *desk.answers.place.borrow_mut() = Some(gallery.join("page.md"));
    assert!(desk.files.save());
    assert!(
        height() > before + 100.0,
        "a saved page finds the pictures next to it"
    );
    desk.answers.take();
}

fn forgetting_closed_pages(desk: &Desk) {
    let (a, b) = (desk.file("a.md", "aaa"), desk.file("b.md", "bbb"));
    desk.files.open(&a);
    let closed = objc2::rc::autoreleasepool(|_| {
        desk.files.open(&b);
        desk.type_at(0, "x");
        desk.files.save();
        let weak = objc2::rc::Weak::from_retained(&desk.editor());
        desk.files.close_current();
        weak
    });
    let started = Instant::now();
    while closed.load().is_some() && started.elapsed() < Duration::from_secs(10) {
        objc2::rc::autoreleasepool(|_| {
            let soon = NSDate::dateWithTimeIntervalSinceNow(0.01);
            NSRunLoop::currentRunLoop().runUntilDate(&soon);
        });
    }
    assert!(closed.load().is_none(), "a closed page leaves memory");
}

fn lost_in_background(desk: &Desk) {
    let [a, b, c] = ["a.md", "b.md", "c.md"].map(|name| desk.file(name, name));
    desk.files.browse(&a);
    desk.files.open(&b);
    fs::remove_file(&a).unwrap();
    desk.files.browse(&c);
    assert_eq!(desk.tabs(), ["a •", "b", "[c]"], "the only copy stays");
    fs::remove_file(&b).unwrap();
    desk.answers.unsaved.set(Some(Unsaved::Discard));
    assert!(desk.files.may_close());
    assert_eq!(desk.answers.take(), ["unsaved a.md", "unsaved b.md"]);
    desk.answers.unsaved.set(Some(Unsaved::Cancel));
    desk.files.choose_tab(0);
    assert!(!desk.files.close_current());
    assert_eq!(desk.editor().source(), "a.md");
}

fn cancelled_quit(desk: &Desk) {
    let (a, b) = (desk.file("a.md", "aaa"), desk.file("b.md", "bbb"));
    desk.files.open(&a);
    desk.files.open_new();
    desk.type_at(0, "new");
    desk.files.open(&b);
    let place = desk.folder.join("saved.md");
    *desk.answers.place.borrow_mut() = Some(place.clone());
    desk.answers.unsaved.set(Some(Unsaved::Save));
    assert!(desk.files.may_close());
    assert_eq!(fs::read_to_string(&place).unwrap(), "new");
    assert!(desk.files.close_current());
    assert_eq!(desk.tabs(), ["a", "[saved]"]);
    desk.type_at(0, "x");
    assert_eq!(desk.tabs(), ["a", "[saved •]"]);
}

fn settings_anywhere(mtm: MainThreadMarker) {
    let desk = Desk::new(mtm, "anywhere");
    let page = desk.file("page.md", "page");
    fs::create_dir(desk.folder.join("config")).unwrap();
    let path = desk.file("config/settings.md", "- [x] Dark\n");
    let preferences = Preferences::new(mtm, desk.files.clone(), path.clone(), || {}, None);
    desk.files.open(&page);
    preferences.toggle_document();
    let whole = desk.editor().source();
    assert!(whole.contains("| Next tab |"));
    let work = desk.files.work_folder().unwrap();
    assert!(
        files::same_file(&work, &desk.folder),
        "a new file goes to the work folder"
    );
    preferences.toggle_document();
    desk.files.reopen();
    assert_eq!(desk.editor().source(), whole, "a reopened page is whole too");
    assert!(!desk.files.is_edited());
    desk.files.choose_tab(0);
    preferences.choose(Theme::Light);
    desk.files.next_tab(false);
    let source = desk.editor().source();
    assert!(
        source.contains("- [x] Light") && source.contains("| Next tab |"),
        "{source}"
    );
    assert!(!desk.files.is_edited());
    preferences.toggle_document();
    fs::write(&path, b"- [x] Light\n\xff\n").unwrap();
    desk.files.reopen();
    assert!(
        desk.editor().source().contains("- [x] Light"),
        "a damaged file is repaired"
    );
    assert_eq!(desk.answers.take(), Vec::<String>::new());
    preferences.choose(Theme::Auto);
    desk.answers.take();
}

#[derive(Clone, Default)]
struct OtherApp {
    is_chosen: Rc<Cell<bool>>,
    takes: Rc<Cell<usize>>,
}

impl Opener for OtherApp {
    fn can_take(&self) -> bool {
        self.is_chosen.get()
    }

    fn take(&self, done: fn()) {
        self.takes.set(self.takes.get() + 1);
        done();
    }
}

fn offer_in_settings(mtm: MainThreadMarker) {
    let base = Desk::new(mtm, "offer");
    let path = base.folder.join("config/settings.md");
    let page = base.file("page.md", "[a](mdv:make-default)\n");
    let ask = Box::new(base.answers.clone());
    let desk = desk::Desk::new(mtm, ask, path.clone(), || {}, None);
    let app = OtherApp::default();
    app.is_chosen.set(true);
    desk.preferences.set_opener(app.clone());
    let offer = "[Open Markdown files in MD Viewer](mdv:make-default)\n\n";
    let source = || desk.files.editor().unwrap().source();
    let click = |part: &str, flags: NSEventModifierFlags| {
        let editor = desk.files.editor().unwrap();
        let source = editor.source();
        let place = source[..source.find(part).unwrap()].encode_utf16().count();
        let range = NSRange::new(place, 1);
        editor.scrollRangeToVisible(range);
        let rect = unsafe { editor.firstRectForCharacterRange_actualRange(range, std::ptr::null_mut()) };
        let rect = desk.window.convertRectFromScreen(rect);
        let place = NSPoint::new(rect.origin.x + 2.0, rect.origin.y + rect.size.height / 2.0);
        let event = |kind| {
            NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                kind, place, flags, NSProcessInfo::processInfo().systemUptime(),
                desk.window.windowNumber(), None, 0, 1, 1.0,
            )
            .unwrap()
        };
        let app = NSApplication::sharedApplication(mtm);
        app.postEvent_atStart(&event(NSEventType::LeftMouseUp), true);
        editor.mouseDown(&event(NSEventType::LeftMouseDown));
        app.discardEventsMatchingMask_beforeEvent(NSEventMask::LeftMouseUp, None);
    };
    let (plain, command) = (NSEventModifierFlags::empty(), NSEventModifierFlags::Command);

    desk.files.open(&page);
    click("a]", command);
    assert_eq!(app.takes.get(), 0, "other documents have no such button");

    desk.preferences.toggle_document();
    assert!(
        source().contains(&format!("at once.\n\n{offer}## Theme")),
        "{}",
        source()
    );
    assert!(!desk.files.is_edited() && !path.exists());
    desk.preferences.choose(Theme::Dark);
    assert!(source().contains(offer), "the button stays after a change");
    let saved = fs::read_to_string(&path).unwrap();
    assert_eq!(saved, source().replace(offer, ""), "and is not in the file");
    assert!(!desk.files.is_edited());
    desk.check_disk();
    assert!(source().contains(offer) && !desk.files.is_edited());

    click("Open Markdown", plain);
    click("Open Markdown", command);
    assert_eq!(app.takes.get(), 2);
    desk.check_disk();
    assert!(source().contains(offer), "a refusal keeps the button");
    app.is_chosen.set(false);
    desk.check_disk();
    assert_eq!(source(), saved, "the button goes away when it has nothing to do");
    assert!(!desk.files.is_edited());
    app.is_chosen.set(true);
    desk.check_disk();
    assert!(source().contains(offer), "and comes back");

    fs::write(&path, saved.replace("⌘P", "⌘K")).unwrap();
    desk.check_disk();
    assert!(
        source().contains("⌘K") && source().contains(offer),
        "the open page follows the file"
    );
    fs::write(&path, format!("{offer}{saved}")).unwrap();
    desk.check_disk();
    assert_eq!(source().matches(offer).count(), 1);
    desk.preferences.choose(Theme::Auto);
    assert!(!fs::read_to_string(&path).unwrap().contains(offer));
    assert_eq!(base.answers.take(), Vec::<String>::new());
    desk.window.close();
}

fn shown_desk(mtm: MainThreadMarker, name: &str) -> Desk {
    let mut desk = Desk::new(mtm, name);
    let frame = NSRect::new(NSPoint::ZERO, NSSize::new(1000.0, 700.0));
    let window = app::window(mtm, frame);
    let files = Files::new(mtm, window.clone(), Box::new(desk.answers.clone()), || {});
    window.setContentView(Some(&files.page()));
    window.setAlphaValue(0.0);
    window.orderFrontRegardless();
    (desk.window, desk.files) = (window, files);
    desk
}

fn send(desk: &Desk, kind: NSEventType, place: NSPoint, flags: NSEventModifierFlags, count: isize) {
    let time = NSProcessInfo::processInfo().systemUptime();
    let number = desk.window.windowNumber();
    let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        kind, place, flags, time, number, None, 0, count, 1.0,
    );
    let event = event.unwrap();
    let root = unsafe { desk.files.page().superview() }.unwrap();
    let root = unsafe { root.superview() }.unwrap_or(root);
    match kind {
        NSEventType::LeftMouseDown => {
            let view = root.hitTest(place).expect("something is under the mouse");
            view.mouseDown(&event);
            *desk.pressed.borrow_mut() = Some(view);
        }
        NSEventType::LeftMouseDragged => desk.pressed.borrow().as_ref().unwrap().mouseDragged(&event),
        _ => desk.pressed.take().unwrap().mouseUp(&event),
    }
}

fn pages_beside(mtm: MainThreadMarker) {
    let desk = shown_desk(mtm, "beside");
    let names = ["a.md", "b.md", "c.md", "d.md"];
    for name in names {
        desk.files.open(&desk.file(name, name));
    }
    let none = NSEventModifierFlags::empty();
    let on_tab = |index: usize| {
        let tab = desk.files.bar().shown()[index].clone();
        tab.convertPoint_toView(NSPoint::new(20.0, 16.0), None)
    };
    let click = |place: NSPoint, flags| {
        send(&desk, NSEventType::LeftMouseDown, place, flags, 1);
        send(&desk, NSEventType::LeftMouseUp, place, flags, 1);
    };
    let command = NSEventModifierFlags::Command;
    let width = || desk.editor().enclosingScrollView().unwrap().frame().size.width;
    assert_eq!(width(), 1000.0);
    click(on_tab(1), command);
    assert_eq!(desk.tabs(), ["a", "[b]", "c", "d"]);
    assert!((width() - 499.5).abs() < 1.0, "two pages share the window");
    let left = desk.editor();
    click(on_tab(2), command);
    click(on_tab(0), command);
    assert_eq!(desk.editor().source(), "a.md");
    assert!(
        (width() - 332.0).abs() < 2.0,
        "only as many pages as can be read: {}",
        width()
    );
    assert!(desk.editor().window().is_some() && left.window().is_some());
    let mut frame = desk.window.frame();
    frame.size.width = 500.0;
    desk.window.setFrame_display(frame, true);
    assert_eq!(width(), 500.0, "a narrow window shows the current page");
    assert!(left.window().is_none());
    frame.size.width = 1400.0;
    desk.window.setFrame_display(frame, true);
    assert!(left.window().is_some(), "the others come back");
    assert!((width() - 349.0).abs() < 2.0, "{}", width());

    assert!(desk.files.close_current());
    assert!(
        (width() - 466.0).abs() < 2.0,
        "the others stay side by side: {}",
        width()
    );
    click(on_tab(0), none);
    assert_eq!(width(), 1400.0, "a plain click shows one page");
    for index in 0..desk.files.tab_count() {
        assert_eq!(desk.tabs()[index].contains('['), index == 0);
    }

    let from = on_tab(0);
    let to = NSPoint::new(on_tab(2).x + 60.0, from.y);
    send(&desk, NSEventType::LeftMouseDown, from, none, 1);
    for step in 1..=10 {
        let x = from.x + (to.x - from.x) * f64::from(step) / 10.0;
        send(
            &desk,
            NSEventType::LeftMouseDragged,
            NSPoint::new(x, from.y),
            none,
            1,
        );
    }
    assert_eq!(desk.tabs(), ["c", "d", "[b]"], "a tab follows the mouse");
    assert!(!desk.window.isMovable(), "the window stays while a tab moves");
    send(&desk, NSEventType::LeftMouseUp, to, none, 1);
    let started = Instant::now();
    let is_even = || {
        let mut end = None;
        desk.files.bar().shown().iter().all(|tab| {
            let frame = tab.frame();
            let fits = end.is_none_or(|end: f64| (end - frame.origin.x).abs() < 0.01);
            end = Some(frame.origin.x + frame.size.width);
            fits
        })
    };
    while !is_even() && started.elapsed() < Duration::from_secs(10) {
        let soon = NSDate::dateWithTimeIntervalSinceNow(0.01);
        NSRunLoop::currentRunLoop().runUntilDate(&soon);
    }
    assert!(is_even(), "tabs settle next to each other");
    assert!(desk.window.isMovable());

    desk.files.choose_tab(0);
    let left = desk.editor();
    click(on_tab(2), command);
    assert_eq!(desk.editor().source(), "b.md");
    desk.files.toggle_reading();
    let origin = left
        .enclosingScrollView()
        .unwrap()
        .convertPoint_toView(NSPoint::new(120.0, 60.0), None);
    let app = NSApplication::sharedApplication(mtm);
    let event = |kind| {
        NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            kind, origin, none, NSProcessInfo::processInfo().systemUptime(),
            desk.window.windowNumber(), None, 0, 1, 1.0,
        )
        .unwrap()
    };
    app.postEvent_atStart(&event(NSEventType::LeftMouseUp), true);
    left.mouseDown(&event(NSEventType::LeftMouseDown));
    app.discardEventsMatchingMask_beforeEvent(NSEventMask::LeftMouseUp, None);
    assert_eq!(
        desk.editor().source(),
        "c.md",
        "a click on a page makes it current"
    );
}

fn closing_near_a_split(mtm: MainThreadMarker) {
    let desk = shown_desk(mtm, "split");
    for name in ["a.md", "b.md", "c.md", "d.md"] {
        desk.files.open(&desk.file(name, name));
    }
    desk.type_at(0, "x");
    desk.files.choose_tab(0);
    desk.files.open_beside(&desk.folder.join("b.md"));
    let is_split = || desk.editor().enclosingScrollView().unwrap().frame().size.width < 600.0;
    assert!(is_split());
    for answer in [Unsaved::Cancel, Unsaved::Discard] {
        desk.answers.unsaved.set(Some(answer));
        desk.files.close_tab(3);
        assert!(is_split(), "a question about another tab keeps the pages");
        assert_eq!(desk.tabs()[1], "[b]");
    }
    assert_eq!(desk.tabs(), ["a", "[b]", "c"]);
    desk.files.open_beside(&desk.folder.join("a.md"));
    assert_eq!(desk.tabs(), ["[a]", "b", "c"], "the chosen page is current");
    assert!(is_split());

    let place = |index: usize| {
        let tab = desk.files.bar().shown()[index].clone();
        tab.convertPoint_toView(NSPoint::new(20.0, 16.0), None)
    };
    let none = NSEventModifierFlags::empty();
    let from = place(1);
    send(&desk, NSEventType::LeftMouseDown, from, none, 1);
    let step = |by: f64| {
        let to = NSPoint::new(from.x + by, from.y);
        send(&desk, NSEventType::LeftMouseDragged, to, none, 1);
    };
    step(10.0);
    desk.files.close_tab(1);
    step(60.0);
    assert_eq!(desk.tabs(), ["[a]", "c"], "a closed tab moves nothing");
    send(&desk, NSEventType::LeftMouseUp, from, none, 1);
}

fn clicking_versions(mtm: MainThreadMarker) {
    let desk = shown_desk(mtm, "strip");
    git(&desk, &["init", "-q"]);
    let path = desk.file("a.md", "0");
    for index in 1..=5 {
        fs::write(&path, format!("text {index}\n")).unwrap();
        git(&desk, &["add", "-A"]);
        git(&desk, &["commit", "-q", "-m", &format!("commit {index}")]);
    }
    desk.files.open(&path);
    desk.files.step_version(true);
    let title = || desk.files.past_caption().map(|caption| caption.title);
    wait("the versions", || title().is_some());
    let shown = title();
    let none = NSEventModifierFlags::empty();
    let start = {
        let editor = desk.files.front_editor().unwrap();
        let left = editor.textContainerOrigin().x + 80.0;
        editor.convertPoint_toView(NSPoint::new(left, 0.0), None).x
    };
    let click = |x: f64, y: f64| {
        let place = NSPoint::new(start + x, y);
        send(&desk, NSEventType::LeftMouseDown, place, none, 1);
        send(&desk, NSEventType::LeftMouseUp, place, none, 1);
    };
    let strokes = 104.0 - 12.0 - 12.0;
    let last = 4.0 * 11.0;
    for (x, y) in [
        (-15.0, strokes),
        (last + 15.0, strokes),
        (last + 300.0, strokes),
        (0.0, 10.0),
    ] {
        click(x, y);
        assert_eq!(title(), shown, "nothing is chosen at {x}, {y}");
    }
    click(-8.0, strokes);
    assert_eq!(title().as_deref(), Some("commit 1"));
    click(22.0, strokes);
    assert_eq!(title().as_deref(), Some("commit 3"));
    click(last + 8.0, strokes);
    assert_eq!(title().as_deref(), Some("commit 5"));
}

fn comparing_versions(mtm: MainThreadMarker) {
    let desk = shown_desk(mtm, "compare");
    git(&desk, &["init", "-q"]);
    let body = "same\n\n".repeat(60);
    let path = desk.file("a.md", &format!("first\n\n{body}"));
    let commit = |text: &str, name: &str| {
        fs::write(&path, text).unwrap();
        git(&desk, &["add", "-A"]);
        git(&desk, &["commit", "-q", "-m", name]);
    };
    commit(&format!("first\n\n{body}"), "one");
    commit(&format!("green tea\n\n{body}gone\n\nlast\n"), "two");
    fs::write(&path, format!("black tea\n\n{body}last\n\nmore\n")).unwrap();
    desk.files.open(&path);

    let files = &desk.files;
    let key = |code: u16| {
        let none = NSEventModifierFlags::empty();
        let empty = NSString::new();
        let event = {
            NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                NSEventType::KeyDown, NSPoint::ZERO, none, 0.0, desk.window.windowNumber(), None, &empty, &empty, false, code,
            )
        };
        files.take_past_key(&event.unwrap())
    };
    let (enter, escape, left, right, down, up) = (36, 53, 123, 124, 125, 126);
    let title = || files.past_caption().map(|caption| caption.title);
    let aside = || files.aside_text().unwrap_or_default();
    let width = |editor: &Editor| editor.enclosingScrollView().unwrap().frame().size.width;

    files.step_version(true);
    wait("the last commit", || aside() == "Compare ↩");
    let words = |editor: &Editor, start: usize, length: usize| -> Vec<String> {
        let text = editor.source()[start..start + length].to_owned();
        let ranges = editor.differences_in(start, length).into_iter();
        ranges.map(|range| text[range].to_owned()).collect()
    };
    let whole = width(&files.past_editor().unwrap());
    assert!(key(enter));
    wait("both pages", || files.is_comparing());
    let old = files.past_editor().unwrap();
    assert!(old.source().starts_with("green tea"));
    assert!(desk.editor().source().starts_with("black tea"));
    assert!(
        width(&old) < whole && width(&desk.editor()) < whole,
        "both share the page"
    );
    assert_eq!(aside(), "3 changes ↑↓");
    assert_eq!(words(&old, 0, 9), ["green"], "only the word that differs");
    assert_eq!(words(&desk.editor(), 0, 9), ["black"]);
    let gone = old.source().find("gone").unwrap();
    assert_eq!(words(&old, gone, 4), ["gone"]);

    let shows = |editor: &Editor, word: &str| {
        let place = editor.source().find(word).unwrap();
        let shown = editor.shown_range().unwrap();
        (shown.location..shown.end()).contains(&place)
    };
    assert!(key(down));
    assert_eq!(aside(), "1 of 3 ↑↓");
    assert!(key(down));
    assert_eq!(aside(), "2 of 3 ↑↓");
    assert!(shows(&old, "gone") && shows(&desk.editor(), "last"));
    let height = |editor: &Editor, word: &str| {
        let place = editor.source().find(word).unwrap();
        editor.distance_from_top(place).unwrap()
    };
    let (before, after) = (height(&old, "gone"), height(&desk.editor(), "last"));
    assert!(
        (before - after).abs() < 1.0,
        "a change is level on both pages: {before}, {after}"
    );
    assert!(key(up) && key(up));
    assert_eq!(aside(), "3 of 3 ↑↓", "the first change follows the last");
    assert!(shows(&desk.editor(), "more"));

    let top = |editor: &Editor| editor.shown_range().unwrap().location;
    let middle = desk.editor().source().match_indices("same").nth(30).unwrap().0;
    desk.editor().bring(middle, 0.0);
    assert_eq!(aside(), "3 changes ↑↓", "scrolling by hand leaves the change");
    assert_eq!(top(&old), top(&desk.editor()), "the old page follows");
    let middle = old.source().match_indices("same").nth(10).unwrap().0;
    old.bring(middle, 0.0);
    assert_eq!(top(&desk.editor()), top(&old), "and the other way around");

    desk.type_at(0, "very ");
    wait("the edit to be compared", || {
        words(&desk.editor(), 0, 14) == ["very black"]
    });
    assert!(files.is_comparing(), "the file stays editable");
    assert!(!key(down) && !key(enter), "the keys belong to the edited page");
    desk.window
        .makeFirstResponder(Some(&old.enclosingScrollView().unwrap()));
    assert!(key(left));
    wait("the first version", || {
        title().as_deref() == Some("one") && old.source().starts_with("first")
    });
    assert!(files.is_comparing(), "another version stays beside the file");
    assert!(key(right));
    wait("the second version", || old.source().starts_with("green"));

    assert!(key(enter) && !files.is_comparing());
    assert_eq!(width(&files.front_editor().unwrap()), whole);
    assert!(desk.editor().differences_in(0, 14).is_empty());
    assert!(key(enter) && files.is_comparing());
    assert!(key(right));
    assert!(!files.is_comparing(), "now has nothing to compare with");
    assert_eq!(width(&desk.editor()), whole);
    files.compare_versions();
    assert!(files.is_comparing());
    assert!(key(escape));
    assert!(!files.is_comparing() && title().is_none());
    assert_eq!(width(&desk.editor()), whole);
    assert!(desk.editor().source().starts_with("very black tea"));

    files.compare_versions();
    wait("the comparison at once", || files.is_comparing());
    desk.window.setContentSize(NSSize::new(500.0, 500.0));
    assert!(old.source().starts_with("green"));
    assert!(key(escape));
    files.step_version(true);
    wait("the last commit", || title().is_some());
    assert_eq!(
        files.aside_text(),
        None,
        "a narrow window has no room for two pages"
    );
    assert!(key(enter) && !files.is_comparing());
}

fn many_tabs(mtm: MainThreadMarker) {
    let desk = shown_desk(mtm, "crowd");
    for index in 0..20 {
        desk.files
            .open(&desk.file(&format!("document {index}.md"), "text"));
    }
    let bar = desk.files.bar();
    let is_shown = |index: usize| !bar.shown()[index].isHidden();
    assert!(bar.has_more(Side::Left) && !bar.has_more(Side::Right));
    wait("the last tab", || is_shown(19) && !is_shown(0));
    let none = NSEventModifierFlags::empty();
    let click = |x: f64| {
        let place = bar.convertPoint_toView(NSPoint::new(x, 16.0), None);
        send(&desk, NSEventType::LeftMouseDown, place, none, 1);
        send(&desk, NSEventType::LeftMouseUp, place, none, 1);
    };
    let width = bar.bounds().size.width;
    let left = (0..200).map(f64::from).find(|x| {
        let place = bar.convertPoint_toView(NSPoint::new(*x, 16.0), None);
        bar.arrow_at(bar.convertPoint_fromView(place, None)) == Some(Side::Left)
    });
    let left = left.expect("an arrow leads to the hidden tabs") + 5.0;
    let current = desk.tabs();
    click(left);
    assert!(bar.has_more(Side::Left) && bar.has_more(Side::Right));
    for _ in 0..10 {
        if bar.has_more(Side::Left) {
            click(left);
        }
    }
    assert_eq!(desk.tabs(), current, "looking around opens nothing");
    wait("the first tab", || is_shown(0) && !is_shown(19));
    bar.arrange(false);
    assert!(is_shown(0), "the row stays where it was scrolled");
    click(width - 20.0);
    assert!(bar.has_more(Side::Left), "the other arrow leads back");
    bar.turn_page(Side::Left);
    bar.arrange(false);
    let first = bar.shown()[0].clone();
    let place = first.convertPoint_toView(NSPoint::new(20.0, 16.0), None);
    send(&desk, NSEventType::LeftMouseDown, place, none, 1);
    send(&desk, NSEventType::LeftMouseUp, place, none, 1);
    assert!(first.is_current());
    desk.files.open(&desk.folder.join("document 19.md"));
    wait("the chosen tab", || is_shown(19));
    while desk.files.tab_count() > 2 {
        desk.files.close_tab(0);
    }
    assert!(!bar.has_more(Side::Left) && !bar.has_more(Side::Right));
}

fn separate_windows(mtm: MainThreadMarker) {
    let base = Desk::new(mtm, "windows");
    let [a, b, c] = ["a.md", "b.md", "c.md"].map(|name| base.file(name, name));
    let settings = base.folder.join("settings/settings.md");
    let open = || desk::Desk::new(mtm, Box::new(base.answers.clone()), settings.clone(), || {}, None);
    let first = open();
    first.files.open(&a);
    let window = objc2::rc::autoreleasepool(|_| {
        let second = open();
        second.place_near(&first.window);
        second.files.open_blank(first.files.work_folder());
        let folder = second.files.work_folder().unwrap();
        assert!(
            files::same_file(&folder, &base.folder),
            "a new window starts in the same folder"
        );
        assert!(second.files.may_close(), "an empty page asks nothing");
        assert!(second.preferences.toggle_document());
        assert_eq!(second.files.tab_count(), 2, "settings do not take the empty page");
        assert!(second.preferences.toggle_document());
        assert_eq!(second.files.tab_count(), 1);
        second.files.open(&b);
        assert_eq!(second.files.tab_count(), 1, "the first file takes the empty page");
        second.files.open_new();
        second.files.open(&c);
        assert_eq!(second.files.tab_count(), 3, "a page made on purpose stays");
        assert!(second.has_file(&b) && !first.has_file(&b));
        assert_eq!(first.files.tab_count(), 1);
        first.browser.toggle_sidebar();
        assert!(!second.browser.is_sidebar_open());

        second.files.open(&a);
        let editor = second.files.editor().unwrap();
        editor.setEditable(true);
        unsafe { editor.insertText_replacementRange(&NSString::from_str("new "), NSRange::new(0, 0)) };
        assert!(!first.files.is_edited());
        assert!(second.files.save());
        first.check_disk();
        assert_eq!(
            first.files.editor().unwrap().source(),
            "new a.md",
            "a save reaches the other window"
        );
        second.preferences.choose(Theme::Dark);
        first.check_disk();
        assert_eq!(first.preferences.current().theme, Theme::Dark);
        second.preferences.choose(Theme::Auto);
        first.check_disk();
        second.preferences.choose(Theme::Dark);
        first.check_disk();
        let good = fs::read(&settings).unwrap();
        fs::write(&settings, b"\xff\xfe\x00").unwrap();
        first.check_disk();
        let ask = Box::new(base.answers.clone());
        let third = desk::Desk::new(mtm, ask, settings.clone(), || {}, Some(&first));
        assert_eq!(
            third.preferences.current().theme,
            Theme::Dark,
            "a damaged file changes nothing"
        );
        fs::write(&settings, good).unwrap();
        second.preferences.choose(Theme::Auto);
        first.check_disk();
        let app = NSApplication::sharedApplication(mtm);
        assert!(app.windowsMenu().is_some());
        (Rc::downgrade(&second), objc2::rc::Weak::from_retained(&editor))
    });
    let started = Instant::now();
    while window.1.load().is_some() && started.elapsed() < Duration::from_secs(10) {
        objc2::rc::autoreleasepool(|_| {
            let soon = NSDate::dateWithTimeIntervalSinceNow(0.01);
            NSRunLoop::currentRunLoop().runUntilDate(&soon);
        });
    }
    assert!(
        window.0.upgrade().is_none() && window.1.load().is_none(),
        "a closed window leaves memory"
    );
    assert_eq!(base.answers.take(), Vec::<String>::new());
}

fn walking_through_versions(desk: &Desk) {
    let git = |arguments: &[&str]| git(desk, arguments);
    let front = || desk.files.front_editor().unwrap().source();
    let title = || desk.files.past_caption().map(|caption| caption.title);
    let body = "text\n\n".repeat(150);
    git(&["init", "-q"]);
    let path = desk.file("a.md", &format!("one\n\n{body}"));
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "first\n\nmore about it"]);
    let outside = desk.file("new.md", "new");
    fs::write(&path, format!("one\n\n{body}two\n")).unwrap();
    git(&["commit", "-q", "-a", "-m", "second"]);
    fs::write(&path, format!("three\n\n{body}two\n")).unwrap();
    git(&["commit", "-q", "-a", "-m", "third"]);

    desk.files.open(&path);
    desk.type_at(0, "mine ");
    desk.files.step_version(false);
    assert!(!desk.files.is_in_past(), "there is nothing newer than now");
    desk.files.step_version(true);
    wait("the last commit", || front().starts_with("three"));
    assert_eq!(title().as_deref(), Some("third"));
    assert!(desk.files.is_edited(), "unsaved text waits below");
    assert!(desk.editor().source().starts_with("mine three"));
    assert!(!desk.files.front_editor().unwrap().isEditable());
    let marks = |place: usize| desk.files.front_editor().unwrap().marks_in(place, 3).len();
    assert_eq!(marks(0), 1, "the changed line has a mark");
    assert_eq!(marks(20), 0);

    desk.files.step_version(true);
    wait("the second version", || {
        front().starts_with("one") && front().ends_with("two\n")
    });
    let editor = desk.files.front_editor().unwrap();
    let shown = editor.shown_range().unwrap();
    assert!(
        shown.end() > front().len() - 10,
        "the page goes to the change: {shown:?}"
    );
    desk.files.step_version(true);
    wait("the first version", || front().ends_with("text\n\n"));
    assert_eq!(title().as_deref(), Some("first"));
    assert_eq!(
        desk.files.past_caption().unwrap().message,
        "first\n\nmore about it"
    );
    assert_eq!(marks(0), 0, "a new file is not one big change");
    desk.files.step_version(true);
    assert_eq!(title().as_deref(), Some("first"));

    for _ in 0..3 {
        desk.files.step_version(false);
    }
    wait("the present", || front().starts_with("mine"));
    assert_eq!(title().as_deref(), Some("Changes not in git yet"));
    assert!(!desk.files.is_in_past());
    desk.type_at(0, "more ");
    assert_eq!(title(), None, "typing puts the strip away");
    desk.editor().undoManager().unwrap().undo();
    assert!(desk.editor().source().starts_with("mine three"));

    desk.files.step_version(true);
    wait("the last commit", || {
        title().is_some() && front().starts_with("three")
    });
    desk.files.choose_tab(0);
    assert_eq!(title(), None, "so does the same tab");
    let is_live = || {
        let focus = desk.window.firstResponder().unwrap();
        focus
            .downcast::<Editor>()
            .is_ok_and(|focus| std::ptr::eq(&*focus, &*desk.editor()))
    };
    assert!(is_live());
    desk.files.step_version(true);
    wait("the last commit", || {
        title().is_some() && front().starts_with("three")
    });
    desk.files.focus_page();
    assert!(!is_live(), "the hidden page never gets the keyboard");
    desk.files.end_preview(false);
    let cover = desk.files.front_editor().unwrap();
    assert!(cover.window().is_some(), "the old text stays on screen");
    desk.files.set_zoom(1.5);
    assert_eq!(cover.zoom(), 1.5);
    desk.files.set_zoom(1.0);
    desk.files.open(&outside);
    assert_eq!(title(), None, "another tab ends the walk");
    assert_eq!(desk.editor().source(), "new");
    desk.files.step_version(true);
    let soon = NSDate::dateWithTimeIntervalSinceNow(0.4);
    NSRunLoop::currentRunLoop().runUntilDate(&soon);
    assert_eq!(title(), None, "a file unknown to git has no past");
}

fn other_formats(desk: &Desk) {
    let page = desk.file("page.md", "page");
    let picture = desk.folder.join("earth.jpg");
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/assets/earthrise.jpg");
    fs::copy(&sample, &picture).unwrap();
    let packed = desk.folder.join("empty.gz");
    fs::write(
        &packed,
        [0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 0, 3, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    )
    .unwrap();
    let notes = desk.file("notes.txt", "# not a heading\n- item\n");
    let code = desk.file("main.rs", "fn main() {\n    run();\n}\n");
    desk.files.open(&page);
    desk.files
        .open_dropped(&[picture.clone(), packed.clone(), notes.clone(), code.clone()]);
    assert_eq!(desk.answers.take(), Vec::<String>::new());
    assert_eq!(
        desk.tabs(),
        ["page", "earth.jpg", "empty.gz", "notes.txt", "[main.rs]"]
    );
    assert_eq!(desk.files.open_paths().len(), 1, "only Markdown makes a project");
    let size_at = |place: usize| {
        let storage = unsafe { desk.editor().textStorage() }.unwrap();
        let key = unsafe { NSFontAttributeName };
        let font = unsafe { storage.attribute_atIndex_effectiveRange(key, place, std::ptr::null_mut()) };
        font.unwrap().downcast::<NSFont>().unwrap().pointSize()
    };
    assert_eq!(size_at(3), 14.0, "code looks like code");
    desk.type_at(12, "let x = 1;");
    assert!(desk.files.save());
    assert!(
        fs::read_to_string(&code)
            .unwrap()
            .contains("let x = 1;    run();")
    );

    desk.files.choose_tab(3);
    assert_eq!(size_at(0), 16.0, "the # is a letter here");
    desk.editor().setEditable(true);
    desk.window.makeFirstResponder(Some(&desk.editor()));
    desk.editor().setSelectedRange(NSRange::new(22, 0));
    unsafe { desk.editor().insertNewline(None) };
    assert_eq!(
        desk.editor().source(),
        "# not a heading\n- item\n\n",
        "no new list item"
    );
    desk.editor().undoManager().unwrap().undo();

    desk.files.choose_tab(1);
    let shown = desk.files.exhibited().unwrap();
    assert!(shown.contains(" × "), "{shown}");
    assert!(desk.files.save() && !desk.files.is_edited());
    let bytes = fs::read(&picture).unwrap();
    assert_eq!(bytes, fs::read(&sample).unwrap(), "a picture is never written");
    desk.files.choose_tab(2);
    let shown = desk.files.exhibited().unwrap();
    assert!(
        shown.starts_with("Binary file") && shown.ends_with("20 bytes"),
        "{shown}"
    );
    fs::write(&packed, [0; 3000]).unwrap();
    desk.files.check_disk();
    assert!(desk.files.exhibited().unwrap().ends_with("3.0 KB"));
    fs::write(&packed, "now it is text").unwrap();
    desk.files.check_disk();
    assert_eq!(
        desk.files.exhibited(),
        None,
        "the page follows the kind of the file"
    );
    assert_eq!(desk.editor().source(), "now it is text");
    desk.type_at(0, "my ");
    fs::copy(&sample, &packed).unwrap();
    assert!(!desk.files.save(), "text is never written over a picture");
    assert_eq!(fs::read(&packed).unwrap(), bytes);
    desk.answers.take();
    desk.editor().undoManager().unwrap().undo();
    desk.files.check_disk();
    assert!(desk.files.exhibited().unwrap().contains(" × "));
    desk.editor().setEditable(true);
    assert!(
        !desk.editor().isEditable(),
        "nothing can be typed under a picture"
    );
    let scroll = desk.editor().enclosingScrollView().unwrap();
    let mut frame = desk.window.frame();
    frame.size.width += 170.0;
    desk.window.setFrame_display(frame, true);
    let covers = scroll.subviews().iter().any(|view| {
        view.class().name().to_bytes() == b"MDVExhibit"
            && view.frame() == scroll.bounds()
            && view.clipsToBounds()
    });
    assert!(covers, "the picture fills its page after a resize");
    fs::remove_file(&packed).unwrap();
    desk.files.check_disk();
    assert!(desk.files.may_close(), "there is nothing to save");
    assert!(desk.files.close_current());
    assert_eq!(desk.answers.take(), Vec::<String>::new());

    let secret = desk.file("secret.txt", "mine");
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o000)).unwrap();
    assert!(!desk.files.open(&secret), "a locked file is not a binary one");
    assert!(desk.answers.take()[0].contains("Cannot open"));

    let markdown = desk.folder.join("bad.md");
    fs::write(&markdown, [0xFF, 0xFE]).unwrap();
    assert!(!desk.files.open(&markdown));
    desk.answers.take();
}

fn reading_mode(desk: &Desk) {
    let path = desk.file("a.md", "- [ ] task and [next](b.md)");
    desk.file("b.md", "bbb");
    desk.files.open(&path);
    desk.type_at(0, "x");
    desk.files.toggle_reading();
    assert!(desk.files.is_reading() && !desk.editor().isEditable());
    assert!(desk.editor().undoManager().is_none(), "undo is an edit too");
    desk.files.open(&desk.folder.join("b.md"));
    assert!(!desk.files.is_reading(), "every tab has its own mode");
    desk.files.choose_tab(0);
    assert!(desk.files.is_reading() && !desk.editor().isEditable());
    desk.files.toggle_reading();
    assert!(desk.editor().isEditable(), "the caret comes back");
    desk.editor().undoManager().unwrap().undo();
    assert_eq!(desk.tabs(), ["[a]", "b"]);

    desk.type_at(0, "more ");
    assert!(desk.files.save());
    desk.files.toggle_reading();
    fs::write(&path, "x").unwrap();
    desk.files.check_disk();
    desk.files.toggle_reading();
    assert!(
        !desk.editor().undoManager().unwrap().canUndo(),
        "old edits do not apply to the new text"
    );
}

fn clicking_tabs(mtm: MainThreadMarker) {
    let desk = shown_desk(mtm, "clicks");
    let names = ["first.md", "second.md", "third.md"];
    for name in names {
        desk.files.open(&desk.file(name, name));
    }
    let app = NSApplication::sharedApplication(mtm);
    let click = |index: usize, from_right: f64, count: isize| {
        let tab = desk.files.bar().shown()[index].clone();
        let size = tab.bounds().size;
        let place = tab.convertPoint_toView(NSPoint::new(size.width - from_right, 16.0), None);
        for kind in [NSEventType::LeftMouseDown, NSEventType::LeftMouseUp] {
            let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                kind, place, NSEventModifierFlags::empty(), NSProcessInfo::processInfo().systemUptime(),
                desk.window.windowNumber(), None, 0, count, 1.0,
            );
            app.sendEvent(&event.unwrap());
        }
    };
    let lights = desk
        .window
        .standardWindowButton(NSWindowButton::ZoomButton)
        .unwrap();
    let end = lights.convertPoint_toView(NSPoint::new(lights.bounds().size.width, 0.0), None);
    let first = desk.files.bar().shown()[0].clone();
    assert!(
        first.convertPoint_toView(NSPoint::ZERO, None).x > end.x,
        "tabs start after the lights"
    );
    click(0, 40.0, 1);
    assert_eq!(desk.tabs(), ["[first]", "second", "third"]);
    click(1, 5.0, 1);
    assert_eq!(desk.tabs(), ["[first]", "third"], "the end of a tab closes it");
    let other = desk.file("other.md", "other");
    desk.files.browse(&other);
    click(2, 40.0, 1);
    click(2, 40.0, 2);
    desk.files.browse(&desk.file("last.md", "last"));
    assert_eq!(
        desk.tabs(),
        ["first", "third", "other", "[last]"],
        "a double click keeps the tab"
    );
}
