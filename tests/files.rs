use std::{
    cell::{Cell, RefCell},
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    rc::Rc,
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, Instant},
};

use md_viewer::core::settings::{Action, Settings, Theme};
use md_viewer::ui::{
    editor::Editor,
    files::{Ask, Files, Unsaved},
    menu,
    settings::Preferences,
};
use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained, sel};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSEvent, NSEventMask, NSEventModifierFlags, NSEventType, NSFont,
    NSFontAttributeName, NSTextInputClient, NSTextSelectionDataSource, NSWindow, NSWindowStyleMask,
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

    fn compose(&self, text: &str) {
        self.editor.setEditable(true);
        self.window.makeFirstResponder(Some(&self.editor));
        self.editor.setSelectedRange(NSRange::new(0, 0));
        let text = NSString::from_str(text);
        let nowhere = NSRange::new(NSNotFound as usize, 0);
        unsafe {
            self.editor.setMarkedText_selectedRange_replacementRange(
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
    saving(&Desk::new(mtm, "saving"));
    switching(&Desk::new(mtm, "switching"));
    outside_changes(&Desk::new(mtm, "outside"));
    switching_during_a_question(&Desk::new(mtm, "question"));
    changing_during_a_question(&Desk::new(mtm, "twice"));
    keeping_my_version(&Desk::new(mtm, "mine"));
    deleted_file(&Desk::new(mtm, "deleted"));
    replaced_file(&Desk::new(mtm, "replaced"));
    change_during_composition(&Desk::new(mtm, "composition"));
    missing_choice(&Desk::new(mtm, "missing"));
    failed_save(&Desk::new(mtm, "failed"));
    undo_after_reload(&Desk::new(mtm, "undo"));
    byte_order_mark(&Desk::new(mtm, "mark"));
    changes_in_other_files(&Desk::new(mtm, "other"));
    closing(&Desk::new(mtm, "closing"));
    switching_while_saving(&Desk::new(mtm, "saving2"));
    closing_during_composition(&Desk::new(mtm, "input"));
    links_and_errors(&Desk::new(mtm, "links"));
    check_settings(mtm);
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
    let fresh = desk.file("fresh.md", &long);
    desk.files.open(&fresh);
    let clip = desk.editor.enclosingScrollView().unwrap().contentView();
    assert_eq!(clip.bounds().origin.y, 0.0, "a new file opens at its beginning");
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
    assert_eq!(desk.editor.source(), "bbb", "the answer is about the other file");
    desk.files.open(&a);
    assert_eq!(desk.editor.source(), "theirs");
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
    assert_eq!(desk.editor.source(), "newer", "no change is missed");
}

fn keeping_my_version(desk: &Desk) {
    let path = desk.file("a.md", "old");
    desk.files.open(&path);
    desk.type_at(0, "x");
    fs::write(&path, "theirs").unwrap();
    desk.files.check_disk();
    desk.editor.undoManager().unwrap().undo();
    assert_eq!(desk.editor.source(), "old");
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
    assert_eq!(desk.editor.source(), "only copy");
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
    assert_eq!(desk.editor.source(), "new");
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
    assert_eq!(desk.editor.source(), "にほんaaa");
}

fn missing_choice(desk: &Desk) {
    let (a, b) = (desk.file("a.md", "aaa"), desk.file("b.md", "bbb"));
    desk.files.open(&a);
    fs::remove_file(&b).unwrap();
    assert!(!desk.files.open_existing(&b));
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
    assert_eq!(desk.editor.source(), "!old");
}

fn undo_after_reload(desk: &Desk) {
    let path = desk.file("a.md", "one two three");
    desk.files.open(&path);
    desk.type_at(0, "!");
    assert!(desk.files.save());
    let undo = desk.editor.undoManager().unwrap();
    undo.undo();
    assert_eq!(desk.title(), "a.md •");
    undo.redo();
    assert_eq!(desk.title(), "a.md");

    desk.type_at(4, "mine ");
    desk.answers.reload.set(true);
    fs::write(&path, "X").unwrap();
    desk.files.check_disk();
    undo.undo();
    assert_eq!(
        desk.editor.source(),
        "X",
        "old edits do not apply to the new text"
    );
}

fn byte_order_mark(desk: &Desk) {
    let path = desk.file("a.md", "\u{feff}one");
    desk.files.open(&path);
    fs::write(&path, "two").unwrap();
    desk.files.check_disk();
    assert_eq!(desk.editor.source(), "two");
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
    assert_eq!(desk.editor.source(), "!a");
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

fn check_settings(mtm: MainThreadMarker) {
    let desk = Desk::new(mtm, "settings");
    let app = NSApplication::sharedApplication(mtm);
    let page = desk.file("page.md", "page");
    desk.files.open(&page);
    let path = desk.folder.join("config/md-viewer/settings.md");
    let preferences = Preferences::new(mtm, desk.files.clone(), path.clone(), || {});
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

    preferences.toggle_document();
    assert!(desk.editor.source().starts_with("# Settings\n"));
    assert!(!path.exists(), "looking at the settings creates nothing");
    assert!(!desk.files.is_edited() && desk.files.may_close());
    preferences.toggle_document();
    assert_eq!(desk.editor.source(), "page", "the same key goes back");

    preferences.toggle_document();
    let place = |part: &str| {
        let source = desk.editor.source();
        source[..source.find(part).unwrap()].encode_utf16().count()
    };
    let point_of = |part: &str| {
        let range = NSRange::new(place(part), 1);
        let rect = unsafe {
            desk.editor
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
        desk.editor.mouseDown(&event(NSEventType::LeftMouseDown));
        app.discardEventsMatchingMask_beforeEvent(NSEventMask::LeftMouseUp, None);
    };
    let strike = |typed: &str, code: u16, flags: NSEventModifierFlags| {
        let typed = NSString::from_str(typed);
        let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
            NSEventType::KeyDown, NSPoint::ZERO, flags, 0.0, desk.window.windowNumber(), None, &typed, &typed, false, code,
        )
        .unwrap();
        if !desk.window.performKeyEquivalent(&event) {
            desk.editor.keyDown(&event);
        }
    };
    let none = NSEventModifierFlags::empty();
    let note = || desk.editor.form_note().map(|note| note.text).unwrap_or_default();
    let checkbox = |part: &str| {
        let point = point_of(part);
        NSPoint::new(point.x - 17.0, point.y)
    };
    click(checkbox("Dark"));
    let themes = "- [ ] Auto\n- [ ] Light\n- [x] Dark\n";
    assert!(desk.editor.source().contains(themes), "one theme at a time");
    assert_eq!(
        preferences.current().theme,
        Theme::Dark,
        "a click applies at once"
    );
    assert!(app.appearance().is_some());
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        desk.editor.source(),
        "and is saved"
    );
    assert!(!desk.files.is_edited());
    click(checkbox("Dark"));
    assert!(desk.editor.source().contains(themes), "and always one");

    for theme in ["Light", "Dark", "Auto", "Dark"] {
        click(checkbox(theme));
        let storage = unsafe { desk.editor.textStorage() }.unwrap();
        for part in ["Auto\n", "Light\n", "Dark\n"] {
            let mark = place(part) - 3;
            let key = unsafe { NSFontAttributeName };
            let font = unsafe { storage.attribute_atIndex_effectiveRange(key, mark, std::ptr::null_mut()) };
            let size = font.unwrap().downcast::<NSFont>().unwrap().pointSize();
            assert!(size < 1.0, "the marker of {part:?} shows after choosing {theme}");
        }
    }

    click(point_of("Settings"));
    assert!(!desk.editor.isEditable(), "the page is for reading");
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
    let storage = unsafe { desk.editor.textStorage() }.unwrap();
    let size = |at: usize| {
        let key = unsafe { NSFontAttributeName };
        let font = unsafe { storage.attribute_atIndex_effectiveRange(key, at, std::ptr::null_mut()) };
        font.unwrap().downcast::<NSFont>().unwrap().pointSize()
    };
    assert!(size(ticks) > 5.0, "the backticks show while the page waits");
    strike("\u{1b}", 53, none);
    assert!(size(ticks) < 1.0, "and hide after that");
    assert!(
        !desk.editor.undoManager().is_some_and(|undo| undo.canUndo()),
        "a click undoes a click"
    );

    let saved = desk.editor.source();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
    click(checkbox("Light"));
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(desk.answers.take().len(), 1, "a failed save is reported");
    assert_eq!(desk.editor.source(), saved, "and the page shows what is true");
    assert_eq!(preferences.current().theme, Theme::Dark);

    desk.files.open(&page);
    desk.files.open(&path);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
    click(checkbox("Light"));
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(desk.answers.take().len(), 1);
    assert_eq!(
        desk.editor.source(),
        saved,
        "the page survives when it was opened as a file"
    );
    assert!(!desk.files.is_edited());

    click(point_of("Find next"));
    strike("\u{7f}", 51, none);
    assert_eq!(shown(Action::FindNext), "", "the whole row can be clicked");
    let hint = |text: &str| {
        let soon = NSDate::dateWithTimeIntervalSinceNow(0.2);
        NSRunLoop::currentRunLoop().runUntilDate(&soon);
        let hints = desk.editor.hinted_areas();
        let area = hints
            .iter()
            .find(|(_, hint)| hint == text)
            .map(|(area, _)| *area)?;
        let middle = NSPoint::new(
            area.origin.x + area.size.width / 2.0,
            area.origin.y + area.size.height / 2.0,
        );
        Some(desk.editor.convertPoint_toView(middle, None))
    };
    click(hint("Restore ⌘P").expect("a changed shortcut can be restored"));
    assert_eq!(shown(Action::GoToFile), "⌘P");
    assert!(hint("Restore ⌘P").is_none(), "the button goes away");
    click(hint("Restore ⌘G").expect("so can one that is off"));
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
    assert!(desk.editor.source().contains("⌘K"), "the open page follows");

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
    let source = desk.editor.source();
    assert!(source.contains("- [x] Light") && source.contains("⌘J") && source.contains("| Find | `⌘F` |"));
    assert_eq!(fs::read(&path).unwrap(), half, "the file waits for a save");
    desk.files.check_disk();
    assert_eq!(desk.editor.source(), source);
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

    fs::remove_file(&page).unwrap();
    desk.files.open(&path);
    assert!(!preferences.toggle_document(), "there is nothing to go back to");
    assert_eq!(desk.answers.take(), Vec::<String>::new());

    let notes = "- [x] milk\n- [ ] ask about [x] boxes\n- [ ] third\n\n- [x] Auto\n- [ ] Dark\n";
    fs::write(&path, notes).unwrap();
    desk.files.check_disk();
    assert!(desk.editor.toggle_task(place("third")));
    assert_eq!(
        desk.editor.source(),
        notes.replace("[ ] third", "[x] third"),
        "notes are ordinary"
    );
    assert!(desk.editor.toggle_task(place("third")));
    assert!(desk.editor.toggle_task(place("Dark")));
    let dark = notes.replace("[x] Auto\n- [ ] Dark", "[ ] Auto\n- [x] Dark");
    assert_eq!(desk.editor.source(), dark);

    preferences.choose(Theme::Light);
    assert_eq!(preferences.current().theme, Theme::Light);
    assert!(!desk.files.is_edited(), "the menu saves too");
    desk.answers.take();

    let linked = Desk::new(mtm, "linked");
    let target = linked.file("dot.md", "");
    fs::write(&target, b"\xff- [x] Dark\n- [x] Light\n").unwrap();
    let link = linked.folder.join("settings.md");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let preferences = Preferences::new(mtm, linked.files.clone(), link.clone(), || {});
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
    let preferences = Preferences::new(mtm, late.files.clone(), path.clone(), changed);
    let wait = |last: usize| {
        let started = Instant::now();
        while DISK_CHANGES.load(Ordering::Relaxed) == last {
            assert!(
                started.elapsed() < Duration::from_secs(3),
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
