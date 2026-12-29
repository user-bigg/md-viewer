use std::time::Instant;

use md_viewer::ui::editor::Editor;
use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSFont, NSFontAttributeName, NSTextInputClient, NSWindow,
    NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRange, NSRect, NSSize, NSString};

fn main() {
    let mtm = MainThreadMarker::new().unwrap();
    NSApplication::sharedApplication(mtm);
    let (window, editor) = open(mtm, "## Привет\n\nтекст **жирный** 👋\n");

    assert_eq!(visible(&editor), "# Привет\n\nтекст жирный 👋\n");
    window.makeFirstResponder(Some(&editor));
    select(&editor, 0);
    assert_eq!(visible(&editor), "## Привет\n\nтекст жирный 👋\n");
    select(&editor, 20);
    assert_eq!(visible(&editor), "# Привет\n\nтекст **жирный** 👋\n");

    let original = editor.string().to_string();
    insert(&editor, "очень ");
    assert_eq!(
        editor.string().to_string(),
        original.replace("**жирный", "**жочень ирный")
    );
    editor.undoManager().unwrap().undo();
    assert_eq!(editor.string().to_string(), original);
    assert_eq!(visible(&editor), "# Привет\n\nтекст **жирный** 👋\n");

    window.makeFirstResponder(None);
    assert_eq!(visible(&editor), "# Привет\n\nтекст жирный 👋\n");

    let large = "## Heading\n\nSome **bold** and `code` текст.\n\n".repeat(20_000);
    let started = Instant::now();
    editor.load(&large);
    println!("load {} KB: {:?}", large.len() / 1024, started.elapsed());
    window.makeFirstResponder(Some(&editor));
    select(&editor, 14);
    let started = Instant::now();
    for _ in 0..3 {
        insert(&editor, "x");
    }
    println!("one key press: {:?}", started.elapsed() / 3);

    assert!(editor.textLayoutManager().is_some(), "fell back to TextKit 1");
    println!("editor test passed");
}

fn open(mtm: MainThreadMarker, source: &str) -> (Retained<NSWindow>, Retained<Editor>) {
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
    editor.load(source);
    (window, editor)
}

fn select(editor: &Editor, location: usize) {
    editor.setSelectedRange(NSRange::new(location, 0));
}

fn insert(editor: &Editor, text: &str) {
    unsafe { editor.insertText_replacementRange(&NSString::from_str(text), editor.selectedRange()) };
}

fn visible(editor: &Editor) -> String {
    let units: Vec<u16> = editor.string().to_string().encode_utf16().collect();
    let storage = unsafe { editor.textStorage() }.unwrap();
    let shown: Vec<u16> = (0..units.len())
        .filter(|&index| {
            let font = unsafe {
                storage.attribute_atIndex_effectiveRange(NSFontAttributeName, index, std::ptr::null_mut())
            };
            font.unwrap().downcast::<NSFont>().unwrap().pointSize() > 1.0
        })
        .map(|index| units[index])
        .collect();
    String::from_utf16(&shown).unwrap()
}
