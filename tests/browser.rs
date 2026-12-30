use std::{
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

use md_viewer::ui::{
    app,
    browser::Browser,
    editor::Editor,
    files::{Ask, Files, Unsaved},
    palette::Mode,
};
use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained, sel};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSControlTextEditingDelegate, NSFont, NSFontAttributeName,
    NSTextField, NSTextInputClient, NSTextView, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{NSDate, NSIndexSet, NSPoint, NSRange, NSRect, NSRunLoop, NSSize, NSString};

struct Never;

impl Ask for Never {
    fn about_unsaved(&self, name: &str) -> Unsaved {
        panic!("asked about {name}")
    }

    fn whether_to_reload(&self, name: &str) -> bool {
        panic!("asked about {name}")
    }

    fn whether_to_overwrite(&self, name: &str) -> bool {
        panic!("asked about {name}")
    }

    fn where_to_save(&self, _usual: &Path) -> Option<PathBuf> {
        panic!("asked for a place")
    }

    fn show_error(&self, title: &str, reason: &str) {
        panic!("{title}: {reason}")
    }
}

struct Desk {
    folder: PathBuf,
    window: Retained<NSWindow>,
    files: Rc<Files>,
    browser: Rc<Browser>,
}

impl Desk {
    fn wait(&self, what: &str, is_done: impl Fn() -> bool) {
        let started = Instant::now();
        while !is_done() {
            assert!(
                started.elapsed() < Duration::from_secs(3),
                "waited too long for {what}"
            );
            let soon = NSDate::dateWithTimeIntervalSinceNow(0.005);
            NSRunLoop::currentRunLoop().runUntilDate(&soon);
        }
    }

    fn editor(&self) -> Retained<Editor> {
        self.files.editor().unwrap()
    }

    fn rows(&self) -> Vec<String> {
        let list = self.browser.sidebar().list();
        (0..list.numberOfRows())
            .filter_map(|row| list.viewAtColumn_row_makeIfNecessary(0, row, true))
            .map(|view| view.subviews().objectAtIndex(0))
            .map(|field| field.downcast::<NSTextField>().unwrap().stringValue().to_string())
            .collect()
    }

    fn select(&self, name: &str) {
        let row = self.rows().iter().position(|row| row == name).expect(name);
        let list = self.browser.sidebar().list();
        list.selectRowIndexes_byExtendingSelection(&NSIndexSet::indexSetWithIndex(row), false);
    }

    fn found(&self) -> Vec<String> {
        let found = self.browser.palette().found();
        found.into_iter().map(|found| found.file).collect()
    }

    fn press(&self, command: objc2::runtime::Sel) {
        let palette = self.browser.palette();
        let mtm = MainThreadMarker::new().unwrap();
        let field = NSTextField::new(mtm);
        let text = NSTextView::new(mtm);
        assert!(unsafe { palette.control_textView_doCommandBySelector(&field, &text, command) });
    }
}

