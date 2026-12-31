use std::{
    cell::OnceCell,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
};

use dispatch2::DispatchQueue;
use md_viewer::ui::{
    alerts::Alerts,
    app, desk,
    files::{Ask, Unsaved},
    palette::Mode,
};
use objc2::{
    MainThreadMarker,
    rc::{Retained, Weak},
    sel,
};
use objc2_app_kit::{
    NSApplication, NSButton, NSControlTextEditingDelegate, NSEvent, NSEventModifierFlags, NSEventType,
    NSTextField, NSTextInputClient, NSTextView, NSView, NSWindow,
};
use objc2_foundation::{NSPoint, NSProcessInfo, NSRange, NSRect, NSSize, NSString};

mod common;
use common::{Cases, wait};

const ENTER: (&str, u16) = ("\r", 36);
const ESCAPE: (&str, u16) = ("\u{1b}", 53);
const TAB: (&str, u16) = ("\t", 48);
const LEFT: (&str, u16) = ("\u{f702}", 123);
const RIGHT: (&str, u16) = ("\u{f703}", 124);

fn main() {
    let mtm = MainThreadMarker::new().unwrap();
    NSApplication::sharedApplication(mtm);
    let mut cases = Cases::new();
    cases.run("answers", || answers(&Desk::new(mtm)));
    cases.run("clicks", || clicks(&Desk::new(mtm)));
    cases.run("place", || place(&Desk::new(mtm)));
    cases.run("long_reason", || long_reason(&Desk::new(mtm)));
    cases.run("place_to_save", || place_to_save(&Desk::new(mtm)));
    cases.run("opening", || opening(&Work::new(mtm, "opening")));
    cases.run("recent_at_once", || recent_at_once(&Work::new(mtm, "recent")));
    cases.run("quick_enter", || quick_enter(&Work::new(mtm, "quick")));
    cases.run("dropping", || dropping(&Work::new(mtm, "dropping")));
    cases.run("stale_rows", || stale_rows(&Work::new(mtm, "stale")));
    cases.run("renaming_onto_the_only_copy", || {
        renaming_onto_the_only_copy(&Work::new(mtm, "copy"))
    });
    cases.run("renaming", || renaming(&Work::new(mtm, "renaming")));
    cases.run("renaming_another_kind", || {
        renaming_another_kind(&Work::new(mtm, "kind"))
    });
    cases.finish("panels");
}

struct Desk {
    window: Retained<NSWindow>,
    alerts: Alerts,
}

impl Desk {
    fn new(mtm: MainThreadMarker) -> Self {
        let frame = NSRect::new(NSPoint::ZERO, NSSize::new(900.0, 700.0));
        let window = app::window(mtm, frame);
        window.setAlphaValue(0.0);
        window.orderFrontRegardless();
        let known = Rc::new(OnceCell::new());
        let _ = known.set(Weak::from(&*window));
        Self {
            window,
            alerts: Alerts::new(mtm, known),
        }
    }
}

fn soon(act: impl FnOnce(&NSWindow) + Send + 'static) {
    DispatchQueue::main().exec_async(move || {
        let mtm = MainThreadMarker::new().unwrap();
        let window = NSApplication::sharedApplication(mtm).modalWindow();
        act(&window.expect("a question is open"));
    });
}

fn press(window: &NSWindow, key: (&str, u16)) {
    press_after(window, key, 1.0);
}

fn press_after(window: &NSWindow, (text, code): (&str, u16), pause: f64) {
    let text = NSString::from_str(text);
    let time = NSProcessInfo::processInfo().systemUptime() + pause;
    let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
        NSEventType::KeyDown, NSPoint::ZERO, NSEventModifierFlags::empty(), time, window.windowNumber(), None,
        &text, &text, false, code,
    );
    window.sendEvent(&event.unwrap());
}

fn after_keys(keys: &'static [(&'static str, u16)]) {
    soon(move |window| {
        for key in keys {
            press(window, *key);
        }
    });
}

