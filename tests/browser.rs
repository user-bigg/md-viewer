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
                started.elapsed() < Duration::from_secs(10),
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
    preview(&desk);
    page_under_palette(&desk);
    commands_during_preview(&desk);
    changing_projects(&desk);
    paging_to_the_end(&desk);
    code_of_others(&desk);
    fs::remove_dir_all(&desk.folder).unwrap();
    check_window_place(mtm);
    println!("browser test passed");
}

fn code_of_others(desk: &Desk) {
    while desk.files.tab_count() > 1 {
        desk.files.close_current();
    }
    let library = desk.folder.join("shop/vendor/lib/README.md");
    fs::create_dir_all(library.parent().unwrap()).unwrap();
    fs::write(&library, "library").unwrap();
    fs::write(library.with_file_name("CHANGES.md"), "changes").unwrap();
    let shop = desk.folder.join("shop/plan.md");
    fs::write(&shop, "plan").unwrap();
    desk.files.open(&shop);
    if !desk.browser.is_sidebar_open() {
        desk.browser.toggle_sidebar();
    }
    let has = |name: &str| desk.rows().iter().any(|row| row == name);
    desk.wait("the shop", || has("plan"));
    assert!(!has("vendor") && !has("lib"));
    desk.files.open(&library);
    desk.wait("the library", || has("lib") && has("CHANGES") && has("plan"));
    assert!(!has("vendor"));
    desk.files.close_current();
    desk.wait("the shop alone", || has("plan") && !has("CHANGES"));
    desk.browser.toggle_sidebar();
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

    desk.files.browse(&desk.folder.join("other/alone.md"));
    desk.wait("both folders", || {
        let rows = desk.rows();
        rows[0] == "work" && rows.ends_with(&["other".to_owned(), "alone".to_owned()])
    });
    assert!(desk.rows().contains(&"docs".to_owned()));
    let work = list.itemAtRow(0).unwrap();
    unsafe { list.collapseItem(Some(&work)) };
    assert_eq!(
        desk.rows(),
        ["work", "other", "alone"],
        "a project folds like a folder"
    );
    fs::write(desk.folder.join("other/more.md"), "").unwrap();
    desk.browser.refresh_if_shown();
    desk.wait("the new file", || desk.rows().contains(&"more".to_owned()));
    assert_eq!(
        desk.rows(),
        ["work", "other", "alone", "more"],
        "and stays folded"
    );
    fs::remove_file(desk.folder.join("other/more.md")).unwrap();
    desk.browser.refresh_if_shown();
    desk.wait("the old list", || desk.rows().len() == 3);
    let work = list.itemAtRow(0).unwrap();
    unsafe { list.expandItem(Some(&work)) };
    let last = list.numberOfRows() - 1;
    assert_eq!(list.selectedRow(), last);
    list.selectRowIndexes_byExtendingSelection(&NSIndexSet::indexSetWithIndex(last as usize - 1), false);
    desk.browser.open_palette(Mode::Names);
    desk.browser.palette().type_query("other");
    desk.wait("a file by its folder", || desk.found() == ["other/alone.md"]);
    desk.press(sel!(cancelOperation:));
    desk.select("note 10");
    desk.wait("one folder again", || !desk.rows().contains(&"alone".to_owned()));
    assert!(
        !desk.rows().contains(&"work".to_owned()),
        "a single folder needs no name"
    );
    desk.files.browse(&desk.folder.join("work/README.md"));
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
    assert_eq!(desk.found()[0], "note 10.md", "the previous file comes first");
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

fn preview(desk: &Desk) {
    let tabs = || -> Vec<String> {
        let tabs = desk.files.bar().shown();
        tabs.iter()
            .map(|tab| format!("{}{}", if tab.is_current() { ">" } else { "" }, tab.text()))
            .collect()
    };
    let palette = desk.browser.palette();
    let shown = || desk.files.previewed().map(|editor| editor.source());
    desk.files.open(&desk.folder.join("work/README.md"));
    desk.editor().setSelectedRange(NSRange::new(3, 0));
    let before = (tabs(), desk.editor().source(), desk.files.recent_paths());

    desk.browser.open_palette(Mode::Names);
    desk.wait("the list", || desk.found().len() > 3);
    assert_ne!(desk.found()[0], "README.md", "the previous tab comes first");
    let soon = NSDate::dateWithTimeIntervalSinceNow(0.1);
    NSRunLoop::currentRunLoop().runUntilDate(&soon);
    assert_eq!(shown(), None, "opening the list changes nothing");
    palette.type_query("note 10");
    desk.wait("the found file", || shown().as_deref() == Some("ten"));
    assert!(desk.files.previewed().unwrap().window().is_some());
    palette.type_query("note 2");
    desk.wait("an open tab", || shown().is_some_and(|text| text.contains("two")));
    assert!(tabs().contains(&">note 2 •".to_owned()), "{:?}", tabs());
    palette.type_query("");
    desk.wait("the old page", || shown().is_none());
    desk.press(sel!(moveDown:));
    desk.wait("the next row", || shown().is_some());
    desk.press(sel!(cancelOperation:));
    assert_eq!(shown(), None);
    assert_eq!(
        (tabs(), desk.editor().source(), desk.files.recent_paths()),
        before
    );
    assert_eq!(desk.editor().selectedRange().location, 3);
    assert!(desk.editor().window().is_some());

    desk.browser.open_palette(Mode::Contents);
    palette.type_query("Readme");
    desk.wait("a match in this page", || {
        desk.files
            .previewed()
            .is_some_and(|editor| editor.shown_place().is_some_and(|place| place.len() == 6))
    });
    desk.press(sel!(cancelOperation:));
    assert_eq!(
        desk.editor().selectedRange(),
        NSRange::new(3, 0),
        "the caret comes back"
    );

    desk.browser.open_palette(Mode::Names);
    palette.type_query("note 10");
    desk.wait("the found file", || shown().as_deref() == Some("ten"));
    desk.press(sel!(insertNewline:));
    assert_eq!(shown(), None);
    assert_eq!(desk.editor().source(), "ten");
    assert!(tabs().contains(&">note 10".to_owned()));
}

fn page_under_palette(desk: &Desk) {
    let palette = desk.browser.palette();
    let filler = "a line of text\n\n".repeat(200);
    let text = format!("opening word\n\n{filler}distant word\n\nnearby phrase\n\n{filler}");
    fs::write(desk.folder.join("work/tall.md"), text).unwrap();
    let previewed = || desk.files.previewed().unwrap();
    let top = || {
        let scroll = previewed().enclosingScrollView().unwrap();
        assert_eq!(scroll.contentInsets().top, 0.0, "no room is made for the palette");
        scroll.contentView().bounds()
    };
    let is_shown = |text: &str| {
        let editor = desk.files.previewed();
        editor.is_some_and(|editor| {
            let place = editor.shown_place();
            place.is_some_and(|place| {
                let range = NSRange::new(place.start, place.len());
                editor.string().substringWithRange(range).to_string() == text
            })
        })
    };

    desk.browser.open_palette(Mode::Names);
    desk.wait("the tall file", || desk.found().contains(&"tall.md".to_owned()));
    palette.type_query("tall");
    desk.wait("its page", || desk.files.previewed().is_some());
    assert_eq!(top().origin.y, 0.0, "a page chosen by name stands as usual");
    assert!(!palette.has_glimpse());
    desk.press(sel!(cancelOperation:));

    desk.browser.open_palette(Mode::Contents);
    palette.type_query("opening word");
    desk.wait("the first line", || is_shown("opening word"));
    assert_eq!(top().origin.y, 0.0, "there is nothing to scroll to");
    assert!(palette.has_glimpse(), "a covered match shows through the palette");
    desk.wait("the end of the glimpse", || !palette.has_glimpse());

    palette.type_query("distant word");
    desk.wait("the far line", || is_shown("distant word"));
    let far = top();
    let found = previewed().shown_frame().unwrap().origin.y;
    let share = (found - far.origin.y) / far.size.height;
    assert!((0.6..0.7).contains(&share), "the match is at {share} of the page");
    assert!(!palette.has_glimpse(), "a visible match needs no glimpse");

    palette.type_query("nearby phrase");
    desk.wait("the next line", || is_shown("nearby phrase"));
    assert_eq!(top().origin.y, far.origin.y, "a visible match moves nothing");
    desk.press(sel!(insertNewline:));
    let scroll = desk.editor().enclosingScrollView().unwrap();
    let moved = scroll.contentView().bounds().origin.y - far.origin.y;
    assert!(moved.abs() < 1.0, "choosing moves the page by {moved}");
}

fn commands_during_preview(desk: &Desk) {
    let palette = desk.browser.palette();
    let shown = || desk.files.previewed().map(|editor| editor.source());
    let (a, b) = (
        desk.folder.join("work/README.md"),
        desk.folder.join("work/note 10.md"),
    );
    desk.files.open(&b);
    desk.files.open(&a);
    let index = {
        let tabs = desk.files.bar().shown();
        tabs.iter().position(|tab| tab.text() == "note 10").unwrap()
    };
    desk.browser.open_palette(Mode::Names);
    palette.type_query("note 10");
    desk.wait("the preview of a tab", || shown().as_deref() == Some("ten"));
    desk.files.choose_tab(index);
    assert!(!palette.is_open(), "another tab closes the palette");
    assert_eq!(desk.editor().source(), "ten");
    assert!(desk.editor().window().is_some(), "the page is on screen");

    desk.files.open(&a);
    fs::write(&b, "new words").unwrap();
    desk.browser.open_palette(Mode::Contents);
    palette.type_query("words");
    desk.wait("the text on disk", || shown().as_deref() == Some("new words"));
    let zoom = desk.files.zoom();
    desk.files.set_zoom(1.5);
    assert_eq!(desk.files.previewed().unwrap().zoom(), 1.5);
    desk.files.set_zoom(zoom);
    desk.press(sel!(insertNewline:));
    assert_eq!(desk.editor().source(), "new words");
    assert_eq!(desk.editor().selectedRange(), NSRange::new(4, 5));

    let long = "start\n\n".to_owned() + &"a line of text\n".repeat(20_000);
    fs::write(desk.folder.join("work/long.md"), &long).unwrap();
    desk.browser.open_palette(Mode::Names);
    desk.wait("the long file", || desk.found().contains(&"long.md".to_owned()));
    palette.type_query("long");
    desk.wait("the start of a long file", || {
        shown().is_some_and(|text| text.starts_with("start") && text.len() < long.len())
    });
    desk.press(sel!(insertNewline:));
    assert_eq!(desk.editor().source(), long);
}

fn changing_projects(desk: &Desk) {
    for (path, text) in [
        ("p/b/docs/x.md", "from first"),
        ("q/b/docs/x.md", "from second"),
        ("q/c/docs/y.md", "yyy"),
    ] {
        let path = desk.folder.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    fs::write(desk.folder.join("p/b/top.md"), "top").unwrap();
    while desk.files.tab_count() > 1 {
        desk.files.close_current();
    }
    desk.files.open(&desk.folder.join("p/b/top.md"));
    desk.browser.open_palette(Mode::Names);
    desk.press(sel!(cancelOperation:));
    desk.files.open(&desk.folder.join("q/b/docs/x.md"));
    desk.files.open(&desk.folder.join("q/c/docs/y.md"));
    let roots = desk.browser.roots();
    desk.browser.open_palette(Mode::Contents);
    desk.browser.palette().type_query("from second");
    desk.wait("the second file", || desk.found().len() == 1);
    desk.press(sel!(insertNewline:));
    assert_eq!(
        desk.editor().source(),
        "from second",
        "equal names do not mix files"
    );
    let soon = NSDate::dateWithTimeIntervalSinceNow(0.2);
    NSRunLoop::currentRunLoop().runUntilDate(&soon);
    assert_eq!(desk.browser.roots(), roots, "a late scan changes no projects");
}

fn paging_to_the_end(desk: &Desk) {
    for name in ["paging one", "paging two"] {
        fs::write(desk.folder.join(format!("q/c/docs/{name}.md")), name).unwrap();
    }
    desk.files.open(&desk.folder.join("q/c/docs/y.md"));
    desk.browser.open_palette(Mode::Names);
    desk.browser.palette().type_query("paging");
    desk.wait("both files", || desk.found().len() == 2);
    let last = desk.found()[1].clone();
    desk.press(sel!(scrollPageDown:));
    desk.press(sel!(scrollPageDown:));
    desk.press(sel!(insertNewline:));
    let chosen = format!("{}.md", desk.editor().source());
    assert!(last.ends_with(&chosen), "{chosen} is chosen, not {last}");
}

fn check_window_place(mtm: MainThreadMarker) {
    let name = NSString::from_str(&format!("MDVTestWindow{}", std::process::id()));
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
    let middle = |frame: NSRect| frame.origin.x + frame.size.width / 2.0;
    let screen = first.screen().unwrap().visibleFrame();
    let off = middle(first.frame()) - middle(screen);
    assert!(off.abs() < 2.0, "a new window is {off} pt off the center");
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