fn main() {
    let mtm = MainThreadMarker::new().unwrap();
    NSApplication::sharedApplication(mtm);
    let folder = std::env::temp_dir().join(format!("mdv-browser-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    for (path, text) in [
        ("work/README.md", "# Readme\n"),
        ("work/note 10.md", "ten"),
        ("work/note 2.md", "two"),
        ("work/docs/deep/api.md", "first\n\nsecond слово here"),
        ("work/image.png", ""),
        ("other/alone.md", "alone"),
    ] {
        let path = folder.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    let frame = NSRect::new(NSPoint::ZERO, NSSize::new(960.0, 700.0));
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
    let files = Files::new(mtm, window.clone(), Box::new(Never), || {});
    let browser = Browser::new(mtm, window.clone(), files.clone(), frame);
    let desk = Desk {
        folder,
        window,
        files,
        browser,
    };
    assert!(desk.files.open(&desk.folder.join("work/README.md")));
    sidebar(&desk);
    palette(&desk);
    content_search(&desk);
    fs::remove_dir_all(&desk.folder).unwrap();
    check_window_place(mtm);
    println!("browser test passed");
}

fn sidebar(desk: &Desk) {
    assert!(!desk.browser.is_sidebar_open(), "the sidebar is closed at first");
    let width = desk.editor().frame().size.width;
    desk.browser.toggle_sidebar();
    desk.wait("the list", || !desk.rows().is_empty());
    assert_eq!(desk.rows(), ["docs", "note 2", "note 10", "README"]);
    assert!(desk.editor().frame().size.width < width - 200.0);
    let list = desk.browser.sidebar().list();
    assert_eq!(list.selectedRow(), 3, "the open file is selected");

    desk.select("note 2");
    assert_eq!(desk.editor().source(), "two");
    desk.editor().setEditable(true);
    unsafe {
        desk.editor()
            .insertText_replacementRange(&NSString::from_str("edited "), NSRange::new(0, 0));
    }
    assert_eq!(desk.rows()[1], "note 2 •", "a dot marks unsaved text");
    desk.select("README");
    assert_eq!(desk.rows()[1], "note 2 •", "also when another file is open");
    assert_eq!(desk.editor().source(), "# Readme\n");

    desk.files.open(&desk.folder.join("work/docs/deep/api.md"));
    assert_eq!(
        desk.rows()[..3],
        ["docs", "deep", "api"],
        "folders open for the current file"
    );
    assert_eq!(list.selectedRow(), 2);

    fs::write(desk.folder.join("work/new.md"), "").unwrap();
    desk.browser.refresh_if_shown();
    desk.wait("the new file", || desk.rows().contains(&"new".to_owned()));
    assert_eq!(
        desk.rows()[..3],
        ["docs", "deep", "api"],
        "folders stay open after a refresh"
    );

    let docs = list.itemAtRow(0).unwrap();
    unsafe { list.collapseItem(Some(&docs)) };
    unsafe {
        desk.editor()
            .insertText_replacementRange(&NSString::from_str("x"), NSRange::new(0, 0));
    }
    assert_eq!(desk.rows()[1], "new", "a folder stays collapsed while typing");
    desk.editor().undoManager().unwrap().undo();

    desk.files.open(&desk.folder.join("other/alone.md"));
    desk.wait("the other folder", || desk.rows() == ["alone"]);
    desk.files.open(&desk.folder.join("work/README.md"));
    desk.wait("the first folder", || desk.rows().len() > 3);
    desk.browser.toggle_sidebar();
    assert!(!desk.browser.is_sidebar_open());
    assert_eq!(
        desk.editor().frame().size.width,
        width,
        "the page takes the whole window again"
    );
}

fn palette(desk: &Desk) {
    let palette = desk.browser.palette();
    desk.browser.open_palette(Mode::Names);
    assert!(palette.is_open());
    desk.wait("all files", || desk.found().len() == 5);
    assert_eq!(desk.found()[0], "README.md", "recent files come first");
    palette.type_query("note");
    assert_eq!(desk.found(), ["note 2.md", "note 10.md"]);
    desk.press(sel!(moveDown:));
    desk.press(sel!(moveDown:));
    fs::write(desk.folder.join("work/note.md"), "").unwrap();
    desk.browser.refresh_if_shown();
    desk.wait("the third note", || desk.found().len() == 3);
    desk.press(sel!(insertNewline:));
    assert!(!palette.is_open());
    assert_eq!(desk.editor().source(), "ten");

    desk.browser.open_palette(Mode::Names);
    palette.type_query("zzz");
    assert!(desk.found().is_empty());
    desk.press(sel!(insertNewline:));
    assert!(palette.is_open(), "nothing to open");
    desk.press(sel!(cancelOperation:));
    assert!(!palette.is_open());
    assert_eq!(desk.editor().source(), "ten");
}

fn content_search(desk: &Desk) {
    let palette = desk.browser.palette();
    desk.browser.open_palette(Mode::Contents);
    palette.type_query("edited");
    desk.wait("unsaved text", || desk.found() == ["note 2.md"]);
    palette.type_query("СЛОВО");
    palette.type_query("слово");
    desk.wait("the word", || desk.found() == ["docs/deep/api.md"]);
    desk.press(sel!(insertNewline:));
    assert!(desk.editor().source().starts_with("first"));
    assert_eq!(
        desk.editor().selectedRange(),
        NSRange::new(14, 5),
        "the found text is selected"
    );
    assert!(!desk.editor().isEditable(), "searching keeps reading mode");
    assert!(desk.window.title().to_string().starts_with("api.md"));
    fs::write(desk.folder.join("work/docs/bold.md"), "**bold** text").unwrap();
    desk.browser.open_palette(Mode::Contents);
    palette.type_query("bold");
    desk.wait("the bold word", || desk.found() == ["docs/bold.md"]);
    desk.press(sel!(insertNewline:));
    let storage = unsafe { desk.editor().textStorage() }.unwrap();
    let marker =
        unsafe { storage.attribute_atIndex_effectiveRange(NSFontAttributeName, 0, std::ptr::null_mut()) };
    let size = marker.unwrap().downcast::<NSFont>().unwrap().pointSize();
    assert!(size > 1.0, "the source of the found text is visible");
}

fn check_window_place(mtm: MainThreadMarker) {
    let name = NSString::from_str("MDVTestWindow");
    let open = || {
        let frame = NSRect::new(NSPoint::ZERO, NSSize::new(500.0, 400.0));
        let style = NSWindowStyleMask::Titled | NSWindowStyleMask::Resizable;
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                frame,
                style,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        unsafe { window.setReleasedWhenClosed(false) };
        app::remember_frame(&window, &name);
        window
    };
    NSWindow::removeFrameUsingName(&name, mtm);
    let first = open();
    assert_ne!(first.frame().origin, NSPoint::ZERO, "a new window is centered");
    let mut place = first.frame();
    place.origin.x += 30.0;
    place.size.width += 70.0;
    first.setFrame_display(place, false);
    first.setFrameAutosaveName(&NSString::new());
    let second = open();
    assert_eq!(
        second.frame(),
        place,
        "the next window opens where the last one was"
    );
    second.setFrameAutosaveName(&NSString::new());
    NSWindow::removeFrameUsingName(&name, mtm);
}