fn all_of<T: objc2::DowncastTarget>(view: &NSView) -> Vec<Retained<T>> {
    let mut found = Vec::new();
    for inner in view.subviews() {
        found.extend(all_of::<T>(&inner));
        found.extend(inner.downcast::<T>().ok());
    }
    found
}

fn answers(desk: &Desk) {
    let ask = &desk.alerts;
    let unsaved = |keys| {
        after_keys(keys);
        ask.about_unsaved("a.md")
    };
    assert_eq!(unsaved(&[ENTER]), Unsaved::Save);
    assert_eq!(unsaved(&[ESCAPE]), Unsaved::Cancel);
    assert_eq!(unsaved(&[LEFT, ENTER]), Unsaved::Cancel);
    assert_eq!(unsaved(&[LEFT, LEFT, LEFT, ENTER]), Unsaved::Discard);
    assert_eq!(unsaved(&[LEFT, LEFT, ESCAPE]), Unsaved::Cancel);
    assert_eq!(unsaved(&[TAB, ENTER]), Unsaved::Discard);

    let reload = |keys| {
        after_keys(keys);
        ask.whether_to_reload("a.md")
    };
    assert!(reload(&[ENTER]));
    assert!(reload(&[RIGHT, ENTER]));
    assert!(!reload(&[LEFT, ENTER]));
    assert!(!reload(&[ESCAPE]));

    soon(|window| {
        for (key, pause) in [
            (("w", 13), 0.0),
            (("\r", 36), 0.3),
            ((" ", 49), 0.8),
            (("o", 31), 1.2),
        ] {
            press_after(window, key, pause);
        }
        press_after(window, ESCAPE, 1.3);
    });
    assert!(
        !ask.whether_to_reload("a.md"),
        "typing that goes on answers nothing"
    );

    let overwrite = |keys| {
        after_keys(keys);
        ask.whether_to_overwrite("a.md")
    };
    assert!(!overwrite(&[ENTER]), "the safe answer is chosen");
    assert!(!overwrite(&[ESCAPE]));
    assert!(overwrite(&[LEFT, ENTER]));
}

fn clicks(desk: &Desk) {
    soon(|window| {
        let buttons = all_of::<NSButton>(&window.contentView().unwrap());
        assert_eq!(buttons.len(), 3);
        unsafe { buttons[0].performClick(None) };
    });
    assert_eq!(desk.alerts.about_unsaved("a.md"), Unsaved::Discard);
}

fn place(desk: &Desk) {
    let page = desk.window.frame();
    soon(move |window| {
        let frame = window.frame();
        assert_eq!(
            frame.origin.x + frame.size.width / 2.0,
            page.origin.x + page.size.width / 2.0
        );
        let top = page.origin.y + page.size.height - frame.origin.y - frame.size.height;
        assert_eq!(top, 56.0, "it stands where the palette does");
        press(window, ESCAPE);
    });
    desk.alerts.show_error("Cannot save “a.md”", "no space");
    desk.window.setFrameOrigin(NSPoint::new(0.0, -650.0));
    soon(|window| {
        let visible = window.screen().unwrap().visibleFrame();
        assert!(
            window.frame().origin.y >= visible.origin.y,
            "the answers stay on the screen"
        );
        press(window, ESCAPE);
    });
    desk.alerts.show_error("Cannot save “a.md”", "no space");
    assert!(
        desk.window
            .childWindows()
            .is_none_or(|windows| windows.is_empty())
    );
}

fn long_reason(desk: &Desk) {
    soon(|window| {
        let view = window.contentView().unwrap();
        let fields = all_of::<NSTextField>(&view);
        let reason = fields
            .iter()
            .find(|field| field.stringValue().to_string().starts_with("Причина"))
            .expect("the first letter is a capital one");
        assert!(reason.frame().size.height > 30.0, "a long reason wraps");
        for field in &fields {
            let frame = field.convertRect_toView(field.bounds(), Some(&view));
            assert!(frame.origin.y >= 0.0 && frame.origin.y + frame.size.height <= view.bounds().size.height);
        }
        press(window, ENTER);
    });
    desk.alerts
        .show_error("Cannot open “a.md”", &"причина очень длинная ".repeat(12));
}

fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("mdv-panels-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    folder.canonicalize().unwrap()
}

fn write_text(window: &NSWindow, text: &str) {
    let view = window.firstResponder().unwrap().downcast::<NSTextView>().unwrap();
    let whole = NSRange::new(0, view.string().length());
    unsafe { view.insertText_replacementRange(&NSString::from_str(text), whole) };
}

fn when(title: &'static str, act: impl FnOnce(&NSWindow) + Send + 'static) {
    DispatchQueue::main().exec_async(move || {
        let mtm = MainThreadMarker::new().unwrap();
        let window = NSApplication::sharedApplication(mtm).modalWindow();
        match window.filter(|window| window.title().to_string().starts_with(title)) {
            Some(window) => act(&window),
            None => when(title, act),
        }
    });
}

fn place_to_save(desk: &Desk) {
    let folder = folder("place");
    let usual = folder.join("untitled.md");
    let save = |text: Option<PathBuf>, keys: &'static [(&'static str, u16)]| {
        soon(move |window| {
            if let Some(text) = text {
                write_text(window, text.to_str().unwrap());
            }
            for key in keys {
                press(window, *key);
            }
        });
        desk.alerts.where_to_save(&usual)
    };
    assert_eq!(save(None, &[ENTER]), Some(usual.clone()));
    assert_eq!(save(None, &[ESCAPE]), None);
    assert_eq!(
        save(Some(folder.join("a b")), &[ENTER]),
        Some(folder.join("a b.md"))
    );
    assert_eq!(
        save(Some(PathBuf::from("near.md")), &[ENTER]),
        Some(folder.join("near.md"))
    );
    assert_eq!(save(Some(folder.join("none/a.md")), &[ENTER, ESCAPE]), None);
    assert_eq!(save(Some(folder.join("")), &[ENTER, ESCAPE]), None);
    soon(|window| {
        write_text(window, "typed.md");
        press(window, ENTER);
    });
    assert_eq!(desk.alerts.where_to_save(&usual), Some(folder.join("typed.md")));

    fs::write(folder.join("taken.md"), "text").unwrap();
    soon(|window| {
        write_text(window, "taken.md");
        press(window, ENTER);
        when("Replace", |window| {
            press(window, ENTER);
            when("Save", |window| {
                press(window, ENTER);
                when("Replace", |window| {
                    press(window, LEFT);
                    press(window, ENTER);
                });
            });
        });
    });
    assert_eq!(desk.alerts.where_to_save(&usual), Some(folder.join("taken.md")));
    fs::remove_dir_all(folder).unwrap();
}

struct Work {
    folder: PathBuf,
    desk: Rc<desk::Desk>,
}

impl Work {
    fn new(mtm: MainThreadMarker, name: &str) -> Self {
        let folder = folder(name);
        let known = Rc::new(OnceCell::new());
        let ask = Box::new(Alerts::new(mtm, known.clone()));
        let desk = desk::Desk::new(mtm, ask, folder.join("settings/settings.md"), || {}, None);
        let _ = known.set(Weak::from(&*desk.window));
        desk.window.setAlphaValue(0.0);
        desk.browser.palette().window().setAlphaValue(0.0);
        desk.window.orderFrontRegardless();
        Self { folder, desk }
    }

    fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.folder.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }

    fn run(&self, command: objc2::runtime::Sel) {
        let palette = self.desk.browser.palette();
        let mtm = MainThreadMarker::new().unwrap();
        let (field, text) = (NSTextField::new(mtm), NSTextView::new(mtm));
        assert!(unsafe { palette.control_textView_doCommandBySelector(&field, &text, command) });
    }

    fn rows(&self) -> Vec<String> {
        let found = self.desk.browser.palette().found().into_iter();
        found.map(|found| name_of(&found.path)).collect()
    }

    fn ask_for(&self, path: &Path) {
        self.desk.browser.palette().type_query(path.to_str().unwrap());
    }

    fn current(&self) -> String {
        name_of(&self.desk.files.current_path().unwrap())
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        self.desk.browser.palette().close();
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn opening(work: &Work) {
    let (files, palette) = (&work.desk.files, work.desk.browser.palette());
    work.file("sub/readme.md", "# Read");
    work.file("sub/release.md", "# Release");
    work.file("sub/deep/a.md", "a");
    work.file("sub/photo.png", "");
    files.open_blank(Some(work.folder.clone()));
    work.desk.browser.open_file();
    assert_eq!(palette.mode(), Mode::Open);

    work.ask_for(&work.folder.join("sub/re"));
    wait("the files", || work.rows() == ["readme.md", "release.md", ""]);
    assert_eq!(palette.ghost_text().as_deref(), Some("adme.md"));
    work.run(sel!(moveDown:));
    assert_eq!(palette.ghost_text().as_deref(), Some("lease.md"));
    work.run(sel!(insertTab:));
    assert!(palette.query().ends_with("/sub/release.md"));

    work.ask_for(&work.folder.join("sub/d"));
    wait("the folder", || work.rows() == ["deep", ""]);
    work.run(sel!(insertNewline:));
    assert!(palette.is_open() && palette.query().ends_with("/sub/deep/"));
    wait("its files", || work.rows() == ["a.md", ""]);
    work.run(sel!(insertNewline:));
    assert!(!palette.is_open());
    assert_eq!((work.current(), files.tab_count()), ("a.md".to_owned(), 1));

    work.desk.browser.open_file();
    work.ask_for(&work.folder.join("sub/new.md"));
    wait("a new file", || work.rows() == ["new.md", ""]);
    work.run(sel!(insertNewline:));
    assert_eq!(work.current(), "new.md");
    assert!(
        !work.folder.join("sub/new.md").exists(),
        "a file appears when it is saved"
    );

    work.desk.browser.open_file();
    work.run(sel!(cancelOperation:));
    assert!(!palette.is_open());
    assert_eq!(work.current(), "new.md");
}

fn recent_at_once(work: &Work) {
    let palette = work.desk.browser.palette();
    let known = [work.file("one.md", "1"), work.file("two.md", "2")];
    let gone = known[0].clone();
    work.desk.browser.set_known_paths(move || known.to_vec());
    work.desk.files.open_blank(None);
    work.desk.browser.open_file();
    assert_eq!(
        work.rows(),
        ["one.md", "two.md", ""],
        "the rows come with the panel"
    );
    let height = palette.window().frame().size.height;
    palette.close();

    fs::remove_file(&gone).unwrap();
    work.desk.browser.open_file();
    wait("the missing file to leave", || work.rows() == ["two.md", ""]);
    assert!(palette.window().frame().size.height < height);
    palette.close();
    work.desk.browser.open_file();
    assert_eq!(work.rows(), ["two.md", ""], "a missing file does not flash again");
    palette.close();

    fs::write(&gone, "1").unwrap();
    work.desk.browser.open_file();
    wait("the file to return", || work.rows() == ["one.md", "two.md", ""]);
}

fn quick_enter(work: &Work) {
    let (one, two) = (work.file("one.md", "1"), work.file("two.md", "2"));
    work.desk.files.open_blank(Some(work.folder.clone()));
    work.desk.browser.open_file();
    work.ask_for(&one);
    wait("the first", || work.rows() == ["one.md", ""]);
    work.ask_for(&two);
    work.run(sel!(insertNewline:));
    wait("the file", || !work.desk.browser.palette().is_open());
    assert_eq!(
        work.current(),
        "two.md",
        "Enter waits for the list of the new text"
    );
}

fn dropping(work: &Work) {
    let path = work.file("dropped.md", "text");
    work.desk.files.open_blank(Some(work.folder.clone()));
    work.desk.browser.open_file();
    assert!(!work.desk.browser.palette().drop_files(&[]));
    assert!(work.desk.browser.palette().is_open());
    assert!(work.desk.browser.palette().drop_files(&[path]));
    assert!(!work.desk.browser.palette().is_open());
    assert_eq!(work.current(), "dropped.md");
}

fn renaming(work: &Work) {
    let (files, palette) = (&work.desk.files, work.desk.browser.palette());
    let old = work.file("old.md", "one");
    work.file("taken.md", "taken");
    files.open(&old);
    let editor = files.editor().unwrap();
    editor.setEditable(true);
    unsafe { editor.insertText_replacementRange(&NSString::from_str("my "), NSRange::new(0, 0)) };

    work.desk.browser.open_rename();
    assert_eq!(
        (palette.mode(), palette.query()),
        (Mode::Rename, "old.md".to_owned())
    );
    palette.type_query("taken");
    assert_eq!(palette.note().as_deref(), Some("“taken.md” already exists"));
    work.run(sel!(insertNewline:));
    assert!(palette.is_open());
    palette.type_query("new");
    work.run(sel!(insertNewline:));
    assert!(!palette.is_open());

    let new = work.folder.join("new.md");
    assert_eq!(files.current_path().as_deref(), Some(&*new));
    assert_eq!(fs::read_to_string(&new).unwrap(), "one", "renaming saves nothing");
    assert!(!old.exists());
    assert_eq!(fs::read_to_string(work.folder.join("taken.md")).unwrap(), "taken");
    assert!(files.is_edited());
    files.check_disk();
    assert_eq!(files.editor().unwrap().source(), "my one");
    assert!(files.save());
    assert_eq!(fs::read_to_string(&new).unwrap(), "my one");
    files.editor().unwrap().undoManager().unwrap().undo();
    assert_eq!(files.editor().unwrap().source(), "one", "undo survives");

    fs::remove_file(&new).unwrap();
    assert!(files.rename("other").is_err(), "there is nothing to rename");
}

fn renaming_another_kind(work: &Work) {
    let files = &work.desk.files;
    files.open(&work.file("a.md", "# text"));
    let editor = files.editor().unwrap();
    editor.setEditable(true);
    unsafe { editor.insertText_replacementRange(&NSString::from_str("x"), NSRange::new(0, 0)) };
    assert!(files.rename("a.txt").is_err(), "unsaved text is not lost");
    assert!(files.save());
    assert_eq!(files.rename("a.txt"), Ok(()));
    assert_eq!(
        (work.current(), files.open_paths().len()),
        ("a.txt".to_owned(), 0)
    );
    assert_eq!(files.editor().unwrap().source(), "x# text");
}

fn stale_rows(work: &Work) {
    let palette = work.desk.browser.palette();
    let (alpha, beta) = (work.file("alpha.md", "a"), work.file("beta.md", "b"));
    work.desk.files.open_blank(Some(work.folder.clone()));
    work.desk.browser.open_file();
    work.ask_for(&alpha.with_file_name("al"));
    wait("the first", || work.rows() == ["alpha.md", ""]);
    work.ask_for(&beta.with_file_name("be"));
    work.run(sel!(insertTab:));
    wait("the completion", || palette.query().ends_with("/beta.md"));

    work.ask_for(&work.folder.join("typo/notes.md"));
    wait("nothing", || work.rows() == ["", ""]);
    work.run(sel!(insertNewline:));
    assert!(palette.is_open(), "a mistyped path stays to be corrected");
    assert!(palette.query().ends_with("typo/notes.md"));
}

fn renaming_onto_the_only_copy(work: &Work) {
    let files = &work.desk.files;
    let gone = work.file("gone.md", "only copy");
    files.open(&gone);
    fs::remove_file(&gone).unwrap();
    files.check_disk();
    files.open(&work.file("a.md", "a"));
    assert!(files.rename_problem("gone").is_some());
    assert!(files.rename("gone").is_err());
    assert_eq!(files.rename("other"), Ok(()));

    files.open(&gone);
    fs::write(&gone, "back").unwrap();
    files.check_disk();
    let editor = files.editor().unwrap();
    assert_eq!(editor.source(), "back");
    editor.undoManager().unwrap().undo();
    assert_eq!(editor.source(), "only copy");
}
